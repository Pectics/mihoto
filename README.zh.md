<div align="center">

# Mihoto

[English](README.md) | 简体中文

**在 Linux 上使用 Mihomo，从首次安装到日常管理。**

安装内核、接入订阅、管理系统服务。<br />
用一个 CLI 完成配置、面板部署、定时更新与版本升级。

[![Release](https://img.shields.io/github/v/release/Pectics/mihoto?label=Release&color=0891b2)](https://github.com/Pectics/mihoto/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Pectics/mihoto/ci.yml?branch=main&label=CI)](https://github.com/Pectics/mihoto/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/Pectics/mihoto/total?label=Downloads&color=0891b2)](https://github.com/Pectics/mihoto/releases)
[![License](https://img.shields.io/github/license/Pectics/mihoto?label=License&color=64748b)](LICENSE)

**[快速开始](#快速开始)** · **[配置说明](#配置说明)** · **[常用命令](#常用命令)** · **[常见问题](#常见问题)**

<sub>Linux + systemd · x86_64 / aarch64 · GNU / musl · 使用 Rust 编写</sub>

</div>

<br />

## 管好你的 Mihomo，从安装到维护

Mihoto 负责系统级 Mihomo 安装的完整生命周期，从第一次下载订阅，到之后的日常维护。
将本地偏好保存在 TOML 中，由订阅提供代理节点、策略组与路由规则。

| | 你可以获得 |
| --- | --- |
| **🚀 引导式安装** | 运行 `mihoto init`，输入订阅地址，即可准备内核、配置、地理数据、Web 面板和 systemd 服务。 |
| **🧩 持久化本地配置** | 在一个 TOML 文件中管理端口、控制器等覆盖设置，刷新订阅时仍保留本地偏好。 |
| **🖥️ 自由选择面板** | 内置 MetaCubeXD、Zashboard、Yacd-meta 的资源管理，也支持自定义面板压缩包。 |
| **⏱️ 定时刷新订阅** | 通过 systemd 定时器自动更新订阅；内核、面板和地理数据可单独更新，也可一次全部更新。 |
| **🛡️ 配置校验与恢复** | 替换配置前由 Mihomo 校验，应用后检查服务健康状态，检查失败时恢复之前的配置。 |
| **📦 安装与升级校验** | 安装器和自升级会验证 SHA256 校验和，并对可执行文件进行冒烟测试，再原子替换管理器程序。 |

## 快速开始

准备一台**运行 systemd 的 Linux 主机**、通过 `sudo` 获取的 root 权限，以及一个
**兼容 Mihomo 的订阅地址**。架构和主机要求详见[支持的系统](#支持的系统)。

### 1. 安装 Mihoto

安装脚本使用 `jq` 从 GitHub 发布元数据读取压缩包的 SHA-256 摘要。若缺少 `jq`，
脚本会通过 APT、DNF 或 pacman 安装；其他系统请先安装 `jq`。

```sh
curl -fsSL https://raw.githubusercontent.com/Pectics/mihoto/main/install.sh | sudo sh
```

安装器默认选择最新稳定版，验证通过后安装到 `/usr/local/bin/mihoto`。

### 2. 初始化服务

```sh
sudo mihoto init
```

根据提示输入远程订阅地址。Mihoto 会将管理配置保存到 `/etc/mihoto.toml`，下载所需组件，
校验配置，并启用、启动 `mihomo.service`。每个阶段都会报告结果，重复运行也能清楚了解进度。

### 3. 检查运行状态

```sh
mihoto status
mihoto timer status
```

代理端口和控制器地址来自订阅，也可以本地覆盖。[配置示例](#配置说明)将混合代理设为 **7890**，将控制器设为 **9090**。远程服务器的访问方式见 [Web 面板](#web-面板)。

> [!TIP]
> 初始化成功后，默认还会配置每 **12 小时**刷新一次订阅。
> 修改 `/etc/mihoto.toml` 中的 `auto_update_interval`，再运行 `sudo mihoto apply`
> 即可调整周期；设为 `0` 可关闭定时更新。

<details>
<summary><strong>其他安装方式：指定版本、发行压缩包与源码编译</strong></summary>

#### 指定版本

使用 `--version <semver>` 安装指定稳定版或候选发布版：

```sh
curl -fsSL https://raw.githubusercontent.com/Pectics/mihoto/main/install.sh \
  | sudo sh -s -- --version v0.1.1
```

#### 通过镜像安装

无法直接访问 GitHub 时，可另行获取 `install.sh` 后运行：

```sh
sudo sh ./install.sh --mirror https://your-mirror.example
```

发布元数据和压缩包都通过指定镜像下载。镜像需支持代理 `api.github.com` 和 `github.com`，
安装器不会回退到直连。安装失败或中断时，原有程序保持不变。

#### 使用发行压缩包

从 [Releases](https://github.com/Pectics/mihoto/releases/latest) 下载适合目标平台的压缩包。
安装前请参阅[更新与验证](#更新与验证)。

#### 从源码编译

```sh
git clone https://github.com/Pectics/mihoto.git
cd mihoto
cargo build --release
sudo install -m 755 target/release/mihoto /usr/local/bin/mihoto
```

</details>

## 常用命令

修改系统状态的命令需要使用 `sudo`。状态查询、日志、补全生成、`timer status` 和
`upgrade --check` 均为只读操作，不会读取或创建管理配置。

| 操作 | 命令 |
| --- | --- |
| 初始化安装 | `sudo mihoto init` |
| 刷新订阅 | `sudo mihoto update` |
| 应用本地 TOML 覆盖设置 | `sudo mihoto apply` |
| 更新所有 Mihomo 组件 | `sudo mihoto update --all` |
| 仅更新内核 | `sudo mihoto update --core` |
| 仅更新面板资源 | `sudo mihoto update --ui` |
| 仅更新地理数据 | `sudo mihoto update --geodata` |
| 启动 / 停止 / 重启服务 | `sudo mihoto start` / `sudo mihoto stop` / `sudo mihoto restart` |
| 查看服务状态 / 持续查看日志 | `mihoto status` / `mihoto log` |
| 启用 / 关闭订阅定时刷新 | `sudo mihoto timer enable` / `sudo mihoto timer disable` |
| 查看更新定时器状态 | `mihoto timer status` |
| 检查 / 安装 Mihoto 升级 | `mihoto upgrade --check` / `sudo mihoto upgrade` |
| 生成 Shell 补全 | `mihoto completions bash` / `mihoto completions zsh` / `mihoto completions fish` |
| 预留控制器入口 | `mihoto control --help`（具体操作尚未实现） |

运行 `mihoto --help` 或 `mihoto <command> --help` 查看可用选项。
如需指定其他管理配置，在子命令前添加全局选项 `--config /absolute/path/to/config.toml`。

## 配置说明

**订阅提供路由配置，TOML 文件管理本地偏好。** 编辑 `/etc/mihoto.toml`，
由 Mihoto 为内核生成最终的 `/etc/mihomo/config.yaml`。

请替换为自己的订阅地址。`[mihomo_config]` 中省略的字段保留订阅值。

```toml
config_url = "https://example.com/your-mihomo-subscription.yaml"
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
```

编辑后运行：

```sh
sudo mihoto apply
```

`apply` 将本地覆盖合并到已安装的 YAML。修改 `config_url` 或删除一项覆盖后想恢复订阅值，运行 `sudo mihoto update --config`。修改 `ui` 后，运行 `sudo mihoto update --ui` 下载面板资源。

`config_url` 同时支持 HTTP(S) 订阅和本地文件 URL。`init`、`update`、`apply` 等命令读取旧配置时，
会自动将 `remote_config_url` 重命名为 `config_url`，保留注释、排版和其他设置，
并以私有权限原子写入。只读命令不修改配置；同一文件同时填写新旧字段会报错。

### 本地配置文件

自行维护少量节点时，可以让现有的 `config_url` 字段指向本地 Mihomo YAML 文件：

```toml
config_url = "file:///etc/mihoto-nodes.yaml"
```

将源文件与生成的 `/etc/mihomo/config.yaml` 分开保存。`mihoto init` 在首次初始化时读取它；
以后编辑源文件后，运行 `sudo mihoto update`，重新读取并合并 TOML 覆盖设置，校验后应用。
源文件保持原样，定时更新也会重新读取同一文件。

文件 URL 使用绝对路径，也支持 `file:/etc/mihoto-nodes.yaml` 和
`file://localhost/etc/mihoto-nodes.yaml`。路径中的空格编码为 `%20`，`#` 编码为 `%23`；
相对路径、其他主机、query 和 fragment 会被拒绝。

### 配置如何应用到 Mihomo

```mermaid
flowchart LR
    A[订阅 YAML] --> C[合并配置]
    B[本地 TOML 覆盖设置] --> C
    C --> D[使用 Mihomo 校验]
    D --> E[应用并检查服务健康状态]
```

`[mihomo_config]` 中显式设置的标量和数组会替换对应的 YAML 值，嵌套表按字段合并。

`strict_config_keys` 默认开启，`[mihomo_config]` 下的未知键会报错。使用 Mihomo 新增配置项时，可以在 TOML 顶层设为 `false`，再把新字段直接写进对应的子表。例如，`auto_rout` 会写成 YAML 的 `auto-rout`。两种模式都会校验已知字段的类型。支持的字段见[配置支持表](docs/mihomo-config-support.md)。

### Web 面板

在 `/etc/mihoto.toml` 中设置顶层 `ui` 字段：

| 面板 | 配置值 |
| --- | --- |
| MetaCubeXD — 默认 | `"metacubexd"` |
| Zashboard | `"zashboard"` |
| Yacd-meta | `"yacd-meta"` |
| 自定义面板压缩包 | `"custom:https://example.com/dashboard.tar.gz"` |

用 `mihomo_config.external_ui` 指定面板安装目录。按[配置示例](#配置说明)设置后，Mihomo 会在
**[http://127.0.0.1:9090/ui/](http://127.0.0.1:9090/ui/)** 提供已安装的面板。
访问远程主机的面板时，可通过 SSH 转发控制器端口，将 `user@your-server` 替换为实际 SSH 地址：

```sh
ssh -L 9090:127.0.0.1:9090 user@your-server
```

然后在浏览器中打开同一个本地面板地址。
如需将控制器开放到回环地址之外，必须显式修改配置，并在 `[mihomo_config]` 中设置 `secret` 保护访问。

### TUN 与 DNS

如果订阅未提供 TUN 或 DNS 配置，可以在 `/etc/mihoto.toml` 中补齐。

```toml
[mihomo_config.tun]
enable = true
stack = "system"
auto_route = true
auto_detect_interface = true
dns_hijack = ["any:53"]

[mihomo_config.dns]
enable = true
enhanced_mode = "fake-ip"
nameserver = ["1.1.1.1"]
```

运行 `sudo mihoto apply`，再用 `ip tuntap show` 检查网卡。

## 支持的系统

**Mihoto 仅支持使用 systemd 的 Linux 系统。** 请根据主机架构和 C 库选择发行目标：

| 架构 | GNU libc | musl libc |
| --- | --- | --- |
| x86_64 | `x86_64-unknown-linux-gnu` | `x86_64-unknown-linux-musl` |
| aarch64 / ARM64 | `aarch64-unknown-linux-gnu` | `aarch64-unknown-linux-musl` |

发布验收覆盖 x86_64 上的 Ubuntu 22.04 和 Ubuntu 24.04，以及独立的原生或虚拟化
aarch64 systemd/TUN 主机。不支持权限不足的容器、非 systemd Linux、Android、BSD、macOS 和 Windows。

版本从 **0.1.0** 起算，准备发布时更新程序版本号。
正式发布需通过自动化检查，以及 x86_64 和 aarch64 的真实 systemd/TUN 验收。

## 更新与验证

**`update` 维护 Mihomo，`upgrade` 升级 Mihoto 本身。**

```sh
sudo mihoto update --all   # 更新订阅、地理数据、面板与 Mihomo 内核
mihoto upgrade --check    # 检查是否有更新的 Mihoto 稳定版
sudo mihoto upgrade      # 验证并安装管理器升级
```

Mihomo 内核更新会先运行暂存程序并校验当前配置，再替换内核。启动或健康检查失败时，
恢复旧内核、文件权限和原服务状态。若文件恢复失败，错误信息会给出保留的备份路径，
供手动恢复。

自升级按语义化版本选择更新的稳定版，默认忽略预发布版本。升级时使用 GitHub 发布元数据中的
SHA-256 摘要校验压缩包，对暂存的可执行文件进行冒烟测试，再原子替换管理器程序。
升级失败时，当前程序保持不变。

<details>
<summary><strong>验证下载的发行压缩包</strong></summary>

每次发布都提供带有 GitHub 构建证明的四个目标平台压缩包。验证下载的压缩包时运行：

```sh
gh attestation verify mihoto-v0.1.1-x86_64-unknown-linux-gnu.tar.gz \
  --repo Pectics/mihoto
```

将示例压缩包名称替换为实际下载的版本和目标平台。

</details>

## 常见问题

<details>
<summary><strong>配置更新失败会怎样？</strong></summary>

替换当前配置前，Mihoto 会使用已安装的内核校验暂存配置。替换后，检查服务是否持续运行，
并确认重启计数没有增加。健康检查失败时，会恢复之前的配置和服务。
组件更新失败时，会跳过最后的服务重启，避免在部分更新的状态下重启。
可通过 `mihoto log` 查看服务详情。

</details>

<details>
<summary><strong>可以不经过交互提示直接初始化吗？</strong></summary>

可以。提前准备好 `/etc/mihoto.toml` 并填写有效的 `config_url`，
然后运行 `sudo mihoto init --yes`。该选项仅跳过交互提示，不会补齐缺失配置。
交互式运行 `sudo mihoto init` 时，会按需创建默认配置文件并询问订阅地址。

</details>

<details>
<summary><strong>Mihoto 支持用户级服务吗？</strong></summary>

Mihoto 管理系统级单元，修改状态时必须显式以 root 身份执行。
用户级服务、用户 cron 和用户目录安装均不在支持范围内。
只读命令不依赖管理配置；服务日志的访问权限仍取决于主机的 journal 权限设置。

</details>

<details>
<summary><strong>如何从 Mihoro 迁移？</strong></summary>

旧版用户级 Mihoro 安装不会自动迁移。请先备份需要保留的数据，手动停用旧的用户服务，
清理旧的用户文件，再初始化 Mihoto。v1 CLI 不再提供旧的 `setup`、`proxy` 和 `cron` 命令。

</details>

<details>
<summary><strong>如何卸载，会删除哪些内容？</strong></summary>

停止并删除 Mihoto 的系统单元，同时保留配置和程序，以便日后重新安装：

```sh
sudo mihoto uninstall
```

如果还要删除 Mihoto 管理的持久化数据和程序：

```sh
sudo mihoto uninstall --purge --yes
```

彻底卸载仅作用于下列受管理位置，不会修改无关单元、网络配置、防火墙设置或用户文件。

| 用途 | 默认位置 |
| --- | --- |
| 管理器配置 | `/etc/mihoto.toml` |
| Mihoto 程序 | `/usr/local/bin/mihoto` |
| Mihomo 程序 | `/usr/local/bin/mihomo` |
| Mihomo 配置、面板与数据 | `/etc/mihomo` |
| Mihomo 服务 | `/etc/systemd/system/mihomo.service` |
| 更新服务 | `/etc/systemd/system/mihoto-update.service` |
| 更新定时器 | `/etc/systemd/system/mihoto-update.timer` |

</details>

## 参与贡献

欢迎提交问题反馈、改进文档，以及目标明确的 Pull Request。
[提交 Issue](https://github.com/Pectics/mihoto/issues) 时，请附上主机架构、Mihoto 版本、
执行的命令及相关日志。分享前请移除订阅地址、密钥等凭据。

Rust 代码按 CLI 展示、应用工作流、领域规则和基础设施适配器分层。
项目结构和本地开发约定见 [AGENTS.md](AGENTS.md)（英文）。

<details>
<summary><strong>开发与验收检查</strong></summary>

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo check --all-targets
cargo test --all-targets
cargo test --all-targets --no-default-features
scripts/check-system-scope.sh
scripts/check-release-workflow.sh
scripts/check-product-contract.sh
scripts/test-installer-contract.sh
```

真实 systemd/TUN 验收脚本需要隔离且具有 root 权限的主机。
脚本会修改 `/etc`、`/usr/local/bin` 和 `/etc/systemd/system` 下的 Mihoto 测试资源，
随后检查清理结果。缺少 root、systemd 或 TUN 前置条件应视为验收受阻，而非通过。

</details>

## 许可证

[MIT](LICENSE) · 版权所有 © 2023 Spencer (Shangbo Wu)，© 2026 Pectics。

<div align="center">

<br />

**Mihomo，交给 Mihoto 管理。**

[下载 Mihoto](https://github.com/Pectics/mihoto/releases/latest) · [反馈问题](https://github.com/Pectics/mihoto/issues) · [浏览源码](src/)

</div>
