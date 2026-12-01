# Mihomo local configuration support matrix

Mihoto applies the settings explicitly supplied in `[mihomo_config]` to the
downloaded subscription. The tables below list Mihoto's typed overrides.

## Schema baseline

The original implementation used Mihomo `v1.19.28` as its schema baseline on
August 4, 2026.

- [Mihomo v1.19.28 `config/config.go`](https://github.com/MetaCubeX/mihomo/blob/v1.19.28/config/config.go)
- [Mihomo configuration index](https://wiki.metacubex.one/en/config/)
- [Mihomo general configuration](https://wiki.metacubex.one/en/config/general/)
- [Mihomo TUN configuration](https://wiki.metacubex.one/en/config/inbound/tun/)
- [Mihomo DNS configuration](https://wiki.metacubex.one/en/config/dns/)

The installed Mihomo binary's `-t` validation remains authoritative for
version-specific behavior.

## Strongly typed local fields

TOML uses `snake_case`; Mihoto renders the corresponding Mihomo kebab-case
keys. Every field is optional, so omission means “do not modify the remote
value”. The supported top-level groups are:

| TOML group | Coverage |
| --- | --- |
| `[mihomo_config]` | Ports, inbound TFO/MPTCP, authentication and LAN address lists, LAN/bind/mode/logging/IPv6, controller and CORS, UI/secret, interface/routing marks, process matching, TCP concurrency, keep-alive, Geo flags and global client settings |
| `[mihomo_config.dns]` | DNS enablement, transports, hosts, nameservers, fallback filters, fake-IP, cache, policy maps, listen and direct/proxy nameserver behavior |
| `[mihomo_config.tun]` | TUN enablement, stack, DNS hijack, routing, interface/UID/package/MAC selectors, MTU/GSO, marks, timeouts, NAT, file descriptor and platform route flags |
| `[mihomo_config.sniffer]` | Sniffing switches, domain/address/port filters, DNS mapping and per-protocol sniff settings |
| `[mihomo_config.hosts]` | Local host mapping keys and arbitrary TOML scalar/array/table values |
| `[[mihomo_config.listeners]]` | Common listener fields such as type, name, port, routing mark and UDP |
| `[mihomo_config.ntp]` | NTP server, interval, dialer proxy and system-write behavior |
| `[mihomo_config.tls]` | Certificate, private key, client auth, ECH and Mihomo's `custom-certifactes` field |
| `[mihomo_config.experimental]` | Fingerprints, QUIC GSO/ECN switches and IP4P conversion |
| `[mihomo_config.profile]` | Selected-proxy and fake-IP persistence |
| `[mihomo_config.geox_url]` | GeoIP, MMDB, ASN and GeoSite URLs |
| `[mihomo_config.iptables]` | IPTables enablement, inbound interface, bypass and DNS redirect |
| `[mihomo_config.tuic_server]` | TUIC listener, credentials, certificates, congestion and relay limits |
| `[mihomo_config.clash_for_android]` | Android system DNS and subtitle pattern options |

## Strict key matching

`strict_config_keys` defaults to `true`. Mihoto reports unknown keys under
`[mihomo_config]` with their paths. In this mode, unmodeled collections such as
`proxies`, `proxy_groups`, and `rules` come from the subscription.

Set `strict_config_keys = false` at the top level to pass unmodeled settings
through the same tables as known settings. For example:

```toml
strict_config_keys = false

[mihomo_config.tun]
auto_rout = true
```

This example writes `tun.auto-rout` to YAML. Mihomo determines which keys it
recognizes. Mihoto checks known field types in both modes and rejects two
TOML keys that would become the same YAML key.

## Merge and management semantics

- Scalars and enums explicitly set in TOML replace the remote value.
- Explicit local objects recursively merge into remote objects.
- Explicit local arrays replace remote arrays; an empty array is a valid clear-to-empty operation.
- Omitted fields and unmodified keys from the subscription retain their values.
- There is no `null` deletion syntax and no environment-variable substitution.
- `ui` selects the dashboard archive. Set `mihomo_config.external_ui` in TOML to
  tell Mihoto where to install the archive and set the rendered `external-ui` field.
- `mihomo_config.geox_url` and `mihomo_config.geodata_mode` also select the URLs and mode for Mihoto-managed geodata downloads. For core settings such as `geo-auto-update` and `external-ui-url`, the merged YAML controls Mihomo.

The generated default `/etc/mihoto.toml` contains Mihoto's management
settings plus commented TUN and DNS examples.
