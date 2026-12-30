use crate::{
    config::{self, Plan, Settings},
    profile::{AppRule, Profile, Provider, RuleSet},
    session, wsl,
};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, ValueEnum)]
pub enum Channel {
    Stable,
    Dev,
}

impl Channel {
    pub fn root(self) -> Result<PathBuf> {
        Profile::root(match self {
            Self::Stable => "Slyne",
            Self::Dev => "Slyne.Dev",
        })
    }
}

#[derive(Args)]
pub struct Desktop {
    /// Operate on the separate development profile.
    #[arg(long, global = true)]
    dev: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Return saved apps, routes, rules and node labels as JSON. Subscription secrets are omitted.
    Show,
    /// List running app trees and WSL distributions together.
    Discover,
    /// Resolve saved app targets and ports without connecting to the network.
    Plan,
    /// Save local runtime paths, mode or the first listener port.
    SetRuntime {
        #[arg(long)]
        core: Option<PathBuf>,
        #[arg(long)]
        filter: Option<PathBuf>,
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        #[arg(long, value_parser = clap::value_parser!(u16).range(1024..))]
        port: Option<u16>,
    },
    /// Add or replace a named app group. Use repeated --exe for independent executables.
    SetApp {
        name: String,
        #[arg(long, required_unless_present = "wsl", conflicts_with = "wsl")]
        exe: Vec<PathBuf>,
        /// Use "*" to capture the shared WSL 2 VM from Windows.
        #[arg(long, required_unless_present = "exe")]
        wsl: Option<String>,
        #[arg(long)]
        provider: String,
        #[arg(long, conflicts_with = "selector")]
        node: Option<String>,
        #[arg(long)]
        selector: Option<String>,
        #[arg(long)]
        rule_set: Option<String>,
        #[arg(long)]
        no_children: bool,
        #[arg(long)]
        disabled: bool,
    },
    /// Enable or disable a named app group without changing its routing choices.
    EnableApp {
        name: String,
        #[arg(value_enum)]
        state: Switch,
    },
    /// Remove a named app group from the saved profile.
    RemoveApp { name: String },
    /// Add or retarget a shared node selector within one provider.
    SetSelector {
        provider: String,
        name: String,
        node: String,
    },
    /// Open a temporary loopback listener for a node, without changing desktop routing.
    Listen {
        provider: String,
        #[arg(long,value_parser=clap::value_parser!(u16).range(1024..))]
        port: u16,
        /// One-based subscription position, or omit for the provider default.
        #[arg(long)]
        index: Option<usize>,
        #[arg(long)]
        stdio: bool,
    },
    /// Measure HTTPS latency on demand. Emits one JSON line per node (1-based).
    Latency {
        provider: String,
        #[arg(long)]
        index: Option<usize>,
        #[arg(long, value_enum, default_value = "openai")]
        target: crate::latency::Target,
        #[arg(long, hide = true)]
        stdio: bool,
    },
    /// Add or replace a rule set.
    SetRules {
        name: String,
        #[arg(long)]
        proxy: Vec<String>,
        #[arg(long)]
        direct: Vec<String>,
        #[arg(long, value_enum, default_value = "proxy")]
        fallback: Fallback,
    },
    /// Import an HTTPS subscription from stdin or a subscription file.
    ImportProvider {
        name: String,
        #[arg(long, required_unless_present_any = ["stdin","refresh"], conflicts_with_all = ["stdin","refresh"])]
        file: Option<PathBuf>,
        #[arg(long, conflicts_with = "refresh")]
        stdin: bool,
        /// Reload a saved subscription without supplying its URL again.
        #[arg(long)]
        refresh: bool,
        /// Print counts and availability without saving changes.
        #[arg(long)]
        preview: bool,
        /// Optional local HTTP proxy for this download only.
        #[arg(long, conflicts_with = "file")]
        via: Option<String>,
    },
    /// Show the currently running desktop-profile session as JSON.
    Status,
    /// Start the desktop profile in the foreground. Use Ctrl+C or desktop stop to stop.
    Run {
        /// Use explicit local proxy endpoints only.
        #[arg(long)]
        local: bool,
        /// Emit live aggregate traffic counters as JSON lines.
        #[arg(long)]
        traffic: bool,
        /// Also stop when stdin closes, for process supervisors.
        #[arg(long)]
        stdio: bool,
    },
    /// Request a graceful stop of this desktop-profile session.
    Stop,
    /// List WSL distributions without starting them.
    WslList,
    /// Show the WSL networking mode and whether the Windows device host is identifiable.
    WslInfo,
    /// Run a single command using proxy variables without editing the guest configuration.
    WslExec {
        distribution: String,
        #[arg(last = true, required = true, num_args = 1..)]
        command: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Application,
    Local,
}

#[derive(Clone, Copy, ValueEnum)]
enum Fallback {
    Reject,
    Proxy,
    Direct,
}

pub fn execute(args: Desktop) -> Result<()> {
    let channel = if args.dev {
        Channel::Dev
    } else {
        Channel::Stable
    };
    let root = channel.root()?;
    match args.action {
        Action::Status => {
            let status = session::read(&root)?;
            return emit(json!({"running":status.is_some(),"session":status}));
        }
        Action::Stop => return emit(json!({"stop_requested":session::request_stop(&root)?})),
        Action::WslList => return emit(json!({"distributions":wsl::distros()?})),
        Action::Discover => return emit(json!({"apps":crate::inventory::discover()?})),
        Action::WslInfo => {
            let mode = wsl::host_mode("*")?;
            let host = crate::inventory::wsl_hosts()?;
            let installed = std::env::current_exe()?
                .with_file_name("Slyne.WslFilter.dll")
                .is_file();
            let session = session::read(&root)?;
            let active = session.as_ref().is_some_and(|v| {
                v["listeners"]
                    .as_array()
                    .is_some_and(|list| list.iter().any(|r| r["wsl_host"] == true))
            });
            return emit(json!({"networking_mode":mode,"host_pids":host,
                "filter_installed":installed,"host_routing_active":active,
                "host_capture_supported":matches!(mode.as_str(),"consomme"|"virtioproxy") && !host.is_empty(),
                "scope":"vm","guest_configuration_modified":false}));
        }
        Action::WslExec {
            distribution,
            command,
        } => {
            ensure!(config::valid_wsl_name(&distribution), "WSL 发行版名称无效");
            let port = shell_port(&root, &distribution)?
                .context("当前会话没有匹配的应用或发行版，请先启用对应的代理")?;
            std::process::exit(
                wsl::exec(&distribution, port, &command)?
                    .code()
                    .unwrap_or(1),
            );
        }
        _ => {}
    }

    let (before, merged) = Profile::load_with_changes(&root)?;
    let mut next = before.clone();
    match args.action {
        Action::Listen {
            provider,
            port,
            index,
            stdio,
        } => {
            let p = before
                .providers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&provider))
                .context("未找到代理商")?;
            let node = index
                .map(|i| {
                    p.labels
                        .get(i.wrapping_sub(1))
                        .cloned()
                        .context("节点序号超出范围")
                })
                .transpose()?;
            let settings = Settings {
                port,
                independent: true,
                core: before.core.clone(),
                providers: vec![serde_json::from_value(p.config(0))?],
                ..Default::default()
            };
            let plan = Plan::loopback(port, node);
            return crate::run_config(&settings, &plan, true, false, false, stdio, None, stdio);
        }
        Action::Latency {
            provider,
            index,
            target,
            stdio,
        } => {
            let p = before
                .providers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&provider))
                .context("未找到代理商")?;
            return crate::latency::measure(&before.core, p, index, target, stdio);
        }
        Action::SetSelector {
            provider,
            name,
            node,
        } => {
            let p = next
                .providers
                .iter_mut()
                .find(|p| p.name.eq_ignore_ascii_case(&provider))
                .context("未找到代理商")?;
            p.set_selector(name.trim(), &node)?;
        }
        Action::Show => {
            let providers: Vec<_> = before.providers.iter().map(|p|
                json!({"name":p.name,"type":p.source,"nodes":p.labels,"selectors":p.selectors,"default_node":p.default,"quota":p.quota,"remaining_bytes":p.quota.as_ref().and_then(|q|q.remaining()),"refreshed":p.refreshed})).collect();
            let apps: Vec<_> = before.apps.iter().map(|a|
                json!({"name":a.label(),"path":a.path,"members":a.members,"wsl_distribution":a.wsl_distribution,
                    "provider":a.provider,"node":a.node,"selector":a.selector,"rule_set":a.rule_set,"enabled":a.enabled,
                    "include_children":a.include_children})).collect();
            return emit(
                json!({"apps":apps,"providers":providers,"rule_sets":before.sets.iter().map(|r|json!({"name":r.name,"direct":r.direct,"proxy":r.proxy,"fallback":r.fallback,
                    "imported":r.imported.as_ref().map(|m|json!({"source":m.source,"entries":m.entries,"skipped":m.skipped,"skipped_types":m.skipped_types,"feeds":m.feeds.len()}))})).collect::<Vec<_>>(),"migrated":merged,
                "base_port":before.port,"mode":if before.local {"local"}else{"application"}}),
            );
        }
        Action::Plan => {
            let (_, plan) = config(&before)?;
            return emit(json!({"listeners": plan.0.iter().map(|r|
                json!({"port":r.port,"targets":r.apps,"windows_capture":r.filter_targets()>0&&!before.local,
                    "include_children":r.include_children,"wsl_host":r.wsl_scope.is_some()&&!before.local})
            ).collect::<Vec<_>>() }));
        }
        Action::Run {
            local,
            stdio,
            traffic,
        } => {
            let (settings, plan) = config(&before)?;
            let local = local || !before.requires_filter();
            return crate::run_config(
                &settings,
                &plan,
                local,
                false,
                false,
                stdio,
                Some(&root),
                traffic,
            );
        }
        Action::SetRuntime {
            core,
            filter,
            mode,
            port,
        } => {
            if let Some(core) = core {
                next.core = local_exe(core)?;
            }
            if let Some(filter) = filter {
                next.filter = local_exe(filter)?;
            }
            if let Some(mode) = mode {
                next.local = matches!(mode, Mode::Local);
            }
            if let Some(port) = port {
                next.port = port;
            }
        }
        Action::SetApp {
            name,
            exe,
            wsl,
            provider,
            node,
            selector,
            rule_set,
            no_children,
            disabled,
        } => {
            let name = clean_name(&name)?.to_owned();
            let provider = next
                .providers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&provider))
                .context("代理商不存在，请先导入订阅")?;
            ensure!(
                node.as_ref().is_none_or(|n| provider.labels.contains(n)),
                "该节点不在所选代理商中"
            );
            ensure!(
                selector
                    .as_ref()
                    .is_none_or(|v| provider.selectors.contains_key(v)),
                "未找到选择器"
            );
            let rule_set = rule_set
                .map(|name| {
                    next.sets
                        .iter()
                        .find(|r| r.name.eq_ignore_ascii_case(&name))
                        .map(|rule| rule.name.clone())
                        .context("规则集不存在")
                })
                .transpose()?;
            let include_children = wsl.is_none() && !no_children;
            if let Some(distro) = &wsl {
                ensure!(
                    distro == "*"
                        || config::valid_wsl_name(distro)
                            && crate::wsl::distros()?
                                .iter()
                                .any(|item| item.eq_ignore_ascii_case(distro)),
                    "WSL 发行版不存在"
                );
            }
            let mut paths: Vec<String> = exe
                .into_iter()
                .map(|p| {
                    ensure!(p.is_absolute() && p.is_file(), "请选择本机已有的 EXE 文件");
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .context("可执行文件名称无效")?;
                    ensure!(!crate::wsl::launcher(name), "请使用 --wsl \"*\" 选择 WSL");
                    ensure!(crate::inventory::selectable(name), "请选择可单独接管的应用");
                    ensure!(
                        p.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
                        "请选择 EXE 文件"
                    );
                    Ok(p.into_os_string()
                        .into_string()
                        .map_err(|_| anyhow::anyhow!("无法读取应用路径"))?)
                })
                .collect::<Result<_>>()?;
            ensure!(!paths.is_empty() || wsl.is_some(), "需要 --exe 或 --wsl");
            let path = if paths.is_empty() {
                String::new()
            } else {
                paths.remove(0)
            };
            let previous = group_index(&before, &name)?;
            let rule = AppRule {
                name: name.clone(),
                path,
                members: paths,
                wsl_distribution: wsl,
                provider: provider.name.clone(),
                node,
                selector,
                rule_set,
                enabled: !disabled,
                include_children,
            };
            before.validate_app(&rule, previous)?;
            if let Some(index) = previous {
                next.apps[index] = rule;
            } else {
                next.apps.push(rule);
            }
            if next.apps.iter().any(|entry| entry.enabled) {
                config(&next)?;
            }
        }
        Action::EnableApp { name, state } => {
            let index = group_index(&before, &name)?.context("找不到这个应用组")?;
            next.apps[index].enabled = matches!(state, Switch::On);
            if next.apps[index].enabled {
                config(&next)?;
            }
        }
        Action::RemoveApp { name } => {
            let index = group_index(&before, &name)?.context("找不到这个应用组")?;
            next.apps.remove(index);
        }
        Action::SetRules {
            name,
            proxy,
            direct,
            fallback,
        } => {
            let name = clean_name(&name)?.to_owned();
            let proxy = crate::profile::domains(&proxy.join("\n"))?;
            let direct = crate::profile::domains(&direct.join("\n"))?;
            ensure!(
                !proxy.iter().any(|p| direct.contains(p)),
                "同一个域名不能同时指定直连和代理"
            );
            let fallback = match fallback {
                Fallback::Proxy => "proxy",
                Fallback::Direct => "direct",
                Fallback::Reject => "reject",
            }
            .into();
            let rules = RuleSet {
                name: name.clone(),
                proxy,
                direct,
                fallback,
                imported: next
                    .sets
                    .iter()
                    .find(|r| r.name.eq_ignore_ascii_case(&name))
                    .and_then(|r| r.imported.clone()),
            };
            if let Some(index) = next
                .sets
                .iter()
                .position(|r| r.name.eq_ignore_ascii_case(&name))
            {
                let old = std::mem::replace(&mut next.sets[index], rules).name;
                for app in &mut next.apps {
                    if app
                        .rule_set
                        .as_ref()
                        .is_some_and(|r| r.eq_ignore_ascii_case(&old))
                    {
                        app.rule_set = Some(name.clone());
                    }
                }
            } else {
                next.sets.push(rules);
            }
        }
        Action::ImportProvider {
            name,
            file,
            stdin,
            refresh,
            preview,
            via,
        } => {
            let name = clean_name(&name)?.to_owned();
            let existing = next
                .providers
                .iter()
                .position(|p| p.name.eq_ignore_ascii_case(&name));
            let saved = if refresh {
                let p = &before.providers[existing.context("未找到该订阅")?];
                ensure!(
                    p.source == "file" || p.source == "url",
                    "此代理商不使用订阅"
                );
                Some(p)
            } else {
                None
            };
            let file = file.or_else(|| {
                saved
                    .filter(|p| p.source == "file")
                    .map(|p| PathBuf::from(&p.file_name))
            });
            let mut provider = Provider {
                name,
                ..Default::default()
            };
            let mut meta = crate::subscription::Subscription::default();
            let (nodes, _) = if let Some(file) = file {
                let file = file.canonicalize().context("无法读取订阅文件")?;
                provider.source = "file".into();
                provider.file_name = file.to_str().context("无法读取文件路径")?.to_owned();
                let settings = serde_json::from_value(provider.config(0))?;
                crate::nodes::load_with_metadata(&settings, &mut meta)?
            } else {
                let mut input = String::new();
                if let Some(p) = saved {
                    input = crate::vault::open_text(&p.secret)?;
                } else {
                    ensure!(stdin, "使用 --stdin 提供 HTTPS 订阅链接");
                    io::stdin().lock().take(8193).read_to_string(&mut input)?;
                }
                ensure!(input.len() <= 8192, "订阅链接过长");
                let link = input.trim();
                let proxy = via.or_else(|| session::proxy(&root));
                let bytes = crate::nodes::fetch_subscription(link, proxy.as_deref(), &mut meta)?;
                let nodes = crate::nodes::sanitize_nodes(crate::import::parse(&bytes, &mut meta)?)?;
                meta.refreshed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs();
                provider.secret = crate::vault::seal_text(link)?;
                nodes
            };
            if preview {
                return emit(
                    json!({"saved":false,"nodes":nodes.len(),"rules":meta.rules.as_ref().map(|r|json!({"entries":r.entries.len(),"feeds":r.feeds.len(),"skipped":r.skipped,"skipped_types":r.skipped_types})),
                    "usage":meta.quota.as_ref().is_some_and(|q|q.used().is_some()),"quota":meta.quota.as_ref().is_some_and(|q|q.remaining().is_some()),"expiry":meta.quota.as_ref().is_some_and(|q|q.expire.is_some())}),
                );
            }
            provider.quota = meta.quota;
            provider.refreshed = meta.refreshed;
            next.update_rules(
                existing.map(|i| before.providers[i].name.as_str()),
                &provider.name,
                meta.rules,
            );
            provider.labels = nodes
                .iter()
                .filter_map(|node| node["name"].as_str().map(str::to_owned))
                .collect();
            provider.catalog = Some(crate::vault::seal(&nodes)?);
            provider.default = provider.labels.first().cloned();
            if let Some(index) = existing {
                let old = &next.providers[index];
                provider.selectors = old.selectors.clone();
                provider.validate_selectors()?;
                if let Some(node) = old
                    .default
                    .as_ref()
                    .filter(|node| provider.labels.contains(node))
                {
                    provider.default = Some(node.clone());
                }
                for app in next
                    .apps
                    .iter_mut()
                    .filter(|a| a.provider.eq_ignore_ascii_case(&old.name))
                {
                    ensure!(
                        app.node
                            .as_ref()
                            .is_none_or(|node| provider.labels.contains(node)),
                        "新订阅缺少应用正在使用的节点。请先调整应用的节点选择"
                    );
                    app.provider = provider.name.clone();
                }
                next.providers[index] = provider;
            } else {
                next.providers.push(provider);
            }
        }
        _ => unreachable!(),
    }
    let changed = before != next;
    if changed {
        next.save_checked(&root, &before)?;
    }
    let (running, can_read_session) = match session::read(&root) {
        Ok(session) => (session.is_some(), true),
        Err(_) => (false, false),
    };
    emit(json!({"saved":changed,"apply_required":changed&&(running||!can_read_session)}))
}

fn local_exe(file: PathBuf) -> Result<PathBuf> {
    ensure!(
        file.is_absolute()
            && !file.to_string_lossy().starts_with(r"\\")
            && file.is_file()
            && file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        "请选择已有的本机 EXE 文件"
    );
    Ok(file)
}

fn config(profile: &Profile) -> Result<(Settings, Plan)> {
    let settings = serde_json::from_value(profile.engine_json())?;
    let plan = Plan::compile(&settings)?;
    Ok((settings, plan))
}

fn clean_name(name: &str) -> Result<&str> {
    let name = name.trim();
    ensure!(
        !name.is_empty()
            && name.chars().count() <= 48
            && name != "应用全局"
            && !name.chars().any(char::is_control),
        "名称须为 1 至 48 个有效字符"
    );
    Ok(name)
}

fn group_index(profile: &Profile, name: &str) -> Result<Option<usize>> {
    let mut matches = profile.apps.iter().enumerate().filter(|(_, a)| {
        (name.eq_ignore_ascii_case("wsl") && a.wsl_distribution.is_some())
            || a.label().eq_ignore_ascii_case(name)
            || a.name.eq_ignore_ascii_case(name)
            || a.target().eq_ignore_ascii_case(name)
            || (Path::new(name).is_absolute() && a.contains(name))
    });
    let first = matches.next().map(|(index, _)| index);
    ensure!(
        matches.next().is_none(),
        "名称对应多个应用，请使用完整路径区分"
    );
    Ok(first)
}

fn shell_port(root: &Path, distro: &str) -> Result<Option<u16>> {
    ensure!(config::valid_wsl_name(distro), "WSL 发行版名称无效");
    let Some(status) = session::read(root)? else {
        return Ok(None);
    };
    let listeners = status["listeners"].as_array().context("代理会话无效")?;
    let target = config::wsl_target(distro);
    let mut inherited = std::collections::HashMap::new();
    let mut fallback = None;
    for row in listeners {
        let Some(port) = row["port"].as_u64().and_then(|p| u16::try_from(p).ok()) else {
            continue;
        };
        for name in row["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if name.eq_ignore_ascii_case(&target) || name == "wsl:*" {
                fallback = Some(port);
            } else if row["include_children"] == true && !name.starts_with("wsl:") {
                inherited.insert(crate::targets::identity(name), port);
            }
        }
    }
    if fallback.is_some() {
        return Ok(fallback);
    }
    if !inherited.is_empty() {
        for caller in crate::inventory::callers()? {
            if let Some(port) = inherited.get(&crate::targets::identity(&caller)) {
                return Ok(Some(*port));
            }
        }
    }
    Ok(fallback)
}

fn emit(mut data: Value) -> Result<()> {
    data["ok"] = Value::Bool(true);
    data["schema"] = Value::from(1);
    println!("{data}");
    Ok(())
}
