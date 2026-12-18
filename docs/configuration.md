# Configuration Reference

This document specifies the TOML schema for `/etc/mihoto.toml` (or any custom path passed via `mihoto --config <ABSOLUTE_PATH>`), how `[mihomo_config]` overrides merge into `/etc/mihomo/config.yaml`, and how Mihomo core architectures are resolved.

For initial setup and operational workflows, see [README.md](../README.md).

## File Location and Permissions

- **Default path**: `/etc/mihoto.toml` (`--config` requires an absolute path naming a file).
- **File mode**: `0600`, written atomically via a temporary file in the same directory.
- **Unknown top-level keys**: Always rejected regardless of `strict_config_keys`.
- **Legacy key migration**: When a state-changing command loads a valid configuration containing `remote_config_url`, `mihoto` rewrites only that root key to `config_url` in place (preserving comments, formatting, and symlinks). Defining both `config_url` and `remote_config_url` is rejected as a duplicate field.

## Top-Level Manager Settings

| Key | Type | Default | Constraints and Behavior |
| :--- | :--- | :--- | :--- |
| `config_url` | `string` | `""` | **Required.** Subscription source: an `http(s)://` URL (plain YAML or Base64-encoded YAML) or a local `file:///absolute/path` URL (host empty or `localhost`, regular file, no `?query` or `#fragment`). |
| `ui` | `string` | `"metacubexd"` | Dashboard bundle downloaded when `[mihomo_config].external_ui` is set. Accepted values: `"metacubexd"`, `"zashboard"`, `"yacd-meta"`, or `"custom:<tar.gz-url>"`. Custom archives must unpack to a single root directory. |
| `mihomo_channel` | `string` | `"stable"` | Mihomo GitHub release channel: `"stable"` or `"alpha"`. |
| `remote_mihomo_binary_url` | `string` | *unset* | Explicit `.gz` URL for the Mihomo core binary. A non-empty URL bypasses GitHub release lookup and architecture detection and requires `remote_mihomo_binary_sha256`. |
| `remote_mihomo_binary_sha256` | `string` | *unset* | Trusted SHA-256 digest of the custom compressed archive, as 64 hexadecimal digits. Obtain it independently of the custom download URL and update it when changing archives. |
| `mihomo_arch` | `string` | *unset* | Overrides automatic Mihomo architecture detection unless `--arch` is passed on the command line. |
| `mihoto_binary_path` | `string` | `"/usr/local/bin/mihoto"` | **Required, absolute path.** Executable invoked by `mihoto-update.service` and removed by `mihoto uninstall --purge`. |
| `mihomo_binary_path` | `string` | `"/usr/local/bin/mihomo"` | **Required, absolute path.** Installation path for the managed Mihomo core binary. |
| `mihomo_config_root` | `string` | `"/etc/mihomo"` | **Required, absolute path.** Working directory (`0750`) holding `config.yaml` and `.mihoto-subscription.yaml` (both `0600`), GeoData files, and relative `external_ui` directories. |
| `auto_update_interval` | `integer` | `12` | Update timer period in hours (`0..=24`). The timer runs the same subscription refresh as `mihoto update`. Each successful refresh restarts a running service once and leaves a stopped service stopped. Setting `0` disables and removes `mihoto-update.timer` when `mihoto init` or `mihoto apply` runs. |
| `strict_config_keys` | `boolean` | `true` | When `true`, rejects any unmodeled key inside `[mihomo_config]`. When `false`, preserves unmodeled keys and merges them into `config.yaml` while still type-checking modeled fields. |

**Migration note.** If you are upgrading from an older release with a non-empty custom top-level `remote_mihomo_binary_url` and no digest, add the top-level `remote_mihomo_binary_sha256` key to the same TOML file before the next custom core download. Set it to a trusted, independently obtained 64-hex-digit SHA-256 digest of the compressed `.gz` archive and refresh it whenever the archive changes. Users relying on automatic stable or alpha release lookup need no configuration change.

## Subscription snapshots and offline changes

`mihoto init` caches the decoded YAML from `config_url` in `.mihoto-subscription.yaml` before applying any overrides. Later runs reuse this private snapshot unless it is missing or you specify `--force`. For a local `file://` subscription, keep the source separate from both managed YAML files.

`mihoto apply` reads only the cached subscription and current TOML settings to rebuild the effective configuration. Removing `stack` from `[mihomo_config.tun]`, for example, restores the upstream `tun.stack` or removes the key if the subscription omits it. Other overrides still apply. Removing the last override restores the subscription on its own.

If you upgraded from a release without snapshots or deleted the snapshot, `apply` exits without fetching the subscription, changing `config.yaml`, restarting the service, or reconciling the timer. Run `sudo mihoto update --config` first. For a custom manager path, run `sudo mihoto --config /path/to/mihoto.toml update --config`. The merged `config.yaml` cannot recover values hidden by earlier overrides.

Use `update --config` or `update --all` to pick up a changed subscription or `config_url`. A successful refresh saves the new snapshot even if local overrides hide every upstream change. Validation precedes installation, and rollback restores the previous snapshot along with the effective configuration.

## `[mihomo_config]` Merge Semantics

1. **Sparse patch generation**: Every field in `[mihomo_config]` is optional. Omitted keys produce no YAML patch and leave upstream subscription values untouched.
2. **YAML anchor resolution**: If the subscription YAML uses anchors and `<<` merge keys, `mihoto` resolves them before applying overrides.
3. **Recursive table merging**: Nested TOML tables merge recursively into existing YAML mappings. Scalar values and arrays (`[...]`, `[[mihomo_config.listeners]]`) replace the target YAML key at that path.
4. **No-op preservation** keeps the contents and formatting of `config.yaml` when the generated YAML is semantically equivalent to the installed file.
5. **Key normalization (`snake_case` to `kebab-case`)**:
   - Standard TOML keys convert underscores (`_`) to hyphens (`-`) when rendered to YAML (for example, `mixed_port` becomes `mixed-port`, and `auto_route` becomes `auto-route`).
   - User-defined map keys inside the following 5 tables are **preserved verbatim** without underscore conversion:
     - `[mihomo_config.hosts]`
     - `[mihomo_config.dns.nameserver_policy]`
     - `[mihomo_config.dns.proxy_server_nameserver_policy]`
     - `[mihomo_config.sniffer.sniff]`
     - `[mihomo_config.tuic_server.users]`
   - When `strict_config_keys = false`, defining two keys in the same table that map to the same YAML key (such as `auto_route` and `auto-route`) fails with a key-collision error.

## Modeled `[mihomo_config]` Sections

### Core, Inbound, and Routing Settings

| TOML Key | Type / Accepted Values | YAML Key |
| :--- | :--- | :--- |
| `port`, `socks_port`, `mixed_port`, `redir_port`, `tproxy_port` | `u16` | `port`, `socks-port`, `mixed-port`, `redir-port`, `tproxy-port` |
| `ss_config`, `vmess_config` | `string` | `ss-config`, `vmess-config` |
| `inbound_tfo`, `inbound_mptcp` | `bool` | `inbound-tfo`, `inbound-mptcp` |
| `authentication`, `skip_auth_prefixes` | `array<string>` | `authentication`, `skip-auth-prefixes` |
| `allow_lan` | `bool` | `allow-lan` |
| `bind_address` | `string` | `bind-address` |
| `lan_allowed_ips`, `lan_disallowed_ips` | `array<string>` | `lan-allowed-ips`, `lan-disallowed-ips` |
| `mode` | `"global"` \| `"rule"` \| `"direct"` (case-insensitive title aliases accepted) | `mode` |
| `unified_delay`, `ipv6`, `etag_support`, `tcp_concurrent` | `bool` | `unified-delay`, `ipv6`, `etag-support`, `tcp-concurrent` |
| `log_level` | `"silent"` \| `"error"` \| `"warning"` \| `"info"` \| `"debug"` | `log-level` |
| `interface_name` | `string` | `interface-name` |
| `routing_mark` | `i32` | `routing-mark` |
| `find_process_mode` | `"always"` \| `"strict"` \| `"off"` | `find-process-mode` |
| `global_client_fingerprint`, `global_ua` | `string` | `global-client-fingerprint`, `global-ua` |
| `keep_alive_idle`, `keep_alive_interval` | `u32` | `keep-alive-idle`, `keep-alive-interval` |
| `disable_keep_alive` | `bool` | `disable-keep-alive` |

### Controller and Web Dashboard Settings

| TOML Key | Type | Notes |
| :--- | :--- | :--- |
| `external_controller` | `string` | Listen address such as `"127.0.0.1:9090"` or an [interface reference](#binding-the-controller-to-an-interface) such as `"if://tailscale0:9090"`. |
| `external_controller_routing_mark` | `i32` | Outbound mark for controller responses. |
| `external_controller_pipe`, `external_controller_unix`, `external_controller_tls` | `string` | Named pipe, Unix socket, or HTTPS controller listener. |
| `external_controller_cors.allow_origins` | `array<string>` | Allowed CORS origins. |
| `external_controller_cors.allow_private_network` | `bool` | Private network access header toggle. |
| `external_ui` | `string` | Relative paths resolve under `mihomo_config_root` (for example, `"ui"` -> `/etc/mihomo/ui`); absolute paths are used as-is. Required for `mihoto` to install or update dashboard assets. |
| `external_ui_url`, `external_ui_name`, `external_doh_server` | `string` | Passed through to Mihomo's `external-ui-url`, `external-ui-name`, and `external-doh-server`. |
| `secret` | `string` | Bearer password for `external-controller` and the web dashboard. |

#### Binding the controller to an interface

Use `if://<interface>:<port>` in your local TOML to follow an interface's IPv4 address. The port must be a decimal number from 1 to 65535.

```toml
[mihomo_config]
external_controller = "if://tailscale0:9090"
secret = "replace-with-a-strong-secret"
```

For example, if `tailscale0` has IPv4 address `100.64.0.7`, Mihoto writes `external-controller: 100.64.0.7:9090` to `config.yaml` and keeps the interface name in TOML. It queries Linux directly each time `init`, `apply`, `update --config` (the default update), or `update --all` generates the YAML. No VPN client command is required. After an address change, run `sudo mihoto apply` to refresh the listener. A service restart alone reuses the existing YAML.

The interface must be up and have exactly one distinct usable IPv4 address. IPv6, unspecified, multicast, and limited broadcast addresses are ignored. If the reference is malformed, the interface is missing, or address selection fails, Mihoto stops before replacing the active YAML or restarting the service. It never falls back to a wildcard address. For interfaces with multiple IPv4 addresses, set an explicit `IP:port`.

Only `[mihomo_config].external_controller` recognizes the literal `if://` prefix. Ordinary hostnames such as `tailscale0:9090`, explicit addresses, and values from subscription YAML retain their usual behavior.

### GeoData Settings and `[mihomo_config.geox_url]`

`mihoto init` and `mihoto update --geodata` skip GeoData management unless `[mihomo_config.geox_url]` is present:

- **MMDB mode** (`geodata_mode = false` or omitted): Requires `geox_url.mmdb` and downloads it to `<mihomo_config_root>/country.mmdb`.
- **DAT mode** (`geodata_mode = true`): Requires both `geox_url.geoip` and `geox_url.geosite`, downloading them to `<mihomo_config_root>/geoip.dat` and `<mihomo_config_root>/geosite.dat`.

Additional modeled GeoData keys: `geo_auto_update` (`bool`), `geo_update_interval` (`u16`), `geodata_mode` (`bool`), `geodata_loader` (`string`), `geosite_matcher` (`string`), and `geox_url.asn` (`string`).

### `[mihomo_config.tun]`

| Key Group | Modeled TOML Keys |
| :--- | :--- |
| Core & stack | `enable` (`bool`), `device` (`string`), `stack` (`"system"` \| `"gvisor"` \| `"mixed"` \| `"mips"`), `mtu` (`u32`), `file_descriptor` (`i32`), `congestion_controller` (`string`, only effective with `mips`) |
| DNS | `dns_mode` (`string`, supports `"disabled"`, `"native"`, and `"hijack"`), `dns_hijack` (`array<string>`) |
| Routing | `auto_route` (`bool`), `auto_detect_interface` (`bool`), `strict_route` (`bool`), `inet6_address` (`array<string>`), `loopback_address` (`array<string>`) |
| Route sets | `route_address`, `route_address_set`, `route_exclude_address`, `route_exclude_address_set`, `inet4_route_address`, `inet6_route_address`, `inet4_route_exclude_address`, `inet6_route_exclude_address` (`array<string>`) |
| Auto-redirect & iproute2 | `iproute2_table_index` (`i32`), `iproute2_rule_index` (`i32`), `auto_redirect` (`bool`), `auto_redirect_input_mark` (`u32`), `auto_redirect_output_mark` (`u32`), `auto_redirect_iproute2_fallback_rule_index` (`i32`) |
| Interface, UID, port, MAC & Android filters | `include_interface`, `exclude_interface` (`array<string>`); `include_uid`, `exclude_uid` (`array<u32>`); `include_uid_range`, `exclude_uid_range` (`array<string>`); `exclude_src_port`, `exclude_dst_port` (`array<u16>`); `exclude_src_port_range`, `exclude_dst_port_range` (`array<string>`); `include_mac_address`, `exclude_mac_address` (`array<string>`); `include_android_user` (`array<i32>`); `include_package`, `exclude_package` (`array<string>`) |
| Offload, NAT & timeouts | `gso` (`bool`), `gso_max_size` (`u32`), `recvmsgx` (`bool`), `sendmsgx` (`bool`), `endpoint_independent_nat` (`bool`), `udp_timeout` (`i64`), `icmp_timeout` (`i64`), `disable_icmp_forwarding` (`bool`) |

Mihomo core support starts at v1.19.31 for `stack = "mips"`, v1.19.32 for `congestion_controller`, and v1.19.33 for `dns_mode`. [Mihomo releases](https://github.com/MetaCubeX/mihomo/releases)

### `[mihomo_config.dns]`

| Key Group | Modeled TOML Keys |
| :--- | :--- |
| General & listen | `enable`, `prefer_h3`, `ipv6`, `use_hosts`, `use_system_hosts`, `respect_rules` (`bool`); `ipv6_timeout` (`u32`); `listen` (`string`); `listen_routing_mark` (`i32`); `cache_algorithm` (`string`); `cache_max_size` (`u32`) |
| Fake-IP & modes | `enhanced_mode` (`"fake-ip"` \| `"redir-host"`, underscore aliases accepted); `fake_ip_range`, `fake_ip_range6` (`string`); `fake_ip_filter` (`array<string>`); `fake_ip_filter_mode` (`"blacklist"` \| `"whitelist"` \| `"rule"`); `fake_ip_ttl` (`u32`) |
| Upstreams & policies | `default_nameserver`, `nameserver`, `fallback`, `proxy_server_nameserver`, `direct_nameserver` (`array<string>`); `direct_nameserver_follow_policy` (`bool`); `nameserver_policy`, `proxy_server_nameserver_policy` (`table`, map keys preserved verbatim) |
| Fallback filter (`[mihomo_config.dns.fallback_filter]`) | `fallback_lazy_query` (`bool`, on `[mihomo_config.dns]`); `geoip` (`bool`), `geoip_code` (`string`), `ipcidr`, `domain`, `geosite` (`array<string>`) |

### Additional Modeled Sub-Tables

- **`[mihomo_config.sniffer]`**: `enable`, `override_destination`, `force_dns_mapping`, `parse_pure_ip` (`bool`); `sniffing`, `force_domain`, `skip_src_address`, `skip_dst_address`, `skip_domain`, `port_whitelist` (`array<string>`); `[mihomo_config.sniffer.sniff.<PROTOCOL>]` with `ports` (`array<string>`) and `override_destination` (`bool`).
- **`[mihomo_config.tls]`**: `certificate`, `private_key`, `client_auth_type`, `client_auth_cert`, `ech_key` (`string`); `custom_certifactes` (`array<string>`, also accepts alias `custom_certificates`, serialized to Mihomo's `custom-certifactes` YAML key).
- **`[mihomo_config.experimental]`**: `fingerprints` (`array<string>`); `quic_go_disable_gso`, `quic_go_disable_ecn`, `dialer_ip4p_convert` (`bool`).
- **`[mihomo_config.profile]`**: `store_selected`, `store_fake_ip` (`bool`).
- **`[mihomo_config.hosts]`**: Arbitrary `hostname = value` mappings (keys preserved verbatim).
- **`[mihomo_config.ntp]`**: `enable`, `write_to_system` (`bool`); `server`, `dialer_proxy` (`string`); `port` (`u16`); `interval` (`u32`).
- **`[mihomo_config.iptables]`**: `enable`, `dns_redirect` (`bool`); `inbound_interface` (`string`); `bypass` (`array<string>`).
- **`[mihomo_config.tuic_server]`**: `enable` (`bool`); `listen`, `certificate`, `private_key`, `congestion_controller` (`string`); `token`, `alpn` (`array<string>`); `users` (`table<string, string>`, keys preserved verbatim); `max_idle_time`, `authentication_timeout`, `max_udp_relay_packet_size`, `cwnd` (`u32`).
- **`[mihomo_config.clash_for_android]`**: `append_system_dns` (`bool`); `ui_subtitle_pattern` (`string`).
- **`[[mihomo_config.listeners]]`**: Array of tables with `name`, `type`, `listen`, `rule`, `proxy` (`string`); `port` (`u16` or range `string`); `routing_mark` (`i32`); `udp` (`bool`).

## Mihomo Architecture Resolution

For stable and alpha releases, Mihoto verifies the compressed core against the SHA-256 digest from the GitHub release API before extracting or running it. Mirrors can serve the archive while the metadata request goes directly to GitHub.

Unless `remote_mihomo_binary_url` is set, `mihoto` selects the Mihomo release asset (`mihomo-linux-<arch>-<version>.gz`) in the following order:

1. `--arch <ARCH>` CLI flag (`mihoto init --arch ...` or `mihoto update --core --arch ...`)
2. `mihomo_arch` in `/etc/mihoto.toml`
3. Automatic host CPU mapping:
   - `x86_64` -> `amd64-compatible`
   - `aarch64` -> `arm64`
   - `arm` -> `armv7`
   - `x86` -> `386`
   - `riscv64` -> `riscv64`
   - `loongarch64` -> `loong64-abi2`
   - `mips64` / `mips64el` -> `mips64` / `mips64le`
   - `mips` / `mipsel` -> `mips-softfloat` / `mipsle-softfloat`
   - `powerpc64le` / `ppc64le` -> `ppc64le`
   - `s390x` -> `s390x`

Accepted explicit `--arch` / `mihomo_arch` values:

- **x86_64**: `amd64`, `amd64-compatible`, `amd64-v1`, `amd64-v1-go120`, `amd64-v1-go123`, `amd64-v2`, `amd64-v2-go120`, `amd64-v2-go123`, `amd64-v3`, `amd64-v3-go120`, `amd64-v3-go123`
- **x86 (32-bit Mihomo core)**: `386`, `386-go120`, `386-go123`, `386-softfloat`
- **ARM**: `arm64`, `armv5`, `armv6`, `armv7`
- **MIPS**: `mips-hardfloat`, `mips-softfloat`, `mips64`, `mips64le`, `mipsle-hardfloat`, `mipsle-softfloat`
- **Other Linux architectures**: `loong64-abi1`, `loong64-abi2`, `ppc64le`, `riscv64`, `s390x`
