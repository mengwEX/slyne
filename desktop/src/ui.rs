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
// Give the text column the remaining width. Long paths and node names
// must never change the width of the controls to their right.
fn fluid() -> El {
    col().w(0.).min_w(0.).grow(1.)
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
    let solid = enabled && primary;
    let btn = row()
        .key(key.into())
        .h(34.)
        .px(12.)
        .gap(6.)
        .center()
        .radius(8.)
        .border(1., if solid { accent() } else { edge() })
        .fill(if solid {
            accent()
        } else if enabled {
            white()
        } else {
            bg()
        })
        .hover(if !enabled {
            bg()
        } else if primary {
            Color::srgba(0x493bc8ff)
        } else {
            pale()
        })
        .label(value.clone())
        .role("button")
        .focusable(enabled)
        .focus_ring(2., 1., accent())
        .disabled(!enabled)
        .child(
            label(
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
            )
            .truncate(),
        );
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
        fluid()
            .gap(4.)
            .child(label(title, 24., true, ink()))
            .child(small(subtitle).wrap_anywhere()),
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
    } else if s.ready && s.pending {
        "有更改待应用 · 当前仍使用旧配置"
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
                    .gap(10.)
                    .center_y()
                    .child(
                        label(&s.message, 13., false, ink())
                            .w(0.)
                            .grow(1.)
                            .wrap_anywhere()
                            .max_lines(4),
                    )
                    .child(if s.busy {
                        el()
                    } else {
                        button("dismiss", "关闭", false, true, |s, _| s.message.clear())
                    }),
            ),
        );
    }
    scene
        .child(
            col()
                .key(format!("body-{:?}-{:?}", s.page, s.editing))
                .w_full()
                .grow(1.)
                .shrink()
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
        "应用代理"
    } else {
        "按应用接管"
    };
    let mut top =
        row()
            .w_full()
            .center_y()
            .px(21.)
            .py(21.)
            .gap(12.)
            .radius(14.)
            .fill(pale())
            .child(col().grow(1.).gap(5.).child(heading(mode)).child(small(
                if s.ready && s.pending {
                    "保存的更改尚未生效".to_string()
                } else if s.ready {
                    format!("{count} 个应用已启用")
                } else {
                    format!("{count} 个应用已启用，等待启动")
                },
            )))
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
            !s.stopping && !s.busy,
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
            .child(heading("我的应用"))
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
        let port = s
            .ports
            .get(&app.target())
            .filter(|_| app.enabled && s.ready && !s.pending && !s.stopping)
            .copied();
        let scope = if let Some(distro) = &app.wsl_distribution {
            s.shell_info
                .get(distro)
                .map(|state| state.as_deref().unwrap_or("未启用自动接入"))
                .unwrap_or("发行版默认 · 首次使用需接入")
        } else if !app.wsl_children.is_empty() {
            "含子进程和 WSL 工具"
        } else if app.include_children {
            "含子进程"
        } else {
            "仅应用本身"
        };
        let status = if s.pending {
            "待应用".into()
        } else if !app.enabled {
            "已停用".into()
        } else if let Some(port) = port {
            format!("127.0.0.1:{port}")
        } else {
            "未启动".into()
        };
        let mut title = row()
            .w_full()
            .center_y()
            .gap(10.)
            .child(label(app.label(), 15., true, ink()).truncate())
            .child(small(scope).truncate());
        if !app.members.is_empty() {
            title = title.child(small(format!("{} 个入口", 1 + app.members.len())));
        }
        let line =
            row()
                .key(format!("app-{index}"))
                .center_y()
                .w_full()
                .gap(10.)
                .px(14.)
                .py(12.)
                .fill(bg())
                .radius(10.)
                .child(el().w(3.).h(32.).radius(1.5).fill(if port.is_some() {
                    accent()
                } else {
                    edge()
                }))
                .child(fluid().gap(5.).child(title).child(
                    small(format!("{}   /   {}   /   {}", app.provider, node, mode)).truncate(),
                ))
                .child(small(status));
        let mut line = line.child(button(
            format!("enable-{index}"),
            if app.enabled { "停用" } else { "启用" },
            false,
            !s.busy,
            move |s, _| {
                let mut profile = s.profile.clone();
                profile.apps[index].enabled = !profile.apps[index].enabled;
                let result = s.persist(profile);
                s.show_result(result);
            },
        ));
        if let Some(port) = port {
            line = line.child(button(
                format!("probe-{index}"),
                "验证节点",
                false,
                !s.busy,
                move |s, _| s.probe_connection(port),
            ));
            if s.profile.local
                && !windows::admin()
                && app.wsl_distribution.is_none()
                && let Ok(paths) = targets::resolve(&app.path)
                && let Some(path) = paths.into_iter().find(|p| Path::new(p).is_file())
            {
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
        let needs_setup = app
            .wsl_distribution
            .iter()
            .chain(&app.wsl_children)
            .any(|d| !s.shell_info.get(d).is_some_and(Option::is_some));
        list = list.child(line.child(button(
            format!("edit-{index}"),
            if needs_setup {
                "编辑与接入"
            } else {
                "编辑"
            },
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
        "搜索应用、子进程或发行版",
        &s.search,
        false,
        |s| &mut s.search,
    ));
    let term = s.search.text.trim().to_lowercase();
    let mut count = 0;
    for (i, item) in s.inventory.iter().enumerate() {
        if !term.is_empty()
            && !item.name.to_lowercase().contains(&term)
            && !item.path.to_lowercase().contains(&term)
            && !item
                .children
                .iter()
                .any(|p| p.to_lowercase().contains(&term))
        {
            continue;
        }
        count += 1;
        let existing = s.profile.apps.iter().position(|app| match &item.distro {
            Some(name) => app
                .wsl_distribution
                .as_ref()
                .is_some_and(|d| d.eq_ignore_ascii_case(name)),
            None => app.contains(&item.path),
        });
        let detail = if item.distro.is_some() {
            "为此发行版的新终端设置默认代理".to_owned()
        } else {
            let tools = item
                .children
                .iter()
                .filter_map(|p| Path::new(p).file_stem()?.to_str())
                .take(3)
                .collect::<Vec<_>>();
            if tools.is_empty() {
                item.path.clone()
            } else {
                format!("包含 {}   ·   {}", tools.join("、"), item.path)
            }
        };
        let path = item.path.clone();
        let distro = item.distro.clone();
        let name = if item.processes > 1 {
            format!("{}    ·    {} 个进程", item.name, item.processes)
        } else {
            item.name.clone()
        };
        list = list.child(
            row()
                .w_full()
                .key(format!("process-{i}"))
                .center_y()
                .gap(12.)
                .py(6.)
                .child(
                    fluid()
                        .gap(4.)
                        .child(label(name, 14., true, ink()).truncate())
                        .child(small(detail).truncate_middle()),
                )
                .child(button(
                    format!("choose-{i}"),
                    if existing.is_some() {
                        "编辑已有应用"
                    } else {
                        "选择"
                    },
                    false,
                    !s.busy,
                    move |s, _| {
                        if let Some(index) = existing {
                            s.edit_app(index);
                            return;
                        }
                        let result = match &distro {
                            Some(name) => s.choose_distro(name),
                            None => s.accept_file(PathBuf::from(&path), FileFor::App),
                        };
                        s.show_result(result);
                    },
                )),
        );
    }
    if !s.busy && count == 0 {
        list = list.child(small("没有匹配的应用。可以选择本机程序文件，或刷新列表。"));
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            "添加应用",
            "同一应用的进程合并显示。搜索工具名可以找到调用它的应用。",
            Some(
                row()
                    .gap(8.)
                    .child(cancel(s))
                    .child(button("refresh", "刷新", false, !s.busy, |s, _| {
                        s.select_app()
                    }))
                    .child(button(
                        "browse-app",
                        "选择程序文件",
                        true,
                        !s.busy,
                        |s, tx| s.choose_members(tx, false),
                    )),
            ),
        ))
        .child(list)
}

fn cancel(s: &State) -> El {
    button("cancel", "返回", false, !s.busy, |s, _| s.page(s.page))
}

fn node_choices(s: &State, labels: &[String], default_for: Option<usize>) -> El {
    let term = s.nodes_search.text.trim().to_lowercase();
    let mut list = col().gap(5.).w_full().key(format!(
        "choices-{:?}-{}-{}",
        default_for, s.draft_app.provider, term
    ));
    let mut count = 0;
    for (i, n) in labels
        .iter()
        .enumerate()
        .filter(|(_, n)| n.to_lowercase().contains(&term))
    {
        count += 1;
        let selected = match default_for {
            Some(_) => s.draft_source.default.as_ref() == Some(n),
            None => s.draft_app.node.as_ref() == Some(n),
        };
        let name = n.clone();
        list = list.child(
            button(format!("node-{i}"), n, selected, !s.busy, move |s, _| {
                if let Some(index) = default_for {
                    let mut next = s.profile.clone();
                    next.providers[index].default = Some(name.clone());
                    let result = s.persist(next);
                    if result.is_ok() {
                        s.draft_source.default = Some(name.clone());
                    }
                    s.show_result(result);
                } else {
                    s.draft_app.node = Some(name.clone());
                }
            })
            .w_full(),
        );
    }
    if count == 0 {
        list = list.child(small("没有匹配的节点"));
    }
    col()
        .w_full()
        .gap(9.)
        .child(field(
            "find-node",
            &format!("搜索节点   ·   {count} / {}", labels.len()),
            &s.nodes_search,
            false,
            |s| &mut s.nodes_search,
        ))
        .child(
            list.h((count as f32 * 39.).clamp(36., 195.))
                .min_h(0.)
                .scroll(ScrollSpec::default()),
        )
}

fn shell_controls(s: &State, distro: &str, i: usize) -> El {
    let mut line = row().w_full().center_y().gap(8.).child(
        fluid()
            .gap(4.)
            .child(label(distro, 14., true, ink()).truncate())
            .child(
                small(
                    s.shell_info
                        .get(distro)
                        .map(|state| state.as_deref().unwrap_or("未启用自动接入"))
                        .unwrap_or("首次使用需开启自动接入"),
                )
                .truncate(),
            ),
    );
    for (action, caption) in [
        ("status", "查看状态"),
        ("on", "开启自动接入"),
        ("off", "移除接入"),
    ] {
        let name = distro.to_owned();
        line = line.child(button(
            format!("wsl-{action}-{i}"),
            caption,
            false,
            !s.busy,
            move |s, _| s.manage_shell(name.clone(), action),
        ));
    }
    line
}

fn app_editor(s: &State) -> El {
    let app = &s.draft_app;
    let mut providers = col().gap(6.).w_full();
    for (i, p) in s.profile.providers.iter().enumerate() {
        let name = p.name.clone();
        providers = providers.child(
            button(
                format!("provider-{i}"),
                &p.name,
                app.provider == p.name,
                !s.busy,
                move |s, _| {
                    if s.draft_app.provider != name {
                        s.draft_app.provider = name.clone();
                        s.draft_app.node = None;
                        s.nodes_search = TextEdit::new("");
                    }
                },
            )
            .w_full(),
        );
    }
    let mut nodes = card().w(0.).grow(1.).min_w(0.).child(heading("节点"));
    if let Some(p) = s.profile.providers.iter().find(|p| p.name == app.provider) {
        if p.labels.is_empty() {
            nodes =
                nodes.child(small(format!("SOCKS5 · {}:{}", p.host, p.upstream)).truncate_middle());
        } else {
            let current = app
                .node
                .as_ref()
                .or(p.default.as_ref())
                .map(String::as_str)
                .unwrap_or("未选择");
            nodes = nodes
                .child(small(format!("当前 · {current}")).truncate())
                .child(
                    button(
                        "node-default",
                        "跟随代理商默认节点",
                        app.node.is_none(),
                        !s.busy,
                        |s, _| s.draft_app.node = None,
                    )
                    .w_full(),
                )
                .child(node_choices(s, &p.labels, None));
        }
    }
    let mut rules = col().w_full().gap(6.).child(
        button(
            "global",
            "应用全局",
            app.rule_set.is_none(),
            !s.busy,
            |s, _| s.draft_app.rule_set = None,
        )
        .w_full(),
    );
    for (i, rule) in s.profile.sets.iter().enumerate() {
        let name = rule.name.clone();
        rules = rules.child(
            button(
                format!("policy-{i}"),
                &rule.name,
                app.rule_set.as_ref() == Some(&rule.name),
                !s.busy,
                move |s, _| s.draft_app.rule_set = Some(name.clone()),
            )
            .w_full(),
        );
    }
    let sections = row()
        .w_full()
        .gap(13.)
        .child(
            fluid()
                .gap(13.)
                .child(
                    card().child(heading("代理商")).child(
                        providers
                            .max_h(160.)
                            .key("providers")
                            .scroll(ScrollSpec::default()),
                    ),
                )
                .child(
                    card().child(heading("策略")).child(
                        rules
                            .max_h(160.)
                            .key("policies")
                            .scroll(ScrollSpec::default()),
                    ),
                ),
        )
        .child(nodes);
    let mut actions = row().gap(8.).child(cancel(s));
    if let Some(index) = s.original {
        actions = actions.child(button(
            "remove-app",
            if s.confirm_delete {
                "确认移除"
            } else {
                "移除应用"
            },
            false,
            !s.busy,
            move |s, _| {
                if !s.confirm_delete {
                    s.confirm_delete = true;
                    return;
                }
                let mut next = s.profile.clone();
                next.apps.remove(index);
                let result = s.persist(next);
                if result.is_ok() {
                    s.editing = Editing::None;
                }
                s.show_result(result);
            },
        ));
    }
    actions = actions.child(button("save-app", "保存", true, !s.busy, |s, _| {
        s.save_app()
    }));
    let mut targets = card().child(field("app-name", "应用名称", &s.label, false, |s| {
        &mut s.label
    }));
    if let Some(distro) = &app.wsl_distribution {
        targets = targets
            .child(heading("发行版默认代理"))
            .child(
                small(
                    "独立打开的终端使用这里的设置。启用了 WSL 继承的应用优先使用自己的节点和规则。",
                )
                .wrap_anywhere(),
            )
            .child(shell_controls(s, distro, 0));
    } else {
        targets = targets.child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(heading("接管范围"))
                .child(el().grow(1.))
                .child(button(
                    "children",
                    if app.include_children {
                        "已包含子进程和工具"
                    } else {
                        "仅应用本身"
                    },
                    app.include_children,
                    !s.busy,
                    |s, _| {
                        s.draft_app.include_children = !s.draft_app.include_children;
                        if !s.draft_app.include_children {
                            s.draft_app.wsl_children.clear();
                        }
                    },
                ))
                .child(button(
                    "targets",
                    if s.expanded {
                        "收起程序文件".to_string()
                    } else {
                        format!("程序文件 · {}", 1 + app.members.len())
                    },
                    false,
                    !s.busy,
                    |s, _| s.expanded = !s.expanded,
                ))
                .child(button(
                    "more-apps",
                    "添加程序文件",
                    false,
                    !s.busy,
                    |s, tx| {
                        s.expanded = true;
                        s.choose_members(tx, true)
                    },
                )),
        );
        if s.expanded {
            for (i, file) in app.paths().enumerate() {
                let mut line = row()
                    .w_full()
                    .gap(8.)
                    .center_y()
                    .child(small(file).w(0.).grow(1.).wrap_anywhere());
                if !app.members.is_empty() {
                    line = line.child(button(
                        format!("remove-member-{i}"),
                        "移除",
                        false,
                        !s.busy,
                        move |s, _| {
                            if i == 0 {
                                s.draft_app.path = s.draft_app.members.remove(0);
                            } else {
                                s.draft_app.members.remove(i - 1);
                            }
                        },
                    ));
                }
                targets = targets.child(line);
            }
        }
        if app.include_children && (!s.distros.is_empty() || !app.wsl_children.is_empty()) {
            targets = targets.child(
                small("让此应用调用的 WSL 工具继承当前代理。独立终端仍使用发行版自己的设置。")
                    .wrap_anywhere(),
            );
            let mut choices = s.distros.clone();
            for d in &app.wsl_children {
                if !choices.iter().any(|name| name.eq_ignore_ascii_case(d)) {
                    choices.push(d.clone());
                }
            }
            for (i, d) in choices.into_iter().enumerate() {
                let on = app
                    .wsl_children
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&d));
                let name = d.clone();
                targets = targets.child(
                    button(
                        format!("inherit-{i}"),
                        format!("{}   ·   {d}", if on { "已继承" } else { "开启 WSL 继承" }),
                        on,
                        !s.busy,
                        move |s, _| {
                            if on {
                                s.draft_app
                                    .wsl_children
                                    .retain(|v| !v.eq_ignore_ascii_case(&name));
                            } else {
                                s.draft_app.wsl_children.push(name.clone());
                            }
                        },
                    )
                    .w_full(),
                );
                if on {
                    targets = targets.child(shell_controls(s, &d, i));
                }
            }
        }
    }
    if app.wsl_distribution.is_some() || !app.wsl_children.is_empty() {
        targets=targets.child(small("自动接入由此发行版共用，点击后立即更新当前 Linux 用户已有的 Bash / Zsh 启动文件。仅对新 Shell 中读取代理变量的程序生效。移除会同时关闭该发行版的自动继承。").wrap_anywhere());
    }
    col()
        .w_full()
        .gap(13.)
        .child(header(
            if s.original.is_some() {
                "编辑应用"
            } else {
                "配置应用"
            },
            "设置此应用的接管范围、节点和策略。",
            Some(actions),
        ))
        .child(targets)
        .child(sections)
        .child(button(
            "save-bottom",
            "保存应用",
            true,
            !s.busy,
            |s, _| s.save_app(),
        ))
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
                        fluid()
                            .gap(5.)
                            .child(heading(name).truncate())
                            .child(small(detail).truncate()),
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
            if s.confirm_delete {
                "确认删除"
            } else {
                "删除规则集"
            },
            false,
            !s.busy,
            move |s, _| {
                if !s.confirm_delete {
                    s.confirm_delete = true;
                    return;
                }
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
        "file" => form.child(small(&s.draft_source.file_name).wrap_anywhere()),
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
                .placeholder(
                    if s.draft_source.secret.is_empty() {
                        "粘贴订阅链接"
                    } else {
                        "已保存订阅链接，留空可刷新"
                    },
                    muted(),
                )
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
        if !s.draft_source.labels.is_empty() && s.draft_source.source != "socks" {
            form = form
                .child(label("默认节点", 15., true, ink()))
                .child(
                    small(format!(
                        "当前 · {}   （选择后立即保存）",
                        s.draft_source.default.as_deref().unwrap_or("未选择")
                    ))
                    .truncate(),
                )
                .child(node_choices(s, &s.draft_source.labels, Some(index)));
        }
        form = form.child(button(
            "delete-source",
            if s.confirm_delete {
                "确认删除"
            } else {
                "删除代理商"
            },
            false,
            !s.busy,
            move |s, _| {
                if !s.confirm_delete {
                    s.confirm_delete = true;
                    return;
                }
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
                !s.busy && !s.checking_update,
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
                !s.busy && !s.checking_update && s.install_after_stop.is_none(),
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
                fluid()
                    .gap(4.)
                    .child(label(caption, 14., true, ink()))
                    .child(small(value.to_string_lossy()).truncate_middle()),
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
        .child(update)
        .child(engines)
        .child(access)
}
