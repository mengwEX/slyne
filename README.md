# Slyne

面向 Windows、macOS 和 Linux 的原生分流代理桌面应用，带托盘和可供 Agent 调用的 Rust CLI。日常在「节点」切换首选出口，在「代理源」查看多个来源的节点、剩余量和到期时间，在「分流规则」配置浏览器域名。流量和日志只显示经过本监听器且确实观测到的活动。转发后端复用独立安装的 Mihomo。

**当前是私有桌面候选，不是发布通知。** [桌面启动与停止本地代理](docs/desktop-local-listener.md) · [主窗功能与验证](docs/desktop-workflows.md) · [候选安装包与兼容要求](docs/desktop-candidate.md) · [仓库改名与保留的安装身份](docs/repository-migration.md)

## 安装包和更新

桌面打包目标分别是 Windows x64 MSI、macOS arm64/x86_64 通用 PKG、Debian/Ubuntu amd64 DEB，均带桌面窗口与配套 CLI。请核对构建出处、提交和 SHA-256；归档的 [v0.1.1](https://github.com/mengwEX/slyne/releases/tag/v0.1.1) 是独立 **CLI**，不是桌面安装包。安装本身不会启动转发或改系统代理；内核、真实订阅、个人凭据均不入包。Windows 预览可显式检查受信任的签名更新清单，并校验、暂存自行选择的 MSI；不会自动安装。

## 接入边界

保存应用选择不等于已接管运行中进程。默认监听器只看显式接入的流量；浏览器独立配置文件可设置精确域名或包含子域的规则，其他站点默认直连。不承诺机器上的游戏零延迟，不伪造未经监听的连接。若显式使用下文的实验性全机 TUN，影响范围不同。

## 推荐：不改电脑的全局网络

1. 下载 [Mihomo 官方发行版](https://github.com/MetaCubeX/mihomo/releases)，将 `mihomo.exe` 放到自己的工具目录。安装匹配版本的 Slyne 桌面包与配套 CLI，或自行用 `cargo build --locked --release` 构建。
2. 在自己的配置目录运行 `relay-rs init` 生成 `relay.toml`，设置 `core`。在自己的 PowerShell 用环境变量 `RELAY_SUBSCRIPTION_URL` 设置自己的订阅链接，或配置 `subscription_file` 指向本地 YAML。也可用 `[[manual]]` 配置代理地址。订阅链接是凭据，请勿发到聊天、提交到 Git 或放进 PowerShell 命令历史；可从本地密钥管理或交互读取后设置进程环境。
3. 运行 `relay-rs.exe check` 检查配置，`relay-rs.exe run` 启动。默认只监听 `127.0.0.1:17891`，不写系统代理、不启用 TUN、不设开机启动。若端口占用，在配置中换端口。
4. 在支持单应用代理设置的应用中填 `http://127.0.0.1:17891`，或单独启动代理浏览器配置。比如另开一个 Edge 配置：`msedge.exe --user-data-dir="%LOCALAPPDATA%\RelayEdge" --proxy-server=http://127.0.0.1:17891`（此例为 cmd 语法）。终端/Codex CLI 则用 `relay-rs.exe exec -- pwsh` 或 `relay-rs.exe exec -- codex`。环境变量只传给这次启动的进程和其子进程；应用不遵守代理环境变量时，这个方式不起作用。

浏览器中的 GitHub、OpenAI、Google、YouTube 等按默认列表代理。内网、常见国内站点和未知地址直连，可通过 `direct_domains`、`proxy_domains` 添加域名后缀。希望更广的海外分类时可明确开启 `foreign_geosite`；这会增加首次运行的地域规则下载和资源开销，默认关闭。默认模式中，没配置代理的游戏及其他应用不会经过本软件。

## Agent 操作

- `relay-rs init`：生成配置，不覆盖现有文件。所有命令可用 `--config` 指定配置文件。
- `relay-rs check --json`：验证订阅和内核配置，返回节点数量与运行模式，不启动代理、不输出链接或节点凭据。
- `relay-rs status --json`：快速读取本地端口是否可连接，不下载订阅。端口可连接不代表确认了监听进程的身份。
- `relay-rs run`：在前台启动。需要代理的命令使用 `relay-rs exec -- <程序> [参数]`，环境只传给该程序和子进程。

在支持该功能的开发版本中，可用 `run --live-nodes` 显式启用本地监听器的实时节点选择，配合 `desktop node-status` 和 `desktop node-apply`。`desktop node-select` 仍只保存下次启动使用的节点。[实时切换与验收边界](docs/live-node-selection.md)

JSON 输出带 `schema` 和 `ok`；操作失败退出码非零。无需点界面、无需 MCP 服务。Agent 不应把订阅凭据放进工具结果或会话。

## 可选：按 Windows 应用自动选路

关闭 Clash 的 TUN，再用管理员终端运行 `relay-rs.exe run --tun`，按需要设置 `proxy_apps` 与 `direct_apps` 中的 EXE 文件名。配置顺序是内网 → 直连游戏进程 → 用户域名规则 → 常见国内域名 → 选中的开发进程 → 国外站点 → 直连。TUN 仍会看见全机流量，不能保证对游戏零影响；对延迟敏感时用默认模式。IP-only 或无法识别域名的流量按进程或默认规则处理，未找到进程时不会代理所有流量。没有修改 Windows 代理设置或注册表的步骤。

## 订阅与凭据

当前的订阅读取器接受带顶层 `proxies:` 节点列表的配置。导入节点配置，不执行订阅里的规则、脚本、控制接口或自动更新；当前不支持仅有 `proxy-providers`、Base64 编码或订阅重定向的响应。会拒绝或跳过不支持的节点，并维持 TLS 证书校验。真实订阅没经过测试时，不应假设某个节点可用。手动 `select_node` 按有效节点顺序从 1 开始选；目前没有后台测速。订阅下载默认不借用系统代理，必要时可显式指定 `bootstrap_proxy`。生成的凭据配置仅在运行时写入用户临时目录，组织权限取决于本机用户；正常退出删除，强制杀进程后可能残留。

测试：`cargo test --locked`。运行 `check --tun` 只做内核配置检查，不会启动 TUN。Windows CI 编译与单元测试不等于真实 Windows 网络、订阅服务或游戏延迟验收。
