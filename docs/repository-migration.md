# Slyne 仓库迁移

`mengwEX/relay-rs` 已原地更名为 [`mengwEX/slyne`](https://github.com/mengwEX/slyne)。这是同一个私有仓库（数值 ID `1500354126`），不是 fork 或重新发布。旧的仓库地址会重定向；不要在原位置创建同名仓库，否则会打断该重定向。

## 工作副本及集成

普通使用者不用动配置。对仍指向旧地址的工作副本，按原连接方式**二选一**；如果远端不叫 `origin`，换成实际名称。

```sh
# HTTPS
git remote set-url origin https://github.com/mengwEX/slyne.git
```

```sh
# SSH
git remote set-url origin git@github.com:mengwEX/slyne.git
```

若单独配置过 push URL，也要按原协议更新它。维护者应同步修改指向旧 slug 的 CI、任务、下载说明和包 Homepage；不要修改第三方仓库的地址。若有下游以 `uses:` 引用本仓库提供的 Action，需通知对方直接使用新路径；GitHub 不给这种引用提供更名重定向。[GitHub 官方说明](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository)

## 有意保留的名字

| 范围 | 保留什么、为什么 |
| --- | --- |
| CLI / 脚本 | 可执行文件 `relay-rs`（Windows 为 `relay-rs.exe`）、参数、环境变量及配置文件名不变，已接入的应用和 agent 不需改命令。 |
| Windows | 独立 CLI MSI 的 UpgradeCode 为 `baa7ba5b-8e28-4f8b-89e4-cc9293212f0f`；桌面预览是另一安装系列，UpgradeCode 为 `c68b50af-07d5-4cc9-938f-372def61e483`。各自的组件 GUID、旧安装和数据目录、注册表键及 PATH 归属不变，预览不得接管独立 CLI。 |
| macOS / Linux | macOS 安装包收据 ID `io.github.mengwex.relay-rs`、桌面 bundle ID `io.github.mengwex.relay-rs.desktop`、既有安装位置；Debian 包名 `relay-rs`、命令路径及桌面入口 `io.github.mengwex.relay-rs.desktop` 不变。包的 Homepage 与包的身份是两回事。 |
| 历史发布 | 不重打标签、不改名或替换旧产物。`v0.1.1` 是 CLI 预发布，原有 `SHA256SUMS`、文件名及下载记录均保留。仓库更名不是新版本发布。 |

## Windows 桌面预览的更新来源

以下描述针对[已验证的预览实现](https://github.com/mengwEX/slyne/blob/a1e47d2de83059968cdf20ca0c5ef70e16cc85bb/src/update.rs)，不代表 v0.1.1 CLI 已带更新器。预览只有显式配置 `update.toml` 才会读取更新清单；HTTPS 来源拒绝重定向。本地绝对路径无需改动。若曾把旧仓 URL 配成清单来源，应改为能直接返回同一已签清单的 HTTPS 地址（直接 200、非登录页面），或沿用可信本地文件。不要关闭验证、改变公钥或改写签名内容；一般的 GitHub Releases 下载链接可能本身还会重定向。

签名保护清单内容，包括 `preview` 渠道、`windows-x64-msi` 目标、预览 UpgradeCode、`relay-rs-{version}-windows-x64-desktop-preview.msi` 的文件名、大小和 SHA-256。清单没有安装包 URL。当前验证器只检查清单，并可校验、暂存用户指定的本地 MSI；不会自行下载安装包或执行安装。

## 只读复核

在已获该私有仓库访问权的 GitHub CLI 下运行：

```sh
gh api repositories/1500354126 --jq '[.id, .full_name, .private, .default_branch] | @tsv'
gh api repos/mengwEX/slyne/branches/main --jq '.commit.sha'
gh api repos/mengwEX/slyne/releases/tags/v0.1.1 --jq '{id, prerelease, assets: [.assets[] | {id, name, digest}]}'
gh run view 50110641900 --repo mengwEX/slyne --json conclusion,url
gh run view 50114150099 --repo mengwEX/slyne --json conclusion,url
```

更名当时：默认分支 `main` 在 `ff60828a0e23792aa5a7dd4a678c030b5d5d1480`；13 条分支的提交逐一相符；预发布 ID 为 `486059049`，8 个产物的 ID、大小、名称、摘要未变。后续正常开发会推进分支，此提交仅作历史对照。
