# Slyne

Slyne 是按应用管理代理的 Windows 桌面工具。选择应用、代理商和节点，再指定「应用全局」或一个可复用的规则集。只把匹配的应用和获准继承的子进程交给代理。未匹配的流量继续使用电脑原来的网络路径。

| 应用 | 代理商 | 节点 | 策略 | 范围 |
| --- | --- | --- | --- | --- |
| 开发工具 | 工作订阅 | 东京 | 应用全局 | 包含子进程及其启动的工具 |
| Chrome | 工作订阅 | 日本 | 浏览器 | 包含子进程 |
| Edge | 家用订阅 | 新加坡 | 浏览器 | 包含子进程 |
| 单独打开的终端、游戏 | 未选择 | — | 不接管 | 不匹配上述进程树时 |

以上是配置示例。首次启动没有预选应用、真实订阅或后台服务。

## 下载与更新

从 [GitHub 正式版](https://github.com/mengwEX/slyne/releases/latest) 下载 Windows x64 MSI，安装时可选择位置，默认在安装成功后自动打开 Slyne。也可以解压便携包。两者使用同一份用户配置。首次从 0.3 或更早版本迁移时，请先退出旧版。在「设置 → 运行组件」可下载缺少的内核和驱动。

- 从 0.4.0 起，正式版启动时和运行期间每 6 小时读取一次 [GitHub 最新正式版](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)。仅查询版本信息，无需 GitHub 账号或令牌。接口限流或无法连接时会尝试读取最新正式版的 `slyne-update.json`，其中包含 MSI 名称、大小及 SHA-256。草稿、预发布、分支推送和普通构建不会触发升级。可在「设置 → 软件更新」关闭自动检查，或随时点击「检查更新」。
- 有新版时侧栏的设置旁会显示提示点。在「设置」点击下载，程序用 [GitHub 提供的文件摘要](https://docs.github.com/en/rest/releases/assets#get-a-release-asset) 校验大小和 SHA-256，并核对 MSI 产品、升级标识和版本。点击「停止代理并安装」或「退出并安装」后，Slyne 会重新校验文件、等待当前代理结束，再打开 Windows 安装器。重开应用时会复用已校验的下载。交互式安装可取消勾选「安装成功后自动打开 Slyne」。静默安装和卸载不会启动应用。
- 新装默认目录为 `%LOCALAPPDATA%\Slyne`，升级时优先使用上次的目录。升级保留应用、规则集、代理商及独立放置的内核。便携版使用内置更新时会安装 MSI，旧目录仍然保留。继续使用便携版可手动下载新版 ZIP。现阶段没有代码签名证书，文件摘要仅校验发布文件的一致性。

## 开始使用

1. 打开 `Slyne.Desktop.exe`，进入 **代理商 → 添加代理商**。粘贴服务商的 HTTPS 订阅链接，点击 **读取并保存订阅**。名称留空时使用链接的主机名。保存后可在编辑页选择默认节点。也可选择本地文件，或手动填写 SOCKS5 地址。
2. 常规应用直接使用 **应用全局**。如需分流，在 **规则集** 新建一份，例如「浏览器」。填入要代理或直连的域名，每行一个，并为其余连接选择走代理或直连。规则集只决定连接的去向，不绑定代理商或节点。
3. 在 **应用 → 添加应用** 搜索应用、子进程或 WSL。选择器按进程树显示应用，搜索子进程也能找到启动它的应用。可在编辑页添加独立启动的其他程序文件，统一使用该应用的策略。普通程序按完整路径匹配。商店应用按软件包家族和包内相对路径匹配，下次启动时解析新版本目录。重新选择同一应用可直接编辑已有设置。
4. 在 **设置** 选择接入方式。点击 **下载并配置内核** 可从官方发布源下载并校验缺少的组件，已有有效路径会保留。使用按应用接管时，再安装缺少的 Windows Packet Filter 驱动或 Visual C++ x64 运行库。回到首页点击 **启动代理**。运行中修改配置时点 **应用更改** 重启会话。重启会中断现有代理连接，切换期间没有断网保护。停用所有应用会停止会话。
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
- **包含子进程**默认开启。普通权限下，Slyne 使用过滤组件的交互模式，在新连接建立时按需查询进程和父进程，并核对创建时间。默认不申请提权。开启「设置 → 接入方式 → 打开时申请管理员权限」后，打开桌面时申请一次，窗口内重新连接无需重复授权。已退出的父进程、高权限应用或受保护的进程可能无法识别，未匹配流量继续直连。需要完整进程跟踪时，停止代理后在「设置 → 接入方式」选择「以管理员身份启动」，确认 Windows 授权后使用 ETW。安装驱动仍需授权。
- **Slyne 自身联网**会在代理运行时通过首个启用的全局策略访问更新、下载组件和读取订阅。如果全部应用都使用规则集，会在应用端口之后额外开一个仅本机可用的 HTTP 端口，使用首个应用的节点。未启动时沿用现有网络设置。CLI 导入订阅时可通过 `--via` 指定本次下载的代理。
- **轻量模式**只运行 Mihomo，无需驱动。按应用行中显示的本地端口手动设置代理，或从列表启动应用。Chrome、Edge、Brave 和 Vivaldi 使用独立浏览器目录，其他应用通过代理环境变量接入。应用可能忽略变量或复用既有进程。此模式不提供透明接管。
- MSI 安装 Slyne 本身。首次配置时，缺少的内核可在应用内下载，也可在「设置」选择已经准备好的文件。驱动通过厂商安装器安装，需单独确认。

### 进程树与网络边界

例如 `editor.exe → terminal.exe → bash.exe → git.exe`，可识别的子孙进程继承编辑器的配置。独立启动的 Bash 不会因为名称相同而被接管。显式指定的子应用优先使用自己的策略。应用把工作交给独立系统服务、已运行的共享进程、WSL 虚拟机或远程工作区时，Windows 进程树未必能将请求归属到父应用。详见 [ProxiFyre 的子进程规则](https://github.com/wiresock/proxifyre/blob/v2.11.0/docs/configuration.md#child-processes)。

若应用仍使用其他软件设置的系统代理，请先在那个代理软件中关闭系统代理，再重新打开应用以建立新连接。Slyne 不会向特定第三方服务发送诊断请求。

### 旧版应用迁移

升级后，桌面和 CLI 都会合并同一程序的重复入口。优先保留已启用的配置，同为启用或停用时保留最后添加的记录。应用包含多个程序时，仅去除重复的程序。旧的独立 `wsl.exe` 记录会映射到已注册的默认发行版。读取时不改原文件，第一次保存更改前会在配置目录保留一份 `profile-before-merge-*.json`。这些备份包含个人设置，请勿上传。

### WSL 2

在「设置」选择「按应用接管」，在「应用代理 → 添加应用」中选择 **WSL**。为它指定代理商、节点和全局或规则集，保存后启动代理，运行中点「应用更改」。选择 WSL 后，Slyne 在启动代理时通过 `wslinfo` 查询网络模式，这可能启动默认发行版。浏览应用列表只读取 Windows 注册信息。

- Slyne 只在 Windows 侧识别 [Consomme 网络](https://github.com/microsoft/WSL/blob/master/doc/docs/technical-documentation/localhost.md#consomme-networking) 的 WSL 设备宿主，检查登录会话、系统进程路径和 WSL 模块。不会按名称匹配所有 `dllhost.exe`。未选 WSL 时不启用宿主识别。
- 接管范围是同一 WSL 2 虚拟机对外新建、能归属到宿主的 TCP 和 UDP 连接。不同发行版、独立终端和其他应用调用的工具可能共享同一宿主，无法在此处按 Linux 进程或 Windows 调用方区分。DNS、回环和已有连接受下文的网络边界限制。NAT、镜像网络或无法识别宿主时会提示，Slyne 不自动切换网络模式。
- 不写入 Linux 文件，不修改 Shell、系统代理或路由。程序自身指定其他代理时仍可能连接那个代理。旧版已开启 Shell 自动接入的用户，可在升级前用旧版的「移除接入」清理原有配置。新版不会去修改这些文件。旧单发行版记录仅在它是唯一发行版时可直接启动，多发行版需要明确选择整个 WSL。
- 只希望给一条命令传入代理时，可使用 `slyne desktop wsl-exec Ubuntu-24.04 -- curl https://example.com`。它仅给新命令传入环境变量，优先使用 WSL 的本地端口，未配置 WSL 时可沿 Windows 父进程查找开启「包含子进程」的应用。需要程序支持环境变量且能访问 Windows 回环地址。

### Windows 接管范围

自动接管针对可归属的 IPv4 / IPv6 新建 TCP、UDP 连接。建议启动后重新打开长连接应用。系统 DNS 与端口 53 保持原状，不做全机 DNS 重定向。回环、分片、非 TCP/UDP 和无法识别归属的流量不保证接管。过滤驱动和进程跟踪仍有开销，无法保证游戏零延迟。对后台负载敏感时可停止代理或使用轻量模式。

## 节点与用量

- 在 **节点** 选择代理商，新建一个选择器（例如「日常」），点击节点更改指向。在应用编辑页选择「日常」，多个应用可以跟随同一个选择器。每个代理商自带一个「默认节点」。已固定具体节点的应用保留原选择。
- 桌面运行时单独更改节点、默认节点或选择器，会在线切换对应应用组的新连接。保留原监听端口和现有连接，长连接有可能仍走旧节点。修改接管范围、规则、代理商或其他运行时配置时仍需点击「应用更改」，重连会关闭旧连接。
- **全部测速** 或单个节点旁的 **测速** 仅在点击后运行，默认目标为 OpenAI，点击目标可切换到 GitHub。使用独立临时内核请求公开的 `robots.txt`，最多同时测量 6 个节点。结果是 HTTPS 延迟，未收到预期成功响应时显示「未连通」。结果不代表下载带宽、登录资格或 API 可用性。
- 运行时侧栏显示内核汇总的上下行速率和本次流量，包括经过内核的直连。停止或重启内核后重置。代理商卡片使用服务商返回的 `Subscription-Userinfo`，显示上次更新时的已用、总额、剩余量和到期日。旧订阅请点击一次 **刷新**，缺少字段时不推算余额。

## 规则与订阅

- 域名按后缀匹配，包含子域。更具体的后缀优先，例如 `intranet.example.com` 可覆盖 `example.com`。同一后缀不可同时指定两种动作。全局策略不引用任何规则集。
- 透明转发时，域名识别依赖可见的 HTTP Host、TLS SNI 或 QUIC 信息。纯 IP、ECH 和部分非标准端口的连接可能无法识别，执行该规则集的未匹配策略。全局策略和规则集里的「走代理」均使用应用选择的节点。
- 支持带 `proxies` 列表的 Clash YAML、常用小火箭订阅中的明文或 Base64 分享链接列表，以及部分 `[Proxy]` 条目。导入器识别常见 SS、SSR、VMess、VLESS、Trojan、Hysteria2、TUIC、HTTP、SOCKS5 节点，各种输入格式支持的参数不同。仅含远程 `proxy-providers` 的配置、特殊插件、重写和脚本不在兼容范围内。订阅中的 DNS 和控制接口不会接管本机。每份订阅上限 2 MiB、512 个节点。识别到节点不等于服务可达。
- 导入或刷新含 `rules` 的 Clash 配置时，会生成独立的「代理商名 · Clash」规则集，需要在应用内选择后才生效。手动后缀优先，其后按原顺序匹配域名、关键词、IP 网段、目标端口、网络类型及支持的 HTTPS `rule-providers`，最后执行兜底策略。保留直连和拒绝，代理组统一使用应用所选的节点。`GEOIP,CN` 映射到 [MetaCubeX 的 CN IP 规则集](https://github.com/MetaCubeX/meta-rules-dat)，使用时由内核通过节点加载。其他地域库、脚本和复杂逻辑规则可能被跳过，可查看跳过数量。刷新会保留本地覆盖项和规则集名称。
- 桌面端把链接和节点凭据用 Windows DPAPI 加密后保存在 `%LOCALAPPDATA%\Slyne\profile.json`。应用路径、规则、代理商及节点名称会保留为可读文本。启动使用本地缓存，需要更新时在代理商页面刷新并保存。按名称保留已选节点，更新缺少使用中的名称时会提示先切换。请勿将订阅、个人配置或运行时临时目录发给他人。
- 桌面为启用的应用组分配独立入口。为支持在线切换，使用中的代理商候选节点会写入临时内核配置。正常退出清理临时文件，异常终止可能残留。自动接管对公网 HTTP、TLS、QUIC 尝试从连接中恢复域名，交给上游解析，无需修改系统 DNS 或 Linux 配置。

## 发布正式版

开发和发布分开进行。默认桌面构建显示「开发版」，使用 `%LOCALAPPDATA%\Slyne.Dev` 和起始端口 18891，不检查更新。正式版默认端口为 17891。两个桌面版本可以同时打开，同一 Windows 会话只允许一个版本启用按应用接管。

1. 同时递增根目录和 `desktop` 中的 `Cargo.toml` 版本号，运行 Cargo 更新对应的两个锁文件，再随代码合入 `main`。安装包、CLI 和正式版桌面端共享该版本号。
2. 打开 [Publish Slyne for Windows](https://github.com/mengwEX/slyne/actions/workflows/publish.yml)，选择 `main` 并填写更新说明。常规 Build Slyne 只构建和打包。
3. 发布任务先创建草稿，上传 MSI、便携包、更新清单和过滤组件源码包，逐个比对 GitHub 返回的文件大小和 SHA-256，全部成功后才设为最新正式版。中途失败时先检查草稿，脚本不会覆盖同名版本。

其他 Windows x64 构建机也可以从干净的 `main` 运行下列命令。发布时通过构建机的密钥管理向当前进程注入含本仓库 Contents 写权限的 `GH_TOKEN`。本地只打包时无需令牌。

```powershell
dotnet tool install --tool-path .wix wix --version 5.0.2
./packaging/publish.ps1
# 确认发布时才使用下面的命令
./packaging/publish.ps1 -Publish -Notes "更新说明"
```

执行 Authenticode 签名时，在 Windows 构建机的当前用户证书库中配置受信任的代码签名证书。向发布脚本传入 `-SigningThumbprint`，并使用 `-SignTool` 指定 Windows SDK 中的工具路径。脚本对两个 EXE、WSL 过滤组件和最终 MSI 签名，加上时间戳，并在上传前验证。没有签名凭据的 GitHub Actions 发布仍生成未签名包。详见 [Microsoft SignTool 文档](https://learn.microsoft.com/windows/win32/seccrypto/using-signtool-to-sign-a-file)。

## 构建与命令行

安装 Rust stable 和 Windows MSVC 工具链。打包时还需要 PowerShell 7、WiX 5、VS 2022 的 MSVC v143、C++/CLI、Windows SDK 和 .NET Framework 4.7.2 开发包。`packaging/wsl-filter/build.ps1` 从校验过的第三方源码构建独立的 ProxiFyre 组件。开发时要启用 WSL 接管，将生成的 `Slyne.WslFilter.dll` 放到 `slyne.exe` 旁。正式包已包含该文件和许可证，相应源码在同一 Release 的 `wsl-filter-source.zip` 中。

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

`slyne desktop --help` 显示可用子命令。管理命令返回 JSON，失败时同时返回非零退出码。命令使用与桌面相同的配置。加 `--dev` 选择独立的开发配置。桌面通过 Windows 文件通知同步更改。正在编辑时会延后到离开编辑器，保存遇到冲突会提示。仅切换节点时由桌面在线应用，其他配置需要点击「应用更改」。

| 命令 | 用途 |
| --- | --- |
| `slyne desktop discover` | 列出运行中的应用、子进程路径和 WSL 发行版 |
| `slyne desktop show` / `plan` | 查询应用组、代理商和规则，或查看解析后的可执行文件和分配端口 |
| `slyne desktop import-provider` / `set-rules` | 从文件或标准输入导入订阅，管理规则集 |
| `slyne desktop set-app` / `enable-app` / `remove-app` | 用多个 `--exe` 添加入口，用 `--wsl "*"` 选择整个 WSL 虚拟机 |
| `slyne desktop set-selector 工作订阅 日常 "Tokyo 01"` | 新建或调整选择器，配置应用时使用 `set-app` 的 `--selector 日常` |
| `slyne desktop latency 工作订阅` | 按节点返回 JSON 行，可指定 `--index 1` 和 `--target github` |
| `slyne desktop listen 工作订阅 --index 1 --port 21891` | 打开独立的本机临时代理入口，不改变当前接管 |
| `slyne desktop import-provider 工作订阅 --refresh --preview` | 只读预览节点数、规则数和用量字段，去掉 `--preview` 保存 |
| `slyne desktop set-runtime` | 选用已有内核，设置模式和起始端口 |
| `slyne desktop run` / `status` / `stop` | 管理使用同一配置的会话 |
| `slyne desktop wsl-list` / `wsl-exec` | 列出发行版，或为单个 WSL 命令传递代理 |
| `slyne desktop wsl-info` | 显示 WSL 网络模式、可识别的宿主、过滤组件及会话状态 |
| `Slyne.Desktop.exe --check-update` | 查询正式版更新，可供 Agent 读取，不下载安装包 |

`Slyne.Desktop.exe --fixture apps` 将应用界面示例以 PNG 写到标准输出，不读取用户订阅或启动代理。也可预览 `empty`、`edit`、`nodes`、`rules`、`sources`、`source` 和 `settings`，末尾加 `compact` 查看紧凑窗口。

订阅的 HTTPS 链接可通过 `import-provider 名称 --stdin` 从标准输入读取，避免将链接放进命令参数。WSL 命令的输出和退出码原样返回。
