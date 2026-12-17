use super::{AppFilter, Application, Call, Job, Screen, SettingsSection, State, brand};
use rune::{
    Color, Cx, El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, row, secret_input, text,
};
use std::hash::{DefaultHasher, Hash, Hasher};

const EYE: TextStyle = TextStyle::new(10.5, 670.);
const SMALL: TextStyle = TextStyle::new(11.5, 470.);
const BODY: TextStyle = TextStyle::new(13.0, 450.);
const LABEL: TextStyle = TextStyle::new(12.0, 640.);
const SECTION: TextStyle = TextStyle::new(20.0, 660.);
const HERO: TextStyle = TextStyle::new(29.0, 690.);

#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub bg: Color,
    pub panel: Color,
    pub quiet: Color,
    pub border: Color,
    pub hover: Color,
    pub ink: Color,
    pub muted: Color,
    pub mint: Color,
    pub mint_ink: Color,
    pub mint_fill: Color,
    pub hold: Color,
    pub hold_fill: Color,
}

impl Tone {
    fn get(dark: bool) -> Self {
        let c = Color::srgba;
        if dark {
            Self {
                bg: c(0x101413ff),
                panel: c(0x1a201fff),
                quiet: c(0x222827ff),
                border: c(0x343d39ff),
                hover: c(0x313b36ff),
                ink: c(0xf2f6f3ff),
                muted: c(0xaebbb5ff),
                mint: c(0xa6f0c0ff),
                mint_ink: c(0x10261cff),
                mint_fill: c(0x293c33ff),
                hold: c(0xefca97ff),
                hold_fill: c(0x3d3227ff),
            }
        } else {
            Self {
                bg: c(0xeff2eeff),
                panel: c(0xfdfffcff),
                quiet: c(0xe9eeeaff),
                border: c(0xd4ded6ff),
                hover: c(0xe0ebe3ff),
                ink: c(0x172821ff),
                muted: c(0x4f6258ff),
                mint: c(0x236b50ff),
                mint_ink: c(0xffffffff),
                mint_fill: c(0xddeee2ff),
                hold: c(0x71471fff),
                hold_fill: c(0xf7ead6ff),
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ActionTone {
    Primary,
    Quiet,
    Border,
}

fn word(label: impl Into<String>, style: TextStyle, color: Color) -> El {
    text(label.into()).font(style).color(color)
}
fn divider(t: Tone) -> El {
    el().w_full().h(1.).fill(t.border)
}

fn action(
    key: &str,
    title: &str,
    t: Tone,
    style: ActionTone,
    enabled: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let (bg, fg, edge, hover) = match style {
        ActionTone::Primary => (t.mint, t.mint_ink, t.mint, t.mint.alpha(0.84)),
        ActionTone::Quiet => (t.quiet, t.ink, t.quiet, t.hover),
        ActionTone::Border => (t.panel, t.ink, t.border, t.hover),
    };
    let (bg, edge) = if enabled {
        (bg, edge)
    } else {
        (t.quiet, t.border)
    };
    let base = row()
        .key(key.to_string())
        .role("button")
        .label(title.to_string())
        .focusable(enabled)
        .disabled(!enabled)
        .h(36.)
        .px(13.)
        .gap(6.)
        .center()
        .radius(9.)
        .border(1., edge)
        .focus_ring(2., 2., t.mint)
        .fill(bg)
        .child(word(title, LABEL, if enabled { fg } else { t.muted }));
    if enabled {
        base.hover(hover).on_press(f)
    } else {
        base
    }
}

fn panel(t: Tone) -> El {
    col()
        .min_w(0.)
        .padding(21.)
        .gap(13.)
        .radius(18.)
        .fill(t.panel)
        .border(1., t.border)
}
fn badge(title: &str, fg: Color, bg: Color) -> El {
    row()
        .h(22.)
        .w_fit()
        .px(8.)
        .gap(6.)
        .center_y()
        .radius(11.)
        .fill(bg)
        .child(el().size(5., 5.).radius(2.5).fill(fg))
        .child(word(title, EYE, fg))
}
fn navigate(s: &mut State, to: Screen) {
    if s.screen != to {
        s.screen = to;
        s.message = "";
        if to == Screen::Overview {
            s.subscription = rune::SecretInput::new("");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Condition {
    Active,
    Inactive,
    Unavailable,
    Unreachable,
    Pending,
}

fn condition(s: &State) -> Condition {
    match s.status.as_ref() {
        Some(r) if r.active() => Condition::Active,
        Some(r) if !r.ok => Condition::Unreachable,
        Some(r) if r.mode == "app-routing" => Condition::Inactive,
        Some(_) => Condition::Unavailable,
        None if s.busy => Condition::Pending,
        None => Condition::Unreachable,
    }
}

fn configured(s: &State) -> bool {
    s.status
        .as_ref()
        .is_some_and(|r| r.ok && r.subscription_configured)
}

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = Tone::get(cx.system_dark());
    let narrow = cx.window_size().0 < 704.;
    let gutter = if narrow { 17. } else { 26. };
    let header = row()
        .key("header")
        .w_full()
        .h(45.)
        .center_y()
        .justify_between()
        .child(
            row().gap(10.).center_y().child(brand::mark(37.)).child(
                col()
                    .gap(1.)
                    .child(word("Relay RS", TextStyle::new(17., 690.), t.ink))
                    .child(word("DESKTOP PREVIEW", EYE, t.muted)),
            ),
        )
        .child(action(
            "nav",
            if s.screen == Screen::Overview {
                "Settings"
            } else {
                "Done"
            },
            t,
            ActionTone::Border,
            true,
            |s, _| {
                let next = if s.screen == Screen::Overview {
                    Screen::Settings
                } else {
                    Screen::Overview
                };
                navigate(s, next);
            },
        ));

    let body = match s.screen {
        Screen::Overview if narrow => col()
            .key("overview-narrow")
            .w_full()
            .gap(14.)
            .child(hero(s, t).w_full())
            .child(applications(s, t).w_full().h(310.))
            .scroll(ScrollSpec::default())
            .grow(1.)
            .min_h(0.),
        Screen::Overview => row()
            .key("overview-wide")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .gap(16.)
            .child(hero(s, t).w(286.).scroll(ScrollSpec::default()).min_h(0.))
            .child(applications(s, t).grow(1.).min_h(0.)),
        Screen::Settings => settings(s, t, narrow)
            .scroll(ScrollSpec::default())
            .grow(1.)
            .min_h(0.),
    };
    let footer = row()
        .key("feedback")
        .w_full()
        .h(21.)
        .center_y()
        .justify_between()
        .child(
            word(
                if s.message.is_empty() { " " } else { s.message },
                SMALL,
                t.muted,
            )
            .truncate_fade(),
        )
        .child(word(
            concat!("v", env!("CARGO_PKG_VERSION")),
            SMALL,
            t.muted,
        ));
    col()
        .key("relay-root")
        .w_full()
        .h_full()
        .padding(gutter)
        .gap(15.)
        .fill(t.bg)
        .child(header)
        .child(body)
        .child(footer)
}

fn hero(s: &State, t: Tone) -> El {
    let c = condition(s);
    let (tag, headline, hint, tint, token) = match c {
        Condition::Active => (
            "ACTIVE",
            "Routing on",
            "Relay is handling eligible new connections from your selected apps.",
            t.mint,
            t.mint_fill,
        ),
        Condition::Inactive => (
            "OFF",
            "Routing off",
            "Nothing is sent through Relay until you turn routing on.",
            t.muted,
            t.quiet,
        ),
        Condition::Unavailable => (
            "PREVIEW",
            "Routing unavailable",
            "This build can save your setup, but cannot route apps yet.",
            t.hold,
            t.hold_fill,
        ),
        Condition::Pending => (
            "CHECKING",
            "Getting ready",
            "Reading the local Relay status.",
            t.muted,
            t.quiet,
        ),
        Condition::Unreachable => (
            "NEEDS ATTENTION",
            "Status unknown",
            "Relay could not confirm routing. Refresh before making changes.",
            t.hold,
            t.hold_fill,
        ),
    };
    let primary = match c {
        Condition::Active => action(
            "power",
            "Stop routing",
            t,
            ActionTone::Primary,
            s.ready(),
            |s, _| s.dispatch(Job::Stop, Call::plain("stop")),
        ),
        Condition::Inactive if configured(s) => action(
            "power",
            "Start routing",
            t,
            ActionTone::Primary,
            s.ready(),
            |s, _| s.dispatch(Job::Start, Call::plain("start")),
        ),
        Condition::Inactive | Condition::Unavailable => action(
            "connection-setup",
            "Connection settings",
            t,
            ActionTone::Primary,
            true,
            |s, _| {
                s.section = SettingsSection::Connection;
                navigate(s, Screen::Settings);
            },
        ),
        Condition::Unreachable | Condition::Pending => action(
            "route-refresh",
            "Check status",
            t,
            ActionTone::Primary,
            s.ready(),
            |s, _| s.refresh(),
        ),
    };
    let count = s.apps.iter().filter(|a| a.selected).count();
    let d = |label: &str, value: String| {
        row()
            .w_full()
            .justify_between()
            .center_y()
            .child(word(label, SMALL, t.muted))
            .child(word(value, LABEL, t.ink))
    };
    panel(t)
        .key("routing-card")
        .gap(15.)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(word("CONNECTION", EYE, t.muted))
                .child(badge(tag, tint, token)),
        )
        .child(
            col()
                .gap(7.)
                .child(word(headline, HERO, t.ink).wrap())
                .child(word(hint, BODY, t.muted).wrap()),
        )
        .child(primary.w_fit())
        .child(divider(t))
        .child(d("Selected apps", count.to_string()))
        .child(d(
            "Subscription",
            if configured(s) { "Saved" } else { "Not set" }.into(),
        ))
}

fn applications(s: &State, t: Tone) -> El {
    let selected = s.apps.iter().filter(|p| p.selected).count();
    let running = s.apps.iter().filter(|p| p.running).count();
    let selected_tab = s.filter == AppFilter::Selected;
    let tab = |key: &str, title: String, which: AppFilter| {
        action(
            key,
            &title,
            t,
            if s.filter == which {
                ActionTone::Quiet
            } else {
                ActionTone::Border
            },
            true,
            move |s, _| s.filter = which,
        )
    };
    let mut list = col().key("app-list").w_full().gap(4.);
    for app in s
        .apps
        .iter()
        .filter(|a| if selected_tab { a.selected } else { a.running })
    {
        list = list.child(app_row(s, t, app));
    }
    if (selected_tab && selected == 0) || (!selected_tab && running == 0) {
        list = list.child(
            col()
                .key("empty-apps")
                .w_full()
                .padding(15.)
                .gap(7.)
                .radius(11.)
                .fill(t.quiet)
                .child(word(
                    if selected_tab {
                        "Select an app to get started"
                    } else {
                        "No running apps found"
                    },
                    LABEL,
                    t.ink,
                ))
                .child(
                    word(
                        if selected_tab {
                            "Choose from running apps, or pick an app file."
                        } else {
                            "Open an app, then refresh the list."
                        },
                        BODY,
                        t.muted,
                    )
                    .wrap(),
                ),
        );
    }
    panel(t).key("applications-card").gap(11.)
        .child(row().w_full().center_y().justify_between().gap(7.)
            .child(word("Applications",SECTION,t.ink).truncate_fade())
            .child(action("add-app","Add app",t,ActionTone::Border,s.ready(),|_,tx| {
                tx.open_file(FileDialogOptions {
                    title:"Select an application".into(), ..FileDialogOptions::default()
                }, |s:&mut State,answer,_| match answer {
                    Ok(Some(path))=>match path.to_str() {
                        Some(p)=>s.select(p,true),
                        None=>s.message="This application path cannot be represented as text.",
                    },
                    Ok(None)=>(),
                    Err(_)=>s.message="Could not open the app picker. Choose a running app instead.",
                });
            })))
        .child(word("Selections apply to new connections when routing is on.",BODY,t.muted).wrap())
        .child(row().w_full().gap(5.).center_y()
            .child(tab("filter-selected",format!("Selected {selected}"),AppFilter::Selected))
            .child(tab("filter-running",format!("Running {running}"),AppFilter::Running))
            .child(el().grow(1.))
            .child(action("refresh","Refresh",t,ActionTone::Border,s.ready(),|s,_|s.refresh())))
        .child(divider(t))
        .child(list.scroll(ScrollSpec::default()).grow(1.).min_h(0.))
}

fn app_row(s: &State, t: Tone, a: &Application) -> El {
    let path = a.path.clone();
    let selected = a.selected;
    let name = app_name(a);
    let letter = name
        .chars()
        .next()
        .unwrap_or('•')
        .to_uppercase()
        .to_string();
    let mut hash = DefaultHasher::new();
    a.path.hash(&mut hash);
    let key = format!("app-{:016x}", hash.finish());
    let state = if a.running { "Running" } else { "Not running" };
    let enabled = s.ready();
    let base = row()
        .key(key)
        .w_full()
        .h(50.)
        .gap(10.)
        .px(9.)
        .center_y()
        .radius(10.)
        .fill(if selected { t.mint_fill } else { t.panel })
        .role("switch")
        .label(format!("{name}, {state}"))
        .checked(selected)
        .focusable(enabled)
        .disabled(!enabled)
        .child(
            row()
                .size(30., 30.)
                .radius(8.)
                .fill(if selected { t.panel } else { t.quiet })
                .center()
                .child(word(letter, LABEL, if selected { t.mint } else { t.muted })),
        )
        .child(
            col()
                .gap(2.)
                .min_w(0.)
                .grow(1.)
                .child(word(name, LABEL, t.ink).truncate_fade())
                .child(word(state, SMALL, t.muted)),
        )
        .child(
            el().size(32., 18.)
                .radius(9.)
                .fill(if selected { t.mint } else { t.border })
                .child(
                    el().size(12., 12.)
                        .radius(6.)
                        .fill(if selected { t.mint_ink } else { t.panel })
                        .absolute(if selected { 17. } else { 3. }, 3.),
                ),
        );
    if enabled {
        base.hover(t.hover)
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

fn settings(s: &State, t: Tone, narrow: bool) -> El {
    let route = |key: &str, title: &str, which: SettingsSection| {
        action(
            key,
            title,
            t,
            if s.section == which {
                ActionTone::Quiet
            } else {
                ActionTone::Border
            },
            true,
            move |s, _| {
                s.section = which;
                s.message = "";
            },
        )
    };
    let mut routes = row().key("settings-tabs").w_full().gap(6.);
    routes = routes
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
    let detail = match s.section {
        SettingsSection::Connection => connection(s, t, narrow),
        SettingsSection::Updates => super::updates_panel::view(s, t),
        SettingsSection::Diagnostics => diagnostics(s, t),
    };
    panel(t)
        .key("settings-panel")
        .w_full()
        .gap(14.)
        .child(word("Settings", SECTION, t.ink))
        .child(routes)
        .child(divider(t))
        .child(detail)
}

fn connection(s: &State, t: Tone, narrow: bool) -> El {
    let ready = s.ready();
    let field = el()
        .key("subscription-field")
        .w_full()
        .h(40.)
        .px(12.)
        .center_y()
        .radius(9.)
        .fill(t.quiet)
        .border(1., t.border)
        .child(
            secret_input(&s.subscription, BODY)
                .key("subscription")
                .label("Subscription URL or local file path")
                .color(t.ink)
                .placeholder("Paste subscription URL", t.muted)
                .on_secret_edit(|s: &mut State| &mut s.subscription),
        );
    let buttons = row()
        .gap(6.)
        .center_y()
        .child(action(
            "import",
            "Import",
            t,
            ActionTone::Primary,
            ready && !s.subscription.is_empty(),
            |s, _| s.import_field(),
        ))
        .child(action(
            "choose-subscription",
            "Choose file",
            t,
            ActionTone::Border,
            ready,
            State::import_file,
        ));
    let input = if narrow {
        col().w_full().gap(7.).child(field).child(buttons)
    } else {
        row()
            .w_full()
            .gap(7.)
            .center_y()
            .child(field.min_w(0.).grow(1.))
            .child(buttons)
    };
    col().w_full().gap(10.)
        .child(row().w_full().center_y().justify_between()
            .child(word("Subscription",LABEL,t.ink))
            .child(badge(if configured(s) {"SAVED"}else{"NOT SET"},t.muted,t.quiet)))
        .child(word("Add a subscription URL or choose a local configuration file. Importing does not start routing.",BODY,t.muted).wrap())
        .child(word("Subscription URL or file path", SMALL, t.muted))
        .child(input)
        .child(word("Subscription addresses may contain access tokens and are hidden while you edit.",SMALL,t.muted).wrap())
}

fn diagnostics(s: &State, t: Tone) -> El {
    let (label, body) = match condition(s) {
        Condition::Active => (
            "Routing active",
            "Local Relay confirmed app routing is active.",
        ),
        Condition::Inactive => (
            "Routing off",
            "Local Relay confirmed app routing is stopped.",
        ),
        Condition::Pending => ("Checking", "Waiting for the local Relay response."),
        Condition::Unavailable => (
            "Routing unavailable",
            "This build has no active app-routing backend, so there are no engine logs.",
        ),
        Condition::Unreachable => (
            "No confirmed status",
            "Relay cannot confirm the companion status. Check the installation and retry.",
        ),
    };
    col()
        .gap(9.)
        .child(word(label, LABEL, t.ink))
        .child(word(body, BODY, t.muted).wrap())
        .child(
            action(
                "diagnostics-refresh",
                "Refresh status",
                t,
                ActionTone::Border,
                s.ready(),
                |s, _| s.refresh(),
            )
            .w_fit(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reply;
    #[test]
    fn truthful_status_requires_confirmed_engine() {
        let mut s = State::default();
        assert!(condition(&s) == Condition::Unreachable);
        s.status = Some(Reply {
            ok: true,
            running: true,
            mode: "unavailable".into(),
            apps: None,
            subscription_configured: true,
        });
        assert!(condition(&s) == Condition::Unavailable);
        assert!(configured(&s));
        s.status.as_mut().unwrap().mode = "app-routing".into();
        assert!(condition(&s) == Condition::Active);
    }
}
