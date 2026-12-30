use super::*;
use rune::{
    Color, Cx, El, Family, Pixels, ScrollSpec, TextStyle, col, el, row, secret_input, text,
    text_input,
};
use std::sync::OnceLock;

fn ink() -> Color {
    Color::srgba(0x191b31ff)
}
fn muted() -> Color {
    Color::srgba(0x686d85ff)
}
fn accent() -> Color {
    Color::srgba(0x5849e3ff)
}
fn pale() -> Color {
    Color::srgba(0xefedffff)
}
fn edge() -> Color {
    Color::srgba(0xe4e6f0ff)
}
fn bg() -> Color {
    Color::srgba(0xf6f7fcff)
}
fn white() -> Color {
    Color::srgba(0xffffffff)
}
const BODY: f32 = 14.;

fn font(size: f32, weight: f32) -> TextStyle {
    let mut style = TextStyle::new(size, weight);
    style.family = Family::Named("Microsoft YaHei UI, Segoe UI, Inter");
    style
}

fn label(value: impl Into<String>, size: f32, strong: bool, color: Color) -> El {
    text(value.into())
        .font(font(size, if strong { 700. } else { 400. }))
        .color(color)
}

fn small(value: impl Into<String>) -> El {
    label(value, 12., false, muted())
}
fn heading(value: impl Into<String>) -> El {
    label(value, 18., true, ink())
}
fn card() -> El {
    col()
        .w_full()
        .px(17.)
        .py(17.)
        .gap(13.)
        .radius(14.)
        .fill(white())
        .border(1., edge())
}

fn button(
    key: impl Into<String>,
    value: impl Into<String>,
    primary: bool,
    enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let value = value.into();
    let btn = row()
        .key(key.into())
        .h(34.)
        .px(12.)
        .gap(6.)
        .center()
        .radius(8.)
        .border(1., if primary { accent() } else { edge() })
        .fill(if primary { accent() } else { white() })
        .hover(if primary {
            Color::srgba(0x493bc8ff)
        } else {
            pale()
        })
        .label(value.clone())
        .role("button")
        .focusable(enabled)
        .focus_ring(2., 1., accent())
        .disabled(!enabled)
        .child(label(
            value,
            13.,
            true,
            if !enabled {
                muted()
            } else if primary {
                white()
            } else {
                ink()
            },
        ));
    if enabled { btn.on_press(press) } else { btn }
}

fn field(
    key: &str,
    caption: &str,
    edit: &TextEdit,
    multiline: bool,
    get: impl Fn(&mut State) -> &mut TextEdit + 'static,
) -> El {
    let input = text_input(edit, font(BODY, 400.))
        .key(key.to_owned())
        .label(caption.to_owned())
        .color(ink())
        .fill(bg())
        .border(1., edge())
        .radius(8.)
        .px(10.)
        .py(8.)
        .w_full()
        .h(if multiline { 92. } else { 39. })
        .on_edit(get);
    col()
        .w_full()
        .gap(5.)
        .child(small(caption))
        .child(if multiline {
            input
        } else {
            input.single_line()
        })
}

fn brand() -> El {
    static MARK: OnceLock<Pixels> = OnceLock::new();
    let pixels = MARK.get_or_init(|| {
        Pixels::from_rgba(64, 64, include_bytes!("../assets/mark-64.rgba").to_vec())
    });
    row()
        .center_y()
        .gap(9.)
        .child(el().size(33., 33.).pixels(pixels))
        .child(label("Slyne", 23., true, ink()))
}

fn header(title: &str, subtitle: &str, action: Option<El>) -> El {
    let base = row().w_full().center_y().gap(12.).child(
        col()
            .grow(1.)
            .gap(4.)
            .child(label(title, 24., true, ink()))
            .child(small(subtitle)),
    );
    if let Some(action) = action {
        base.child(action)
    } else {
        base
    }
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let active = s.app.is_some() && !s.busy;
    let mut nav = row()
        .w_full()
        .h(66.)
        .px(24.)
        .gap(8.)
        .center_y()
        .fill(white())
        .border(1., edge())
        .child(brand())
        .child(el().grow(1.));
    for (page, id, caption) in [
        (Page::Apps, "apps", "应用代理"),
        (Page::Rules, "rules", "规则集"),
        (Page::Sources, "sources", "代理商"),
        (Page::Setup, "setup", "运行设置"),
    ] {
        nav = nav.child(button(id, caption, page == s.page, active, move |s, _| {
            s.page(page)
        }));
    }

    let panel = match s.editing {
        Editing::App => app_editor(s),
        Editing::Rule => rule_editor(s),
        Editing::Source => source_editor(s),
        Editing::PickApp => app_picker(s),
        Editing::None => match s.page {
            Page::Apps => apps(s),
            Page::Sources => library(s, true),
            Page::Rules => library(s, false),
            Page::Setup => setup(s),
        },
    };
    let badge = s.update.as_ref().map_or_else(
        || {
            if STABLE {
                format!("v{}", env!("CARGO_PKG_VERSION"))
            } else {
                "开发版".into()
            }
        },
        |u| format!("新版 {}", u.tag),
    );
    let state = if s.stopping {
        "正在停止"
    } else if s.ready {
        "代理运行中"
    } else if s.stop.is_some() {
        "正在启动"
    } else {
        "代理未启动"
    };
    let footer = row()
        .w_full()
        .h(42.)
        .px(24.)
        .gap(9.)
        .center_y()
        .child(
            el().size(7., 7.)
                .radius(3.5)
                .fill(if s.ready { accent() } else { muted() }),
        )
        .child(small(state))
        .child(el().grow(1.))
        .child(button("version", badge, false, active, |s, _| {
            s.page(Page::Setup)
        }));
    let mut scene = col().w_full().h_full().fill(bg()).child(nav);
    if !s.message.is_empty() {
        scene = scene.child(
            row().w_full().px(24.).py(7.).child(
                row()
                    .w_full()
                    .fill(pale())
                    .radius(9.)
                    .px(12.)
                    .py(9.)
                    .child(label(&s.message, 13., false, ink())),
            ),
        );
    }
    scene
        .child(
            col()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .px(24.)
                .py(14.)
                .gap(13.)
                .child(panel)
                .scroll(ScrollSpec::default()),
        )
        .child(footer)
}

fn apps(s: &State) -> El {
    let start = if s.stopping {
        "正在停止…"
    } else if s.stop.is_some() {
        if s.ready {
            "停止代理"
        } else {
            "取消启动"
        }
    } else {
        "启动代理"
    };
    let count = s.profile.apps.iter().filter(|a| a.enabled).count();
    let mode = if s.profile.local {
        "轻量模式"
    } else if count > 0 && !s.profile.requires_filter() {
        "WSL 命令代理"
    } else {
        "按应用接管"
    };
    let mut top = row()
        .w_full()
        .center_y()
        .px(21.)
        .py(21.)
        .gap(12.)
        .radius(14.)
        .fill(pale())
        .child(
            col()
                .grow(1.)
                .gap(5.)
                .child(heading(mode))
                .child(small(format!("{count} 个已启用的应用"))),
        )
        .child(button(
            "power",
            start,
            true,
            !s.busy && !s.stopping,
            State::power,
        ));
    if s.ready && s.pending {
        top = top.child(button(
            "apply",
            "应用更改",
            false,
            !s.stopping,
            |s, _| s.stop(true),
        ));
    }
    top = top.child(button(
        "sync",
        "加载 CLI 更改",
        false,
        !s.busy,
        |s, _| match s.sync_profile() {
            Ok(true) => s.note("已加载配置变更。运行中的代理可点击「应用更改」。"),
            Ok(false) => s.note("桌面已使用最新配置。"),
            Err(error) => s.note(error.to_string()),
        },
    ));
    let mut list = card().child(
        row()
            .w_full()
            .center_y()
            .child(heading("应用组"))
            .child(el().grow(1.))
            .child(button("new-app", "添加应用", true, !s.busy, |s, _| {
                s.select_app()
            })),
    );
    if s.profile.apps.is_empty() {
        list = list.child(small(if s.profile.providers.is_empty() {
            "先添加代理商，再选择要接管的应用。"
        } else {
            "选择应用后，可分别指定代理商、节点和规则集。"
        }));
    }
    for (index, app) in s.profile.apps.iter().enumerate() {
        let mode = app.rule_set.as_deref().unwrap_or("应用全局");
        let node = app
            .node
            .as_deref()
            .or_else(|| {
                s.profile
                    .providers
                    .iter()
                    .find(|p| p.name == app.provider)?
                    .default
                    .as_deref()
            })
            .unwrap_or("默认");
        let target = if app.wsl_distribution.is_some() {
            "WSL 命令代理".to_owned()
        } else {
            format!(
                "{} 个 EXE{}",
                1 + app.members.len(),
                if app.include_children {
                    " + 子进程"
                } else {
                    ""
                }
            )
        };
        let detail = format!("{} / {} / {} / {}", app.provider, node, mode, target);
        let line = row()
            .key(format!("app-{index}"))
            .center_y()
            .w_full()
            .gap(8.)
            .px(12.)
            .py(9.)
            .fill(bg())
            .radius(8.)
            .child(
                col()
                    .grow(1.)
                    .gap(4.)
                    .child(label(app.label(), 14., true, ink()))
                    .child(small(detail)),
            );
        let mut line = line.child(button(
            format!("enable-{index}"),
            if app.enabled {
                "已启用"
            } else {
                "已停用"
            },
            false,
            !s.busy,
            move |s, _| {
                let mut profile = s.profile.clone();
                profile.apps[index].enabled = !profile.apps[index].enabled;
                let result = s.persist(profile);
                s.show_result(result);
            },
        ));
        if app.enabled
            && s.ready
            && !s.pending
            && let Some(&port) = s.ports.get(&app.target())
        {
            line = line.child(button(
                format!("probe-{index}"),
                "验证连接",
                false,
                !s.busy,
                move |s, _| {
                    s.probe_connection(port);
                },
            ));
            if let Some(distro) = &app.wsl_distribution {
                let distro = distro.clone();
                line = line.child(button(
                    format!("copy-wsl-{index}"),
                    "复制 WSL 命令",
                    false,
                    !s.busy,
                    move |s, tx| {
                        let live = if STABLE { "" } else { " --dev" };
                        tx.copy(format!(
                            "slyne desktop{live} wsl-exec '{}' -- bash",
                            distro.replace('\'', "''")
                        ));
                        s.note(
                            "已复制命令。在 PowerShell 运行后，代理仅传给该 Bash 会话及其子进程。",
                        );
                    },
                ));
            } else if s.profile.local && !windows::admin() && Path::new(&app.path).is_file() {
                let path = app.path.clone();
                line = line.child(button(
                    format!("launch-{index}"),
                    "启动应用",
                    false,
                    !s.busy,
                    move |s, _| {
                        let result = engine::launch(&path, port, &s.root);
                        s.show_result(result);
                    },
                ));
            }
        }
        list = list.child(line.child(button(
            format!("edit-{index}"),
            "编辑",
            false,
            !s.busy,
            move |s, _| s.edit_app(index),
        )));
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            "应用代理",
            "选择要接管的应用，其他应用沿用原有网络路径。",
            None,
        ))
        .child(top)
        .child(list)
}

fn app_picker(s: &State) -> El {
    let mut list = card().child(field(
        "search",
        "搜索运行中的应用",
        &s.search,
        false,
        |s| &mut s.search,
    ));
    let term = s.search.text.to_ascii_lowercase();
    for (i, path) in s
        .inventory
        .iter()
        .enumerate()
        .filter(|(_, p)| p.to_ascii_lowercase().contains(&term))
    {
        let selected = path.clone();
        let name = Path::new(path)
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or(path);
        list = list.child(
            row()
                .w_full()
                .key(format!("process-{i}"))
                .center_y()
                .gap(13.)
                .child(
                    col()
                        .grow(1.)
                        .gap(3.)
                        .child(label(name, 14., true, ink()))
                        .child(small(path)),
                )
                .child(button(
                    format!("choose-{i}"),
                    "选择",
                    false,
                    !s.busy,
                    move |s, _| {
                        let result = s.accept_file(PathBuf::from(&selected), FileFor::App);
                        s.show_result(result);
                    },
                )),
        );
    }
    let mut page = col()
        .w_full()
        .gap(13.)
        .child(header(
            "添加应用",
            "选择正在运行的程序、多个 EXE，或一个 WSL 发行版。",
            Some(button(
                "browse-app",
                "选择一个或多个 EXE",
                true,
                !s.busy,
                |s, tx| s.choose_members(tx, false),
            )),
        ))
        .child(cancel(s));
    if !s.distros.is_empty() {
        let mut distros = card()
            .child(heading("WSL 发行版"))
            .child(small("通过 Windows 的回环代理为 Linux 命令联网。"));
        for (i, distro) in s.distros.iter().enumerate() {
            let name = distro.clone();
            distros = distros.child(button(
                format!("distro-{i}"),
                distro,
                false,
                !s.busy,
                move |s, _| {
                    let result = s.choose_distro(&name);
                    s.show_result(result);
                },
            ));
        }
        page = page.child(distros);
    }
    page.child(list)
}

fn cancel(s: &State) -> El {
    button("cancel", "返回", false, !s.busy, |s, _| s.page(s.page))
}

fn app_editor(s: &State) -> El {
    let mut providers = col().gap(6.).w_full().child(small("代理商"));
    for (i, p) in s.profile.providers.iter().enumerate() {
        let name = p.name.clone();
        let node = p.default.clone();
        providers = providers.child(button(
            format!("provider-{i}"),
            &p.name,
            s.draft_app.provider == p.name,
            !s.busy,
            move |s, _| {
                s.draft_app.provider = name.clone();
                s.draft_app.node = node.clone();
            },
        ));
    }
    let mut nodes = col().gap(6.).w_full().child(small("节点"));
    if let Some(p) = s
        .profile
        .providers
        .iter()
        .find(|p| p.name == s.draft_app.provider)
    {
        nodes = nodes.child(button(
            "node-default",
            "使用代理商默认节点",
            s.draft_app.node.is_none(),
            !s.busy,
            |s, _| s.draft_app.node = None,
        ));
        if let Some(choices) = s.profile.providers.iter().find(|a| a.name == p.name) {
            for (i, n) in choices.labels.iter().enumerate() {
                let selection = n.clone();
                nodes = nodes.child(button(
                    format!("node-{i}"),
                    n,
                    s.draft_app.node.as_ref() == Some(n),
                    !s.busy,
                    move |s, _| s.draft_app.node = Some(selection.clone()),
                ));
            }
        }
    }
    let mut rules = col().gap(6.).w_full().child(small("策略")).child(button(
        "global",
        "应用全局",
        s.draft_app.rule_set.is_none(),
        !s.busy,
        |s, _| s.draft_app.rule_set = None,
    ));
    for (i, r) in s.profile.sets.iter().enumerate() {
        let name = r.name.clone();
        rules = rules.child(button(
            format!("policy-{i}"),
            &r.name,
            s.draft_app.rule_set.as_ref() == Some(&r.name),
            !s.busy,
            move |s, _| s.draft_app.rule_set = Some(name.clone()),
        ));
    }
    let sections = row()
        .w_full()
        .gap(12.)
        .child(card().w(230.).child(providers))
        .child(card().w(230.).child(rules))
        .child(
            card()
                .grow(1.)
                .max_h(320.)
                .child(nodes.scroll(ScrollSpec::default())),
        );
    let save = button("save-app", "保存应用组", true, !s.busy, |s, _| {
        s.save_app()
    });
    let mut actions = row().gap(9.).center_y().child(cancel(s)).child(save);
    if let Some(index) = s.original {
        actions = actions.child(button(
            "remove-app",
            "移除应用",
            false,
            !s.busy,
            move |s, _| {
                let mut profile = s.profile.clone();
                profile.apps.remove(index);
                let result = s.persist(profile);
                if result.is_ok() {
                    s.editing = Editing::None;
                }
                s.show_result(result);
            },
        ));
    }
    let mut targets = card().child(heading("接管目标")).child(field(
        "app-name",
        "应用组名称",
        &s.label,
        false,
        |s| &mut s.label,
    ));
    if let Some(distro) = &s.draft_app.wsl_distribution {
        targets = targets
            .child(small(format!("WSL · {distro}")))
            .child(small("代理仅传给通过 Slyne 启动的命令及其子进程。"));
        if s.original
            .is_some_and(|i| s.profile.apps[i].wsl_distribution.is_none())
        {
            targets = targets.child(small("保存后，这个发行版入口会替换旧的 wsl.exe 规则。"));
        }
    } else {
        targets = targets.child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(heading("可执行文件"))
                .child(el().grow(1.))
                .child(button(
                    "more-apps",
                    "添加其他 EXE",
                    false,
                    !s.busy,
                    |s, tx| s.choose_members(tx, true),
                )),
        );
        targets = targets.child(small(&s.draft_app.path));
        for (i, file) in s.draft_app.members.iter().enumerate() {
            targets = targets.child(
                row()
                    .w_full()
                    .gap(9.)
                    .center_y()
                    .child(small(file).grow(1.))
                    .child(button(
                        format!("remove-member-{i}"),
                        "移除",
                        false,
                        !s.busy,
                        move |s, _| {
                            s.draft_app.members.remove(i);
                        },
                    )),
            );
        }
        targets = targets.child(button(
            "children",
            if s.draft_app.include_children {
                "已包含子进程和工具"
            } else {
                "仅接管所选 EXE"
            },
            s.draft_app.include_children,
            !s.busy,
            |s, _| s.draft_app.include_children = !s.draft_app.include_children,
        ));
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            "编辑应用组",
            "组内的目标共用代理商、节点和规则集。",
            Some(actions),
        ))
        .child(targets)
        .child(sections)
}

fn library(s: &State, providers: bool) -> El {
    let mut list = col().w_full().gap(9.);
    let rows: Vec<_> = if providers {
        s.profile
            .providers
            .iter()
            .map(|p| {
                let detail = if p.source == "socks" {
                    format!("SOCKS5 / {}:{}", p.host, p.upstream)
                } else {
                    format!(
                        "{} 个节点 / 默认 {}",
                        p.labels.len(),
                        p.default.as_deref().unwrap_or("未选择")
                    )
                };
                (p.name.clone(), detail)
            })
            .collect()
    } else {
        s.profile
            .sets
            .iter()
            .map(|r| {
                (
                    r.name.clone(),
                    format!(
                        "{} 个代理域名 / {} 个直连域名",
                        r.proxy.len(),
                        r.direct.len()
                    ),
                )
            })
            .collect()
    };
    if rows.is_empty() {
        list = list.child(
            card()
                .child(heading(if providers {
                    "添加一个代理商"
                } else {
                    "新建一套规则集"
                }))
                .child(small(if providers {
                    "粘贴 HTTPS 订阅或选用 SOCKS5。"
                } else {
                    "规则集可分配给多个应用。"
                })),
        );
    }
    for (i, (name, detail)) in rows.into_iter().enumerate() {
        list = list.child(
            card().child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        col()
                            .grow(1.)
                            .gap(5.)
                            .child(heading(name))
                            .child(small(detail)),
                    )
                    .child(button(
                        format!("library-edit-{i}"),
                        "编辑",
                        false,
                        !s.busy,
                        move |s, _| {
                            if providers {
                                s.edit_source(Some(i));
                            } else {
                                s.edit_rule(Some(i));
                            }
                        },
                    )),
            ),
        );
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            if providers { "代理商" } else { "规则集" },
            if providers {
                "为不同应用独立选择代理商和节点。"
            } else {
                "设置域名的代理或直连方式。"
            },
            Some(button(
                "new-library",
                if providers {
                    "添加代理商"
                } else {
                    "新建规则集"
                },
                true,
                !s.busy,
                move |s, _| {
                    if providers {
                        s.edit_source(None)
                    } else {
                        s.edit_rule(None)
                    }
                },
            )),
        ))
        .child(list)
}

fn remove_from_library(s: &mut State, provider: bool, index: usize) -> Result<()> {
    let mut profile = s.profile.clone();
    if provider {
        let id = &s.profile.providers[index].name;
        ensure!(
            !s.profile.apps.iter().any(|a| &a.provider == id),
            "仍有应用在使用此代理商。"
        );
        profile.providers.remove(index);
    } else {
        let id = &s.profile.sets[index].name;
        ensure!(
            !s.profile
                .apps
                .iter()
                .any(|a| a.rule_set.as_ref() == Some(id)),
            "仍有应用在使用此规则集。"
        );
        profile.sets.remove(index);
    }
    s.persist(profile)?;
    s.editing = Editing::None;
    Ok(())
}

fn rule_editor(s: &State) -> El {
    let mut actions = row().gap(8.).child(button(
        "save-rule",
        "保存规则集",
        true,
        !s.busy,
        |s, _| {
            let result = s.save_rule();
            s.show_result(result);
        },
    ));
    if let Some(i) = s.original {
        actions = actions.child(button(
            "delete-rule",
            "删除规则集",
            false,
            !s.busy,
            move |s, _| {
                let result = remove_from_library(s, false, i);
                s.show_result(result);
            },
        ));
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            "规则集",
            "域名按后缀匹配，包含子域。",
            Some(cancel(s)),
        ))
        .child(
            card()
                .child(field("rule-name", "名称", &s.label, false, |s| {
                    &mut s.label
                }))
                .child(field(
                    "proxy-domains",
                    "走代理的域名（每行一个）",
                    &s.proxy_domains,
                    true,
                    |s| &mut s.proxy_domains,
                ))
                .child(field(
                    "direct-domains",
                    "直连域名（每行一个）",
                    &s.direct_domains,
                    true,
                    |s| &mut s.direct_domains,
                ))
                .child(button(
                    "fallback",
                    if s.fallback_direct {
                        "其余连接直连"
                    } else {
                        "其余连接走代理"
                    },
                    false,
                    !s.busy,
                    |s, _| s.fallback_direct = !s.fallback_direct,
                ))
                .child(actions),
        )
}

fn source_editor(s: &State) -> El {
    let form = card()
        .child(field(
            "source-name",
            "代理商名称",
            &s.label,
            false,
            |s| &mut s.label,
        ))
        .child(
            row()
                .gap(8.)
                .child(button(
                    "url-choice",
                    "HTTPS 订阅",
                    s.draft_source.source == "url",
                    !s.busy,
                    |s, _| s.draft_source.source = "url".into(),
                ))
                .child(button(
                    "file-choice",
                    "本地文件",
                    s.draft_source.source == "file",
                    !s.busy,
                    |s, tx| s.choose_file(tx, FileFor::Source),
                ))
                .child(button(
                    "socks-choice",
                    "SOCKS5",
                    s.draft_source.source == "socks",
                    !s.busy,
                    |s, _| s.draft_source.source = "socks".into(),
                )),
        );
    let mut form = match s.draft_source.source.as_str() {
        "file" => form.child(small(&s.draft_source.file_name)),
        "socks" => form
            .child(field("host", "主机地址", &s.host, false, |s| {
                &mut s.host
            }))
            .child(field("port", "端口", &s.upstream, false, |s| {
                &mut s.upstream
            })),
        _ => form.child(
            secret_input(&s.url, font(BODY, 400.))
                .key("url")
                .label("HTTPS 订阅链接")
                .color(ink())
                .placeholder("粘贴订阅链接", muted())
                .fill(bg())
                .border(1., edge())
                .radius(8.)
                .w_full()
                .h(39.)
                .px(10.)
                .on_secret_edit(|s: &mut State| &mut s.url),
        ),
    };
    form = form.child(button(
        "submit-source",
        if s.draft_source.source == "socks" {
            "保存代理商"
        } else {
            "读取并保存订阅"
        },
        true,
        !s.busy,
        |s, _| {
            if let Err(error) = s.save_source() {
                s.note(error.to_string());
            }
        },
    ));
    if let Some(index) = s.original {
        if !s.draft_source.labels.is_empty() {
            let mut choices = col().gap(6.).child(small("默认节点"));
            for (i, node) in s.draft_source.labels.iter().enumerate() {
                let node = node.clone();
                choices = choices.child(button(
                    format!("default-node-{i}"),
                    node.clone(),
                    s.draft_source.default.as_ref() == Some(&node),
                    !s.busy,
                    move |s, _| {
                        let mut next = s.profile.clone();
                        next.providers[index].default = Some(node.clone());
                        let result = s.persist(next);
                        if result.is_ok() {
                            s.draft_source.default = Some(node.clone());
                        }
                        s.show_result(result);
                    },
                ));
            }
            form = form.child(choices.max_h(220.).scroll(ScrollSpec::default()));
        }
        form = form.child(button(
            "delete-source",
            "删除代理商",
            false,
            !s.busy,
            move |s, _| {
                let result = remove_from_library(s, true, index);
                s.show_result(result);
            },
        ));
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            "代理商",
            "支持常见 Clash 和小火箭订阅。",
            Some(cancel(s)),
        ))
        .child(form)
}

fn setup(s: &State) -> El {
    let mut update = card().child(heading("软件更新")).child(small(if STABLE {
        format!("正式版 v{}", env!("CARGO_PKG_VERSION"))
    } else {
        "开发版使用独立配置".into()
    }));
    if STABLE {
        let auto = !s.root.join("manual-updates").exists();
        let mut actions = row()
            .gap(8.)
            .child(button(
                "check-update",
                "检查更新",
                false,
                !s.checking_update && !s.busy && s.install_after_stop.is_none(),
                |s, _| s.check_update(),
            ))
            .child(button(
                "auto-check",
                if auto {
                    "自动检查已开启"
                } else {
                    "自动检查已关闭"
                },
                false,
                true,
                move |s, _| {
                    let file = s.root.join("manual-updates");
                    let result = if auto {
                        std::fs::write(file, b"")
                    } else {
                        std::fs::remove_file(file)
                    };
                    s.show_result(result.map_err(Into::into));
                },
            ));
        if s.update.is_some() && s.downloaded.is_none() {
            actions = actions.child(button(
                "download-update",
                "下载新版",
                true,
                !s.busy,
                |s, _| s.download_update(),
            ));
        }
        if s.downloaded.is_some() {
            actions = actions.child(button(
                "install-update",
                if s.install_after_stop.is_some() {
                    "正在停止代理…"
                } else if s.stop.is_some() || s.stopping {
                    "停止代理并安装"
                } else {
                    "退出并安装"
                },
                true,
                !s.busy && s.install_after_stop.is_none(),
                |s, _| s.install_update(),
            ));
        }
        update = update.child(small(&s.update_text)).child(actions);
        if s.downloaded.is_some() {
            update = update.child(small(
                "安装会退出 Slyne。若代理仍在运行，会先停止当前会话。",
            ));
        }
    }

    let mut engines = card()
        .child(heading("运行组件"))
        .child(small(if s.missing.is_empty() {
            if s.driver_restart {
                "请重启 Windows 以完成驱动安装。".into()
            } else {
                "当前模式所需组件已就绪。".into()
            }
        } else {
            format!("待准备 {}", s.missing.join("、"))
        }));
    let mut actions = row().gap(8.);
    if s.missing.contains(&"Mihomo") || s.missing.contains(&"ProxiFyre") {
        actions = actions.child(button(
            "prepare",
            "下载并配置内核",
            true,
            !s.busy,
            |s, _| s.prepare_cores(),
        ));
    }
    if s.missing.contains(&"Windows Packet Filter") && !s.driver_restart {
        actions = actions.child(button(
            "driver",
            "下载并安装过滤驱动",
            false,
            !s.busy,
            |s, _| s.install_driver(),
        ));
    }
    if s.missing.contains(&"Visual C++ x64") {
        actions = actions.child(button(
            "vc",
            "下载 Visual C++ x64",
            false,
            !s.busy,
            |s, _| {
                let result =
                    windows::shell("https://aka.ms/vc14/vc_redist.x64.exe", "", false, false)
                        .map(|_| ());
                s.show_result(result);
            },
        ));
    }
    let choose = |caption: &'static str, value: &Path, key: &'static str, kind: FileFor| -> El {
        row()
            .w_full()
            .center_y()
            .gap(9.)
            .child(
                col()
                    .grow(1.)
                    .gap(4.)
                    .child(label(caption, 14., true, ink()))
                    .child(small(value.to_string_lossy())),
            )
            .child(button(key, "选择文件", false, !s.busy, move |s, tx| {
                s.choose_file(tx, kind)
            }))
    };
    engines = engines
        .child(
            actions.child(button("recheck", "重新检查", false, !s.busy, |s, _| {
                s.missing = download::missing(&s.profile)
            })),
        )
        .child(choose(
            "Mihomo",
            &s.profile.core,
            "core-path",
            FileFor::Core,
        ));
    if !s.profile.local {
        engines = engines.child(choose(
            "ProxiFyre",
            &s.profile.filter,
            "filter-path",
            FileFor::Filter,
        ));
    }
    let mut modes = row().gap(8.);
    for (local, name) in [(false, "按应用接管"), (true, "轻量模式")] {
        modes = modes.child(button(
            if local { "light" } else { "auto" },
            name,
            s.profile.local == local,
            !s.busy,
            move |s, _| {
                let mut profile = s.profile.clone();
                profile.local = local;
                let result = s.persist(profile);
                s.show_result(result);
                s.missing = download::missing(&s.profile);
            },
        ));
    }
    let access = card()
        .child(heading("接入方式"))
        .child(modes)
        .child(small(if s.profile.local {
            "应用通过分配的本地端口主动连接，不需要驱动。"
        } else {
            "接管 Windows 应用时会请求管理员授权。"
        }))
        .child(
            row()
                .gap(8.)
                .center_y()
                .child(col().w(180.).child(field(
                    "base-port",
                    "本地起始端口",
                    &s.base_port,
                    false,
                    |s| &mut s.base_port,
                )))
                .child(button(
                    "save-port",
                    "保存端口",
                    false,
                    !s.busy,
                    |s, _| {
                        let result = s
                            .base_port
                            .text
                            .trim()
                            .parse::<u16>()
                            .context("请输入有效的端口号")
                            .and_then(|port| {
                                ensure!(port >= 1024, "端口须在 1024 至 65535 之间。");
                                let mut profile = s.profile.clone();
                                profile.port = port;
                                s.persist(profile)
                            });
                        s.show_result(result);
                    },
                )),
        );
    col()
        .w_full()
        .gap(13.)
        .child(header(
            "运行设置",
            "管理运行组件、接入方式与软件更新。",
            None,
        ))
        .child(engines)
        .child(access)
        .child(update)
}
