<h1 align="center">mihoto</h1>

<p align="center">
  <a href="https://github.com/Pectics/mihoto/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Pectics/mihoto/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/Pectics/mihoto/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Pectics/mihoto"></a>
  <a href="./LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <a href="https://github.com/Pectics/mihoto/issues"><img alt="Open issues" src="https://img.shields.io/github/issues/Pectics/mihoto"></a>
  <a href="https://github.com/Pectics/mihoto/pulls"><img alt="Open pull requests" src="https://img.shields.io/github/issues-pr/Pectics/mihoto"></a>
  <a href="https://github.com/Pectics/mihoto/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/Pectics/mihoto"></a>
</p>

<p align="center">Manage Mihomo as a systemd service on Linux.</p>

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

`mihoto` installs [Mihomo](https://github.com/MetaCubeX/mihomo), keeps subscriptions up to date, and manages the system service.

- **Setup**: `mihoto init` installs the core, prepares the subscription and optional GeoData and dashboard files, starts and enables `mihomo.service`, and configures the update timer.
- **Updates and rollback**: `mihoto` validates the configuration before installation. Updates preserve the service's running or stopped state. If a restart fails its health check, `mihoto` restores the previous files.
- **Local settings**: Set ports, TUN, DNS, and other host-specific options in `/etc/mihoto.toml`. Each subscription refresh reapplies those settings.
- **Release verification** uses the archive's SHA-256 digest. The installer and `mihoto upgrade` replace the binary atomically after verification. You can also [verify the build provenance](#release-verification).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-overview-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-overview-light.svg">
    <img alt="mihoto merges subscription YAML with local settings from /etc/mihoto.toml and validates config.yaml for mihomo.service" src="./docs/assets/hero-overview-light.svg" width="840">
  </picture>
</p>

## Requirements and Support

| Requirement | Supported Baseline |
| :--- | :--- |
| Operating system | 64-bit Linux with `systemd` as PID 1. `mihoto` manages system-wide units. |
| Distributions | Verified on Ubuntu 22.04 and Ubuntu 24.04. Compatible with Debian, Fedora/RHEL, Arch, and other distributions that meet the system requirements. |
| Prebuilt `mihoto` targets | `x86_64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-gnu`, `aarch64-unknown-linux-musl` |
| Privileges | `root` (via `sudo`) for installation and state-changing commands; read-only status, log, completion, and update-check commands run unprivileged |
| Installer utilities | `curl` or `wget`, `tar`, `sha256sum`, and `jq` (`install.sh` installs `jq` via `apt-get`, `dnf`, or `pacman` if missing) |

> [!IMPORTANT]
> **Existing Mihomo installations** managed by hand or with another tool require manual migration. Before running `mihoto init`, back up your configuration, review the [managed files](#managed-files), and set `config_url` and any local overrides in `/etc/mihoto.toml`.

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

Both [install.sh](./install.sh) and `mihoto upgrade` check the **SHA-256 digest** from GitHub Release metadata before extraction. They require an archive containing a single `mihoto` executable and run it with `--version` before installation. The installer writes to `/usr/local/bin/mihoto`. An upgrade replaces the running CLI executable at its current path.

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

   With just `config_url` set, a first installation ends with the summary below. The new core validates the configuration before installation, so the separate validation step is skipped.

   ```text
   mihoto: init summary
     ✓ mihomo binary
     ✓ subscription config
     ↷ geodata (geox_url not configured)
     ↷ web dashboard (`external_ui` path unset)
     ✓ install binary
     ↷ config validation (validated before install)
     ✓ systemd service
     ✓ service start
     ✓ update timer
   ```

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

`mihoto` reads `/etc/mihoto.toml` by default (override with `-c, --config <ABSOLUTE_PATH>`). Top-level keys configure `mihoto` itself. Use `[mihomo_config]` for local settings to merge into `/etc/mihomo/config.yaml`.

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

After editing local overrides in `/etc/mihoto.toml`, rebuild the configuration and restart Mihomo.

```sh
sudo mihoto apply
```

`apply` rebuilds `config.yaml` offline from the cached subscription and current overrides. Removing an override restores the subscription value or removes the key if the subscription omits it. Keep local edits in TOML because a rebuild can replace edits to `config.yaml`. Run `sudo mihoto update --config` to refresh the subscription after changing `config_url`.

**Missing subscription snapshot?** Run `sudo mihoto update --config` once to create it. With a custom manager file, use `sudo mihoto --config /path/to/mihoto.toml update --config`. Until the snapshot exists, `apply` leaves the configuration, service, and timer unchanged.

Key configuration rules:

- **Merge rules**: Each TOML table overrides the corresponding subscription fields recursively. Field names change from `snake_case` to `kebab-case`. [User-defined map keys](./docs/configuration.md#mihomo_config-merge-semantics) keep their spelling.
- **Key validation** rejects unknown keys in `[mihomo_config]` by default. Set `strict_config_keys = false` to pass through extra keys while keeping type checks for known settings.
- **Remote and local sources**: `config_url` accepts `http(s)://` endpoints (raw YAML or Base64-encoded YAML) and local `file:///absolute/path.yaml` URLs.
- In **existing `mihoto` configurations**, `mihoto` [renames `remote_config_url` to `config_url` in place](./docs/configuration.md#file-location-and-permissions) when a state-changing command loads a valid file.

See the [Configuration Reference](./docs/configuration.md) for all manager settings, modeled `[mihomo_config]` sections, GeoData modes (`mmdb` and `dat`), and Mihomo architecture overrides.

## Commands

Global option: `-c, --config <MIHOTO_CONFIG>` (must be an absolute file path; defaults to `/etc/mihoto.toml`).

| Command | Root | Loads Config | Purpose |
| :--- | :---: | :---: | :--- |
| `mihoto init [--force] [-y\|--yes] [--arch <ARCH>]` | Yes | Bootstraps | Provision core, subscription config, optional GeoData/UI, `mihomo.service`, and timer |
| `mihoto update [--config\|--core\|--geodata\|--ui\|--all] [--arch <ARCH>]` | Yes | Yes | Refresh one component or all components. Defaults to `--config` (subscription). |
| `mihoto apply` | Yes | Yes | Rebuild from the cached subscription and current overrides, validate, restart, and sync timer |
| `mihoto start \| stop \| restart` | Yes | No | Start, stop, or restart `mihomo.service` |
| `mihoto status` | No | No | Show `systemctl status mihomo.service` |
| `mihoto log` (alias: `logs`) | No | No | Follow recent service logs via `journalctl -xeu mihomo.service -n 10 -f` |
| `mihoto timer enable \| disable \| status` | `enable`/`disable`: Yes<br>`status`: No | `enable` only | Manage `mihoto-update.timer` (`auto_update_interval` must be `1..=24` hours to enable) |
| `mihoto upgrade [--check] [-y\|--yes] [--target <TARGET>]` | Install: Yes<br>`--check`: No | No | Check for or install the latest verified stable `mihoto` release |
| `mihoto uninstall [--purge] [-y\|--yes]` | Yes | If present | Disable and remove managed `systemd` units. `--purge` also deletes the binaries, manager configuration, and Mihomo data directory. |
| `mihoto completions bash \| fish \| zsh` | No | No | Print shell completion script to stdout |
| `mihoto control` | No | No | Reserved for Mihomo `external-controller` operations |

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

- **Downloads**: `init`, `update --core`, and `update --all` finish downloads while the existing proxy is still available. `update --all` refreshes optional assets before switching the core and configuration.
- **Validation**: `mihoto` checks the core archive's SHA-256 digest and runs the staged binary with `-v`. Before replacing the core or configuration, it tests the YAML with `mihomo -t`. When installing both together, the new core performs the test.
- **Recovery**: When `init`, `update`, or `apply` starts or restarts Mihomo, `mihoto` waits five seconds. It then checks that the service is active and that systemd's `NRestarts` counter has not increased. On failure, it restores the affected files (core, configuration, and subscription snapshot) and attempts to recover the previous service state.
- **File permissions**: `mihoto` writes `/etc/mihoto.toml`, the subscription snapshot, and `config.yaml` atomically with mode `0600`. The two YAML files live under `/etc/mihomo` (`0750`) by default. Read-only commands leave these files untouched.
- **Serialized changes**: Commands that change system state wait for the same lock at `/run/mihoto.lock`, including updates launched by the timer.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/transactional-rollback-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/transactional-rollback-light.svg">
    <img alt="mihoto update --all installing a new core on a running service, with a five-second health check and rollback" src="./docs/assets/transactional-rollback-light.svg" width="840">
  </picture>
</p>

## Common Operations

### Update Components and Manage the Timer

Updates preserve the running state and boot settings of `mihomo.service`. A stopped service stays stopped during updates and rollback, so the health check applies only to a running service. If systemd cannot report the service state, `mihoto` stops before replacing the core or configuration.

| Update | When `mihomo.service` is running |
| :--- | :--- |
| Timer, `mihoto update`, or `mihoto update --config` | Restart once after a successful subscription refresh, even if the YAML is unchanged. |
| `mihoto update --core` | Restart once after installing a core. If the installed version is already current, leave the service running without a restart. |
| `mihoto update --all` | Refresh the subscription even when the core is current. Restart once if a core was installed or the effective YAML changed after local overrides. Formatting and comments alone do not trigger a restart. |
| `mihoto update --ui` or `mihoto update --geodata` | Refresh the selected assets without restarting the service. |

For core and subscription updates, the summary reports whether the service restarted or why it skipped the restart. Recovery may restart the previous installation. Both `init` and `apply` can start a stopped service.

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
> `--purge` permanently deletes the configured Mihomo data directory, both binaries, and the manager configuration. The default paths are `/etc/mihomo`, `/usr/local/bin/mihomo`, `/usr/local/bin/mihoto`, and `/etc/mihoto.toml`. Check any custom paths before confirming. `mihoto` rejects unsafe system root paths.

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

For each stable or release-candidate tag, the release workflow builds four Linux archives and tests them across 26 distribution containers and two native VMs. Assembly, attestation, and publication wait for the full matrix to pass. To run it without publishing, select [Linux acceptance matrix](https://github.com/Pectics/mihoto/actions/workflows/real-host.yml) in GitHub Actions and enter the commit or tag to test.

## Acknowledgments

- [MetaCubeX/mihomo](https://github.com/MetaCubeX/mihomo) provides the proxy core that mihoto manages.
- [spencerwooo/mihoro](https://github.com/spencerwooo/mihoro) is the upstream CLI project from which mihoto was forked.

## License

Released under the [MIT License](./LICENSE).
