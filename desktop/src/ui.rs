#[path = "browser_rules.rs"]
pub(crate) mod browser_rules;
#[path = "provider_flow.rs"]
pub(crate) mod provider_flow;
#[path = "workspace.rs"]
mod workspace;
use super::{AppFilter, Application, Call, Job, Screen, SettingsSection, State, brand};
use crate::icons::{Icon, glyph};
use crate::locale::Locale;
use crate::telemetry::{self, State as TelemetryState};
use rune::{
    Color, Cx, El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, row, secret_input, text,
    text_input,
};
use std::hash::{DefaultHasher, Hash, Hasher};

const H1: TextStyle = TextStyle::new(22., 650.);
const H2: TextStyle = TextStyle::new(16., 630.);
const BODY: TextStyle = TextStyle::new(14., 450.);
const EMPH: TextStyle = TextStyle::new(13., 630.);
const SMALL: TextStyle = TextStyle::new(12., 470.);

#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub lang: Locale,
    base: Color,
    rail: Color,
    layer: Color,
    edge: Color,
    hover: Color,
    pub ink: Color,
    pub muted: Color,
    accent: Color,
    select: Color,
    dim: Color,
}
impl Tone {
    fn system<S>(cx: &Cx<S>) -> Self {
        Self::new(cx.system_dark(), Locale::preferred(cx.system_languages()))
    }
    pub(super) fn font(self, mut style: TextStyle) -> TextStyle {
        if cfg!(target_os = "windows") && style.family == rune::Family::Sans {
            // Use one UI family for the localized text and the Latin it contains.
            // Keep the default fallback for other scripts. Explicit Malgun Gothic
            // avoids missing Hangul in mixed Han labels with Rune's named-family path.
            let families = match self.lang {
                Locale::SimplifiedChinese => "Microsoft YaHei UI, Segoe UI, Inter, Malgun Gothic",
                Locale::English => "Segoe UI, Inter",
            };
            style.family = rune::Family::Named(families);
            // The Windows Chinese UI family has regular and bold, not medium or
            // semibold. Use the same two weights for headings and body in both scripts.
            style.weight = if style.weight < 550. { 400. } else { 700. };
        }
        style
    }

    fn new(dark: bool, lang: Locale) -> Self {
        let c = Color::srgba;
        if dark {
            Self {
                lang,
                base: c(0x222025ff),
                rail: c(0x1d1b20ff),
                layer: c(0x2b282eff),
                edge: c(0x464149ff),
                hover: c(0x342f38ff),
                ink: c(0xf1edf3ff),
                muted: c(0xaba6b0ff),
                accent: c(0xbdaaf0ff),
                select: c(0x38323dff),
                dim: c(0x9a929eff),
            }
        } else {
            Self {
                lang,
                base: c(0xffffffff),
                rail: c(0xf8f7f5ff),
                layer: c(0xf8f7f5ff),
                edge: c(0xdedbdfff),
                hover: c(0xf1edf2ff),
                ink: c(0x231f23ff),
                muted: c(0x625d67ff),
                accent: c(0x594287ff),
                select: c(0xede9efff),
                dim: c(0x716b76ff),
            }
        }
    }
}
fn txt(t: Tone, s: impl Into<String>, style: TextStyle, c: Color) -> El {
    text(s.into()).font(t.font(style)).color(c)
}
fn copy(t: Tone, source: &str, style: TextStyle, c: Color) -> El {
    txt(t, t.lang.text(source), style, c)
}
fn line(t: Tone) -> El {
    el().w_full().h(1.).fill(t.edge)
}
fn dot(t: Color) -> El {
    el().size(7., 7.).radius(3.5).fill(t)
}
pub(super) fn button(
    key: &str,
    label: &str,
    icon: Option<Icon>,
    t: Tone,
    enabled: bool,
    emph: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let label = t.lang.text(label);
    let is_primary = emph
        && enabled
        && matches!(
            key,
            "new-source" | "split-add-source" | "source-file-add" | "source-url-submit" | "power"
        );
    let fg = if !enabled {
        t.dim
    } else if is_primary {
        t.base
    } else {
        t.ink
    };
    let mut btn = row()
        .key(key.to_owned())
        .w_fit()
        .h(35.)
        .px(11.)
        .gap(7.)
        .center()
        .radius(5.)
        .role("button")
        .label(label.to_owned())
        .focusable(enabled)
        .disabled(!enabled)
        .fill(if is_primary {
            t.accent
        } else if emph && enabled {
            t.select
        } else {
            t.base
        })
        .border(1., t.edge)
        .focus_ring(2., 2., t.accent);
    if let Some(i) = icon {
        btn = btn.child(glyph(i, 15., fg));
    }
    btn = btn.child(txt(t, label, EMPH, fg));
    if enabled {
        btn.hover(if is_primary { t.muted } else { t.hover })
            .on_press(f)
    } else {
        btn
    }
}
fn icon_tile(icon: Icon, size: f32, t: Tone, highlight: bool) -> El {
    row()
        .size(size, size)
        .radius(if size > 38. { 12. } else { 7. })
        .center()
        .fill(if highlight { t.select } else { t.layer })
        .border(1., t.edge)
        .child(glyph(
            icon,
            size * 0.53,
            if highlight { t.accent } else { t.muted },
        ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Live {
    On,
    Off,
    Unavailable,
    Reading,
    Unknown,
}
fn live(s: &State) -> Live {
    match s.status.as_ref() {
        Some(r) if r.active() => Live::On,
        Some(r) if !r.ok => Live::Unknown,
        Some(r) if r.mode == "app-routing" => Live::Off,
        Some(_) => Live::Unavailable,
        None if s.busy || (s.cli.is_none() && s.message.is_empty()) => Live::Reading,
        None => Live::Unknown,
    }
}
fn has_profile(s: &State) -> bool {
    s.sources
        .as_ref()
        .is_some_and(|sources| !sources.is_empty())
        || s.status
            .as_ref()
            .is_some_and(|r| r.ok && r.subscription_configured)
}
fn nav_item(
    id: &str,
    label: &str,
    icon: Icon,
    to: Screen,
    s: &State,
    t: Tone,
    compact: bool,
) -> El {
    let current = s.screen == to;
    let label = t.lang.text(label);
    let mut item = row()
        .key(id.to_owned())
        .w_full()
        .h(39.)
        .px(if compact { 10. } else { 11. })
        .gap(10.)
        .center_y()
        .radius(5.)
        .role("button")
        .label(label.to_owned())
        .checked(current)
        .focusable(true)
        .focus_ring(2., 0., t.accent)
        .fill(if current { t.select } else { t.rail })
        .hover(t.hover)
        .child(glyph(icon, 18., if current { t.accent } else { t.muted }));
    if !compact {
        item = item.child(txt(t, label, EMPH, if current { t.ink } else { t.muted }));
    } else {
        item = item.help(label.to_owned());
    }
    item.on_press(move |s: &mut State| s.open_screen(to))
}
fn navigation(s: &State, t: Tone, compact: bool) -> El {
    let mut identity = row()
        .w_full()
        .h(48.)
        .gap(10.)
        .center_y()
        .child(brand::mark(36.));
    if !compact {
        identity = identity.child(copy(t, "Slyne", H2, t.ink));
    }
    col()
        .key("main-navigation")
        .w(if compact { 62. } else { 162. })
        .h_full()
        .padding(12.)
        .gap(7.)
        .fill(t.rail)
        .child(identity)
        .child(nav_item(
            "nav-rules",
            "Split routing",
            Icon::Split,
            Screen::Rules,
            s,
            t,
            compact,
        ))
        .child(nav_item(
            "nav-nodes",
            "Nodes",
            Icon::Node,
            Screen::Nodes,
            s,
            t,
            compact,
        ))
        .child(nav_item(
            "nav-sources",
            "Proxy sources",
            Icon::Sources,
            Screen::Sources,
            s,
            t,
            compact,
        ))
        .child(nav_item(
            "nav-activity",
            "Traffic & logs",
            Icon::Activity,
            Screen::Activity,
            s,
            t,
            compact,
        ))
        .child(el().grow(1.))
        .child(nav_item(
            "nav-settings",
            "Settings",
            Icon::Settings,
            Screen::Settings,
            s,
            t,
            compact,
        ))
}
pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = Tone::system(cx);
    let w = cx.window_size().0;
    let compact = w < 820.;
    let workspace = match s.screen {
        Screen::Nodes => workspace::nodes(s, t, cx.a11y_active()),
        Screen::Sources => match &s.sources {
            Some(a) => workspace::source_workspace(s, t, a, compact),
            None => legacy_sources(s, t),
        },
        Screen::Rules => rules(s, t),
        Screen::Activity => activity(s, t, w - if compact { 105. } else { 215. }),
        Screen::Settings => settings(s, t),
    };
    let mut body = col()
        .key("workspace")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .padding(if compact { 18. } else { 24. })
        .gap(15.)
        .child(workspace::context(s, t))
        .child(line(t).key("workspace-rule"))
        .child(
            workspace
                .key(match s.screen {
                    Screen::Nodes => "nodes-page",
                    Screen::Sources => "sources-page",
                    Screen::Rules => "rules-page",
                    Screen::Activity => "activity-page",
                    Screen::Settings => "settings-page",
                })
                // A route changes documents, not rows within the same document. Keep
                // other controls' motion but never paint outgoing and incoming pages together.
                .mount_whole()
                .transition(rune::Transition::none())
                .scroll(ScrollSpec::default())
                .min_h(0.)
                .grow(1.),
        );
    if !s.message.is_empty() {
        body = body.child(line(t).key("operation-line")).child(
            copy(t, s.message, SMALL, t.muted)
                .wrap()
                .key("operation-status"),
        );
    }
    row()
        .key("relay-root")
        .lang(t.lang.tag())
        .w_full()
        .h_full()
        .fill(t.base)
        .child(navigation(s, t, compact))
        .child(el().w(1.).h_full().fill(t.edge))
        .child(body)
}

const PAGE_GAP: f32 = 17.;

fn page() -> El {
    col().w_full().gap(PAGE_GAP).min_w(0.)
}
fn legacy_sources(s: &State, t: Tone) -> El {
    let existing = has_profile(s);
    let left = col()
        .w(156.)
        .min_w(148.)
        .gap(8.)
        .px(8.)
        .py(12.)
        .fill(t.rail)
        .radius(8.)
        .child(copy(t, "Sources", EMPH, t.ink))
        .child(
            row()
                .h(33.)
                .padding(5.)
                .gap(6.)
                .center_y()
                .radius(6.)
                .fill(t.select)
                .child(glyph(Icon::Sources, 16., t.accent))
                .child(copy(
                    t,
                    if existing {
                        "Local source"
                    } else {
                        "No sources"
                    },
                    SMALL,
                    t.ink,
                )),
        );
    let mut right=col().grow(1.).min_w(0.).gap(10.)
        .child(row().gap(9.).center_y().child(icon_tile(Icon::Node,34.,t,false)).child(copy(t,"Nodes",H2,t.ink)))
        .child(line(t))
        .child(copy(t, if existing{"The existing profile is saved. Source grouping and node inspection are not available in this build."}
            else{"Import a profile to configure a source."},BODY,t.muted).wrap());
    right = right
        .child(copy(t, "Subscription URL or local file", EMPH, t.ink))
        .child(
            secret_input(&s.subscription, t.font(BODY))
                .key("subscription")
                .label(t.lang.text("Subscription URL or local file path"))
                .color(t.ink)
                .on_secret_edit(|s: &mut State| &mut s.subscription)
                .fill(t.layer)
                .border(1., t.edge)
                .radius(6.)
                .px(8.)
                .h(34.),
        )
        .child(
            row()
                .gap(7.)
                .child(button(
                    "import",
                    "Import URL",
                    Some(Icon::Import),
                    t,
                    s.ready() && !s.subscription.is_empty(),
                    true,
                    |s, _| s.import_field(),
                ))
                .child(button(
                    "choose-subscription",
                    "Choose file",
                    None,
                    t,
                    s.ready(),
                    false,
                    State::import_file,
                )),
        );
    page()
        .child(copy(t, "Proxy sources", H1, t.ink))
        .child(row().w_full().min_h(282.).gap(14.).child(left).child(right))
}
fn plan_section(
    s: &State,
    t: Tone,
    source: &crate::cli::Source,
    plan: &crate::allowance::Plan,
) -> El {
    let open = s.plan_details_for.as_deref() == Some(source.id.as_str());
    let id = source.id.clone();
    let not_reported = || t.lang.text("Not provided").to_owned();
    let format_b = |b: Option<u64>| b.map(telemetry::bytes).unwrap_or_else(not_reported);
    let remain = format_b(plan.remaining());
    let toggle = button(
        "plan-details",
        if open { "Hide plan" } else { "Plan details" },
        Some(if open { Icon::Up } else { Icon::Down }),
        t,
        true,
        false,
        move |s, _| {
            s.plan_details_for = if open { None } else { Some(id.clone()) };
        },
    );
    let mut area = col().key("source-plan").w_full().gap(6.).child(
        row()
            .center_y()
            .gap(7.)
            .child(copy(t, "Remaining", SMALL, t.muted))
            .child(txt(t, remain, EMPH, t.ink).grow(1.))
            .child(toggle),
    );
    if open {
        let id = source.id.clone();
        let field = |k: &str, value: String| {
            row()
                .w_full()
                .center_y()
                .gap(7.)
                .child(copy(t, k, SMALL, t.muted).w(95.))
                .child(txt(t, value, BODY, t.ink).grow(1.).min_w(0.).wrap())
        };
        let verified = plan.verified();
        area = area
            .child(field(
                "Total allowance",
                format_b(verified.then_some(plan.total_bytes).flatten()),
            ))
            .child(field(
                "Expires",
                crate::allowance::utc(verified.then_some(plan.expires_at_unix).flatten())
                    .unwrap_or_else(not_reported),
            ))
            .child(field(
                "Resets",
                crate::allowance::utc(verified.then_some(plan.resets_at_unix).flatten())
                    .unwrap_or_else(not_reported),
            ))
            .child(field(
                "Metadata read",
                crate::allowance::utc(plan.observed_at_unix).unwrap_or_else(not_reported),
            ))
            .child(
                copy(
                    t,
                    if plan.remaining().is_some()
                        && plan.remaining_basis.as_deref()
                            == Some("calculated_from_reported_fields")
                    {
                        "Remaining = provider total minus provider-reported usage."
                    } else {
                        "Only information supplied by this source is shown."
                    },
                    SMALL,
                    t.muted,
                )
                .wrap(),
            )
            .child(button(
                "import-plan",
                "Import plan metadata",
                Some(Icon::Import),
                t,
                s.ready(),
                false,
                move |s, tx| s.plan_dialog(tx, id.clone()),
            ));
    }
    area.child(line(t))
}

fn display_label(s: &str, limit: usize) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(limit).collect();
    if s.chars().count() > limit {
        out.push('…');
    }
    out
}
fn rule_tabs(s: &State, t: Tone) -> El {
    row()
        .w_full()
        .gap(7.)
        .child(button(
            "rules-apps",
            "Applications",
            Some(Icon::App),
            t,
            true,
            !s.domain_tab,
            |s, _| s.domain_tab = false,
        ))
        .child(button(
            "rules-domains",
            "Browser domains",
            Some(Icon::Rules),
            t,
            true,
            s.domain_tab,
            |s, _| browser_rules::open(s),
        ))
}
fn rules(s: &State, t: Tone) -> El {
    let mut p = page()
        .child(copy(t, "Split routing", H1, t.ink))
        .child(rule_tabs(s, t));
    if s.domain_tab {
        return p.child(browser_rules::view(s, t));
    }
    let checked = s.filter == AppFilter::Selected;
    p = p
        .child(workspace::local_proxy(s, t))
        .child(
            row().w_full().gap(8.).center_y()
                .child(button(
                    "filter-running", "Running", None, t, true, !checked,
                    |s, _| { s.filter = AppFilter::Running; },
                ))
                .child(button(
                    "filter-selected", "Saved rules", None, t, true, checked,
                    |s, _| { s.filter = AppFilter::Selected; },
                ))
                .child(el().grow(1.))
                .child(button(
                    "refresh-apps", "Refresh", Some(Icon::Sync), t, s.ready(), false,
                    |s, _| s.refresh(),
                ))
                .child(button(
                    "add-app", "Add app", Some(Icon::Plus), t, s.ready(), false, choose_app,
                )),
        )
        .child(
            row().w_full().gap(8.).center_y()
                .child(glyph(Icon::Search, 17., t.muted))
                .child(
                    text_input(&s.search, t.font(BODY))
                        .key("app-search")
                        .label(t.lang.text("Search applications"))
                        .color(t.ink)
                        .placeholder(t.lang.text("Search applications"), t.muted)
                        .on_edit(|s: &mut State| &mut s.search)
                        .grow(1.).min_w(0.).h(34.).px(8.).radius(5.)
                        .border(1., t.edge).fill(t.base),
                ),
        )
        .child(
            row().w_full().gap(14.).center_y()
                .child(copy(t, "Application", SMALL, t.muted).grow(1.).min_w(0.))
                .child(copy(t, "Saved rule", SMALL, t.muted).w(APP_RULE_WIDTH))
                .child(copy(t, "Current route", SMALL, t.muted).w(APP_STATUS_WIDTH)),
        )
        .child(line(t));
    let q = s.search.text.trim().to_lowercase();
    let mut list = col().w_full().gap(4.).key("application-list");
    let mut n = 0;
    for a in s.apps.iter().filter(|a| {
        (if checked { a.selected } else { a.running })
            && (q.is_empty()
                || app_name(a).to_lowercase().contains(&q)
                || a.path.to_lowercase().contains(&q))
    }) {
        if n == 72 {
            list = list.child(copy(t, "Search to narrow the application list.", SMALL, t.muted));
            break;
        }
        list = list.child(app_row(s, t, a));
        n += 1;
    }
    if n == 0 {
        let empty = if checked {
            "No saved app rules."
        } else if s.running_inventory == Some(false) {
            "Running apps could not be verified. You can still add an app."
        } else if s.running_inventory.is_none() {
            "Reading running apps…"
        } else {
            "No matching applications."
        };
        list = list.child(copy(t, empty, BODY, t.muted).wrap());
    }
    p.child(list)
}
fn choose_app(_: &mut State, tx: &mut Tx) {
    tx.open_file(
        FileDialogOptions {
            title: Locale::system().text("Select an application").into(),
            ..FileDialogOptions::default()
        },
        |s: &mut State, outcome, _| match outcome {
            Ok(Some(p)) => {
                if let Some(p) = p.to_str() {
                    s.select(p, true)
                } else {
                    s.message = "Cannot read this application path."
                }
            }
            Ok(None) => (),
            _ => s.message = "Could not open the application picker.",
        },
    );
}
fn app_name(a: &Application) -> String {
    if a.name.eq_ignore_ascii_case("ChatGPT.exe") && a.path.to_lowercase().contains("openai.codex_")
    {
        "Codex".into()
    } else {
        a.name.strip_suffix(".exe").unwrap_or(&a.name).to_owned()
    }
}
fn app_icon(name: &str) -> Icon {
    let n = name.to_lowercase();
    if ["edge", "firefox", "chrome", "browser"]
        .iter()
        .any(|s| n.contains(s))
    {
        Icon::Browser
    } else if n.contains("terminal") {
        Icon::Terminal
    } else if n.contains("obsidian") || n.contains("notes") {
        Icon::Editor
    } else {
        Icon::App
    }
}
const APP_RULE_WIDTH: f32 = 166.;
const APP_STATUS_WIDTH: f32 = 124.;

fn app_route_status(s: &State) -> (Icon, &'static str, &'static str) {
    match s.status.as_ref().filter(|r| r.ok && r.schema == Some(1)) {
        Some(r) if !r.running && matches!(r.mode.as_str(), "unavailable" | "app-routing") => (
            Icon::NotCaptured,
            "Not captured",
            "Slyne has not taken over this app. Its route outside Slyne is unknown.",
        ),
        _ => (
            Icon::More,
            "Not verified",
            "No connection has been verified for this app.",
        ),
    }
}

fn app_row(s: &State, t: Tone, a: &Application) -> El {
    let name = app_name(a);
    let parent = std::path::Path::new(&a.path)
        .parent().and_then(|p| p.file_name()).and_then(|p| p.to_str());
    let run_state = if a.running {
        "Running"
    } else if s.running_inventory == Some(true) {
        "Not seen running"
    } else {
        "Running state unknown"
    };
    let detail = match parent {
        Some(p) => format!("{} · {p}", t.lang.text(run_state)),
        None => t.lang.text(run_state).to_owned(),
    };
    let mut hash = DefaultHasher::new();
    a.path.hash(&mut hash);
    let hash = hash.finish();
    let path = a.path.clone();
    let rule = if a.selected {
        let remove_label = t.lang.text("Remove proxy rule");
        let mut remove = row()
            .key(format!("app-rule-remove-{hash:016x}"))
            .size(30., 32.)
            .center()
            .radius(5.)
            .role("button")
            .label(format!("{remove_label} · {name}"))
            .help(remove_label)
            .focusable(s.ready())
            .disabled(!s.ready())
            .focus_ring(2., 0., t.accent)
            .child(glyph(Icon::Close, 14., if s.ready() { t.muted } else { t.dim }));
        if s.ready() {
            remove = remove.hover(t.hover).on_press(move |s: &mut State| {
                if s.apps.iter().any(|a| crate::same_app_path(&a.path, &path) && a.selected) {
                    s.select(&path, false);
                }
            });
        }
        row().key("configured-app-rule").center_y().gap(2.).h(35.).px(8.)
            .radius(5.).fill(t.select)
            .child(glyph(Icon::Split, 14., t.accent))
            .child(copy(t, "Proxy rule", SMALL, t.ink))
            .child(remove)
    } else {
        button(
            &format!("app-rule-add-{hash:016x}"),
            "Add proxy rule", Some(Icon::Plus), t, s.ready(), false, move |s, _| {
                if s.apps.iter().any(|a| crate::same_app_path(&a.path, &path) && !a.selected) {
                    s.select(&path, true);
                }
            },
        )
        .label(format!("{} · {name}", t.lang.text("Add proxy rule")))
    };
    let (icon, actual, help) = app_route_status(s);
    row()
        .key(format!("app-{hash:016x}"))
        .w_full().min_h(52.).gap(14.).center_y()
        .child(
            row().grow(1.).min_w(0.).gap(10.).center_y()
                .child(icon_tile(app_icon(&name), 33., t, false))
                .child(
                    col().grow(1.).min_w(0.).gap(3.).help(a.path.clone())
                        .child(txt(t, name, EMPH, t.ink).truncate_fade())
                        .child(txt(t, detail, SMALL, t.muted).truncate_fade()),
                ),
        )
        .child(row().key("saved-app-rule-cell").w(APP_RULE_WIDTH).center_y().child(rule))
        .child(
            row().key("app-current-route").w(APP_STATUS_WIDTH).gap(6.).center_y()
                .help(t.lang.text(help))
                .child(glyph(icon, 15., t.muted))
                .child(copy(t, actual, SMALL, t.muted)),
        )
}

fn activity(s: &State, t: Tone, width: f32) -> El {
    let top = page()
        .child(copy(t, "Connections & logs", H1, t.ink))
        .child(
            row()
                .gap(7.)
                .child(button(
                    "activity-connections",
                    "Live connections",
                    Some(Icon::Activity),
                    t,
                    true,
                    !s.log_tab,
                    |s, _| s.open_activity_tab(false),
                ))
                .child(button(
                    "activity-logs",
                    "Logs",
                    Some(Icon::Logs),
                    t,
                    true,
                    s.log_tab,
                    |s, _| s.open_activity_tab(true),
                )),
        )
        .child(line(t));
    let status = match s.telemetry_state {
        Some(TelemetryState::Observed) => "Local Slyne listener only",
        Some(TelemetryState::NotEnabled) => "Engine diagnostics are not enabled.",
        Some(TelemetryState::Stopped) => "The local Slyne listener has stopped.",
        Some(TelemetryState::Unavailable) => "No verified local listener data.",
        None => "Waiting for local listener diagnostics.",
    };
    let top = top.child(
        row()
            .center_y()
            .gap(10.)
            .child(copy(t, status, SMALL, t.muted).grow(1.).wrap())
            .child(button(
                "refresh-diagnostics",
                "Refresh",
                Some(Icon::Sync),
                t,
                !s.telemetry_in_flight && !s.telemetry_scheduled,
                false,
                |s, _| s.poll_telemetry(),
            )),
    );
    if s.log_tab {
        let mut list = col()
            .gap(7.)
            .child(copy(t, "Engine samples", EMPH, t.ink))
            .child(copy(
                t,
                "Only recent redacted events, not historical logs.",
                SMALL,
                t.muted,
            ));
        if s.engine_log.is_empty() {
            list = list.child(copy(t, "No engine events sampled.", BODY, t.muted));
        }
        for event in s.engine_log.iter().rev() {
            let level = match event.level.as_str() {
                "info" => "Info",
                "warning" => "Warning",
                "error" => "Error",
                _ => "Unknown",
            };
            let description = match event.kind.as_str() {
                "tcp_route_observed" => "TCP route observed",
                "udp_route_observed" => "UDP route observed",
                _ => "Engine message redacted",
            };
            list = list.child(
                row()
                    .gap(8.)
                    .center_y()
                    .child(copy(t, level, SMALL, t.accent).w(70.))
                    .child(copy(t, description, BODY, t.ink)),
            );
        }
        list = list
            .child(line(t))
            .child(copy(t, "Desktop session", EMPH, t.ink));
        if s.log.is_empty() {
            list = list.child(copy(
                t,
                "No desktop events recorded in this session.",
                BODY,
                t.muted,
            ));
        }
        for event in s.log.iter().rev() {
            list = list.child(
                row()
                    .gap(8.)
                    .center_y()
                    .child(dot(t.dim))
                    .child(copy(t, event, SMALL, t.muted)),
            );
        }
        top.child(list)
    } else {
        let Some(traffic) = &s.traffic else {
            return top;
        };
        let top = if let Some(rates) = workspace::connection_rates(s, t, width) {
            top.child(rates)
        } else {
            top
        };
        let column = |label: &str| copy(t, label, SMALL, t.muted).grow(1.).min_w(0.);
        let mut table = col()
            .gap(9.)
            .child(
                row()
                    .w_full()
                    .gap(10.)
                    .child(column("Route"))
                    .child(column("Rule"))
                    .child(column("Uploaded"))
                    .child(column("Downloaded")),
            )
            .child(line(t));
        for connection in &traffic.connections {
            let route = match connection.route.as_str() {
                "direct" => "Direct",
                "upstream" => "Proxy",
                _ => "Unknown",
            };
            let rule = match connection.rule.as_str() {
                "domain" => "Domain",
                "domain_suffix" => "Domain suffix",
                "cidr" => "IP range",
                "geo" => "Region",
                "default" => "Default",
                _ => "Unknown",
            };
            table = table.child(
                row()
                    .w_full()
                    .gap(10.)
                    .child(copy(t, route, EMPH, t.ink).grow(1.).min_w(0.))
                    .child(copy(t, rule, BODY, t.muted).grow(1.).min_w(0.))
                    .child(
                        txt(t, telemetry::bytes(connection.upload_bytes), BODY, t.ink)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        txt(t, telemetry::bytes(connection.download_bytes), BODY, t.ink)
                            .grow(1.)
                            .min_w(0.),
                    ),
            );
        }
        if traffic.connection_count == Some(0) {
            table = table.child(copy(t, "No open connections in Slyne.", BODY, t.muted));
        }
        if let Some(count) = traffic
            .connection_count
            .filter(|count| *count > traffic.connections.len())
        {
            let cap = format!("{} / {count}", traffic.connections.len());
            table = table.child(txt(t, cap, SMALL, t.muted));
        }
        top.child(table)
    }
}

fn settings(s: &State, t: Tone) -> El {
    let content = match s.section {
        SettingsSection::Updates => super::updates_panel::view(s, t),
        _ => col()
            .gap(9.)
            .child(copy(t, "Local diagnostics", H2, t.ink))
            .child(button(
                "diagnostics-refresh",
                "Check status",
                Some(Icon::Sync),
                t,
                s.ready(),
                false,
                |s, _| s.refresh(),
            )),
    };
    page()
        .child(copy(t, "Settings", H1, t.ink))
        .child(
            row()
                .gap(7.)
                .child(button(
                    "settings-diagnostics",
                    "Diagnostics",
                    Some(Icon::Activity),
                    t,
                    true,
                    s.section != SettingsSection::Updates,
                    |s, _| s.section = SettingsSection::Diagnostics,
                ))
                .child(button(
                    "settings-updates",
                    "Updates",
                    None,
                    t,
                    true,
                    s.section == SettingsSection::Updates,
                    |s, _| s.section = SettingsSection::Updates,
                )),
        )
        .child(line(t))
        .child(content)
        .child(line(t))
        .child(
            row()
                .gap(9.)
                .center_y()
                .child(copy(t, "Language", EMPH, t.ink).grow(1.))
                .child(copy(t, "Follow system", SMALL, t.muted)),
        )
        .child(
            row()
                .gap(9.)
                .center_y()
                .child(copy(t, "Appearance", EMPH, t.ink).grow(1.))
                .child(copy(t, "Follow system", SMALL, t.muted)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn app_route_never_inherits_a_local_listener_or_global_running_status() {
        let mut s = State::default();
        s.status = Some(serde_json::from_value(serde_json::json!({
            "schema":1, "ok":true, "mode":"unavailable", "running":false,
            "local_listener":{"scope":"managed_loopback","host":"127.0.0.1","port":17891,
                "running":true, "state":"running", "app_capture":false, "tun":false,
                "session":"0123456789abcdef0123456789abcdef"}
        })).unwrap());
        assert!(s.status.as_ref().unwrap().local_listener.as_ref().unwrap().on());
        assert_eq!(app_route_status(&s).1, "Not captured");
        let r = s.status.as_mut().unwrap();
        r.mode = "app-routing".into();
        r.running = true;
        assert_eq!(app_route_status(&s).1, "Not verified");
        s.status = None;
        assert_eq!(app_route_status(&s).1, "Not verified");
    }

    #[test]
    fn first_split_controls_fit_and_routes_remain_accessible_at_small_and_normal_sizes() {
        for (width, height, dark, scale) in [(675., 480., true, 1.5), (1024., 680., false, 1.)] {
            let mut state = State::default();
            assert!(state.screen == Screen::Rules);
            crate::preview_fixture(&mut state, "unavailable", false, false);
            state.sources = Some(vec![]);
            let mut rt = rune::Runtime::new(state, view, (width, height), rune::Env::new(dark, scale));
            rt.set_languages(["zh-CN"]);
            rt.frame(0.);
            assert!(rt.find("nav-overview").is_none());
            assert!(rt.find("traffic-history").is_none());
            for key in ["split-add-source", "rules-domains", "nav-activity", "nav-settings"] {
                let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
                assert!(x > 0. && x < width && y > 0. && y < height, "{key} goes outside the window");
            }
            rt.key(rune::KeyEvent { key: rune::Key::Tab, mods: rune::Mods::default() });
            rt.frame(1. / 60.);
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("nav-rules") && e.focused));
            rt.click("split-add-source");
            assert!(rt.state.screen == Screen::Sources && rt.state.return_to_split_after_source);
            rt.click("cancel-source");
            assert!(rt.state.screen == Screen::Rules && !rt.state.return_to_split_after_source);
        }
    }

    // Use actual input and the first draw, not Runtime::click or settle after a switch:
    // that would hide a short-lived outgoing tree.
    #[test]
    fn routes_replace_visible_content_in_one_frame() {
        let pages = [
            (Screen::Nodes, "nav-nodes", "nodes-page"),
            (Screen::Sources, "nav-sources", "sources-page"),
            (Screen::Rules, "nav-rules", "rules-page"),
            (Screen::Activity, "nav-activity", "activity-page"),
            (Screen::Settings, "nav-settings", "settings-page"),
        ];
        for (from, _, old_key) in pages {
            for (to, navigation, new_key) in pages {
                if from == to {
                    continue;
                }
                let mut state = State::default();
                crate::preview_fixture(&mut state, "unavailable", false, false);
                state.screen = from;
                let mut rt = rune::Runtime::new(state, view, (1024., 680.), rune::Env::new(true, 1.));
                rt.set_languages(["zh-CN"]);
                rt.frame(0.);
                let (x, y) = rt.find(navigation).expect("navigation target");
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(1. / 60.);
                assert!(rt.state.screen == to, "{old_key} -> {new_key}: not dispatched");
                assert!(rt.find(old_key).is_none(), "{old_key} is still actionable");
                let elements = rt.elements();
                assert!(!elements.iter().any(|e| e.exiting && e.text.is_some() && e.opacity > 0.01),
                    "{old_key} -> {new_key}: outgoing text is still drawn");
                assert!(elements.iter().any(|e| e.key.as_deref() == Some(new_key)
                    && !e.exiting && e.opacity >= 0.999),
                    "{old_key} -> {new_key}: destination was not drawn whole");
            }
        }
    }

    #[test]
    fn switching_by_keyboard_releases_the_old_scroll_and_controls() {
        let mut state = State::default();
        crate::preview_fixture(&mut state, "unavailable", false, false);
        state.screen = Screen::Nodes;
        state.sources = Some(vec![crate::cli::Source {
            id: "local".into(), label: "Local".into(), allowance: None,
            nodes: (0..30).map(|i| crate::cli::Node {
                id: format!("{i}"), label: format!("Test {i}"),
            }).collect(),
        }]);
        let mut rt = rune::Runtime::new(state, view, (1024., 680.), rune::Env::new(true, 1.));
        rt.set_languages(["en-US"]);
        rt.frame(0.);
        rt.click("node-search");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("node-search") && e.focused));
        let (x, y) = rt.find("nodes-page").expect("node scrollport");
        assert!(rt.scroll_max_f64("nodes-page").unwrap().1 > 0.);
        rt.wheel(x, y, -128.);
        for _ in 0..20 { rt.frame(1. / 60.); }
        assert!(rt.scroll_offset_f64("nodes-page").unwrap().1 > 0.);
        rt.focus_by_role_in("main-navigation", "button", "Settings");
        let space = rune::KeyEvent { key: rune::Key::Text(" ".into()), mods: Default::default() };
        rt.key(space.clone());
        rt.frame(1. / 60.);
        rt.key_up(space);
        rt.frame(1. / 60.);
        assert!(rt.state.screen == Screen::Settings);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("nav-settings") && e.focused));
        assert!(rt.find("node-filter-menu").is_none());
        assert!(rt.find("node-search").is_none());
        assert!(rt.find("nodes-page").is_none());
        assert!(rt.find("settings-page").is_some());
        rt.click("nav-nodes");
        rt.click("node-filter-menu");
        assert!(rt.state.node_filter_open);
        assert!(rt.find("source-filter-options").is_some());
    }

    #[cfg(target_os = "windows")]
    fn many_nodes() -> rune::Runtime<State> {
        let mut state = State::default();
        crate::preview_fixture(&mut state, "unavailable", false, false);
        state.screen = Screen::Nodes;
        state.sources = Some(
            ["alpha", "beta"]
                .into_iter()
                .map(|id| crate::cli::Source {
                    id: id.into(),
                    label: id.into(),
                    allowance: None,
                    nodes: (0..64)
                        .map(|i| crate::cli::Node {
                            id: format!("{i:032x}"),
                            label: format!("Shared name {i}"),
                        })
                        .collect(),
                })
                .collect(),
        );
        let mut rt = rune::Runtime::new(state, view, (1024., 680.), rune::Env::new(true, 1.));
        rt.set_languages(["en-US"]);
        rt.frame(0.);
        rt
    }

    #[cfg(target_os = "windows")]
    fn focused_control(rt: &rune::Runtime<State>) -> Option<String> {
        rt.elements()
            .into_iter()
            .find(|e| e.focused)
            .and_then(|e| e.key)
    }

    #[cfg(target_os = "windows")]
    fn next_tab(rt: &mut rune::Runtime<State>, shift: bool) -> Option<String> {
        rt.key(rune::KeyEvent {
            key: rune::Key::Tab,
            mods: rune::Mods {
                shift,
                ..Default::default()
            },
        });
        rt.frame(1. / 60.);
        focused_control(rt)
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windowed_nodes_preserve_tab_order_across_providers() {
        let mut rt = many_nodes();
        let mounted = rt
            .elements()
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|key| key.starts_with("row-node-")))
            .count();
        assert!((1..48).contains(&mounted));
        rt.update(|_, tx| tx.focus("node-filter-menu", true));
        rt.frame(0.);

        let expected: Vec<_> = ["alpha", "beta"]
            .into_iter()
            .flat_map(|id| (0..64).map(move |i| format!("node-{id}-{i:032x}")))
            .collect();
        for key in &expected {
            assert_eq!(next_tab(&mut rt, false).as_deref(), Some(key.as_str()));
        }
        for key in expected.iter().rev().skip(1) {
            assert_eq!(next_tab(&mut rt, true).as_deref(), Some(key.as_str()));
        }
        assert_eq!(next_tab(&mut rt, true).as_deref(), Some("node-filter-menu"));

        // An update can disable every row button. Tab must skip the disabled list, not
        // search it row by row or get stuck at a group stop.
        rt.update(|s, _| s.busy = true);
        rt.frame(0.);
        assert_eq!(next_tab(&mut rt, false).as_deref(), Some("nav-rules"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn active_accessibility_can_reach_previously_unmounted_nodes() {
        let mut rt = many_nodes();
        let first = format!("node-alpha-{:032x}", 0);
        let last = format!("node-beta-{:032x}", 63);
        assert!(rt.find(&last).is_none());
        rt.update(|_, tx| tx.focus(first.as_str(), true));
        rt.frame(0.);
        let offset = rt.scroll_offset_f64("nodes-page");
        rune::a11y::tree::activate(&mut rt.core_mut().semantic_host(), "Slyne test");
        rt.frame(0.);
        assert_eq!(focused_control(&rt).as_ref(), Some(&first));
        assert_eq!(rt.scroll_offset_f64("nodes-page"), offset);
        let tree = rt.accessibility_tree();
        assert!(tree.nodes.iter().any(|(_, node)| node.author_id() == Some(last.as_str())));
        assert!(rt.accessibility_action(&last, rune::a11y::Action::Focus, None));
        rt.frame(0.);
        assert_eq!(focused_control(&rt).as_ref(), Some(&last));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_typography_follows_locale_without_changing_requested_sizes() {
        for (locale, family) in [
            (Locale::English, "Segoe UI, Inter"),
            (
                Locale::SimplifiedChinese,
                "Microsoft YaHei UI, Segoe UI, Inter, Malgun Gothic",
            ),
        ] {
            let tone = Tone::new(false, locale);
            for (style, weight) in [(SMALL, 400.), (BODY, 400.), (EMPH, 700.), (H1, 700.)] {
                let actual = tone.font(style);
                assert_eq!(actual.family, rune::Family::Named(family));
                assert_eq!(actual.weight, weight);
                assert_eq!(actual.size, style.size);
                assert_eq!(actual.line_px(), style.line_px());
            }
            assert_eq!(tone.font(BODY.mono()), BODY.mono());
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn installed_windows_fonts_render_mixed_script_node_names() {
        let Some(windows) = std::env::var_os("WINDIR") else {
            return;
        };
        let fonts = std::path::PathBuf::from(windows).join("Fonts");
        // Some minimal Windows images don't include the optional East Asian faces.
        if !["msyh.ttc", "msyhbd.ttc", "malgun.ttf", "malgunbd.ttf"]
            .iter()
            .all(|face| fonts.join(face).is_file())
        {
            return;
        }
        let mut shaper =
            rune::text::TextSystem::with_config(rune::text::FontConfig::new().language("zh-Hans"));
        if !shaper.system_fonts_allowed() {
            return;
        }
        let tone = Tone::new(false, Locale::SimplifiedChinese);
        for style in [BODY, H1] {
            let layout = shaper.layout_rich(
                "Slyne 节点 · Zürich · 香港 台灣 한글",
                &[],
                tone.font(style),
                1.25,
                None,
            );
            let mut glyphs = layout
                .lines()
                .flat_map(|line| line.glyph_runs())
                .flat_map(|run| run.glyphs());
            assert!(glyphs.next().is_some_and(|glyph| glyph.id != 0));
            assert!(glyphs.all(|glyph| glyph.id != 0));
        }
    }

    #[test]
    fn view_tracks_rune_os_appearance_and_language() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut rt = rune::Runtime::new(
            seen.clone(),
            |seen: &Rc<RefCell<Vec<_>>>, cx| {
                let tone = Tone::system(cx);
                seen.borrow_mut().push((tone.lang, tone.base));
                el()
            },
            (900.0, 620.0),
            rune::Env::default(),
        );
        rt.set_languages(["zh-CN", "en-US"]);
        rt.set_system_dark(false);
        rt.frame(0.0);
        rt.set_languages(["en-US", "zh-CN"]);
        rt.set_system_dark(true);
        rt.frame(0.1);
        assert_eq!(
            *seen.borrow(),
            [
                (
                    Locale::SimplifiedChinese,
                    Tone::new(false, Locale::SimplifiedChinese).base
                ),
                (Locale::English, Tone::new(true, Locale::English).base),
            ]
        );
    }
}
