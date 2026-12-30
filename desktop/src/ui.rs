use super::*;
#[path = "nodes_ui.rs"]
mod node_picker;
use rune::{
    Color, Cx, El, Family, Pixels, ScrollSpec, TextStyle, col, el, row, secret_input, text,
    text_input,
};
use std::sync::OnceLock;

use rune::{Cursor, Icon, icon};

macro_rules! symbol {
    ($id:ident,$path:literal) => {
        static $id:Icon=Icon {name:stringify!($id),view:24.,body:concat!(
            r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#,
            $path, r#""/>"#)};
    };
}
symbol!(
    GRID,
    "M3 3H10V10H3ZM14 3H21V10H14ZM3 14H10V21H3ZM14 14H21V21H14Z"
);
symbol!(
    ROUTES,
    "M5 3L9 7L5 11L1 7ZM19 13L23 17L19 21L15 17ZM9 7H16Q19 7 19 10V13M15 17H8Q5 17 5 14V11"
);
symbol!(
    GLOBE,
    "M22 12A10 10 0 1 1 2 12A10 10 0 1 1 22 12ZM2 12H22M12 2C6 7 6 17 12 22C18 17 18 7 12 2Z"
);
symbol!(
    SLIDERS,
    "M3 6H6M12 6H21M3 18H12M18 18H21M12 6A3 3 0 1 1 6 6A3 3 0 1 1 12 6ZM18 18A3 3 0 1 1 12 18A3 3 0 1 1 18 18Z"
);
symbol!(POWER, "M12 2V12M6.2 5.5A9 9 0 1 0 17.8 5.5");
symbol!(PLUS, "M12 5V19M5 12H19");
symbol!(EDIT, "M4 16L16 4Q18 2 20 4Q22 6 20 8L8 20L3 21ZM14 6L18 10");
symbol!(NODES, "M3 7H18M14 3L18 7L14 11M21 17H6M10 13L6 17L10 21");
symbol!(TERMINAL, "M5 7L10 12L5 17M12 17H20");

fn divider() -> El {
    el().w_full().h(1.).fill(edge())
}

fn switch(
    key: String,
    title: String,
    checked: bool,
    enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut track = row()
        .key(key)
        .label(title)
        .role("button")
        .size(39., 22.)
        .radius(11.)
        .focusable(enabled)
        .focus_ring(2., 2., accent())
        .disabled(!enabled)
        .center_y()
        .px(3.)
        .fill(if checked {
            accent()
        } else {
            Color::srgba(0xc8cdd9ff)
        });
    if checked {
        track = track.justify_end();
    }
    track = track.child(el().size(16., 16.).radius(8.).fill(white()));
    if enabled {
        track.cursor(Cursor::Pointer).on_press(press)
    } else {
        track
    }
}

fn ink() -> Color {
    Color::srgba(0x191e32ff)
}
fn muted() -> Color {
    Color::srgba(0x666f85ff)
}
fn accent() -> Color {
    Color::srgba(0x5045dcff)
}
fn pale() -> Color {
    Color::srgba(0xefedffff)
}
fn edge() -> Color {
    Color::srgba(0xe3e6eeff)
}
fn bg() -> Color {
    Color::srgba(0xf5f6faff)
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
    label(value, 16., true, ink())
}
// Give the text column the remaining width. Long paths and node names
// must never change the width of the controls to their right.
fn fluid() -> El {
    col().w(0.).min_w(0.).grow(1.)
}
fn card() -> El {
    col()
        .w_full()
        .px(20.)
        .py(19.)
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
    let adding = matches!(value.as_str(), "添加应用" | "添加代理商" | "新建规则集");
    let solid = enabled && primary;
    let mut btn = row()
        .key(key.into())
        .h(36.)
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
        .disabled(!enabled);
    if adding && solid {
        btn = btn.child(icon(&PLUS, 16.).color(white()));
    }
    let btn = btn.child(
        label(
            value,
            13.,
            primary,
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
    if enabled {
        btn.cursor(Cursor::Pointer).on_press(press)
    } else {
        btn
    }
}

symbol!(CHECK, "M4 12L9 17L20 6");
fn choice(
    key: impl Into<String>,
    title: impl Into<String>,
    selected: bool,
    enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let title = title.into();
    let mut item = row()
        .key(key.into())
        .label(title.clone())
        .role("button")
        .focusable(enabled)
        .disabled(!enabled)
        .focus_ring(2., 1., accent())
        .h(36.)
        .px(11.)
        .center_y()
        .gap(6.)
        .radius(8.)
        .fill(if selected { pale() } else { white() })
        .hover(if selected { pale() } else { bg() })
        .child(
            label(
                title,
                13.,
                selected,
                if selected { accent() } else { ink() },
            )
            .w(0.)
            .grow(1.)
            .truncate(),
        );
    if selected {
        item = item.child(icon(&CHECK, 17.).color(accent()));
    }
    if enabled {
        item.cursor(Cursor::Pointer).on_press(press)
    } else {
        item
    }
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
        .child(label("Slyne", 22., true, white()))
}

fn header(title: &str, subtitle: &str, action: Option<El>) -> El {
    let base = row().w_full().center_y().gap(12.).child(
        fluid()
            .gap(6.)
            .child(label(title, 26., true, ink()))
            .child(small(subtitle).wrap_anywhere()),
    );
    if let Some(action) = action {
        base.child(action)
    } else {
        base
    }
}

fn bytes(n: u64) -> String {
    let mut v = n as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB"] {
        if v < 1024. {
            break;
        }
        unit = next;
        v /= 1024.;
    }
    if v.fract() == 0. || v >= 100. {
        format!("{v:.0} {unit}")
    } else {
        format!("{v:.2} {unit}")
    }
}

fn traffic_panel(sample: Option<engine::Traffic>) -> El {
    let rate = |n: Option<u64>| {
        n.map(|v| format!("{}/s", bytes(v)))
            .unwrap_or_else(|| "—".into())
    };
    let line = |title: &str, value: String, color: u32| {
        row()
            .w_full()
            .center_y()
            .child(label(title, 12., false, Color::srgba(color)))
            .child(el().grow(1.))
            .child(label(value, 12., true, white()))
    };
    col()
        .w_full()
        .px(10.)
        .py(12.)
        .gap(9.)
        .radius(11.)
        .fill(Color::srgba(0x22293fff))
        .child(line("↓ 下载", rate(sample.map(|v| v.down)), 0x9dcbffff))
        .child(line("↑ 上传", rate(sample.map(|v| v.up)), 0xc4b4ffff))
        .child(el().w_full().h(1.).fill(Color::srgba(0x363f57ff)))
        .child(line(
            "本次流量",
            sample
                .map(|v| bytes(v.sent.saturating_add(v.received)))
                .unwrap_or_else(|| "—".into()),
            0xb0bad3ff,
        ))
}

fn sidebar(s: &State) -> El {
    let active = s.app.is_some() && !s.busy;
    let faint = Color::srgba(0xaab3cdff);
    let dim = Color::srgba(0x343b53ff);
    let mut nav = col()
        .w(183.)
        .h_full()
        .px(14.)
        .py(23.)
        .gap(6.)
        .fill(Color::srgba(0x171c2eff))
        .child(row().px(9.).child(brand()))
        .child(el().h(26.));
    for (page, id, caption, mark) in [
        (Page::Apps, "apps", "应用", &GRID),
        (Page::Nodes, "nodes", "节点", &NODES),
        (Page::Rules, "rules", "规则集", &ROUTES),
        (Page::Sources, "sources", "代理商", &GLOBE),
        (Page::Setup, "setup", "设置", &SLIDERS),
    ] {
        let selected = s.page == page;
        let tint = if selected {
            white()
        } else {
            Color::srgba(0xb9c1d7ff)
        };
        let mut item = row()
            .key(id)
            .label(caption)
            .role("button")
            .w_full()
            .h(42.)
            .px(13.)
            .center_y()
            .gap(12.)
            .radius(9.)
            .fill(if selected {
                Color::srgba(0x363c60ff)
            } else {
                Color::srgba(0x00000000)
            })
            .hover(dim)
            .focusable(active)
            .disabled(!active)
            .focus_ring(1., 1., faint)
            .child(icon(mark, 18.).color(if selected {
                Color::srgba(0xc3c1ffff)
            } else {
                tint
            }))
            .child(label(caption, 14., selected, tint));
        if page == Page::Setup && s.update.is_some() {
            item = item
                .child(el().grow(1.))
                .child(el().size(6., 6.).radius(3.).fill(Color::srgba(0xafa8ffff)));
        }
        if active {
            item = item
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.page(page));
        }
        nav = nav.child(item);
    }
    let (status, action) = if s.stopping {
        ("正在停止", "请稍候")
    } else if s.ready {
        ("运行中", "停止代理")
    } else if s.stop.is_some() {
        ("正在连接", "取消启动")
    } else {
        ("未连接", "启动代理")
    };
    let enabled = active && !s.stopping && s.editing == Editing::None;
    let mut power = row()
        .key("power")
        .role("button")
        .label(action)
        .disabled(!enabled)
        .focusable(enabled)
        .focus_ring(2., 1., faint)
        .center()
        .w_full()
        .h(40.)
        .gap(8.)
        .radius(9.)
        .fill(if !enabled || s.ready {
            dim
        } else {
            Color::srgba(0x6056ecff)
        })
        .child(icon(&POWER, 17.).color(if enabled { white() } else { faint }))
        .child(label(
            action,
            14.,
            true,
            if enabled { white() } else { faint },
        ));
    if enabled {
        power = power
            .cursor(Cursor::Pointer)
            .hover(if s.ready {
                Color::srgba(0x484e69ff)
            } else {
                Color::srgba(0x7168ffff)
            })
            .on_press(State::power);
    }
    let version = if STABLE {
        format!("v{}", env!("CARGO_PKG_VERSION"))
    } else {
        "开发版".into()
    };
    nav.child(el().grow(1.))
        .child(if s.ready {
            traffic_panel(s.traffic)
        } else {
            el()
        })
        .child(
            row()
                .center_y()
                .gap(7.)
                .px(5.)
                .py(6.)
                .child(el().size(7., 7.).radius(4.).fill(if s.ready {
                    Color::srgba(0x94bdffff)
                } else {
                    faint
                }))
                .child(label(status, 12., false, faint))
                .child(el().grow(1.))
                .child(label(version, 11., false, faint)),
        )
        .child(power)
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let panel = match s.editing {
        Editing::App => app_editor(s),
        Editing::Rule => rule_editor(s),
        Editing::Source => source_editor(s),
        Editing::PickApp => app_picker(s),
        Editing::None => match s.page {
            Page::Apps => apps(s),
            Page::Nodes => node_picker::view(s),
            Page::Sources => library(s, true),
            Page::Rules => library(s, false),
            Page::Setup => setup(s),
        },
    };
    let mut scene = col()
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .h_full()
        .fill(bg())
        .px(27.)
        .py(25.)
        .gap(14.);
    if s.pending && s.ready && !s.stopping {
        scene = scene.child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .fill(pale())
                .px(16.)
                .py(9.)
                .radius(10.)
                .child(fluid().child(label("设置已保存，重新连接后生效", 13., false, ink())))
                .child(button(
                    "apply",
                    "应用更改",
                    true,
                    !s.busy && s.editing == Editing::None,
                    |s, _| s.stop(true),
                )),
        );
    }
    if !s.message.is_empty() {
        scene = scene.child(
            row().w_full().child(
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
    let scene = scene.child(
        col()
            .key(format!("body-{:?}-{:?}", s.page, s.editing))
            .w_full()
            .grow(1.)
            .shrink()
            .min_h(0.)
            .child(panel)
            .scroll(ScrollSpec::default()),
    );
    row()
        .w_full()
        .h_full()
        .fill(bg())
        .child(sidebar(s))
        .child(scene)
}

fn apps(s: &State) -> El {
    let count = s.profile.apps.iter().filter(|a| a.enabled).count();
    let detail = if s.profile.local {
        format!("轻量模式  ·  {count} 个应用已启用")
    } else {
        format!("共 {} 个应用，已启用 {count} 个", s.profile.apps.len())
    };
    let panel = col().w_full().gap(22.).child(header(
        "应用",
        &detail,
        Some(button("new-app", "添加应用", true, !s.busy, |s, _| {
            s.select_app()
        })),
    ));
    if s.profile.apps.is_empty() {
        return panel.child(
            card()
                .center()
                .py(54.)
                .child(icon(&GRID, 32.).color(accent()))
                .child(heading("选择要代理的应用"))
                .child(small("只有选中的应用和指定的子进程会使用代理。")),
        );
    }
    let local = s.profile.local;
    let mut list = col()
        .w_full()
        .fill(white())
        .radius(13.)
        .border(1., edge())
        .child(
            row()
                .w_full()
                .h(44.)
                .px(19.)
                .gap(14.)
                .center_y()
                .child(fluid().grow(1.1).child(small("应用与范围")))
                .child(fluid().child(small("代理商与节点")))
                .child(col().w(90.).child(small("策略")))
                .child(row().w(if local { 164. } else { 85. }).child(small("启用"))),
        );
    for (index, app) in s.profile.apps.iter().enumerate() {
        let mode = app.rule_set.as_deref().unwrap_or("全局");
        let p = s.profile.providers.iter().find(|p| p.name == app.provider);
        let node = if let Some(key) = app.selector.as_ref() {
            format!(
                "{key}  ·  {}",
                p.and_then(|p| p.selectors.get(key))
                    .map(String::as_str)
                    .unwrap_or("未选择")
            )
        } else {
            app.node
                .as_deref()
                .or_else(|| p?.default.as_deref())
                .unwrap_or("默认节点")
                .to_owned()
        };
        let port = s
            .ports
            .get(&app.target())
            .filter(|_| app.enabled && s.ready && !s.pending && !s.stopping)
            .copied();
        let scope = if local {
            port.map(|p| format!("127.0.0.1:{p}"))
                .unwrap_or_else(|| "本地端口".into())
        } else if app.wsl_distribution.is_some() {
            "整个虚拟机".into()
        } else {
            let base = if app.include_children {
                "含子进程"
            } else {
                "仅应用本身"
            };
            if app.members.is_empty() {
                base.to_owned()
            } else {
                format!("{} 个入口 · {base}", 1 + app.members.len())
            }
        };
        let (paper, pen) = [
            (0xeae9ffff, 0x5145cbff),
            (0xe5efffff, 0x3458aeff),
            (0xffebdfff, 0xa75425ff),
            (0xeee8fbff, 0x7143b9ff),
        ][app.label().bytes().fold(0usize, |i, n| i + n as usize) % 4];
        let avatar = if app.wsl_distribution.is_some() {
            row()
                .size(35., 35.)
                .radius(9.)
                .center()
                .fill(ink())
                .child(icon(&TERMINAL, 23.).color(white()))
        } else if let Some(Some(image)) = s.icons.get(&app.path) {
            row()
                .size(35., 35.)
                .center()
                .child(el().size(32., 32.).pixels(image))
        } else {
            row()
                .size(35., 35.)
                .radius(9.)
                .center()
                .fill(Color::srgba(paper))
                .child(label(
                    app.label()
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                    16.,
                    true,
                    Color::srgba(pen),
                ))
        };
        let text_color = if app.enabled { ink() } else { muted() };
        let mut controls = row()
            .w(if local { 164. } else { 85. })
            .gap(10.)
            .center_y()
            .child(switch(
                format!("enable-{index}"),
                format!(
                    "{} {}",
                    if app.enabled { "停用" } else { "启用" },
                    app.label()
                ),
                app.enabled,
                !s.busy,
                move |s, _| {
                    let mut profile = s.profile.clone();
                    profile.apps[index].enabled = !profile.apps[index].enabled;
                    let result = s.persist(profile);
                    s.show_result(result);
                },
            ));
        if local
            && let Some(port) = port
            && !windows::admin()
            && app.wsl_distribution.is_none()
            && let Ok(paths) = targets::resolve(&app.path)
            && let Some(path) = paths.into_iter().find(|p| Path::new(p).is_file())
        {
            controls = controls.child(button(
                format!("launch-{index}"),
                "启动",
                false,
                !s.busy,
                move |s, _| {
                    let result = engine::launch(&path, port, &s.root);
                    s.show_result(result);
                },
            ));
        }
        let mut edit = row()
            .key(format!("edit-{index}"))
            .size(32., 32.)
            .center()
            .radius(8.)
            .hover(pale())
            .label(format!("编辑 {}", app.label()))
            .role("button")
            .disabled(s.busy)
            .focusable(!s.busy)
            .focus_ring(1., 1., accent())
            .child(icon(&EDIT, 17.).color(muted()));
        if !s.busy {
            edit = edit
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.edit_app(index));
        }
        controls = controls.child(el().grow(1.)).child(edit);
        list = list.child(divider()).child(
            row()
                .key(format!("app-{index}"))
                .center_y()
                .w_full()
                .gap(14.)
                .px(19.)
                .h(78.)
                .hover(Color::srgba(0xf9faffff))
                .child(
                    row()
                        .w(0.)
                        .min_w(0.)
                        .grow(1.1)
                        .center_y()
                        .gap(11.)
                        .child(avatar)
                        .child(
                            fluid()
                                .gap(4.)
                                .child(label(app.label(), 14., true, text_color).truncate())
                                .child(small(scope).truncate()),
                        ),
                )
                .child(
                    fluid()
                        .gap(4.)
                        .child(label(&app.provider, 14., false, text_color).truncate())
                        .child(small(node).truncate()),
                )
                .child(
                    col().w(90.).child(
                        row()
                            .radius(6.)
                            .px(8.)
                            .py(5.)
                            .fill(if app.rule_set.is_some() { pale() } else { bg() })
                            .child(
                                label(
                                    mode,
                                    12.,
                                    false,
                                    if app.rule_set.is_some() {
                                        accent()
                                    } else {
                                        muted()
                                    },
                                )
                                .truncate(),
                            ),
                    ),
                )
                .child(controls),
        );
    }
    panel.child(list)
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
                .distro
                .as_ref()
                .is_some_and(|d| d.to_lowercase().contains(&term))
            && !item
                .children
                .iter()
                .any(|p| p.to_lowercase().contains(&term))
        {
            continue;
        }
        count += 1;
        let existing = s.profile.apps.iter().position(|app| match &item.distro {
            Some(_) => app.wsl_distribution.is_some(),
            None => app.contains(&item.path),
        });
        let detail = if item.distro.is_some() {
            format!(
                "整个 WSL 虚拟机 · {}",
                item.distro.as_deref().unwrap_or_default()
            )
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
                            Some(_) => s.choose_wsl(),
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
            choice(format!("node-{i}"), n, selected, !s.busy, move |s, _| {
                if let Some(index) = default_for {
                    let mut next = s.profile.clone();
                    next.providers[index].default = Some(name.clone());
                    let result = s.persist(next);
                    if result.is_ok() {
                        s.draft_source.default = Some(name.clone());
                    }
                    s.show_result(result);
                } else {
                    s.draft_app.selector = None;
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
            list.h((count as f32 * 41.).clamp(36., 205.))
                .min_h(0.)
                .scroll(ScrollSpec::default()),
        )
}

fn app_editor(s: &State) -> El {
    let app = &s.draft_app;
    let mut providers = col().gap(6.).w_full();
    for (i, p) in s.profile.providers.iter().enumerate() {
        let name = p.name.clone();
        providers = providers.child(
            choice(
                format!("provider-{i}"),
                &p.name,
                app.provider == p.name,
                !s.busy,
                move |s, _| {
                    if s.draft_app.provider != name {
                        s.draft_app.provider = name.clone();
                        s.draft_app.selector = None;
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
            nodes = nodes.child(
                choice(
                    "node-default",
                    format!("默认节点 · {}", p.default.as_deref().unwrap_or("未选择")),
                    app.node.is_none() && app.selector.is_none(),
                    !s.busy,
                    |s, _| {
                        s.draft_app.node = None;
                        s.draft_app.selector = None;
                    },
                )
                .w_full(),
            );
            for (i, (name, node)) in p.selectors.iter().enumerate() {
                let key = name.clone();
                nodes = nodes.child(
                    choice(
                        format!("bind-{i}"),
                        format!("{name} · {node}"),
                        app.selector.as_ref() == Some(name),
                        !s.busy,
                        move |s, _| {
                            s.draft_app.selector = Some(key.clone());
                            s.draft_app.node = None;
                        },
                    )
                    .w_full(),
                );
            }
            nodes = nodes
                .child(small("在「节点」新建选择器，或在下方固定节点。").wrap_anywhere())
                .child(node_choices(s, &p.labels, None));
        }
    }
    let mut rules = col().w_full().gap(6.).child(
        choice(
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
            choice(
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
    if app.wsl_distribution.is_some() {
        targets = targets.child(heading("接管范围"))
            .child(small(if s.profile.local {
                "轻量模式只提供本地端口。在设置中选择「按应用接管」即可启用透明转发。"
            } else {
                "保存后作用于同一虚拟机内所有发行版的新连接，包括独立终端和应用调用的工具。支持 Consomme 网络，无需更改 Linux 配置。"
            }).wrap_anywhere());
    } else {
        targets = targets.child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(label("包含子进程和工具", 14., false, ink()))
                .child(switch(
                    "children".into(),
                    "包含子进程和工具".into(),
                    app.include_children,
                    !s.busy,
                    |s, _| {
                        s.draft_app.include_children = !s.draft_app.include_children;
                    },
                ))
                .child(el().grow(1.))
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
}

fn usage(p: &Provider) -> El {
    let stamp = if p.refreshed == 0 {
        "刷新订阅以获取用量".to_string()
    } else {
        windows::local_date(p.refreshed, true)
            .map(|v| format!("更新于 {v}"))
            .unwrap_or_default()
    };
    let q = p.quota.clone().unwrap_or_default();
    let fmt = |v: Option<u64>| v.map(bytes).unwrap_or_else(|| "—".into());
    let mut info = col().gap(9.).w_full();
    if let (Some(used), Some(total)) = (q.used(), q.total.filter(|n| *n > 0)) {
        let progress = (used as f32 / total as f32).min(1.);
        let mut bar = row().w_full().h(6.).radius(3.).fill(pale());
        if progress > 0. {
            bar = bar.child(
                el().h(6.)
                    .w(0.)
                    .grow(progress)
                    .radius(3.)
                    .fill(if progress >= 0.9 {
                        Color::srgba(0xe4894dff)
                    } else {
                        accent()
                    }),
            );
        }
        info = info
            .child(
                row()
                    .center_y()
                    .w_full()
                    .child(label(
                        format!("剩余 {}", fmt(q.remaining())),
                        14.,
                        true,
                        accent(),
                    ))
                    .child(el().grow(1.))
                    .child(small(format!("已用 {} / {}", bytes(used), bytes(total)))),
            )
            .child(bar);
    } else if q.upload.is_some() || q.download.is_some() || q.total.is_some() {
        info = info.child(small(format!(
            "已上传 {}   ·   已下载 {}   ·   总量 {}",
            fmt(q.upload),
            fmt(q.download),
            fmt(q.total)
        )));
    } else if p.refreshed != 0 {
        info = info.child(small("订阅未提供流量数据"));
    }
    let expiry = q
        .expire
        .and_then(|t| windows::local_date(t, false))
        .map(|date| format!("{date} 到期"))
        .unwrap_or_default();
    info.child(
        row()
            .w_full()
            .child(small(stamp))
            .child(el().grow(1.))
            .child(small(expiry)),
    )
}

fn library(s: &State, providers: bool) -> El {
    let mut list = col().w_full().gap(10.);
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
                    if let Some(m) = &r.imported {
                        format!(
                            "{} 条订阅规则   ·   {} 个远程来源   ·   跳过 {} 条",
                            m.entries.len(),
                            m.feeds.len(),
                            m.skipped
                        )
                    } else {
                        format!(
                            "{} 个代理域名 / {} 个直连域名",
                            r.proxy.len(),
                            r.direct.len()
                        )
                    },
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
        let refresh = providers && s.profile.providers[i].source != "socks";
        let mut panel = card().child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    row()
                        .size(42., 42.)
                        .radius(12.)
                        .fill(pale())
                        .center()
                        .child(icon(if providers { &GLOBE } else { &ROUTES }, 21.).color(accent())),
                )
                .child(
                    fluid()
                        .gap(5.)
                        .child(heading(name).truncate())
                        .child(small(detail).truncate()),
                )
                .child(if refresh {
                    button(
                        format!("go-nodes-{i}"),
                        "节点",
                        false,
                        !s.busy,
                        move |s, _| {
                            s.page(Page::Nodes);
                            s.pick_provider(i);
                        },
                    )
                } else {
                    el()
                })
                .child(if refresh {
                    button(
                        format!("refresh-{i}"),
                        "刷新",
                        false,
                        !s.busy,
                        move |s, _| s.refresh_provider(i),
                    )
                } else {
                    el()
                })
                .child(button(
                    format!("library-edit-{i}"),
                    "管理",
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
        );
        if providers && s.profile.providers[i].source == "url" {
            panel = panel.child(divider()).child(usage(&s.profile.providers[i]));
        }
        list = list.child(panel);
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
        s.nodes.reset();
        profile.detach_rules(id);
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
            "手动域名优先，随后按订阅顺序匹配，最后使用默认策略。",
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
                    if s.fallback_reject {
                        "其余连接拒绝"
                    } else if s.fallback_direct {
                        "其余连接直连"
                    } else {
                        "其余连接走代理"
                    },
                    false,
                    !s.busy,
                    |s, _| {
                        (s.fallback_direct, s.fallback_reject) = if s.fallback_direct {
                            (false, true)
                        } else if s.fallback_reject {
                            (false, false)
                        } else {
                            (true, false)
                        };
                    },
                ))
                .child(actions),
        )
        .child(
            if let Some(m) = s.original.and_then(|i| s.profile.sets[i].imported.as_ref()) {
                let term = s.nodes_search.text.trim().to_ascii_lowercase();
                let mut list = col().w_full().gap(6.);
                let mut count = 0;
                for line in m
                    .entries
                    .iter()
                    .filter(|e| term.is_empty() || e.to_ascii_lowercase().contains(&term))
                    .take(50)
                {
                    count += 1;
                    list = list.child(small(line.replace(",SLYNE", ",应用节点")).truncate());
                }
                card()
                    .child(heading(format!("订阅规则   ·   {} 条", m.entries.len())))
                    .child(small(format!(
                        "代理组使用应用所选节点。已跳过 {} 条不支持的规则。",
                        m.skipped
                    )))
                    .child(field(
                        "rule-search",
                        "搜索规则（最多显示前 50 条）",
                        &s.nodes_search,
                        false,
                        |s| &mut s.nodes_search,
                    ))
                    .child(if count == 0 {
                        small("没有匹配的规则")
                    } else {
                        list.h((count as f32 * 26.).min(215.))
                            .min_h(0.)
                            .scroll(ScrollSpec::default())
                    })
            } else {
                el()
            },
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
        if !s.update_text.is_empty() {
            update = update.child(small(&s.update_text));
        }
        update = update.child(actions);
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
    if !s.profile.local && !windows::admin() && s.stop.is_none() {
        modes = modes.child(button(
            "admin-start",
            "以管理员身份启动",
            false,
            !s.busy && !s.stopping,
            |s, _| s.start_admin(),
        ));
    }
    let access = card()
        .child(heading("接入方式"))
        .child(modes)
        .child(if !s.profile.local {
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    fluid()
                        .gap(4.)
                        .child(label("打开时申请管理员权限", 14., true, ink()))
                        .child(small("每次打开由 Windows 确认，窗口内重连无需再次授权。")),
                )
                .child(switch(
                    "elevate".into(),
                    "打开时申请管理员权限".into(),
                    s.elevate_on_open,
                    !s.busy,
                    |s, _| {
                        let path = s.root.join("admin-on-open");
                        let result = if s.elevate_on_open {
                            std::fs::remove_file(path)
                        } else {
                            std::fs::write(path, b"")
                        };
                        match result {
                            Ok(()) => s.elevate_on_open = !s.elevate_on_open,
                            Err(e) => s.note(e.to_string()),
                        }
                    },
                ))
        } else {
            el()
        })
        .child(small(if s.profile.local {
            "应用通过分配的本地端口主动连接，不需要驱动。"
        } else {
            if windows::admin() {
                "当前以管理员权限运行，可跟踪高权限应用及子进程。"
            } else {
                "当前使用普通权限，部分高权限应用和短暂运行的父进程可能无法识别。"
            }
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
        .child(header("设置", "管理运行组件、接入方式与软件更新。", None))
        .child(access)
        .child(update)
        .child(engines)
}
