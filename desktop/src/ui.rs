use super::{AppFilter, Application, Call, Job, Screen, SettingsSection, State, brand};
use rune::{
    Color, Cx, El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, row, secret_input, text,
    text_input,
};
use std::hash::{DefaultHasher, Hash, Hasher};

const META: TextStyle = TextStyle::new(11., 510.);
const LABEL: TextStyle = TextStyle::new(12., 620.);
const BODY: TextStyle = TextStyle::new(13., 450.);
const TITLE: TextStyle = TextStyle::new(17., 680.);

#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub base: Color,
    pub surface: Color,
    pub control: Color,
    pub line: Color,
    pub edge: Color,
    pub hover: Color,
    pub ink: Color,
    pub muted: Color,
    pub focus: Color,
}
impl Tone {
    fn get(dark: bool) -> Self {
        let c = Color::srgba;
        if dark {
            Self {
                base: c(0x191a1dff),
                surface: c(0x202125ff),
                control: c(0x292b30ff),
                line: c(0x2e3035ff),
                edge: c(0x45474fff),
                hover: c(0x303238ff),
                ink: c(0xf3f3f5ff),
                muted: c(0xb0b2baff),
                focus: c(0xa7bbdaff),
            }
        } else {
            Self {
                base: c(0xf8f8f7ff),
                surface: c(0xeeeef0ff),
                control: c(0xe6e7eaff),
                line: c(0xdddddfFF),
                edge: c(0xc2c4caFF),
                hover: c(0xe1e4e9ff),
                ink: c(0x25262bff),
                muted: c(0x595b64ff),
                focus: c(0x496488ff),
            }
        }
    }
}
fn word(value: impl Into<String>, style: TextStyle, color: Color) -> El {
    text(value.into()).font(style).color(color)
}
fn divider(t: Tone) -> El {
    el().h(1.).w_full().fill(t.line)
}
fn small_dot(size: f32, tint: Color) -> El {
    el().size(size, size).radius(size / 2.).fill(tint)
}

fn button(
    key: &str,
    label: &str,
    t: Tone,
    enabled: bool,
    emphasized: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let base = row()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(enabled)
        .disabled(!enabled)
        .h(32.)
        .w_fit()
        .px(11.)
        .center()
        .radius(7.)
        .border(1., if emphasized { t.edge } else { t.line })
        .fill(if emphasized && enabled {
            t.control
        } else {
            t.surface
        })
        .focus_ring(2., 2., t.focus)
        .child(word(label, LABEL, if enabled { t.ink } else { t.muted }));
    if enabled {
        base.hover(t.hover).on_press(f)
    } else {
        base
    }
}

fn settings_button(s: &State, t: Tone) -> El {
    let settings = s.screen == Screen::Settings;
    button(
        "nav",
        if settings { "Done" } else { "Settings" },
        t,
        true,
        false,
        move |s, _| {
            if settings {
                s.screen = Screen::Overview;
                s.subscription = rune::SecretInput::new("");
            } else {
                s.screen = Screen::Settings;
            }
            s.message = "";
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Condition {
    Active,
    Off,
    Unavailable,
    Unknown,
    Reading,
}

fn condition(s: &State) -> Condition {
    match s.status.as_ref() {
        Some(r) if r.active() => Condition::Active,
        Some(r) if !r.ok => Condition::Unknown,
        Some(r) if r.mode == "app-routing" => Condition::Off,
        Some(_) => Condition::Unavailable,
        None if s.busy || (s.cli.is_none() && s.message.is_empty()) => Condition::Reading,
        None => Condition::Unknown,
    }
}
fn configured(s: &State) -> bool {
    s.status
        .as_ref()
        .is_some_and(|r| r.ok && r.subscription_configured)
}
fn go_connection(s: &mut State, _: &mut Tx) {
    s.screen = Screen::Settings;
    s.section = SettingsSection::Connection;
    s.message = "";
}

fn status_strip(s: &State, t: Tone) -> El {
    let c = condition(s);
    let (label, hint) = match c {
        Condition::Active => (
            "Routing on",
            "Relay is handling eligible new connections from selected apps.",
        ),
        Condition::Off => ("Routing off", "No traffic is being routed through Relay."),
        Condition::Unavailable => (
            "Routing unavailable",
            "You can save app selections, but this preview does not route traffic.",
        ),
        Condition::Reading => ("Checking status", "Waiting for the local Relay companion."),
        Condition::Unknown => (
            "Status unknown",
            "Relay could not verify the local routing state.",
        ),
    };
    let b = match c {
        Condition::Active => button("power", "Stop routing", t, s.ready(), true, |s, _| {
            s.dispatch(Job::Stop, Call::plain("stop"))
        }),
        Condition::Off if configured(s) => {
            button("power", "Start routing", t, s.ready(), true, |s, _| {
                s.dispatch(Job::Start, Call::plain("start"))
            })
        }
        Condition::Unavailable | Condition::Off => button(
            "connection-setup",
            "Connection",
            t,
            true,
            false,
            go_connection,
        ),
        Condition::Reading | Condition::Unknown => button(
            "route-refresh",
            "Check status",
            t,
            s.ready(),
            false,
            |s, _| s.refresh(),
        ),
    };
    row()
        .key("routing-status")
        .w_full()
        .padding(11.)
        .gap(10.)
        .center_y()
        .radius(8.)
        .fill(t.surface)
        .child(small_dot(
            6.,
            if c == Condition::Active {
                t.focus
            } else {
                t.muted
            },
        ))
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .gap(3.)
                .child(word(label, LABEL, t.ink))
                .child(word(hint, META, t.muted).wrap()),
        )
        .child(b)
}

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = Tone::get(cx.system_dark());
    let compact = cx.window_size().0 < 535.;
    let gutter = if compact { 17. } else { 27. };
    let header = row()
        .key("relay-header")
        .w_full()
        .h(44.)
        .justify_between()
        .center_y()
        .child(
            row().gap(10.).center_y().child(brand::mark(35.)).child(
                col()
                    .gap(1.)
                    .child(word("Relay RS", TITLE, t.ink))
                    .child(word("Desktop preview", META, t.muted)),
            ),
        )
        .child(settings_button(s, t));
    let content = match s.screen {
        Screen::Overview => col()
            .grow(1.)
            .min_h(0.)
            .gap(16.)
            .child(status_strip(s, t))
            .child(applications(s, t, compact)),
        Screen::Settings => settings(s, t, compact)
            .scroll(ScrollSpec::default())
            .grow(1.)
            .min_h(0.),
    };
    let frame = col()
        .key("relay-root")
        .w_full()
        .h_full()
        .px(gutter)
        .py(17.)
        .gap(13.)
        .fill(t.base)
        .child(header)
        .child(divider(t))
        .child(content);
    if s.message.is_empty() {
        frame
    } else {
        frame
            .child(divider(t))
            .child(word(s.message, META, t.muted).key("feedback").wrap())
    }
}

fn search_icon(t: Tone) -> El {
    el().size(15., 15.)
        .child(
            el().size(10., 10.)
                .radius(5.)
                .border(1.45, t.muted)
                .absolute(1., 1.),
        )
        .child(
            el().size(3., 3.)
                .radius(1.5)
                .fill(t.muted)
                .absolute(10., 10.),
        )
}
fn search(s: &State, t: Tone) -> El {
    row()
        .key("app-search-field")
        .w_full()
        .grow(1.)
        .min_w(0.)
        .h(36.)
        .px(10.)
        .gap(8.)
        .center_y()
        .radius(7.)
        .border(1., t.edge)
        .fill(t.surface)
        .child(search_icon(t))
        .child(
            text_input(&s.search, BODY)
                .key("app-search")
                .label("Search applications")
                .on_edit(|s: &mut State| &mut s.search)
                .placeholder("Search applications", t.muted)
                .color(t.ink)
                .min_w(0.)
                .grow(1.),
        )
}

fn filter(s: &State, t: Tone) -> El {
    let item = |key: &str, label: &str, which: AppFilter| {
        let current = s.filter == which;
        row()
            .key(key.to_string())
            .h(29.)
            .px(10.)
            .center()
            .role("button")
            .label(label.to_string())
            .checked(current)
            .focusable(true)
            .focus_ring(2., 2., t.focus)
            .radius(5.)
            .fill(if current { t.control } else { t.surface })
            .hover(t.hover)
            .on_press(move |s: &mut State| {
                if s.filter != which {
                    s.filter = which;
                    if which == AppFilter::Running && s.ready() {
                        s.refresh();
                    }
                }
            })
            .child(word(label, LABEL, if current { t.ink } else { t.muted }))
    };
    row()
        .key("app-filter")
        .w_fit()
        .padding(3.)
        .gap(2.)
        .center_y()
        .radius(7.)
        .fill(t.surface)
        .border(1., t.line)
        .child(item("filter-selected", "Selected", AppFilter::Selected))
        .child(item("filter-running", "Running", AppFilter::Running))
}
fn choose_app(_: &mut State, tx: &mut Tx) {
    tx.open_file(
        FileDialogOptions {
            title: "Select an application".into(),
            ..FileDialogOptions::default()
        },
        |s: &mut State, result, _| match result {
            Ok(Some(path)) => match path.to_str() {
                Some(path) => s.select(path, true),
                None => s.message = "This application path cannot be represented as text.",
            },
            Ok(None) => (),
            Err(_) => s.message = "Could not open the app picker. Choose a running app instead.",
        },
    );
}

fn applications(s: &State, t: Tone, compact: bool) -> El {
    let selected = s.filter == AppFilter::Selected;
    let q = s.search.text.trim().to_lowercase();
    let matches = s.apps.iter().filter(|a| {
        (if selected { a.selected } else { a.running })
            && (q.is_empty()
                || app_name(a).to_lowercase().contains(&q)
                || a.name.to_lowercase().contains(&q))
    });
    let mut list = col().key("app-list").w_full();
    let mut count = 0;
    for a in matches {
        if count != 0 {
            list = list.child(divider(t));
        }
        list = list.child(app_row(s, t, a));
        count += 1;
    }
    if count == 0 {
        list = list.child(
            col()
                .w_full()
                .px(10.)
                .py(18.)
                .gap(4.)
                .child(word(
                    if q.is_empty() {
                        if selected {
                            "No apps selected"
                        } else {
                            "No running apps found"
                        }
                    } else {
                        "No matching apps"
                    },
                    LABEL,
                    t.ink,
                ))
                .child(
                    word(
                        if q.is_empty() {
                            if selected {
                                "Use Running or Add app to pick an application."
                            } else {
                                "Open an app, then refresh."
                            }
                        } else {
                            "Try a different search."
                        },
                        BODY,
                        t.muted,
                    )
                    .wrap(),
                ),
        );
    }
    let add = button("add-app", "+ Add app", t, s.ready(), true, choose_app);
    let tools = if compact {
        col()
            .w_full()
            .gap(7.)
            .child(search(s, t))
            .child(filter(s, t))
    } else {
        row()
            .w_full()
            .gap(8.)
            .center_y()
            .child(search(s, t))
            .child(filter(s, t))
    };
    let columns = row()
        .key("app-columns")
        .w_full()
        .h(21.)
        .px(9.)
        .gap(7.)
        .center_y()
        .child(word("APPLICATION", META, t.muted).grow(1.))
        .child(word("PROCESS", META, t.muted).w(90.))
        .child(word("SELECTED", META, t.muted).w(54.));
    col()
        .key("apps")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(7.)
        .child(
            row()
                .w_full()
                .h(32.)
                .center_y()
                .justify_between()
                .child(word("Applications", TITLE, t.ink))
                .child(add),
        )
        .child(tools)
        .child(columns)
        .child(divider(t))
        .child(list.scroll(ScrollSpec::default()).grow(1.).min_h(0.))
}

fn app_row(s: &State, t: Tone, a: &Application) -> El {
    let name = app_name(a);
    let path = a.path.clone();
    let selected = a.selected;
    let subtitle = if a.running { "Running" } else { "Not running" };
    let mut key = DefaultHasher::new();
    a.path.hash(&mut key);
    let base = row()
        .key(format!("app-{:016x}", key.finish()))
        .w_full()
        .min_h(45.)
        .px(9.)
        .gap(7.)
        .center_y()
        .radius(5.)
        .role("checkbox")
        .label(format!("{name}, {subtitle}"))
        .checked(selected)
        .focusable(s.ready())
        .disabled(!s.ready())
        .focus_ring(2., 0., t.focus)
        .child(
            word(name, TextStyle::new(13., 630.), t.ink)
                .min_w(0.)
                .grow(1.)
                .truncate_fade(),
        )
        .child(word(subtitle, META, t.muted).w(90.))
        .child(
            row().w(54.).center().child(
                row()
                    .size(18., 18.)
                    .center()
                    .radius(5.)
                    .fill(if selected { t.control } else { t.base })
                    .border(1., if selected { t.muted } else { t.edge })
                    .child(word(if selected { "✓" } else { " " }, LABEL, t.ink)),
            ),
        );
    if s.ready() {
        base.hover(t.surface)
            .on_press(move |s: &mut State| s.select(&path, !selected))
    } else {
        base
    }
}
fn app_name(a: &Application) -> String {
    if a.name.eq_ignore_ascii_case("ChatGPT.exe") && a.path.to_lowercase().contains("openai.codex_")
    {
        "Codex".into()
    } else {
        a.name.strip_suffix(".exe").unwrap_or(&a.name).to_owned()
    }
}
fn settings(s: &State, t: Tone, compact: bool) -> El {
    let route = |key: &str, title: &str, which: SettingsSection| {
        button(key, title, t, true, s.section == which, move |s, _| {
            s.section = which;
            s.message = "";
        })
    };
    let tabs = row()
        .key("settings-tabs")
        .w_full()
        .gap(7.)
        .center_y()
        .child(route(
            "settings-connection",
            "Connection",
            SettingsSection::Connection,
        ))
        .child(route(
            "settings-updates",
            "Updates",
            SettingsSection::Updates,
        ))
        .child(route(
            "settings-diagnostics",
            "Diagnostics",
            SettingsSection::Diagnostics,
        ));
    let body = match s.section {
        SettingsSection::Connection => connection(s, t, compact),
        SettingsSection::Updates => super::updates_panel::view(s, t),
        SettingsSection::Diagnostics => diagnostics(s, t),
    };
    col()
        .key("settings-panel")
        .w_full()
        .gap(14.)
        .py(3.)
        .child(word("Settings", TITLE, t.ink))
        .child(tabs)
        .child(divider(t))
        .child(body)
}
fn connection(s: &State, t: Tone, compact: bool) -> El {
    let field = el()
        .key("subscription-field")
        .w_full()
        .min_w(0.)
        .h(36.)
        .px(10.)
        .center_y()
        .radius(7.)
        .fill(t.surface)
        .border(1., t.edge)
        .child(
            secret_input(&s.subscription, BODY)
                .key("subscription")
                .label("Subscription URL or local file path")
                .color(t.ink)
                .on_secret_edit(|s: &mut State| &mut s.subscription),
        );
    let controls = row()
        .gap(7.)
        .center_y()
        .w_fit()
        .child(button(
            "import",
            "Import",
            t,
            s.ready() && !s.subscription.is_empty(),
            true,
            |s, _| s.import_field(),
        ))
        .child(button(
            "choose-subscription",
            "Choose file",
            t,
            s.ready(),
            false,
            State::import_file,
        ));
    let input = if compact {
        col().w_full().gap(6.).child(field).child(controls)
    } else {
        row()
            .w_full()
            .gap(8.)
            .center_y()
            .child(field.grow(1.))
            .child(controls)
    };
    col()
        .w_full()
        .gap(10.)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(word("Subscription", LABEL, t.ink))
                .child(word(
                    if configured(s) { "Saved" } else { "Not set" },
                    META,
                    t.muted,
                )),
        )
        .child(
            word(
                "Importing a subscription does not start routing.",
                BODY,
                t.muted,
            )
            .wrap(),
        )
        .child(word(
            "Subscription URL or configuration file path",
            META,
            t.muted,
        ))
        .child(input)
        .child(
            word(
                "Addresses can contain access tokens. Relay keeps the entry hidden while you edit.",
                META,
                t.muted,
            )
            .wrap(),
        )
}
fn diagnostics(s: &State, t: Tone) -> El {
    let (title, hint) = match condition(s) {
        Condition::Active => (
            "Routing active",
            "Relay confirmed an active app-routing service.",
        ),
        Condition::Off => (
            "Routing off",
            "Relay confirmed that app routing is stopped.",
        ),
        Condition::Reading => ("Checking", "Waiting for the local Relay response."),
        Condition::Unavailable => (
            "Routing unavailable",
            "No engine log is available because this preview does not route traffic.",
        ),
        Condition::Unknown => (
            "No confirmed status",
            "Check the installation and try again.",
        ),
    };
    col()
        .w_full()
        .gap(8.)
        .child(word(title, LABEL, t.ink))
        .child(word(hint, BODY, t.muted).wrap())
        .child(button(
            "diagnostics-refresh",
            "Refresh status",
            t,
            s.ready(),
            false,
            |s, _| s.refresh(),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reply;
    #[test]
    fn truth_requires_confirmed_backend() {
        let mut s = State::default();
        assert!(condition(&s) == Condition::Reading);
        s.status = Some(Reply {
            ok: true,
            running: true,
            mode: "unavailable".to_owned(),
            apps: None,
            subscription_configured: true,
        });
        assert!(condition(&s) == Condition::Unavailable && configured(&s));
        s.status.as_mut().unwrap().mode = "app-routing".into();
        assert!(condition(&s) == Condition::Active);
    }
}
