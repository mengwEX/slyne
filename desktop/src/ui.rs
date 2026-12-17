use super::{AppFilter, Application, Call, Job, Screen, SettingsSection, State, brand};
use crate::icons::{Icon, glyph};
use crate::locale::Locale;
use crate::telemetry::{self, State as TelemetryState};
use rune::{
    Color, Cx, El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, row, secret_input, text,
    text_input,
};
use std::hash::{DefaultHasher, Hash, Hasher};

const H1: TextStyle = TextStyle::new(26., 670.);
const H2: TextStyle = TextStyle::new(17., 650.);
const BODY: TextStyle = TextStyle::new(13., 470.);
const EMPH: TextStyle = TextStyle::new(13., 630.);
const SMALL: TextStyle = TextStyle::new(11.5, 490.);
const RATE: TextStyle = TextStyle::new(25., 580.);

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
    fn new(dark: bool, lang: Locale) -> Self {
        let c = Color::srgba;
        if dark {
            Self {
                lang,
                base: c(0x18202eff),
                rail: c(0x111827ff),
                layer: c(0x202b3cff),
                edge: c(0x35435aff),
                hover: c(0x2c3b55ff),
                ink: c(0xf0f5ffff),
                muted: c(0xb5c2d7ff),
                accent: c(0xa4bafdff),
                select: c(0x273856ff),
                dim: c(0x7c8aa3ff),
            }
        } else {
            Self {
                lang,
                base: c(0xf6f8fcff),
                rail: c(0xe8edf7ff),
                layer: c(0xeaf0faff),
                edge: c(0xcfd9ebff),
                hover: c(0xdde7fbff),
                ink: c(0x202d45ff),
                muted: c(0x556580ff),
                accent: c(0x3d5eaeff),
                select: c(0xd9e5ffff),
                dim: c(0x687c9fff),
            }
        }
    }
}
fn txt(s: impl Into<String>, style: TextStyle, c: Color) -> El {
    text(s.into()).font(style).color(c)
}
fn copy(t: Tone, source: &str, style: TextStyle, c: Color) -> El {
    txt(t.lang.text(source), style, c)
}
fn line(t: Tone) -> El {
    el().w_full().h(1.).fill(t.edge)
}
fn dot(t: Color) -> El {
    el().size(7., 7.).radius(3.5).fill(t)
}
fn button(
    key: &str,
    label: &str,
    icon: Option<Icon>,
    t: Tone,
    enabled: bool,
    emph: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let label = t.lang.text(label);
    let fg = if enabled { t.ink } else { t.dim };
    let mut btn = row()
        .key(key.to_owned())
        .w_fit()
        .h(35.)
        .px(11.)
        .gap(7.)
        .center()
        .radius(7.)
        .role("button")
        .label(label.to_owned())
        .focusable(enabled)
        .disabled(!enabled)
        .fill(if emph && enabled { t.select } else { t.base })
        .border(1., t.edge)
        .focus_ring(2., 2., t.accent);
    if let Some(i) = icon {
        btn = btn.child(glyph(i, 15., fg));
    }
    btn = btn.child(txt(label, EMPH, fg));
    if enabled {
        btn.hover(t.hover).on_press(f)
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
        .radius(7.)
        .role("button")
        .label(label.to_owned())
        .checked(current)
        .focusable(true)
        .focus_ring(2., 0., t.accent)
        .fill(if current { t.select } else { t.rail })
        .hover(t.hover)
        .child(glyph(icon, 18., if current { t.accent } else { t.muted }));
    if !compact {
        item = item.child(txt(label, EMPH, if current { t.ink } else { t.muted }));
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
        identity = identity.child(copy(t, "Relay RS", H2, t.ink));
    }
    col()
        .key("main-navigation")
        .w(if compact { 66. } else { 183. })
        .h_full()
        .padding(12.)
        .gap(7.)
        .fill(t.rail)
        .child(identity)
        .child(nav_item(
            "nav-overview",
            "Overview",
            Icon::Overview,
            Screen::Overview,
            s,
            t,
            compact,
        ))
        .child(nav_item(
            "nav-sources",
            "Sources & nodes",
            Icon::Sources,
            Screen::Sources,
            s,
            t,
            compact,
        ))
        .child(nav_item(
            "nav-rules",
            "Rules",
            Icon::Rules,
            Screen::Rules,
            s,
            t,
            compact,
        ))
        .child(nav_item(
            "nav-activity",
            "Activity",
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
    let compact = cx.window_size().0 < 805.;
    let workspace = match s.screen {
        Screen::Overview => overview(s, t),
        Screen::Sources => sources(s, t),
        Screen::Rules => rules(s, t),
        Screen::Activity => activity(s, t),
        Screen::Settings => settings(s, t),
    };
    let mut body = col()
        .key("workspace")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .padding(if compact { 21. } else { 29. })
        .gap(13.)
        .child(workspace.scroll(ScrollSpec::default()).min_h(0.).grow(1.));
    if !s.message.is_empty() {
        body = body
            .child(line(t))
            .child(copy(t, s.message, SMALL, t.muted).wrap());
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

fn page() -> El {
    col().w_full().gap(17.).min_w(0.)
}
fn overview(s: &State, t: Tone) -> El {
    let status = live(s);
    let on = status == Live::On;
    let (name, hint) = match status {
        Live::On => ("Routing on", "Relay is accepting eligible new connections."),
        Live::Off => ("Routing off", "No traffic is being routed through Relay."),
        Live::Unavailable => (
            "App routing unavailable",
            "This build does not take over app traffic.",
        ),
        Live::Reading => ("Checking Relay", "Waiting for the local companion."),
        Live::Unknown => (
            "Status unknown",
            "Relay could not verify the routing service.",
        ),
    };
    let mut header = row()
        .w_full()
        .gap(10.)
        .center_y()
        .justify_between()
        .child(copy(t, "Overview", H1, t.ink))
        .child(
            row()
                .gap(7.)
                .center_y()
                .h(29.)
                .px(9.)
                .radius(5.)
                .fill(t.layer)
                .child(dot(if on { t.accent } else { t.dim }))
                .child(copy(t, name, SMALL, t.muted)),
        );
    header = header.key("overview-header");
    let action = if on {
        button(
            "power",
            "Stop routing",
            Some(Icon::Stop),
            t,
            s.ready(),
            true,
            |s, _| s.dispatch(Job::Stop, Call::plain("stop")),
        )
    } else if status == Live::Off && has_profile(s) {
        button(
            "power",
            "Start routing",
            Some(Icon::Play),
            t,
            s.ready(),
            true,
            |s, _| s.dispatch(Job::Start, Call::plain("start")),
        )
    } else if !has_profile(s) {
        button(
            "setup-source",
            "Set up a source",
            Some(Icon::Plus),
            t,
            true,
            true,
            |s, _| s.open_screen(Screen::Sources),
        )
    } else {
        button(
            "inspect-status",
            "Check status",
            Some(Icon::Sync),
            t,
            s.ready(),
            false,
            |s, _| s.refresh(),
        )
    };
    let route = col()
        .key("route-status")
        .w_full()
        .gap(12.)
        .padding(16.)
        .radius(10.)
        .fill(t.layer)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(copy(t, "Route", H2, t.ink))
                .child(action),
        )
        .child(
            row()
                .w_full()
                .h(108.)
                .gap(7.)
                .center_y()
                .child(route_point(
                    t,
                    Icon::Screen,
                    "This device",
                    "App rules",
                    false,
                ))
                .child(rail(t, on))
                .child(route_point(
                    t,
                    Icon::Split,
                    "Relay",
                    if on {
                        "Engine ready"
                    } else if s.traffic.is_some() {
                        "Local listener observed"
                    } else {
                        "Not routing"
                    },
                    true,
                ))
                .child(rail(t, false))
                .child(route_point(
                    t,
                    Icon::Node,
                    "Proxy exit",
                    if has_profile(s) {
                        "Not verified"
                    } else {
                        "No source"
                    },
                    false,
                )),
        )
        .child(copy(t, hint, SMALL, t.muted).wrap());
    let meter = |ico: Icon, label: &str, value: Option<u64>| {
        row()
            .grow(1.)
            .min_w(0.)
            .gap(10.)
            .center_y()
            .padding(8.)
            .child(icon_tile(ico, 31., t, false))
            .child(
                col()
                    .gap(2.)
                    .child(copy(t, label, SMALL, t.muted))
                    .child(txt(
                        value
                            .map(|v| format!("{}/s", telemetry::bytes(v)))
                            .unwrap_or_else(|| "—".into()),
                        RATE,
                        t.ink,
                    )),
            )
    };
    let transfer = col()
        .w_full()
        .gap(9.)
        .child(copy(t, "Transfer", H2, t.ink))
        .child(line(t))
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(meter(
                    Icon::Down,
                    "Download",
                    s.traffic
                        .as_ref()
                        .and_then(|r| r.rate.as_ref())
                        .map(|r| r.download_bps),
                ))
                .child(meter(
                    Icon::Up,
                    "Upload",
                    s.traffic
                        .as_ref()
                        .and_then(|r| r.rate.as_ref())
                        .map(|r| r.upload_bps),
                )),
        );
    let connections = row()
        .w_full()
        .gap(8.)
        .center_y()
        .justify_between()
        .child(
            row()
                .gap(9.)
                .center_y()
                .child(icon_tile(Icon::Activity, 33., t, false))
                .child(copy(t, "Live connections", EMPH, t.ink)),
        )
        .child(button(
            "open-activity",
            "View activity",
            Some(Icon::Arrow),
            t,
            true,
            false,
            |s, _| s.open_screen(Screen::Activity),
        ));
    page()
        .child(header)
        .child(route)
        .child(transfer)
        .child(line(t))
        .child(connections)
}
fn route_point(t: Tone, icon: Icon, label: &str, value: &str, central: bool) -> El {
    col()
        .w(111.)
        .h_full()
        .center()
        .gap(5.)
        .child(icon_tile(icon, 44., t, central))
        .child(copy(t, label, EMPH, t.ink))
        .child(copy(t, value, SMALL, t.muted))
}
fn rail(t: Tone, on: bool) -> El {
    let accent = if on { t.accent } else { t.dim };
    let dash = || el().w(5.).h(1.).fill(accent);
    if on {
        el().grow(1.).h(2.).fill(accent)
    } else {
        row()
            .grow(1.)
            .min_w(22.)
            .gap(5.)
            .center()
            .child(dash())
            .child(dash())
            .child(dash())
    }
}

fn sources(s: &State, t: Tone) -> El {
    if let Some(sources) = &s.sources {
        return provider_sources(s, t, sources);
    }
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
            secret_input(&s.subscription, BODY)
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
        .child(copy(t, "Sources & nodes", H1, t.ink))
        .child(row().w_full().min_h(282.).gap(14.).child(left).child(right))
}
fn provider_sources(s: &State, t: Tone, sources: &[crate::cli::Source]) -> El {
    let focused = s
        .source_focus
        .as_ref()
        .and_then(|id| sources.iter().find(|a| &a.id == id))
        .or_else(|| {
            s.source_selection
                .as_ref()
                .and_then(|sel| sources.iter().find(|a| a.id == sel.source_id))
        })
        .or_else(|| sources.first());
    let mut list = col()
        .w(166.)
        .min_w(146.)
        .gap(6.)
        .px(9.)
        .py(10.)
        .fill(t.rail)
        .radius(8.)
        .child(copy(t, "Sources", EMPH, t.ink))
        .child(button(
            "new-source",
            "Add source",
            Some(Icon::Import),
            t,
            s.ready(),
            false,
            |s, _| {
                s.source_form = true;
                s.source_label = rune::TextEdit::new("");
            },
        ));
    for source in sources {
        let id = source.id.clone();
        let current = !s.source_form && focused.is_some_and(|f| f.id == id);
        list = list.child(
            row()
                .key(format!("source-{id}"))
                .w_full()
                .h(34.)
                .px(7.)
                .gap(6.)
                .center_y()
                .radius(6.)
                .role("button")
                .label(source.label.clone())
                .checked(current)
                .focusable(!s.busy)
                .focus_ring(2., 0., t.accent)
                .fill(if current { t.select } else { t.rail })
                .hover(t.hover)
                .child(glyph(
                    Icon::Sources,
                    15.,
                    if current { t.accent } else { t.muted },
                ))
                .child(txt(display_label(&source.label, 16), EMPH, t.ink).min_w(0.))
                .on_press(move |s: &mut State| {
                    if !s.busy {
                        s.source_focus = Some(id.clone());
                        s.source_form = false;
                    }
                }),
        );
    }
    let mut detail = col().grow(1.).min_w(0.).gap(10.);
    if s.source_form || sources.is_empty() {
        detail = detail
            .child(copy(t, "Add a source", H2, t.ink))
            .child(line(t))
            .child(
                copy(
                    t,
                    "Name this source, then choose its subscription file.",
                    BODY,
                    t.muted,
                )
                .wrap(),
            )
            .child(
                text_input(&s.source_label, BODY)
                    .key("source-label")
                    .label(t.lang.text("Source name"))
                    .color(t.ink)
                    .placeholder(t.lang.text("Source name"), t.muted)
                    .on_edit(|s: &mut State| &mut s.source_label)
                    .h(34.)
                    .px(8.)
                    .fill(t.layer)
                    .border(1., t.edge)
                    .radius(6.),
            )
            .child(button(
                "source-file-add",
                "Choose file",
                Some(Icon::Import),
                t,
                s.ready() && crate::valid_source_label(s.source_label.text.trim()),
                true,
                |s, tx| s.source_dialog(tx, None),
            ));
    } else if let Some(f) = focused {
        let id = f.id.clone();
        detail = detail
            .child(
                row()
                    .gap(8.)
                    .center_y()
                    .child(icon_tile(Icon::Node, 34., t, false))
                    .child(txt(display_label(&f.label, 45), H2, t.ink).grow(1.).wrap())
                    .child(button(
                        "refresh-source-file",
                        "Replace file",
                        Some(Icon::Import),
                        t,
                        s.ready(),
                        false,
                        move |s, tx| s.source_dialog(tx, Some(id.clone())),
                    )),
            )
            .child(line(t));
        if let Some(plan) = &f.allowance {
            detail = detail.child(plan_section(s, t, f, plan));
        }
        detail = detail.child(copy(
            t,
            "Preferred exit · saved, not applied",
            SMALL,
            t.muted,
        ));
        if f.nodes.is_empty() {
            detail =
                detail.child(copy(t, "No supported nodes in this source.", BODY, t.muted).wrap());
        }
        if s.source_selection
            .as_ref()
            .is_some_and(|current| current.source_id == f.id && current.state == "missing")
        {
            detail = detail.child(
                copy(
                    t,
                    "The saved node is missing. Choose another node.",
                    BODY,
                    t.muted,
                )
                .wrap(),
            );
        }
        for node in &f.nodes {
            let source_id = f.id.clone();
            let node_id = node.id.clone();
            let selected = s.source_selection.as_ref().is_some_and(|current| {
                current.source_id == source_id
                    && current.node_id == node_id
                    && current.state == "available"
            });
            let key = format!("node-{source_id}-{node_id}");
            let select = button(
                &key,
                if selected { "Preferred" } else { "Select" },
                None,
                t,
                s.ready() && !selected,
                false,
                move |s, _| s.select_node(&source_id, &node_id),
            );
            detail = detail.child(
                row()
                    .gap(7.)
                    .center_y()
                    .min_h(40.)
                    .child(glyph(
                        Icon::Node,
                        17.,
                        if selected { t.accent } else { t.muted },
                    ))
                    .child(
                        txt(display_label(&node.label, 60), EMPH, t.ink)
                            .grow(1.)
                            .wrap(),
                    )
                    .child(select),
            );
        }
    }
    page()
        .child(
            row()
                .center_y()
                .gap(8.)
                .child(copy(t, "Sources & nodes", H1, t.ink).grow(1.))
                .child(button(
                    "refresh-sources",
                    "Refresh",
                    None,
                    t,
                    s.ready(),
                    false,
                    |s, _| {
                        s.dispatch(Job::Sources, Call::plain("sources"));
                    },
                )),
        )
        .child(
            row()
                .w_full()
                .min_h(282.)
                .gap(14.)
                .child(list)
                .child(detail),
        )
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
        Some(Icon::Node),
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
            .child(txt(remain, EMPH, t.ink).grow(1.))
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
                .child(txt(value, BODY, t.ink).grow(1.).min_w(0.).wrap())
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
                "Imported",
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
            "Domain rules",
            Some(Icon::Rules),
            t,
            true,
            s.domain_tab,
            |s, _| s.domain_tab = true,
        ))
}
fn rules(s: &State, t: Tone) -> El {
    let mut p = page()
        .child(copy(t, "Rules", H1, t.ink))
        .child(rule_tabs(s, t));
    if s.domain_tab {
        let clause = |i: Icon, word: &str| {
            row()
                .h(43.)
                .gap(7.)
                .px(8.)
                .center_y()
                .fill(t.layer)
                .radius(6.)
                .child(glyph(i, 17., t.accent))
                .child(copy(t, word, SMALL, t.ink))
        };
        return p
            .child(
                row()
                    .w_full()
                    .gap(6.)
                    .center_y()
                    .child(clause(Icon::App, "App"))
                    .child(copy(t, "+", BODY, t.muted))
                    .child(clause(Icon::Rules, "Domain"))
                    .child(glyph(Icon::Arrow, 16., t.muted))
                    .child(clause(Icon::Split, "Route")),
            )
            .child(
                copy(
                    t,
                    "Combined application and domain rules are unavailable in this build.",
                    BODY,
                    t.muted,
                )
                .wrap(),
            );
    }
    let selected = s.filter == AppFilter::Selected;
    let q = s.search.text.trim().to_lowercase();
    p = p
        .child(
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .child(glyph(Icon::Search, 18., t.muted))
                .child(
                    text_input(&s.search, BODY)
                        .key("app-search")
                        .label(t.lang.text("Search applications"))
                        .color(t.ink)
                        .placeholder(t.lang.text("Search applications"), t.muted)
                        .on_edit(|s: &mut State| &mut s.search)
                        .grow(1.)
                        .min_w(0.)
                        .h(35.)
                        .px(8.)
                        .radius(7.)
                        .border(1., t.edge)
                        .fill(t.layer),
                )
                .child(button(
                    "add-app",
                    "Add app",
                    Some(Icon::Plus),
                    t,
                    s.ready(),
                    true,
                    choose_app,
                )),
        )
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(button(
                    "filter-selected",
                    "Selected",
                    None,
                    t,
                    true,
                    selected,
                    |s, _| s.filter = AppFilter::Selected,
                ))
                .child(button(
                    "filter-running",
                    "Running",
                    None,
                    t,
                    true,
                    !selected,
                    |s, _| {
                        s.filter = AppFilter::Running;
                        if s.ready() && !s.render_fixture {
                            s.refresh()
                        }
                    },
                )),
        )
        .child(line(t));
    let mut list = col().w_full().gap(3.).key("application-list");
    let mut n = 0;
    for a in s.apps.iter().filter(|a| {
        (if selected { a.selected } else { a.running })
            && (q.is_empty()
                || app_name(a).to_lowercase().contains(&q)
                || a.name.to_lowercase().contains(&q))
    }) {
        list = list.child(app_row(s, t, a));
        n += 1;
    }
    if n == 0 {
        list = list.child(copy(t, "No matching applications.", SMALL, t.muted));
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
fn app_row(s: &State, t: Tone, a: &Application) -> El {
    let name = app_name(a);
    let path = a.path.clone();
    let selected = a.selected;
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    let item = row()
        .key(format!("app-{:016x}", hash.finish()))
        .role("checkbox")
        .label(name.clone())
        .checked(selected)
        .focusable(s.ready())
        .disabled(!s.ready())
        .focus_ring(2., 0., t.accent)
        .w_full()
        .h(42.)
        .px(5.)
        .gap(10.)
        .center_y()
        .radius(7.)
        .child(icon_tile(app_icon(&name), 30., t, false))
        .child(txt(name, EMPH, t.ink).min_w(0.).grow(1.).truncate_fade())
        .child(copy(
            t,
            if a.running { "Running" } else { "Not running" },
            SMALL,
            t.muted,
        ))
        .child(
            row()
                .size(22., 22.)
                .center()
                .radius(5.)
                .border(1., t.edge)
                .fill(if selected { t.select } else { t.base })
                .child(if selected {
                    glyph(Icon::Check, 13., t.accent)
                } else {
                    el()
                }),
        );
    if s.ready() {
        item.hover(t.hover)
            .on_press(move |s: &mut State| s.select(&path, !selected))
    } else {
        item
    }
}
fn activity(s: &State, t: Tone) -> El {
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
        Some(TelemetryState::Observed) => "Local Relay listener only",
        Some(TelemetryState::NotEnabled) => "Engine diagnostics are not enabled.",
        Some(TelemetryState::Stopped) => "The local Relay listener has stopped.",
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
                        txt(telemetry::bytes(connection.upload_bytes), BODY, t.ink)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        txt(telemetry::bytes(connection.download_bytes), BODY, t.ink)
                            .grow(1.)
                            .min_w(0.),
                    ),
            );
        }
        if traffic.connection_count == Some(0) {
            table = table.child(copy(t, "No open connections in Relay.", BODY, t.muted));
        }
        if let Some(count) = traffic
            .connection_count
            .filter(|count| *count > traffic.connections.len())
        {
            let cap = format!("{} / {count}", traffic.connections.len());
            table = table.child(txt(cap, SMALL, t.muted));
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
