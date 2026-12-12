use std::{collections::BTreeMap, fmt::Write};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_ignored::Path as IgnoredPath;
use serde_yaml::{Mapping, Value as YamlValue};

type ValueMap = toml::map::Map<String, toml::Value>;

/// Sparse local overrides for Mihomo's non-dynamic configuration.
///
/// Every field is optional on purpose: an omitted TOML key does not produce a
/// YAML patch and therefore leaves the remote configuration untouched.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct MihomoConfig {
    pub port: Option<u16>,
    pub socks_port: Option<u16>,
    pub mixed_port: Option<u16>,
    pub redir_port: Option<u16>,
    pub tproxy_port: Option<u16>,
    pub ss_config: Option<String>,
    pub vmess_config: Option<String>,
    pub inbound_tfo: Option<bool>,
    pub inbound_mptcp: Option<bool>,
    pub authentication: Option<Vec<String>>,
    pub skip_auth_prefixes: Option<Vec<String>>,
    pub lan_allowed_ips: Option<Vec<String>>,
    pub lan_disallowed_ips: Option<Vec<String>>,
    pub allow_lan: Option<bool>,
    pub bind_address: Option<String>,
    pub mode: Option<MihomoMode>,
    pub unified_delay: Option<bool>,
    pub log_level: Option<MihomoLogLevel>,
    pub ipv6: Option<bool>,
    pub external_controller: Option<String>,
    pub external_controller_routing_mark: Option<i32>,
    pub external_controller_pipe: Option<String>,
    pub external_controller_unix: Option<String>,
    pub external_controller_tls: Option<String>,
    pub external_controller_cors: Option<ExternalControllerCors>,
    pub external_ui: Option<String>,
    pub external_ui_url: Option<String>,
    pub external_ui_name: Option<String>,
    pub external_doh_server: Option<String>,
    pub secret: Option<String>,
    pub interface_name: Option<String>,
    pub routing_mark: Option<i32>,
    pub geo_auto_update: Option<bool>,
    pub geo_update_interval: Option<u16>,
    pub geodata_mode: Option<bool>,
    pub geodata_loader: Option<String>,
    pub geosite_matcher: Option<String>,
    pub global_client_fingerprint: Option<String>,
    pub global_ua: Option<String>,
    pub etag_support: Option<bool>,
    pub tcp_concurrent: Option<bool>,
    pub find_process_mode: Option<FindProcessMode>,
    pub keep_alive_idle: Option<u32>,
    pub keep_alive_interval: Option<u32>,
    pub disable_keep_alive: Option<bool>,
    pub geox_url: Option<GeoxUrl>,
    pub tls: Option<TlsConfig>,
    pub experimental: Option<ExperimentalConfig>,
    pub hosts: Option<ValueMap>,
    pub profile: Option<ProfileConfig>,
    pub tun: Option<TunConfig>,
    pub sniffer: Option<SnifferConfig>,
    pub dns: Option<DnsConfig>,
    pub ntp: Option<NtpConfig>,
    pub iptables: Option<IptablesConfig>,
    pub tuic_server: Option<TuicServerConfig>,
    pub clash_for_android: Option<ClashForAndroidConfig>,
    pub listeners: Option<Vec<ListenerConfig>>,
    // Reinsert these fields at their original paths when building the overlay.
    #[serde(skip)]
    unmodeled: Vec<UnmodeledField>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum MihomoMode {
    #[serde(rename = "global", alias = "Global")]
    Global,
    #[serde(rename = "rule", alias = "Rule")]
    Rule,
    #[serde(rename = "direct", alias = "Direct")]
    Direct,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum MihomoLogLevel {
    #[serde(rename = "silent", alias = "Silent")]
    Silent,
    #[serde(rename = "error", alias = "Error")]
    Error,
    #[serde(rename = "warning", alias = "Warning")]
    Warning,
    #[serde(rename = "info", alias = "Info")]
    Info,
    #[serde(rename = "debug", alias = "Debug")]
    Debug,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum FindProcessMode {
    #[serde(rename = "always", alias = "Always")]
    Always,
    #[serde(rename = "strict", alias = "Strict")]
    Strict,
    #[serde(rename = "off", alias = "Off")]
    Off,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum DnsMode {
    #[serde(rename = "fake-ip", alias = "fake_ip")]
    FakeIp,
    #[serde(rename = "redir-host", alias = "redir_host")]
    RedirHost,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum DnsFilterMode {
    #[serde(rename = "blacklist", alias = "BlackList")]
    BlackList,
    #[serde(rename = "whitelist", alias = "WhiteList")]
    WhiteList,
    #[serde(rename = "rule", alias = "Rule")]
    Rule,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum TunStack {
    #[serde(rename = "system", alias = "System")]
    System,
    #[serde(rename = "gvisor", alias = "Gvisor")]
    Gvisor,
    #[serde(rename = "mixed", alias = "Mixed")]
    Mixed,
    #[serde(rename = "mips", alias = "Mips")]
    Mips,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct ExternalControllerCors {
    pub allow_origins: Option<Vec<String>>,
    pub allow_private_network: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct GeoxUrl {
    pub geoip: Option<String>,
    pub geosite: Option<String>,
    pub mmdb: Option<String>,
    pub asn: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct TlsConfig {
    pub certificate: Option<String>,
    pub private_key: Option<String>,
    pub client_auth_type: Option<String>,
    pub client_auth_cert: Option<String>,
    pub ech_key: Option<String>,
    /// Mihomo currently spells this YAML key `custom-certifactes`.
    #[serde(rename = "custom_certifactes", alias = "custom_certificates")]
    pub custom_certifactes: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct ExperimentalConfig {
    pub fingerprints: Option<Vec<String>>,
    pub quic_go_disable_gso: Option<bool>,
    pub quic_go_disable_ecn: Option<bool>,
    pub dialer_ip4p_convert: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct ProfileConfig {
    pub store_selected: Option<bool>,
    pub store_fake_ip: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct TunConfig {
    pub enable: Option<bool>,
    pub device: Option<String>,
    pub stack: Option<TunStack>,
    #[serde(alias = "dns-mode")]
    pub dns_mode: Option<String>,
    pub dns_hijack: Option<Vec<String>>,
    pub auto_route: Option<bool>,
    pub auto_detect_interface: Option<bool>,
    pub mtu: Option<u32>,
    pub gso: Option<bool>,
    pub gso_max_size: Option<u32>,
    pub inet6_address: Option<Vec<String>>,
    pub iproute2_table_index: Option<i32>,
    pub iproute2_rule_index: Option<i32>,
    pub auto_redirect: Option<bool>,
    pub auto_redirect_input_mark: Option<u32>,
    pub auto_redirect_output_mark: Option<u32>,
    pub auto_redirect_iproute2_fallback_rule_index: Option<i32>,
    pub loopback_address: Option<Vec<String>>,
    pub strict_route: Option<bool>,
    pub route_address: Option<Vec<String>>,
    pub route_address_set: Option<Vec<String>>,
    pub route_exclude_address: Option<Vec<String>>,
    pub route_exclude_address_set: Option<Vec<String>>,
    pub include_interface: Option<Vec<String>>,
    pub exclude_interface: Option<Vec<String>>,
    pub include_uid: Option<Vec<u32>>,
    pub include_uid_range: Option<Vec<String>>,
    pub exclude_uid: Option<Vec<u32>>,
    pub exclude_uid_range: Option<Vec<String>>,
    pub exclude_src_port: Option<Vec<u16>>,
    pub exclude_src_port_range: Option<Vec<String>>,
    pub exclude_dst_port: Option<Vec<u16>>,
    pub exclude_dst_port_range: Option<Vec<String>>,
    pub include_android_user: Option<Vec<i32>>,
    pub include_package: Option<Vec<String>>,
    pub exclude_package: Option<Vec<String>>,
    pub include_mac_address: Option<Vec<String>>,
    pub exclude_mac_address: Option<Vec<String>>,
    pub endpoint_independent_nat: Option<bool>,
    pub udp_timeout: Option<i64>,
    pub icmp_timeout: Option<i64>,
    pub disable_icmp_forwarding: Option<bool>,
    #[serde(alias = "congestion-controller")]
    pub congestion_controller: Option<String>,
    pub file_descriptor: Option<i32>,
    pub inet4_route_address: Option<Vec<String>>,
    pub inet6_route_address: Option<Vec<String>>,
    pub inet4_route_exclude_address: Option<Vec<String>>,
    pub inet6_route_exclude_address: Option<Vec<String>>,
    pub recvmsgx: Option<bool>,
    pub sendmsgx: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct FallbackFilter {
    pub geoip: Option<bool>,
    pub geoip_code: Option<String>,
    pub ipcidr: Option<Vec<String>>,
    pub domain: Option<Vec<String>>,
    pub geosite: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct DnsConfig {
    pub enable: Option<bool>,
    pub prefer_h3: Option<bool>,
    pub ipv6: Option<bool>,
    pub ipv6_timeout: Option<u32>,
    pub use_hosts: Option<bool>,
    pub use_system_hosts: Option<bool>,
    pub respect_rules: Option<bool>,
    pub nameserver: Option<Vec<String>>,
    pub fallback: Option<Vec<String>>,
    pub fallback_filter: Option<FallbackFilter>,
    pub fallback_lazy_query: Option<bool>,
    pub listen: Option<String>,
    pub listen_routing_mark: Option<i32>,
    pub enhanced_mode: Option<DnsMode>,
    pub fake_ip_range: Option<String>,
    pub fake_ip_range6: Option<String>,
    pub fake_ip_filter: Option<Vec<String>>,
    pub fake_ip_filter_mode: Option<DnsFilterMode>,
    pub fake_ip_ttl: Option<u32>,
    pub default_nameserver: Option<Vec<String>>,
    pub cache_algorithm: Option<String>,
    pub cache_max_size: Option<u32>,
    pub nameserver_policy: Option<ValueMap>,
    pub proxy_server_nameserver: Option<Vec<String>>,
    pub proxy_server_nameserver_policy: Option<ValueMap>,
    pub direct_nameserver: Option<Vec<String>>,
    pub direct_nameserver_follow_policy: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct SnifferConfig {
    pub enable: Option<bool>,
    pub override_destination: Option<bool>,
    pub sniffing: Option<Vec<String>>,
    pub force_domain: Option<Vec<String>>,
    pub skip_src_address: Option<Vec<String>>,
    pub skip_dst_address: Option<Vec<String>>,
    pub skip_domain: Option<Vec<String>>,
    pub port_whitelist: Option<Vec<String>>,
    pub force_dns_mapping: Option<bool>,
    pub parse_pure_ip: Option<bool>,
    pub sniff: Option<BTreeMap<String, SniffingConfig>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct SniffingConfig {
    pub ports: Option<Vec<String>>,
    pub override_destination: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct NtpConfig {
    pub enable: Option<bool>,
    pub server: Option<String>,
    pub port: Option<u16>,
    pub interval: Option<u32>,
    pub dialer_proxy: Option<String>,
    pub write_to_system: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct IptablesConfig {
    pub enable: Option<bool>,
    pub inbound_interface: Option<String>,
    pub bypass: Option<Vec<String>>,
    pub dns_redirect: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct TuicServerConfig {
    pub enable: Option<bool>,
    pub listen: Option<String>,
    pub token: Option<Vec<String>>,
    pub users: Option<BTreeMap<String, String>>,
    pub certificate: Option<String>,
    pub private_key: Option<String>,
    pub congestion_controller: Option<String>,
    pub max_idle_time: Option<u32>,
    pub authentication_timeout: Option<u32>,
    pub alpn: Option<Vec<String>>,
    pub max_udp_relay_packet_size: Option<u32>,
    pub cwnd: Option<u32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct ClashForAndroidConfig {
    pub append_system_dns: Option<bool>,
    pub ui_subtitle_pattern: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(untagged)]
pub enum ListenerPort {
    Number(u16),
    Range(String),
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct ListenerConfig {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub listener_type: Option<String>,
    pub port: Option<ListenerPort>,
    pub listen: Option<String>,
    pub routing_mark: Option<i32>,
    pub rule: Option<String>,
    pub proxy: Option<String>,
    pub udp: Option<bool>,
}

#[derive(Clone, Debug)]
enum PathPart {
    Key(String),
    Index(usize),
}

#[derive(Clone, Debug)]
struct UnmodeledField {
    parent: Vec<PathPart>,
    key: String,
    value: toml::Value,
}

impl MihomoConfig {
    pub(crate) fn from_toml(source: toml::Value, strict_keys: bool) -> Result<Self> {
        let mut paths = Vec::new();
        let mut config: Self = serde_ignored::deserialize(source.clone(), |path| {
            let mut parts = Vec::new();
            collect_path(&path, &mut parts);
            paths.push(parts);
        })?;
        for mut path in paths {
            if strict_keys {
                bail!("unknown field `{}`", field_path(&path));
            }
            let Some(PathPart::Key(key)) = path.pop() else {
                bail!("expected a key for an unmodeled Mihomo setting");
            };
            let parent = path.iter().try_fold(&source, |value, part| match part {
                PathPart::Key(key) => value.get(key),
                PathPart::Index(index) => value.get(*index),
            });
            let value = parent
                .and_then(|parent| parent.get(&key))
                .with_context(|| format!("could not read unmodeled Mihomo setting `{key}`"))?;
            config.unmodeled.push(UnmodeledField {
                parent: path,
                key,
                value: value.clone(),
            });
        }
        Ok(config)
    }

    pub(crate) fn to_toml(&self) -> Result<toml::Value> {
        let mut settings =
            toml::Value::try_from(self).context("serialize Mihomo TOML overrides")?;
        for field in &self.unmodeled {
            let parent = field
                .parent
                .iter()
                .try_fold(&mut settings, |value, part| match part {
                    PathPart::Key(key) => value.get_mut(key),
                    PathPart::Index(index) => value.get_mut(*index),
                });
            let parent = parent
                .and_then(toml::Value::as_table_mut)
                .with_context(|| {
                    format!("could not place unmodeled Mihomo setting `{}`", field.key)
                })?;
            parent.insert(field.key.clone(), field.value.clone());
        }
        Ok(settings)
    }
}

fn collect_path(path: &IgnoredPath<'_>, parts: &mut Vec<PathPart>) {
    match path {
        IgnoredPath::Root => {}
        IgnoredPath::Map { parent, key } => {
            collect_path(parent, parts);
            parts.push(PathPart::Key(key.clone()));
        }
        IgnoredPath::Seq { parent, index } => {
            collect_path(parent, parts);
            parts.push(PathPart::Index(*index));
        }
        IgnoredPath::Some { parent }
        | IgnoredPath::NewtypeStruct { parent }
        | IgnoredPath::NewtypeVariant { parent } => collect_path(parent, parts),
    }
}

fn field_path(parts: &[PathPart]) -> String {
    let mut path = String::from("mihomo_config");
    for part in parts {
        match part {
            PathPart::Key(key) => {
                path.push('.');
                path.push_str(key);
            }
            PathPart::Index(index) => write!(path, "[{index}]").unwrap(),
        }
    }
    path
}

pub fn merge_mihomo_override(raw_yaml: &str, overrides: &MihomoConfig) -> Result<Option<String>> {
    let mut original: YamlValue = serde_yaml::from_str(raw_yaml)?;
    original.apply_merge()?;
    let mut merged = original.clone();
    let root = merged
        .as_mapping_mut()
        .context("Mihomo config root must be a YAML mapping")?;
    let patch = toml_to_yaml_value(&overrides.to_toml()?, &[])?;
    let YamlValue::Mapping(patch) = patch else {
        bail!("Mihomo overrides must be a YAML mapping");
    };
    merge_yaml_mapping(root, patch);

    if original == merged {
        return Ok(None);
    }
    Ok(Some(serde_yaml::to_string(&merged)?))
}

fn merge_yaml_mapping(target: &mut Mapping, patch: Mapping) {
    for (key, value) in patch {
        match (target.get_mut(&key), value) {
            (Some(YamlValue::Mapping(target)), YamlValue::Mapping(patch)) => {
                merge_yaml_mapping(target, patch);
            }
            (Some(target), value) => *target = value,
            (None, value) => {
                target.insert(key, value);
            }
        }
    }
}

fn toml_to_yaml_value(value: &toml::Value, path: &[String]) -> Result<YamlValue> {
    let value = match value {
        toml::Value::String(value) => YamlValue::String(value.clone()),
        toml::Value::Integer(value) => YamlValue::Number((*value).into()),
        toml::Value::Float(value) => YamlValue::Number((*value).into()),
        toml::Value::Boolean(value) => YamlValue::Bool(*value),
        toml::Value::Datetime(value) => YamlValue::String(value.to_string()),
        toml::Value::Array(values) => YamlValue::Sequence(
            values
                .iter()
                .map(|value| toml_to_yaml_value(value, path))
                .collect::<Result<_>>()?,
        ),
        toml::Value::Table(values) => {
            let mut mapping = Mapping::new();
            for (key, value) in values {
                let output_key = if preserve_map_key(path) {
                    key.clone()
                } else {
                    key.replace('_', "-")
                };
                let mut child_path = path.to_vec();
                child_path.push(key.clone());
                if mapping
                    .insert(
                        YamlValue::String(output_key.clone()),
                        toml_to_yaml_value(value, &child_path)?,
                    )
                    .is_some()
                {
                    bail!("multiple TOML fields in `mihomo_config{}` map to the YAML key `{output_key}`",
                        path.iter().map(|key| format!(".{key}")).collect::<String>());
                }
            }
            YamlValue::Mapping(mapping)
        }
    };
    Ok(value)
}

fn preserve_map_key(path: &[String]) -> bool {
    match path {
        [section] => section == "hosts",
        [section, map] => {
            (section == "dns"
                && (map == "nameserver_policy" || map == "proxy_server_nameserver_policy"))
                || (section == "sniffer" && map == "sniff")
                || (section == "tuic_server" && map == "users")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_overrides_merge_sections_and_preserve_subscription_values() {
        let overrides: MihomoConfig = toml::from_str(
            r#"
            mixed_port = 7890

            [tun]
            enable = true
            stack = "system"
            auto_route = true
            route_exclude_address = []

            [dns]
            enhanced_mode = "fake-ip"
            [dns.nameserver_policy]
            "domain_with_underscore.example" = ["1.1.1.1"]
            "#,
        )
        .unwrap();
        let subscription = r#"
port: 8080
tun:
  enable: false
  device: mihomo-tun0
  route-exclude-address: [192.168.0.0/16]
  future-tun-option: keep
dns:
  nameserver: [223.5.5.5]
  nameserver-policy:
    existing.example: 8.8.8.8
proxies:
  - name: subscription-node
proxy-groups:
  - name: Auto
rules:
  - MATCH,Auto
"#;
        let rendered = merge_mihomo_override(subscription, &overrides)
            .unwrap()
            .unwrap();
        let yaml: YamlValue = serde_yaml::from_str(&rendered).unwrap();
        let original: YamlValue = serde_yaml::from_str(subscription).unwrap();
        for key in ["port", "proxies", "proxy-groups", "rules"] {
            assert_eq!(yaml[key], original[key], "{key}");
        }
        assert_eq!(yaml["mixed-port"], 7890);
        assert_eq!(yaml["tun"]["enable"], true);
        assert_eq!(yaml["tun"]["stack"], "system");
        assert_eq!(yaml["tun"]["auto-route"], true);
        assert_eq!(yaml["tun"]["device"], "mihomo-tun0");
        assert_eq!(
            yaml["tun"]["route-exclude-address"],
            YamlValue::Sequence(vec![])
        );
        assert_eq!(yaml["tun"]["future-tun-option"], "keep");
        assert_eq!(yaml["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(yaml["dns"]["nameserver"], original["dns"]["nameserver"]);
        assert_eq!(
            yaml["dns"]["nameserver-policy"]["existing.example"],
            "8.8.8.8"
        );
        assert_eq!(
            yaml["dns"]["nameserver-policy"]["domain_with_underscore.example"][0],
            "1.1.1.1"
        );
        assert!(merge_mihomo_override(&rendered, &overrides)
            .unwrap()
            .is_none());
    }

    #[test]
    fn merge_applies_overrides_to_already_inherited_yaml_fields() {
        let subscription =
            "base: &base\n  device: mihomo-tun0\ntun:\n  <<: *base\n  enable: false\n";
        assert!(
            merge_mihomo_override(subscription, &MihomoConfig::default())
                .unwrap()
                .is_none()
        );
        let overrides = toml::from_str("[tun]\nenable = true").unwrap();
        let rendered = merge_mihomo_override(subscription, &overrides)
            .unwrap()
            .unwrap();
        let yaml: YamlValue = serde_yaml::from_str(&rendered).unwrap();
        assert_eq!(yaml["tun"]["device"], "mihomo-tun0");
        assert_eq!(yaml["tun"]["enable"], true);
        assert!(merge_mihomo_override("[not, a, map]", &overrides).is_err());
        assert!(merge_mihomo_override("tun: [", &overrides).is_err());
    }
}
