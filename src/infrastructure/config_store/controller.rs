use crate::domain::mihomo_config::MihomoConfig;

use std::{borrow::Cow, net::Ipv4Addr, num::NonZeroU16};

use anyhow::{bail, Context, Result};
use nix::{ifaddrs::InterfaceAddress, net::if_::InterfaceFlags};

const FIELD: &str = "mihomo_config.external_controller";

/// Resolve only the local override, leaving the manager config reusable on the next render.
pub(super) fn resolve<I>(
    config: &MihomoConfig,
    interfaces: impl FnOnce() -> nix::Result<I>,
) -> Result<Cow<'_, MihomoConfig>>
where
    I: IntoIterator<Item = InterfaceAddress>,
{
    let Some(target) = config
        .external_controller
        .as_deref()
        .and_then(|value| value.strip_prefix("if://"))
    else {
        return Ok(Cow::Borrowed(config));
    };

    let (name, port) = target
        .split_once(':')
        .with_context(|| format!("invalid `{FIELD}`: expected if://<interface>:<port>"))?;
    if matches!(name, "" | "." | "..")
        || name.len() >= libc::IFNAMSIZ
        || name.contains(['/', '?', '#'])
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("invalid interface name in `{FIELD}`: expected if://<interface>:<port>");
    }
    let port = port
        .parse::<NonZeroU16>()
        .ok()
        .filter(|_| port.bytes().all(|b| b.is_ascii_digit()))
        .with_context(|| format!("invalid port in `{FIELD}`: expected a number from 1 to 65535"))?;

    let entries = interfaces().map_err(|error| {
        anyhow::anyhow!("failed to query interface `{name}` for `{FIELD}`: {error}")
    })?;
    let ip = interface_ipv4(name, entries)?;
    let mut resolved = config.clone();
    resolved.external_controller = Some(format!("{ip}:{port}"));
    Ok(Cow::Owned(resolved))
}

fn interface_ipv4(
    name: &str,
    entries: impl IntoIterator<Item = InterfaceAddress>,
) -> Result<Ipv4Addr> {
    let mut found = false;
    let mut address = None;
    for entry in entries {
        // Linux may return an IPv4 address label such as eth0:1 instead of eth0.
        if entry.interface_name.split(':').next() != Some(name) {
            continue;
        }
        found = true;
        if !entry.flags.contains(InterfaceFlags::IFF_UP) {
            bail!("interface `{name}` for `{FIELD}` is down");
        }
        let Some(addr) = entry
            .address
            .as_ref()
            .and_then(|addr| addr.as_sockaddr_in())
        else {
            continue;
        };
        let ip = addr.ip();
        if ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() {
            continue;
        }
        if address.is_some_and(|previous| previous != ip) {
            bail!("interface `{name}` has multiple IPv4 addresses. Set `{FIELD}` to an explicit IP:port");
        }
        address = Some(ip);
    }

    if !found {
        bail!("interface `{name}` for `{FIELD}` not found");
    }
    address.with_context(|| format!("interface `{name}` for `{FIELD}` has no usable IPv4 address"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::mihomo_config::merge_mihomo_override;
    use std::net::SocketAddr;

    fn controller(value: &str) -> MihomoConfig {
        toml::from_str(&format!("external_controller = {value:?}")).unwrap()
    }

    fn entry(name: &str, addr: &str) -> InterfaceAddress {
        InterfaceAddress {
            interface_name: name.into(),
            flags: InterfaceFlags::IFF_UP,
            address: Some(addr.parse::<SocketAddr>().unwrap().into()),
            netmask: None,
            broadcast: None,
            destination: None,
        }
    }

    fn unexpected_lookup() -> nix::Result<Vec<InterfaceAddress>> {
        panic!("unexpected interface lookup")
    }

    #[test]
    fn ordinary_controller_values_do_not_query_interfaces() {
        for value in [
            "",
            "tailscale0:9090",
            "127.0.0.1:80",
            "[::1]:9090",
            ":9090",
            "0.0.0.0:9090",
        ] {
            let config = controller(value);
            let result = resolve(&config, unexpected_lookup).unwrap();
            assert_eq!(result.external_controller.as_deref(), Some(value));
        }
    }

    #[test]
    fn malformed_targets_fail_before_lookup() {
        for value in [
            "if://",
            "if://:9090",
            "if://lo",
            "if://lo:",
            "if://lo:0",
            "if://lo:65536",
            "if://lo:+80",
            "if://lo:http",
            "if://lo:80:90",
            "if://lo:9090/path",
            "if://lo/eth0:90",
            "if://lo 0:9090",
            "if://0123456789abcdef:9090",
        ] {
            let error = resolve(&controller(value), unexpected_lookup).unwrap_err();
            assert!(error.to_string().contains(FIELD), "{value}: {error}");
        }
    }

    #[test]
    fn every_render_uses_the_current_distinct_ipv4_and_preserves_the_override() {
        let config = controller("if://wg-0.1:9090");
        let mut yaml = String::from("external-controller: 0.0.0.0:9090\n");
        for ip in ["100.64.0.1", "100.64.0.2"] {
            let addr = entry("wg-0.1", &format!("{ip}:0"));
            let result = resolve(&config, || {
                Ok([
                    entry("wg-0.10", "192.0.2.1:0"),
                    entry("wg-0.1", "[fd00::1]:0"),
                    addr.clone(),
                    addr,
                ])
            })
            .unwrap();
            yaml = merge_mihomo_override(&yaml, &result).unwrap().unwrap();
            assert_eq!(yaml, format!("external-controller: {ip}:9090\n"));
            assert!(merge_mihomo_override(&yaml, &result).unwrap().is_none());
            assert_eq!(
                config.external_controller.as_deref(),
                Some("if://wg-0.1:9090")
            );
        }
    }

    #[test]
    fn unusable_or_ambiguous_interfaces_fail_with_context() {
        let config = controller("if://vpn0:9090");
        let mut down = entry("vpn0", "192.0.2.1:0");
        down.flags = InterfaceFlags::empty();
        for (query, reason) in [
            (Err(nix::errno::Errno::EIO), "failed to query"),
            (Ok(vec![entry("vpn1", "192.0.2.1:0")]), "not found"),
            (Ok(vec![down]), "is down"),
            (
                Ok(vec![
                    entry("vpn0", "[::1]:0"),
                    entry("vpn0", "0.0.0.0:0"),
                    entry("vpn0", "224.0.0.1:0"),
                    entry("vpn0", "255.255.255.255:0"),
                ]),
                "no usable IPv4",
            ),
            (
                Ok(vec![
                    entry("vpn0", "192.0.2.1:0"),
                    entry("vpn0:1", "192.0.2.2:0"),
                ]),
                "multiple IPv4",
            ),
        ] {
            let error = resolve(&config, || query).unwrap_err().to_string();
            for expected in [FIELD, "vpn0", reason] {
                assert!(error.contains(expected), "{error}");
            }
        }
    }
}
