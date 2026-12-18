<h1 align="center">mihoto</h1>

<p align="center">
  <a href="https://github.com/Pectics/mihoto/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Pectics/mihoto/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/Pectics/mihoto/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Pectics/mihoto"></a>
  <a href="./LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <a href="https://github.com/Pectics/mihoto/issues"><img alt="Open issues" src="https://img.shields.io/github/issues/Pectics/mihoto"></a>
  <a href="https://github.com/Pectics/mihoto/pulls"><img alt="Open pull requests" src="https://img.shields.io/github/issues-pr/Pectics/mihoto"></a>
  <a href="https://github.com/Pectics/mihoto/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/Pectics/mihoto"></a>
</p>

<p align="center">Mihomo CLI client and system service manager for systemd Linux.</p>

<p align="center">
  <a href="#requirements-and-support">Requirements</a> ·
  <a href="#install">Install</a> ·
  <a href="#quickstart">Quickstart</a> ·
  <a href="#configuration">Config</a> ·
  <a href="#commands">Commands</a> ·
  <a href="#managed-files">Files</a> ·
  <a href="#how-it-stays-safe">Safety</a> ·
  <a href="#common-operations">Ops</a> ·
  <a href="./docs/configuration.md">Docs</a>
</p>

`mihoto` automates the system-wide lifecycle of [Mihomo](https://github.com/MetaCubeX/mihomo) on Linux hosts:

- **Idempotent bootstrap (`mihoto init`)**: Installs the Mihomo core, fetches remote `http(s)://` or local `file://` subscriptions, merges local TOML overrides, provisions GeoData and web dashboards, and enables `mihomo.service` alongside `mihoto-update.timer`.
- **Transactional updates with rollback**: Validates staged configurations with `mihomo -t`, checks `mihomo.service` stability after restart, and restores the previous binary or configuration automatically if health checks fail.
- **Sparse TOML overrides**: Stores host-specific settings (ports, TUN, DNS, sniffer, listeners) in `/etc/mihoto.toml` while leaving upstream subscription proxies and rules intact.
- **Verified releases**: Enforces GitHub Release asset SHA-256 digest verification, build provenance attestations, and atomic binary replacement across installation and self-upgrades.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-overview-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-overview-light.svg">
    <img alt="mihoto system architecture overview: merging subscription YAML and /etc/mihoto.toml into systemd-managed mihomo.service" src="./docs/assets/hero-overview-light.svg" width="840">
  </picture>
</p>

## Requirements and Support

| Requirement | Supported Baseline |
| :--- | :--- |
| Operating system | Linux with `systemd` as PID 1 (verified on `Ubuntu 22.04` and `Ubuntu 24.04`; compatible with Debian, Fedora/RHEL, Arch, and other `systemd` distributions) |
| Prebuilt `mihoto` targets | `x86_64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-gnu`, `aarch64-unknown-linux-musl` |
| Privileges | `root` (via `sudo`) for installation and state-changing commands; read-only status, log, completion, and update-check commands run unprivileged |
| Installer utilities | `curl` or `wget`, `tar`, `sha256sum`, and `jq` (`install.sh` installs `jq` via `apt-get`, `dnf`, or `pacman` if missing) |

> [!IMPORTANT]
> - Non-`systemd` Linux distributions, macOS, Windows, per-user service managers, and 32-bit targets (such as `i686`) are **not supported**.
> - Existing manual or third-party Mihomo setups are **not migrated automatically**. Provision a clean system configuration in `/etc/mihoto.toml` before running `mihoto init` (within `/etc/mihoto.toml` itself, the legacy `remote_config_url` key is migrated in place to `config_url`).

## Install

Install the latest stable release to `/usr/local/bin/mihoto`:

```sh
curl -fsSL https://raw.githubusercontent.com/Pectics/mihoto/main/install.sh | sudo sh
```

Pin a specific stable or release-candidate version with `--version <semver>`, or route release archive downloads through a reverse proxy with `--mirror <url>`. The installer obtains the SHA-256 digest directly from the GitHub API:

```sh
curl -fsSL https://raw.githubusercontent.com/Pectics/mihoto/main/install.sh | sudo sh -s -- --version <semver>
curl -fsSL https://raw.githubusercontent.com/Pectics/mihoto/main/install.sh | sudo sh -s -- --mirror https://mirror.example.com
```

### Release Verification

Both [install.sh](./install.sh) and `mihoto upgrade` validate the target archive against the **SHA-256 digest** published in GitHub Release metadata before extraction, enforce that the archive contains a single `mihoto` executable, run a `--version` smoke check, and replace `/usr/local/bin/mihoto` atomically.

Every release archive also carries a GitHub build provenance **attestation**. To verify a downloaded archive manually with the GitHub CLI:

```sh
gh attestation verify mihoto-v0.1.3-x86_64-unknown-linux-gnu.tar.gz --repo Pectics/mihoto
```

## Quickstart

1. **Initialize `mihoto` and start `mihomo.service`**:

   ```sh
   sudo mihoto init
   ```

   On first run, `mihoto` creates `/etc/mihoto.toml` (`0600`), prompts for your subscription URL (`https://...` or `file:///absolute/path.yaml`), downloads the Mihomo core, merges any local overrides into `/etc/mihomo/config.yaml`, validates the configuration, starts and enables `mihomo.service`, and configures `mihoto-update.timer`.

   For unattended provisioning, write `config_url` into `/etc/mihoto.toml` beforehand and pass `--yes`:

   ```sh
   sudo mihoto init --yes
   ```

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/quickstart-init-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/quickstart-init-light.png">
    <img alt="Terminal output of sudo mihoto init showing stage-by-stage installation, config validation, and init summary" src="./docs/assets/quickstart-init-light.png" width="800">
  </picture>
</p>

2. **Check service health and live logs** (no `sudo` required):

   ```sh
   mihoto status
   mihoto log
   ```

3. **Enable the local web dashboard (optional)**:

   `mihoto` ships with `ui = "metacubexd"` configured by default (`zashboard`, `yacd-meta`, and `custom:<tar.gz-url>` are also available), and downloads dashboard assets once `[mihomo_config]` defines `external_ui`:

   ```toml
   # Append to /etc/mihoto.toml
   [mihomo_config]
   external_controller = "127.0.0.1:9090"
   external_ui = "ui"
   secret = "replace-with-a-strong-secret"
   ```

   Download the UI assets and apply the controller settings:

   ```sh
   sudo mihoto update --ui
   sudo mihoto apply
   ```

   Open `http://127.0.0.1:9090/ui/` in a browser and authenticate with your `secret`.

   To listen on a VPN interface, set `external_controller = "if://tailscale0:9090"` and keep a strong `secret`. Mihoto uses the interface's current IPv4 address when generating the configuration. Run `sudo mihoto apply` after an address change. See [binding the controller to an interface](./docs/configuration.md#binding-the-controller-to-an-interface).

## Configuration

`mihoto` reads `/etc/mihoto.toml` by default (override with `-c, --config <ABSOLUTE_PATH>`). Top-level keys configure `mihoto` itself, while `[mihomo_config]` defines sparse local overrides merged into `/etc/mihomo/config.yaml`:

```toml
config_url = "https://example.com/subscription.yaml"
ui = "metacubexd"
mihomo_channel = "stable"
auto_update_interval = 12
strict_config_keys = true

[mihomo_config]
mixed_port = 7890
allow_lan = false
mode = "rule"
log_level = "info"
external_controller = "127.0.0.1:9090"
external_ui = "ui"
secret = "replace-with-a-strong-secret"

[mihomo_config.tun]
enable = true
stack = "mixed"
auto_route = true
auto_detect_interface = true

[mihomo_config.dns]
enable = true
enhanced_mode = "fake-ip"
```

After editing `/etc/mihoto.toml`, apply changes without re-downloading the subscription:

```sh
sudo mihoto apply
```

`apply` rebuilds `config.yaml` offline from the last decoded subscription snapshot and the current TOML overrides. Removing a field or section restores the subscription value. Keys added only by that override disappear. Keep local changes in the TOML file because the next rebuild can replace edits to `config.yaml`.

**Upgrading an existing installation?** If the snapshot is missing, `apply` stops before changing the effective configuration, restarting Mihomo, or touching the timer. Run `sudo mihoto update --config` once to fetch the subscription and create the snapshot. With a custom manager file, use `sudo mihoto --config /path/to/mihoto.toml update --config`.

Key configuration rules:

- **Sparse deep merge**: Omitted TOML fields never overwrite subscription values. Present tables merge recursively into `/etc/mihomo/config.yaml`, converting TOML `snake_case` field names to Mihomo's `kebab-case` YAML keys (while preserving user-defined map keys under `hosts`, `dns.nameserver_policy`, `dns.proxy_server_nameserver_policy`, `sniffer.sniff`, and `tuic_server.users`).
- **Typo protection vs. forward compatibility**: `strict_config_keys = true` (default) rejects unknown keys in `[mihomo_config]`. Set `strict_config_keys = false` to pass through newly introduced Mihomo settings not yet modeled by `mihoto`.
- **Remote and local sources**: `config_url` accepts `http(s)://` endpoints (raw YAML or Base64-encoded YAML) and local `file:///absolute/path.yaml` URLs.

See the [Configuration Reference](./docs/configuration.md) for all manager settings, modeled `[mihomo_config]` sections, GeoData modes (`mmdb` vs. `dat`), and Mihomo architecture overrides.

## Commands

Global option: `-c, --config <MIHOTO_CONFIG>` (must be an absolute file path; defaults to `/etc/mihoto.toml`).

| Command | Root | Loads Config | Purpose |
| :--- | :---: | :---: | :--- |
| `mihoto init [--force] [-y\|--yes] [--arch <ARCH>]` | Yes | Bootstraps | Provision core, subscription config, optional GeoData/UI, `mihomo.service`, and timer |
| `mihoto update [--config\|--core\|--geodata\|--ui\|--all] [--arch <ARCH>]` | Yes | Yes | Refresh selected component(s); defaults to `--config` when no component flag is given |
| `mihoto apply` | Yes | Yes | Rebuild from the cached subscription and current overrides, validate, restart, and sync timer |
| `mihoto start \| stop \| restart` | Yes | No | Start, stop, or restart `mihomo.service` |
| `mihoto status` | No | No | Show `systemctl status mihomo.service` |
| `mihoto log` (alias: `logs`) | No | No | Follow recent service logs via `journalctl -xeu mihomo.service -n 10 -f` |
| `mihoto timer enable \| disable \| status` | `enable`/`disable`: Yes<br>`status`: No | `enable` only | Manage `mihoto-update.timer` (`auto_update_interval` must be `1..=24` hours to enable) |
| `mihoto upgrade [--check] [-y\|--yes] [--target <TARGET>]` | Install: Yes<br>`--check`: No | No | Check for or install the latest verified stable `mihoto` release |
| `mihoto uninstall [--purge] [-y\|--yes]` | Yes | If present | Disable and remove managed `systemd` units; `--purge` also removes binaries and configs |
| `mihoto completions bash \| fish \| zsh` | No | No | Print shell completion script to stdout |
| `mihoto control` | No | No | Reserved for future `external-controller` operations (not implemented yet) |

## Managed Files

| Path | Mode | Description |
| :--- | :---: | :--- |
| `/usr/local/bin/mihoto` | `0755` | `mihoto` CLI binary (configurable via `mihoto_binary_path` for timer execution) |
| `/usr/local/bin/mihomo` | `0755` | Managed Mihomo core binary (configurable via `mihomo_binary_path`) |
| `/etc/mihoto.toml` | `0600` | Manager settings and `[mihomo_config]` local overrides |
| `/etc/mihomo` | `0750` | Mihomo working directory containing `config.yaml` (`0600`), GeoData, and UI assets |
| `/etc/mihomo/.mihoto-subscription.yaml` | `0600` | Private decoded subscription before local overrides |
| `/etc/systemd/system/mihomo.service` | `0644` | System unit running Mihomo as `root` with `CAP_NET_ADMIN` and `CAP_NET_RAW` |
| `/etc/systemd/system/mihoto-update.service` | `0644` | Oneshot unit executing `mihoto --config <path> update` |
| `/etc/systemd/system/mihoto-update.timer` | `0644` | Persistent `systemd` timer triggering periodic subscription updates |

## How It Stays Safe

- **Proxy-preserving download phase**: During `mihoto init` and `mihoto update --core`, all network artifacts are downloaded to temporary files *before* `mihomo.service` is stopped, so hosts routing outbound traffic through an already-running Mihomo instance do not lose connectivity mid-update.
- **Preflight validation and health-checked rollback**: Staged cores must pass `-v` version checks, and merged configurations must pass `mihomo -t -d /etc/mihomo -f <staged-config>` before cutover. After restarting `mihomo.service`, `mihoto` waits through a 5-second health window and verifies both `systemctl is-active` and an unchanged `NRestarts` counter; on failure or crash-loop, `mihoto` restores the backed-up configuration or binary and recovers the prior service state.
- **Strict permissions and read-only isolation**: Secret-bearing files (`/etc/mihoto.toml` and `/etc/mihomo/config.yaml`) are persisted atomically with `0600` permissions inside `0750` `/etc/mihomo`. Unprivileged inspection commands never create or rewrite configuration files.
- **Serialized changes**: Commands that change system state wait for the same lock at `/run/mihoto.lock`, including updates launched by the timer.
- **Core and configuration cutover**: When `init` or `update --all` installs a new core, that core validates the staged YAML before any file is replaced. A failed service start restores the previous core, configuration, and subscription snapshot. `update --all` refreshes optional assets before the switch.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/transactional-rollback-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/transactional-rollback-light.svg">
    <img alt="Two-phase transactional update and 5-second health check rollback workflow in mihoto" src="./docs/assets/transactional-rollback-light.svg" width="840">
  </picture>
</p>

## Common Operations

### Update Components and Manage the Timer

Updates preserve the running state of `mihomo.service`. If you stopped the service, Mihoto still validates and installs updates but leaves it stopped, including during rollback. It skips the running-service health check and leaves boot enablement alone. If systemd cannot report the service state, Mihoto aborts before replacing the core or configuration.

| Update | When `mihomo.service` is running |
| :--- | :--- |
| Timer, `mihoto update`, or `mihoto update --config` | Restart once after a successful subscription refresh, even if the YAML is unchanged. |
| `mihoto update --core` | Restart once after installing a core. If the installed version is already current, leave the service running without a restart. |
| `mihoto update --all` | Refresh the subscription even when the core is current. Restart once if a core was installed or the effective YAML changed after local overrides. Formatting and comments alone do not trigger a restart. |
| `mihoto update --ui` or `mihoto update --geodata` | Refresh the selected assets without restarting the service. |

The update summary reports whether Mihoto restarted the service or why it skipped the restart. If a restart fails its health check, recovery can restart the previous installation. Explicit service commands, `init`, and `apply` retain their own startup behavior.

```sh
# Refresh subscription config and apply local overrides (default)
sudo mihoto update

# Refresh individual components or everything at once
sudo mihoto update --core
sudo mihoto update --geodata
sudo mihoto update --ui
sudo mihoto update --all

# Inspect or toggle periodic updates (interval set by auto_update_interval in /etc/mihoto.toml)
mihoto timer status
sudo mihoto timer enable
sudo mihoto timer disable
```

### Accelerate GitHub Downloads Through a Mirror

Set `MIHOTO_GITHUB_MIRROR` when running `mihoto init` or `mihoto update` to prefix downloads from `github.com` and `*.githubusercontent.com` (GitHub API requests to `api.github.com` remain direct):

```sh
sudo env MIHOTO_GITHUB_MIRROR=https://mirror.example.com mihoto init
sudo env MIHOTO_GITHUB_MIRROR=https://mirror.example.com mihoto update --all
```

### Check and Install `mihoto` Releases

```sh
mihoto upgrade --check
sudo mihoto upgrade
```

### Generate Shell Completions

```sh
mihoto completions bash | sudo tee /etc/bash_completion.d/mihoto >/dev/null
mihoto completions zsh  | sudo tee /usr/local/share/zsh/site-functions/_mihoto >/dev/null
mihoto completions fish | sudo tee /etc/fish/completions/mihoto.fish >/dev/null
```

### Uninstall or Purge

Stop and remove `mihomo.service` and `mihoto-update.{service,timer}` while keeping `/etc/mihoto.toml`, `/etc/mihomo`, and installed binaries:

```sh
sudo mihoto uninstall
```

> [!WARNING]
> Passing `--purge` permanently deletes `/etc/mihomo`, `/usr/local/bin/mihomo`, `/usr/local/bin/mihoto`, and `/etc/mihoto.toml` (refusing unsafe system root paths).

```sh
sudo mihoto uninstall --purge
```

Add `--yes` to skip the interactive confirmation prompt in automation.

## Building from Source

Building requires Rust `1.88.0` or newer (with a C toolchain for vendored OpenSSL):

```sh
cargo build --locked --release
```

Distribution packagers managing updates externally can omit the compiled-in self-updater:

```sh
cargo build --locked --release --no-default-features
```

Run the local verification suite before submitting pull requests or reporting bugs on [GitHub Issues](https://github.com/Pectics/mihoto/issues):

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --all-targets --no-default-features
scripts/check-product-contract.sh
```

Pull requests and pushes to `main` run one [CI job](https://github.com/Pectics/mihoto/actions/workflows/ci.yml) with Rust checks, tests with and without self-update, and installer and workflow contract checks.

Before publishing a stable or release-candidate tag, the release workflow builds four Linux archives and tests them across 26 distribution containers and two native VMs. Assembly, attestation, and publication wait for the full matrix to pass. To run it without publishing, select [Linux acceptance matrix](https://github.com/Pectics/mihoto/actions/workflows/real-host.yml) in GitHub Actions and enter the commit or tag to test.

## Acknowledgments

- [MetaCubeX/mihomo](https://github.com/MetaCubeX/mihomo) provides the proxy core that mihoto manages.
- [spencerwooo/mihoro](https://github.com/spencerwooo/mihoro) is the upstream CLI project from which mihoto was forked.

## License

Released under the [MIT License](./LICENSE).
