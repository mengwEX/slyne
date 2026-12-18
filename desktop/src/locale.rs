//! Product copy keyed by the English source text. Never translate user-provided labels/paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    English,
    SimplifiedChinese,
}

impl Locale {
    pub fn preferred(preferences: &[String]) -> Self {
        for tag in preferences {
            let normalized = tag.to_ascii_lowercase().replace('_', "-");
            let mut parts = normalized.split(['-', '.', '@']);
            match parts.next() {
                Some("en") => return Self::English,
                Some("zh") => {
                    let parts: Vec<_> = parts.collect();
                    if parts.contains(&"hans")
                        || (!parts.contains(&"hant")
                            && !parts.iter().any(|p| matches!(*p, "tw" | "hk" | "mo")))
                    {
                        return Self::SimplifiedChinese;
                    }
                }
                _ => {}
            }
        }
        Self::English
    }

    pub fn system() -> Self {
        Self::preferred(&rune::system_languages())
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::SimplifiedChinese => "zh-Hans",
        }
    }

    pub fn text<'a>(self, source: &'a str) -> &'a str {
        if self == Self::English {
            return source;
        }
        match source {
            "Split routing" => "分流",
            "Local proxy" => "本地代理",
            "Add a proxy source to start" => "添加代理源后可启动",
            "Local proxy is stopped" => "本地代理未启动",
            "Checking local proxy…" => "正在核实本地代理…",
            "Local proxy state is unverified" => "本地代理状态未核实",
            "Saved rule" => "已存规则",
            "Current route" => "实际流向",
            "Not captured" => "未接管",
            "Add proxy rule" => "添加代理规则",
            "Proxy rule" => "代理规则",
            "Remove proxy rule" => "移除代理规则",
            "Slyne has not taken over this app. Its route outside Slyne is unknown." => {
                "Slyne 未接管此应用，应用在 Slyne 之外的路径未知。"
            }
            "No connection has been verified for this app." => "还没有核实属于此应用的连接。",
            "Local connections" => "查看本地连接",
            "Saved rules" => "已保存规则",
            "App rule saved. Existing traffic unchanged." => "已保存应用规则，未改变现有流量。",
            "Could not confirm the saved app rule. Refresh to check." => "未能确认规则已保存，请刷新查看。",
            "Not seen running" => "未发现运行",
            "Running state unknown" => "运行状态未核实",
            "Running apps could not be verified. You can still add an app." => "无法核实运行中的应用，仍可手动添加。",
            "Reading running apps…" => "正在读取运行中的应用…",
            "No saved app rules." => "还没有保存应用规则。",
            "Search to narrow the application list." => "可搜索应用以缩小范围。",
            "Metadata read" => "信息读取时间",
            "Could not verify this refresh. Reload the source list to check." => {
                "未能确认本次更新，请重新读取来源以核对。"
            }
            "Use a subscription address or choose a local file." => {
                "输入订阅地址，或选取本地文件。"
            }
            "Private HTTPS subscription address" => "HTTPS 订阅地址（保密）",
            "Used once; the subscription address is not saved." => "仅本次使用，不保存订阅地址。",
            "Add from address" => "从地址添加",
            "Refresh from address" => "从地址更新",
            "Cancel refresh" => "取消更新",
            "Refresh now" => "立即更新",
            "Source refreshed. Address not saved." => "代理源已更新，未保存订阅地址。",
            "Refresh failed. Previously saved source data was not replaced." => {
                "更新失败，原有代理源数据未被替换。"
            }
            "The response did not contain a usable source. Nothing was replaced." => {
                "返回内容不是可用的代理源，未替换原数据。"
            }
            "The source changed during refresh. Your newer settings were kept." => {
                "更新期间代理源已被修改，已保留较新的设置。"
            }
            "Use an HTTPS address without embedded credentials or fragments." => {
                "请使用 HTTPS 地址，不要在域名前嵌入用户名、密码，也不要含 # 片段。"
            }
            "Profile actions" => "配置操作",
            "Profile ID" => "配置标识",
            "Use letters, digits, hyphens or underscores for the profile ID." => {
                "配置标识只能包含英文字母、数字、连字符或下划线。"
            }
            "Browser domains" => "浏览器域名",
            "Browser profiles" => "浏览器配置",
            "Only a browser explicitly configured to use its profile follows these rules." => {
                "这些规则只影响明确接入该配置的浏览器，不会接管其他浏览器。"
            }
            "Read profiles" => "读取配置",
            "Choose profile" => "选择配置",
            "New profile" => "新建配置",
            "Profile name" => "配置名称",
            "Save profile" => "保存配置",
            "Changed elsewhere; your draft was kept." => "配置已在别处变更，你的草稿仍保留。",
            "Unsaved draft" => "尚未保存",
            "Discard draft and reload" => "放弃草稿并重新读取",
            "Destination rules" => "目标域名规则",
            "All other domains" => "其他所有域名",
            "Add rule" => "添加规则",
            "New rule" => "新规则",
            "Edit rule" => "编辑规则",
            "Hostname, not URL" => "域名（不是网址）",
            "Exact" => "精确匹配",
            "With subdomains" => "含子域名",
            "Keep rule" => "保留到草稿",
            "Remove rule" => "移除规则",
            "Previous" => "上一页",
            "Next" => "下一页",
            "Hostname to preview" => "输入要试算的域名",
            "Preview route" => "试算路径",
            "Preview, not live" => "规则试算，非实时观测",
            "Remove profile" => "移除配置",
            "Remove this saved profile?" => "移除此已保存的配置？",
            "Confirm removal" => "确认移除",
            "Could not read browser policy. Your draft was kept." => {
                "暂时无法读取浏览器配置，草稿已保留。"
            }
            "The saved profile changed elsewhere. Your draft was kept." => {
                "已保存的配置在别处发生变化，草稿未丢失。"
            }
            "Check the profile name and domain rules." => "请检查配置名称及域名规则。",
            "Unverified browser policy response." => "未能确认浏览器配置结果。",
            "Browser rules saved. Not applied to running browsers." => {
                "浏览器规则已保存，未自动应用到正在运行的浏览器。"
            }
            "Browser profile removed." => "浏览器配置已移除。",
            "Duplicate or invalid domain rule." => "域名规则重复或无效。",
            "Draft changed. Save the profile when ready." => "已更改草稿，请保存配置。",
            "Application choices are saved; this build does not capture traffic for those processes." => {
                "已保存所选应用，但当前版本不会接管这些进程的流量。"
            }
            "Traffic & logs" => "连接与日志",
            "Collecting the first samples…" => "正在收集首批样本…",
            "−60 s" => "−60 秒",
            "Now" => "现在",
            "Reload source list" => "重新读取来源",
            "Proxy sources" => "代理源",
            "Source" => "来源",
            "Source details" => "来源详情",
            "Remaining / total" => "剩余 / 总量",
            "Choose an exit" => "选择出口",
            "Preferred exit" => "首选出口",
            "Saved exit" => "下次启动出口",
            "Saved for next launch" => "下次启动时使用",
            "Previously loaded node" => "之前加载的节点",
            "Checking live selector" => "正在核对本地会话",
            "Confirming selected exit" => "正在确认新出口",
            "Local listener stopped" => "本地监听已停止",
            "Live switching is off" => "未开启实时切换",
            "Live controls unavailable" => "无法使用实时切换",
            "Running exit not verified" => "尚未核对运行中的出口",
            "The running exit is no longer in its source." => "当前出口已从代理源移除。",
            "Could not check the current source list." => "无法核对当前代理源列表。",
            "Running exit · local listener" => "当前出口 · 本地监听",
            "Use now" => "立即应用",
            "Check" => "核对",
            "Save" => "保存",
            "Save for next launch. Use now changes only new connections." => "保存用于下次启动；立即应用只影响新连接。",
            "Applied to new connections." => "已应用到新连接。",
            "Change not confirmed. Check the running exit." => "未确认切换结果，请核对当前出口。",
            "Running selection changed. Review it before trying again." => {
                "运行中的出口已变动，请确认后重试。"
            }
            "This node changed. Reopen the local listener to load it." => {
                "节点已变动，重开本地监听后再加载。"
            }
            "Start local proxy" => "启动本地代理",
            "Stop local proxy" => "停止本地代理",
            "Stop local proxy and quit" => "停止本地代理并退出",
            "Start proxy with these rules" => "启用这组规则",
            "Copy browser config" => "复制浏览器配置",
            "For an isolated Chromium profile" => "仅供独立 Chromium 资料目录使用",
            "Browser configuration could not be verified." => "未能核实浏览器配置，未复制。",
            "Another proxy operation is in progress. Try again shortly." => "另一个代理操作正在进行，稍后重试。",
            "Too many rules for an inline browser configuration." => "规则过多，无法安全复制为内联配置。",
            "The browser rules or listener changed. Refresh before copying." => {
                "规则或监听已变化，刷新核实后再复制。"
            }
            "Browser configuration copied. No browser settings were changed." => "已复制配置，未改浏览器设置。",
            "The clipboard could not be written. No browser settings were changed." => "剪贴板写入失败，未改浏览器设置。",
            "Copying browser configuration…" => "正在复制浏览器配置…",
            "Local browser proxy · Last check" => "浏览器分流 · 上次核实",
            "Check rules and local status" => "刷新规则与本地状态",
            "Saved rules are not running" => "仅保存，未启用",
            "This version is loaded locally" => "本地已加载这版规则",
            "Saved version loaded; draft not applied" => "本地仍使用已保存版，草稿未生效",
            "An older version is still running" => "旧版规则仍在运行",
            "Stop this browser proxy" => "停止本地代理",
            "Stop the older session" => "停止旧会话",
            "Stopping disconnects apps using this local proxy." => "停止会断开正在使用此本地代理的连接。",
            "Another browser profile is loaded" => "本地正在运行另一套浏览器规则",
            "Proxy running without a browser profile" => "本地代理正在运行，未加载浏览器规则",
            "Local rule version is unverified" => "未能核实本地运行的规则版本",
            "Local proxy is changing state…" => "本地代理正在切换状态…",
            "Local proxy did not start" => "本地代理未启动",
            "Add a proxy source first" => "先添加代理源",
            "Exact host, then longest suffix; unmatched sites go direct." => {
                "精确域名优先，其次是最长匹配后缀；未命中则直连。"
            }
            "Only explicitly connected apps" => "仅代理手动接入的应用",
            "Local proxy started." => "本地代理已启动。",
            "Local proxy stopped." => "本地代理已停止。",
            "The saved browser rules changed. Read the profile again." => {
                "浏览器规则已变更，请重新读取。"
            }
            "That local port is already in use." => "本地端口已被占用。",
            "Mihomo was not found. Check the core path in your settings file." => {
                "未找到 Mihomo，请检查配置文件中的内核路径。"
            }
            "Choose a usable exit before starting the local proxy." => {
                "请先选择可用节点，再启动本地代理。"
            }
            "The local session changed. Check its status before stopping." => {
                "本地代理已换为新会话，请刷新后再停止。"
            }
            "The local proxy change was not confirmed. Check its status." => {
                "未能确认本地代理状态，请重新检查。"
            }
            "App capture unavailable" => "未接管应用",
            "App routing on" => "应用分流已开启",
            "App routing off" => "应用分流已关闭",
            "App routing unverified" => "应用分流状态未确认",
            "Checking app routing" => "正在检查应用分流",
            "Saved node missing" => "原节点已不存在",
            "Saved node no longer in source" => "原选节点已从代理源移除",
            "Source reports no remaining data" => "代理源报告：套餐流量已用完",
            "Source reports this plan has expired" => "代理源报告：套餐已到期",
            "Cancel" => "取消",
            "View nodes" => "查看节点",
            "This companion does not report plan information." => "连接的后端不提供套餐信息。",
            "The connected companion does not expose nodes." => "连接的后端不提供节点列表。",
            "Manage sources" => "管理代理源",
            "Add a source to see its nodes." => "添加代理源后即可查看节点。",
            "Find a node or source" => "搜索节点或代理源",
            "All sources" => "全部来源",
            "Filter by source" => "按代理源筛选",
            "Clear" => "清除",
            "Node" => "节点",
            "No matching nodes." => "没有匹配的节点。",
            "Saved" => "已保存",
            "Saved preference; the running exit is not verified here." => {
                "这里仅保存首选项，不表示当前运行中的出口已切换。"
            }
            "Checking listener observations" => "正在检查本地监听状态",
            "No machine-wide traffic is measured." => "不会统计整台电脑的流量。",
            "Last 60 s" => "最近 60 秒",
            "Observed download and upload over the last minute" => "最近一分钟实际观测的上下行速率",
            "Only traffic that enters the local listener is measured." => {
                "只统计实际进入本地监听器的流量。"
            }
            "Open Slyne" => "打开 Slyne",
            "Slyne Preview" => "Slyne 预览版",
            "Sources & nodes" => "订阅与节点",
            "Rules" => "分流规则",
            "Activity" => "活动",
            "Settings" => "设置",
            "Routing on" => "分流已启用",
            "Routing off" => "分流已关闭",
            "Routing unavailable" => "分流不可用",
            "Checking Slyne" => "正在检查",
            "Status unknown" => "状态未知",
            "Slyne is accepting eligible new connections." => "Slyne 正在接收符合规则的新连接。",
            "No traffic is being routed through Slyne." => "目前没有流量经过 Slyne。",
            "This build saves setup but cannot route traffic." => {
                "当前版本可以保存配置，但不会接管流量。"
            }
            "Waiting for the local companion." => "正在连接本地服务。",
            "Slyne could not verify the routing service." => "无法确认分流服务状态。",
            "Stop routing" => "停止分流",
            "Start routing" => "启动分流",
            "Set up a source" => "添加订阅",
            "Check status" => "检查状态",
            "Route" => "路径",
            "This device" => "本机",
            "App rules" => "应用规则",
            "Engine ready" => "引擎已就绪",
            "Not routing" => "未启用分流",
            "Proxy exit" => "代理出口",
            "Not verified" => "未验证",
            "No source" => "未配置订阅",
            "Download" => "下载",
            "Upload" => "上传",
            "Transfer" => "实时速率",
            "Live connections" => "实时连接",
            "View activity" => "查看连接",
            "Sources" => "订阅",
            "Local source" => "本地订阅",
            "No sources" => "暂无订阅",
            "Nodes" => "节点",
            "Remaining" => "剩余流量",
            "Plan details" => "套餐详情",
            "Hide plan" => "收起套餐",
            "Not provided" => "未提供",
            "Total allowance" => "套餐总量",
            "Expires" => "到期时间",
            "Resets" => "重置时间",
            "Imported" => "导入时间",
            "Only information supplied by this source is shown." => "仅显示该订阅提供的套餐信息。",
            "Remaining = provider total minus provider-reported usage." => {
                "剩余流量由服务方报告的套餐总量减去已用量计算。"
            }
            "Choose provider plan metadata" => "选择服务方套餐元数据",
            "Import plan metadata" => "导入套餐信息",
            "Plan metadata imported." => "套餐信息已导入。",
            "The existing profile is saved. Source grouping and node inspection are not available in this build." => {
                "已保存现有配置。当前版本不支持订阅分组或查看节点。"
            }
            "Import a profile to configure a source." => "导入配置以添加订阅。",
            "Subscription URL or local file" | "Subscription URL or local file path" => {
                "订阅地址或本地文件"
            }
            "Import URL" => "导入地址",
            "Choose file" => "选择文件",
            "Refresh" => "刷新",
            "Add source" | "Add a source" => "添加来源",
            "Name this source, then choose its subscription file." => {
                "为订阅命名，然后选择订阅文件。"
            }
            "Source name" => "来源名称",
            "Replace file" => "替换文件",
            "Preferred exit · saved, not applied" => "首选出口 · 已保存，未生效",
            "No supported nodes in this source." => "该订阅没有受支持的节点。",
            "The saved node is missing. Choose another node." => {
                "原选节点已不存在，请选择其他节点。"
            }
            "Preferred" => "首选",
            "Select" => "选用",
            "Applications" => "应用",
            "Domain rules" => "域名规则",
            "App" | "Application" => "应用",
            "Domain" => "域名",
            "Combined application and domain rules are unavailable in this build." => {
                "当前版本尚不支持应用与域名组合规则。"
            }
            "Search applications" => "搜索应用",
            "Add app" => "添加应用",
            "Selected" => "已选",
            "Running" => "运行中",
            "Not running" => "未运行",
            "No matching applications." => "没有匹配的应用。",
            "Select an application" => "选择应用程序",
            "Cannot read this application path." => "无法读取该应用的路径。",
            "Could not open the application picker." => "无法打开应用选择窗口。",
            "Connections & logs" => "连接与日志",
            "Logs" => "日志",
            "No desktop events recorded in this session." => "本次会话没有操作日志。",
            "Destination" => "目标地址",
            "Rule" => "规则",
            "Exit" => "出口",
            "No connection data from the routing backend." => "尚未获取分流引擎的连接数据。",
            "Local diagnostics" => "本地诊断",
            "Diagnostics" => "诊断",
            "Check your trusted preview feed. Installing an update is always manual." => {
                "检查受信任的预览版更新源。安装始终由你手动完成。"
            }
            "Verified staging is available only for the Windows x64 preview." => {
                "只有 Windows x64 预览版支持验证并暂存安装包。"
            }
            "No trusted update feed configured. No network request was made." => {
                "尚未配置受信任的更新源，没有发起网络请求。"
            }
            "This version matches the trusted feed." => "当前版本与受信任的更新源一致。",
            "The trusted feed is older. No downgrade is offered." => {
                "更新源版本低于已安装版本，不提供降级。"
            }
            "A newer version is available. Choose its installer to verify." => {
                "有新版本。请选择对应的安装包进行验证。"
            }
            "Installer verified and staged. Open it yourself to install." => {
                "安装包已验证并暂存。请自行打开安装。"
            }
            "Could not verify the update. Nothing was installed." => {
                "未能验证更新，没有安装任何内容。"
            }
            "Feed version" => "更新源版本",
            "Check for updates" => "检查更新",
            "Download and verify" => "下载并验证",
            "A newer version is available. Download it to verify before installing." => "有新版本。可先下载并验证，安装由你手动完成。",
            "Verify installer" => "验证安装包",
            "Updates" => "更新",
            "Installed version" => "已安装版本",
            "Update checks are not available in this build." => "当前版本不支持检查更新。",
            "Follow system" => "跟随系统",
            "App routing unavailable" => "应用分流不可用",
            "This build does not take over app traffic." => "当前版本不会接管应用流量。",
            "Local listener observed" => "已检测到本地代理",
            "Local Slyne listener only" => "仅显示 Slyne 本地代理的流量",
            "Engine diagnostics are not enabled." => "未开启引擎诊断。",
            "The local Slyne listener has stopped." => "Slyne 本地代理已停止。",
            "No verified local listener data." => "未取得已验证的本地代理数据。",
            "Waiting for local listener diagnostics." => "正在查询本地代理诊断。",
            "Engine samples" => "引擎日志",
            "Only recent redacted events, not historical logs." => {
                "仅显示近期脱敏事件，不包含历史日志。"
            }
            "No engine events sampled." => "暂无引擎事件。",
            "Info" => "信息",
            "Warning" => "警告",
            "Error" => "错误",
            "Unknown" => "未知",
            "TCP route observed" => "检测到 TCP 分流",
            "UDP route observed" => "检测到 UDP 分流",
            "Engine message redacted" => "引擎消息已脱敏",
            "Desktop session" => "本次操作",
            "Uploaded" => "已上传",
            "Downloaded" => "已下载",
            "Direct" => "直连",
            "Proxy" => "代理",
            "Domain suffix" => "域名后缀",
            "IP range" => "IP 网段",
            "Region" => "地区",
            "Default" => "默认",
            "No open connections in Slyne." => "Slyne 当前没有打开的连接。",
            "Appearance" => "外观",
            "Language" => "语言",
            "Enter a subscription address or choose a local file." => {
                "请输入订阅地址，或选择本地文件。"
            }
            "Use one subscription address or local file path." => {
                "一次只能输入一个订阅地址或文件路径。"
            }
            "Import a Slyne subscription" => "导入 Slyne 订阅",
            "Use a file path that can be represented as text." => "请选择可识别的文件路径。",
            "Could not open the file chooser. You can paste a local path instead." => {
                "无法打开文件选择窗口。可以改为粘贴文件路径。"
            }
            "Use a name of up to 120 bytes: letters, numbers, spaces, -_.()." => {
                "名称仅支持字母、数字、空格和 -_.()，最多 120 字节。"
            }
            "Choose a subscription file" => "选择订阅文件",
            "Choose an absolute file path." => "请选择完整文件路径。",
            "Could not open the file chooser." => "无法打开文件选择窗口。",
            "The Slyne command-line companion is unavailable." => "无法连接 Slyne 命令行组件。",
            "Working…" => "正在处理…",
            "App routing is unavailable on this installation." => "当前版本不能接管应用流量。",
            "App routing was requested." => "已请求启动应用分流。",
            "App routing stopped." => "应用分流已停止。",
            "Subscription imported." => "订阅已导入。",
            "Source saved." => "订阅已保存。",
            "Node preference saved." => "首选节点已保存。",
            "Selection saved." => "应用选择已保存。",
            "Slyne could not complete this request." => "Slyne 无法完成此操作。",
            "Could not refresh the application list." => "无法刷新应用列表。",
            "Could not reach Slyne." => "无法连接 Slyne。",
            "Stop routing and quit" => "停止分流并退出",
            "Could not encode the request." => "无法封装本次请求。",
            "Could not locate the installed app." => "找不到已安装的应用。",
            "The Slyne command-line companion is missing. Reinstall Slyne." => {
                "缺少 Slyne 命令行组件。请重新安装 Slyne。"
            }
            "Could not launch the Slyne companion." => "无法启动 Slyne 命令行组件。",
            "Could not read the Slyne companion's exit status." => {
                "无法读取 Slyne 命令行组件的运行结果。"
            }
            "The Slyne companion did not respond in time." => "Slyne 命令行组件响应超时。",
            "Could not write to the Slyne companion." => "无法向 Slyne 命令行组件发送请求。",
            "Could not read the Slyne companion response." => "无法读取 Slyne 命令行组件的响应。",
            "The Slyne companion returned too much data." => "Slyne 命令行组件返回的数据过多。",
            "Invalid response from the Slyne companion. Update both together." => {
                "Slyne 命令行组件的响应不兼容。请同时更新应用和组件。"
            }
            "The Slyne companion exited unexpectedly." => "Slyne 命令行组件意外退出。",
            "Could not locate the Slyne configuration." => "找不到 Slyne 配置。",
            value => value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Locale;
    fn preferred(tags: &[&str]) -> Locale {
        let tags: Vec<_> = tags.iter().copied().map(String::from).collect();
        Locale::preferred(&tags)
    }

    #[test]
    fn looks_up_the_first_supported_os_preference() {
        use Locale::*;
        assert_eq!(preferred(&["en-GB", "zh-CN"]), English);
        assert_eq!(
            preferred(&["fr-FR", "zh-Hans-SG", "en-US"]),
            SimplifiedChinese
        );
        assert_eq!(preferred(&["zh_CN.UTF-8"]), SimplifiedChinese);
        assert_eq!(preferred(&["zh-Hant-TW", "en-US"]), English);
        assert_eq!(preferred(&["zh-TW", "zh-Hans"]), SimplifiedChinese);
        assert_eq!(preferred(&["C", "de-DE"]), English);
        assert_eq!(preferred(&[]), English);
    }

    #[test]
    fn common_actions_and_error_copy_are_localized() {
        let lang = Locale::SimplifiedChinese;
        assert_eq!(lang.text("Sources & nodes"), "订阅与节点");
        assert_eq!(lang.text("Node preference saved."), "首选节点已保存。");
        assert_eq!(
            lang.text("The Slyne companion did not respond in time."),
            "Slyne 命令行组件响应超时。"
        );
        assert_eq!(Locale::English.text("Settings"), "Settings");
    }
}
