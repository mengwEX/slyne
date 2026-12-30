# Slyne

Slyne 是按应用管理代理的 Windows 桌面工具。选择应用、代理商和节点，再指定「应用全局」或一个可复用的规则集。只把匹配的应用和获准继承的子进程交给代理。未匹配的流量继续使用电脑原来的网络路径。

| 应用 | 代理商 | 节点 | 策略 | 范围 |
| --- | --- | --- | --- | --- |
| Codex | 工作订阅 | 香港 | 应用全局 | 包含 Agent 和它启动的工具 |
| Chrome | 工作订阅 | 日本 | 浏览器 | 包含子进程 |
| Edge | 家用订阅 | 新加坡 | 浏览器 | 包含子进程 |
| 单独打开的终端、游戏 | 未选择 | — | 不接管 | 不匹配上述进程树时 |

以上是配置示例。首次启动没有预选应用、真实订阅或后台服务。

## 下载与更新

从 [GitHub 正式版](https://github.com/mengwEX/slyne/releases/latest) 下载 Windows x64 MSI，安装后从桌面或开始菜单打开 Slyne。也可以解压便携包。两者使用同一份用户配置。首次从 0.3 或更早版本迁移时，请先退出旧版。在「运行设置 → 运行组件」可下载缺少的内核和驱动。

- 从 0.4.0 起，正式版启动时和运行期间每 6 小时读取一次 [GitHub 最新正式版](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)。仅查询版本信息，无需 GitHub 账号或令牌。草稿、预发布、分支推送和普通构建不会触发升级。可在「运行设置 → 软件更新」关闭自动检查，或随时点击「检查更新」。
- 窗口右下角会显示可用版本。在「运行设置」点击下载，程序用 [GitHub 提供的文件摘要](https://docs.github.com/en/rest/releases/assets#get-a-release-asset) 校验大小和 SHA-256，并核对 MSI 产品、升级标识和版本。点击「停止代理并安装」或「退出并安装」后，Slyne 会重新校验文件、等待当前代理结束，再打开 Windows 安装器。重开应用时会复用已校验的下载。安装完成后从开始菜单重新打开。
- 安装目录为 `%LOCALAPPDATA%\Slyne`。升级保留应用、规则集、代理商及独立放置的内核。便携版使用内置更新时会安装 MSI，旧目录仍然保留。继续使用便携版可手动下载新版 ZIP。现阶段没有代码签名证书，文件摘要仅校验发布文件的一致性。

## 开始使用

1. 打开 `Slyne.Desktop.exe`，进入 **代理商 → 添加代理商**。粘贴服务商的 HTTPS 订阅链接，点击 **读取并保存订阅**。名称留空时使用链接的主机名。保存后可在编辑页选择默认节点。也可选择本地文件，或手动填写 SOCKS5 地址。
2. 常规应用直接使用 **应用全局**。如需分流，在 **规则集** 新建一份，例如「浏览器」。填入要代理或直连的域名，每行一个，并为其余连接选择走代理或直连。规则集只决定连接的去向，不绑定代理商或节点。
3. 在 **应用代理 → 添加应用** 选择正在运行的程序，或者一次选择多个 EXE。同组 EXE 共用代理商、节点和规则集。普通 EXE 按完整路径匹配。Windows 商店应用按注册的软件包家族和包内相对路径定位，升级后的版本目录会在下次启动代理时重新解析。
4. 在 **运行设置** 选择接入方式。点击 **下载并配置内核** 可从官方发布源下载并校验缺少的组件，已有有效路径会保留。使用按应用接管时，再安装缺少的 Windows Packet Filter 驱动或 Visual C++ x64 运行库。回到首页点击 **启动代理**。运行中修改配置时点 **应用更改** 重启会话。重启会中断现有代理连接，切换期间没有断网保护。停用所有应用会停止会话。
5. 关闭窗口会保留托盘图标。双击图标恢复窗口，右键可停止代理或退出。打开应用选择面板时才枚举进程。平时不自动测速、刷新订阅或轮询连接列表。

## Windows 运行条件

桌面端与配套的 `slyne.exe` 都使用 Rust。两者放在同一目录。Windows x64 可使用以下目录结构，也可在界面中指定已准备好的可执行文件。

```text
Slyne/
  Slyne.Desktop.exe
  slyne.exe
  engines/
    mihomo.exe
    ProxiFyre/
      ProxiFyre.exe
      ...便携版随附的 DLL 和配置文件
```

- **按应用接管**使用 [Mihomo v1.19.35](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.35) 和 [ProxiFyre v2.11.0 x64 便携版](https://github.com/wiresock/proxifyre/releases/tag/v2.11.0)。需已安装 [Windows Packet Filter x64 驱动](https://github.com/wiresock/ndisapi/releases/tag/v3.6.2) 和 [Visual C++ x64 运行库](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist)。自动接管需要支持 UDP 的节点。不要同时启动另一个 ProxiFyre 实例或全机 TUN。
- **包含子进程**默认开启。点击「启动代理」并确认 Windows 管理员授权后，Slyne 会重开并继续启动接管。授权使用当前 Windows 账户，以便读取本用户的配置和订阅。未收到 Windows ETW 进程跟踪启动确认时会中止启动。
- **轻量模式**只运行 Mihomo，无需驱动。按应用行中显示的本地端口手动设置代理，或从列表启动应用。Chrome、Edge、Brave 和 Vivaldi 使用独立浏览器目录，其他应用通过代理环境变量接入。应用可能忽略变量或复用既有进程。此模式不提供透明接管。
- MSI 安装 Slyne 本身。首次配置时，缺少的内核可在应用内下载，也可在「运行设置」选择已经准备好的文件。驱动通过厂商安装器安装，需单独确认。

### 进程树与网络边界

例如 `Codex.exe → agent.exe → bash.exe → git.exe`，可识别的子孙进程继承 Codex 的配置。独立启动的 Bash 不会因为名称相同而被接管。显式指定的子应用优先使用自己的策略。应用把工作交给独立系统服务、已运行的共享进程、WSL 虚拟机或远程工作区时，Windows 进程树未必能将请求归属到父应用。详见 [ProxiFyre 的子进程规则](https://github.com/wiresock/proxifyre/blob/v2.11.0/docs/configuration.md#child-processes)。

若应用仍使用其他软件设置的系统代理，请先在那个代理软件中关闭系统代理，再重新打开应用以建立新连接。在应用组行点击「验证连接」，可指定 Slyne 的端口访问 OpenAI API。HTTP 401 表示已到达接口且请求未带 API 密钥。此操作验证节点路径，应用实际流量是否命中还取决于进程归属及已有连接。

### WSL 2

通过「添加应用」选择 WSL 发行版。启动 Slyne 后可复制命令到 PowerShell，或者直接运行下面的命令。它为命令及其子进程传入代理环境变量，适用于遵守这些变量的 HTTP 客户端。Windows 侧仍只监听回环地址，不修改发行版的配置、路由或防火墙。此功能需要发行版能通过 `127.0.0.1` 访问 Windows 上的监听端口。镜像网络可以提供这种访问。如果当前网络模式无法访问 Windows 回环，Slyne 不会自行开放局域网入口。详见 [Microsoft 的 WSL 网络说明](https://learn.microsoft.com/windows/wsl/networking#mirrored-mode-networking)。

```powershell
slyne desktop wsl-exec Ubuntu-24.04 -- bash
```

自动接管针对可归属的 IPv4 / IPv6 新建 TCP、UDP 连接。建议启动后重新打开长连接应用。系统 DNS 与端口 53 保持原状，不做全机 DNS 重定向。回环、分片、非 TCP/UDP 和无法识别归属的流量不保证接管。过滤驱动和进程跟踪仍有开销，无法保证游戏零延迟。对后台负载敏感时可停止代理或使用轻量模式。

## 规则与订阅

- 域名按后缀匹配，包含子域。更具体的后缀优先，例如 `intranet.example.com` 可覆盖 `example.com`。同一后缀不可同时指定两种动作。全局策略不引用任何规则集。
- 透明转发时，域名识别依赖可见的 HTTP Host、TLS SNI 或 QUIC 信息。纯 IP、ECH 和部分非标准端口的连接可能无法识别，执行该规则集的未匹配策略。全局策略和规则集里的「走代理」均使用应用选择的节点。
- 支持带 `proxies` 列表的 Clash YAML、常用小火箭订阅中的明文或 Base64 分享链接列表，以及部分 `[Proxy]` 条目。导入器识别常见 SS、SSR、VMess、VLESS、Trojan、Hysteria2、TUIC、HTTP、SOCKS5 节点，各种输入格式支持的参数不同。仅含远程 `proxy-providers` 的配置、特殊插件、重写和脚本不在兼容范围内。订阅中的 DNS、分流、控制接口不会接管本机。每份订阅上限 2 MiB、512 个节点。识别到节点不等于服务可达。
- 桌面端把链接和节点凭据用 Windows DPAPI 加密后保存在 `%LOCALAPPDATA%\Slyne\profile.json`。应用路径、规则、代理商及节点名称会保留为可读文本。启动使用本地缓存，需要更新时在代理商页面刷新并保存。按名称保留已选节点，更新缺少使用中的名称时会提示先切换。请勿将订阅、个人配置或运行时临时目录发给他人。
- 运行时只将用到的节点写入临时内核配置。正常退出清理临时文件，异常终止可能残留。不同应用仅在策略、代理商、节点和子进程选项一致时共享入口。无系统 TUN、全局代理规则或后台地域库下载。

## 发布正式版

开发和发布分开进行。默认桌面构建显示「开发版」，使用 `%LOCALAPPDATA%\Slyne.Dev` 和起始端口 18891，不检查更新。正式版默认端口为 17891。两个桌面版本可以同时打开，同一 Windows 会话只允许一个版本启用按应用接管。

1. 同时递增根目录和 `desktop` 中的 `Cargo.toml` 版本号，运行 Cargo 更新对应的两个锁文件，再随代码合入 `main`。安装包、CLI 和正式版桌面端共享该版本号。
2. 打开 [Publish Slyne for Windows](https://github.com/mengwEX/slyne/actions/workflows/publish.yml)，选择 `main` 并填写更新说明。常规 Build Slyne 只构建和打包。
3. 发布任务先创建草稿，上传 MSI 和 ZIP，逐个比对 GitHub 返回的文件大小和 SHA-256，全部成功后才设为最新正式版。中途失败时先检查草稿，脚本不会覆盖同名版本。

其他 Windows x64 构建机也可以从干净的 `main` 运行下列命令。发布时通过构建机的密钥管理向当前进程注入含本仓库 Contents 写权限的 `GH_TOKEN`。本地只打包时无需令牌。

```powershell
dotnet tool install --tool-path .wix wix --version 5.0.2
./packaging/publish.ps1
# 确认发布时才使用下面的命令
./packaging/publish.ps1 -Publish -Notes "更新说明"
```

执行 Authenticode 签名时，在 Windows 构建机的当前用户证书库中配置受信任的代码签名证书。向发布脚本传入 `-SigningThumbprint`，并使用 `-SignTool` 指定 Windows SDK 中的工具路径。脚本对两个 EXE 和最终 MSI 签名，加上时间戳，并在上传前验证。没有签名凭据的 GitHub Actions 发布仍生成未签名包。详见 [Microsoft SignTool 文档](https://learn.microsoft.com/windows/win32/seccrypto/using-signtool-to-sign-a-file)。

## 构建与命令行

安装 Rust stable 和 Windows MSVC 工具链。只有打 MSI 时需要使用 .NET SDK 安装 WiX。

```powershell
cargo build --locked --release
cargo build --manifest-path desktop/Cargo.toml --locked --release
Copy-Item target/release/slyne.exe desktop/target/release/
& .\desktop\target\release\slyne-desktop.exe
```

桌面可执行文件的 `--status` 会输出当前配置概要和缺少的组件，可在命令行重定向读取。它不启动代理，也不输出订阅或节点名称。

命令行使用独立的 `slyne.toml`。运行 `slyne init` 生成[示例配置](slyne.example.toml)，保留已有文件。旧版 `relay.toml` 不会自动转换，原来的通用域名规则需要改为具名规则集，并明确分配给应用。

| 命令 | 用途 |
| --- | --- |
| `slyne plan` | 离线查看应用和入口端口 |
| `slyne check --json` | 读取选用的节点并让 Mihomo 解析配置，不启动接管 |
| `slyne run` | Windows 自动接管，Ctrl+C 停止 |
| `slyne run --local` | Windows、macOS、Linux 显式代理，后两者使用可执行文件的绝对路径 |
| `slyne exec -- <程序完整路径> [参数]` | 传入该应用对应的代理环境变量 |
| `slyne status --json` | 检查本地端口可达性，不验证进程身份 |

所有命令可用 `--config` 指定文件。订阅可由 `subscription_file` 或以 `SLYNE_SUBSCRIPTION_` 开头的环境变量提供。不要把真实链接写入仓库。

### Agent 管理桌面配置

`slyne desktop --help` 显示可用子命令。管理命令返回 JSON，失败时同时返回非零退出码。命令使用与桌面相同的配置。加 `--dev` 选择独立的开发配置。已运行的会话在点击「加载 CLI 更改」和「应用更改」后更新，也可停止后重新启动。

| 命令 | 用途 |
| --- | --- |
| `slyne desktop show` / `plan` | 查询应用组、代理商和规则，或查看解析后的可执行文件和分配端口 |
| `slyne desktop import-provider` / `set-rules` | 从文件或标准输入导入订阅，管理规则集 |
| `slyne desktop set-app` / `enable-app` / `remove-app` | 设置多个 EXE 或一个 WSL 发行版，切换启用和移除 |
| `slyne desktop set-runtime` | 选用已有内核，设置模式和起始端口 |
| `slyne desktop run` / `status` / `stop` | 管理使用同一配置的会话 |
| `slyne desktop probe --port 17891` | 直接检查指定的本地代理端口能否访问 OpenAI API |
| `slyne desktop wsl-list` / `wsl-exec` | 列出发行版，或为单个 WSL 命令传递代理 |

订阅的 HTTPS 链接可通过 `import-provider 名称 --stdin` 从标准输入读取，避免将链接放进命令参数。WSL 命令的输出和退出码原样返回。
