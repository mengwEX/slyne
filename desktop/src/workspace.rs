//! Conceived around three common jobs: change exit, maintain a source, diagnose one listener.
//! No synthetic traffic history or endpoint/port guesses. User names are never localized.
use super::*;
use crate::cli::{Node, Source};
use rune::{LineCap, Shape};
use std::{
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) fn choice(s: &State) -> Option<(&Source, &Node)> {
    let sel = s.source_selection.as_ref()?;
    if sel.state != "available" {
        return None;
    }
    let src = s.sources.as_ref()?.iter().find(|a| a.id == sel.source_id)?;
    Some((src, src.nodes.iter().find(|n| n.id == sel.node_id)?))
}
fn source_notice(s: &State, t: Tone) -> Option<&'static str> {
    if s.source_selection
        .as_ref()
        .is_some_and(|p| p.state == "missing")
    {
        return Some(t.lang.text("Saved node no longer in source"));
    }
    let plan = choice(s)?.0.allowance.as_ref()?;
    if !plan.verified() {
        return None;
    }
    if plan.remaining() == Some(0) {
        return Some(t.lang.text("Source reports no remaining data"));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    if plan.expires_at_unix.is_some_and(|d| d > 0 && d <= now) {
        return Some(t.lang.text("Source reports this plan has expired"));
    }
    None
}
pub(super) fn context(s: &State, t: Tone) -> El {
    let state = match live(s) {
        Live::On => "App routing on",
        Live::Off => "App routing off",
        Live::Reading => "Checking app routing",
        Live::Unknown => "App routing unverified",
        Live::Unavailable => "App capture unavailable",
    };
    let current = choice(s)
        .map(|(src, n)| {
            format!(
                "{} · {}",
                display_label(&n.label, 24),
                display_label(&src.label, 22)
            )
        })
        .unwrap_or_else(|| {
            t.lang
                .text(
                    if s.source_selection
                        .as_ref()
                        .is_some_and(|v| v.state == "missing")
                    {
                        "Saved node missing"
                    } else {
                        "Choose an exit"
                    },
                )
                .into()
        });
    row()
        .key("access-status")
        .w_full()
        .h(39.)
        .center_y()
        .gap(8.)
        .child(glyph(Icon::Split, 16., t.muted))
        .child(copy(t, state, SMALL, t.muted))
        .child(el().grow(1.))
        .child(copy(t, "Saved exit", SMALL, t.muted))
        .child(
            row()
                .key("global-exit")
                .h(31.)
                .px(8.)
                .gap(7.)
                .center_y()
                .role("button")
                .label(t.lang.text("Choose an exit"))
                .focusable(true)
                .focus_ring(2., 0., t.accent)
                .hover(t.hover)
                .radius(4.)
                .child(txt(t, current, EMPH, t.ink))
                .child(glyph(Icon::Arrow, 15., t.muted))
                .on_press(|s: &mut State| s.open_screen(Screen::Nodes)),
        )
}
fn header(t: Tone, title: &str, action: El) -> El {
    row()
        .w_full()
        .min_h(37.)
        .gap(10.)
        .center_y()
        .child(copy(t, title, H1, t.ink).grow(1.).min_w(0.))
        .child(action)
}
fn new_source(s: &State, t: Tone) -> El {
    button(
        "new-source",
        "Add source",
        Some(Icon::Plus),
        t,
        s.ready(),
        true,
        |s, _| {
            super::provider_flow::clear_input(s);
            s.source_form = true;
            s.source_label = rune::TextEdit::new("");
            s.open_screen(Screen::Sources);
        },
    )
}
fn source_form(s: &State, t: Tone) -> El {
    let form = col()
        .key("source-add-form")
        .w_full()
        .gap(12.)
        .child(copy(t, "Add a source", H2, t.ink))
        .child(
            copy(
                t,
                if s.provider
                    .caps
                    .is_some_and(|c| c.https_import && c.address_stored == Some(false))
                {
                    "Use a subscription address or choose a local file."
                } else {
                    "Name this source, then choose its subscription file."
                },
                BODY,
                t.muted,
            )
            .wrap(),
        )
        .child(
            text_input(&s.source_label, t.font(BODY))
                .key("source-label")
                .label(t.lang.text("Source name"))
                .color(t.ink)
                .placeholder(t.lang.text("Source name"), t.muted)
                .on_edit(|s: &mut State| &mut s.source_label)
                .h(36.)
                .px(8.)
                .fill(t.layer)
                .border(1., t.edge)
                .radius(4.),
        );
    let form = if let Some(add) = super::provider_flow::add(s, t) {
        form.child(add)
    } else {
        form
    };
    form.child(
        row()
            .gap(8.)
            .child(button(
                "source-file-add",
                "Choose file",
                Some(Icon::Import),
                t,
                s.ready() && crate::valid_source_label(s.source_label.text.trim()),
                true,
                |s, tx| s.source_dialog(tx, None),
            ))
            .child(button(
                "cancel-source",
                "Cancel",
                None,
                t,
                s.sources.as_ref().is_some_and(|a| !a.is_empty()),
                false,
                |s, _| {
                    super::provider_flow::clear_input(s);
                    s.source_form = false;
                },
            )),
    )
}
pub(super) fn source_workspace(s: &State, t: Tone, sources: &[Source], compact: bool) -> El {
    let mut out = page()
        .child(header(
            t,
            "Proxy sources",
            row()
                .gap(8.)
                .center_y()
                .child(
                    row()
                        .key("refresh-sources")
                        .size(32., 32.)
                        .center()
                        .radius(4.)
                        .role("button")
                        .label(t.lang.text("Reload source list"))
                        .help(t.lang.text("Reload source list"))
                        .focusable(s.ready())
                        .disabled(!s.ready())
                        .focus_ring(2., 0., t.accent)
                        .hover(t.hover)
                        .child(glyph(Icon::Sync, 16., t.muted))
                        .on_press(|s: &mut State| {
                            if s.ready() {
                                s.dispatch(Job::Sources, Call::plain("sources"));
                            }
                        }),
                )
                .child(new_source(s, t)),
        ))
        .child(line(t));
    if s.source_form || sources.is_empty() {
        return out.child(source_form(s, t));
    }
    let column = |label: &str| copy(t, label, SMALL, t.muted).grow(1.).min_w(0.);
    let mut cols = row()
        .w_full()
        .gap(8.)
        .center_y()
        .min_h(29.)
        .child(column("Source"))
        .child(column("Remaining / total"));
    if !compact {
        cols = cols.child(column("Expires"));
    }
    out = out.child(cols.child(el().w(16.)));
    for src in sources {
        let current = s.source_focus.as_deref() == Some(src.id.as_str());
        let id = src.id.clone();
        let plan = src.allowance.as_ref();
        let missing = || t.lang.text("Not provided").to_owned();
        let remainder = plan
            .and_then(|p| p.remaining())
            .map(telemetry::bytes)
            .unwrap_or_else(missing);
        let limit = plan
            .filter(|p| p.verified())
            .and_then(|p| p.total_bytes)
            .map(telemetry::bytes);
        let count = if let Some(limit) = limit {
            format!("{remainder} / {limit}")
        } else {
            remainder
        };
        let expires = plan
            .filter(|p| p.verified())
            .and_then(|p| crate::allowance::utc(p.expires_at_unix))
            .map(|v| v.split(' ').next().unwrap_or("").to_owned())
            .unwrap_or_else(missing);
        let mut r = row()
            .key(format!("source-{id}"))
            .w_full()
            .min_h(44.)
            .px(6.)
            .gap(8.)
            .center_y()
            .role("button")
            .label(src.label.clone())
            .checked(current)
            .focusable(true)
            .focus_ring(2., 0., t.accent)
            .hover(t.hover)
            .radius(4.)
            .fill(if current { t.select } else { t.base })
            .child(
                row()
                    .grow(1.)
                    .min_w(0.)
                    .gap(8.)
                    .center_y()
                    .child(glyph(Icon::Sources, 17., t.muted))
                    .child(
                        txt(t, display_label(&src.label, 36), EMPH, t.ink)
                            .min_w(0.)
                            .wrap(),
                    ),
            )
            .child(txt(t, count, BODY, t.ink).grow(1.).min_w(0.));
        if !compact {
            r = r.child(txt(t, expires, BODY, t.muted).grow(1.).min_w(0.));
        }
        out = out.child(
            r.child(glyph(
                if current { Icon::Down } else { Icon::Arrow },
                16.,
                t.muted,
            ))
            .on_press(move |s: &mut State| {
                super::provider_flow::clear_input(s);
                s.source_form = false;
                s.source_focus = if current { None } else { Some(id.clone()) };
            }),
        );
        if current {
            let id = src.id.clone();
            let filter = src.id.clone();
            let mut detail = col()
                .key(format!("source-detail-{id}"))
                .w_full()
                .gap(8.)
                .px(12.)
                .py(8.)
                .child(
                    row()
                        .w_full()
                        .gap(8.)
                        .center_y()
                        .child(copy(t, "Source details", EMPH, t.ink).grow(1.))
                        .child(button(
                            "source-nodes",
                            "View nodes",
                            Some(Icon::Node),
                            t,
                            true,
                            false,
                            move |s, _| {
                                s.node_filter = Some(filter.clone());
                                s.node_search = rune::TextEdit::new("");
                                s.open_screen(Screen::Nodes);
                            },
                        ))
                        .child(button(
                            "refresh-source-file",
                            "Replace file",
                            Some(Icon::Import),
                            t,
                            s.ready(),
                            false,
                            move |s, tx| s.source_dialog(tx, Some(id.clone())),
                        )),
                );
            if let Some(form) = super::provider_flow::refresh(s, t, &src.id) {
                detail = detail.child(form);
            }
            if let Some(plan) = plan {
                detail = detail.child(super::plan_section(s, t, src, plan));
            } else {
                detail = detail.child(copy(
                    t,
                    "This companion does not report plan information.",
                    BODY,
                    t.muted,
                ));
            }
            out = out.child(detail);
        }
    }
    out
}
fn running_exit(s: &State, t: Tone) -> El {
    use crate::live_selection::Status;
    let (detail, active) = match &s.live_selection {
        Status::Active(v) => {
            let selected = s.sources.as_ref().and_then(|sources| {
                let source = sources.iter().find(|a| a.id == v.current.source_id)?;
                let node = source.nodes.iter().find(|n| n.id == v.current.node_id)?;
                Some(format!("{} · {}", display_label(&node.label, 34), display_label(&source.label, 26)))
            });
            (selected.unwrap_or_else(|| t.lang.text("Previously loaded node").into()), true)
        }
        Status::Checking => (t.lang.text("Checking live selector").into(), false),
        Status::Applying => (t.lang.text("Confirming selected exit").into(), false),
        Status::Stopped => (t.lang.text("Local listener stopped").into(), false),
        Status::NotEnabled => (t.lang.text("Live switching is off").into(), false),
        Status::Unavailable => (t.lang.text("Live controls unavailable").into(), false),
        Status::NotChecked | Status::Unverified => (t.lang.text("Running exit not verified").into(), false),
    };
    let information = if !s.live_note.is_empty() {
        Some(s.live_note)
    } else if matches!(&s.live_selection, Status::Active(snapshot) if snapshot.configured == Some(false)) {
        Some("The running exit is no longer in its source.")
    } else if matches!(&s.live_selection, Status::Active(snapshot) if snapshot.configured.is_none()) {
        Some("Could not check the current source list.")
    } else { None };

    let panel = col().key("running-exit").w_full().padding(9.).gap(4.).radius(5.)
        .fill(t.layer).border(1., t.edge)
        .child(row().w_full().gap(8.).center_y()
            .child(glyph(Icon::Cable, 16., if active { t.accent } else { t.muted }))
            .child(col().grow(1.).min_w(0.).gap(2.)
                .child(copy(t, "Running exit · local listener", SMALL, t.muted))
                .child(txt(t, detail, EMPH, t.ink).wrap()))
            .child(button("check-running-exit", "Check", Some(Icon::Sync), t, s.ready(), false,
                |s, _| s.refresh_running_exit())));
    if let Some(information) = information {
        panel.child(copy(t, information, SMALL, t.muted).wrap())
    } else { panel }
}

const NODE_WINDOW_THRESHOLD: usize = 48;
const NODE_ROW_MIN_HEIGHT: f32 = 39.;

pub(super) fn nodes(s: &State, t: Tone, a11y_active: bool) -> El {
    let Some(sources) = &s.sources else {
        return page()
            .child(header(t, "Nodes", el()))
            .child(copy(
                t,
                "The connected companion does not expose nodes.",
                BODY,
                t.muted,
            ))
            .child(new_source(s, t));
    };
    let mut out = page().child(header(
        t,
        "Nodes",
        button(
            "manage-sources",
            "Manage sources",
            Some(Icon::Sources),
            t,
            true,
            false,
            |s, _| s.open_screen(Screen::Sources),
        ),
    ));
    if sources.is_empty() {
        return out
            .child(line(t))
            .child(copy(t, "Add a source to see its nodes.", BODY, t.muted))
            .child(new_source(s, t));
    }
    out = out.child(running_exit(s, t));
    if let Some(notice) = source_notice(s, t) {
        out = out.child(txt(t, notice, EMPH, t.muted));
    }
    out = out.child(
        row()
            .w_full()
            .gap(8.)
            .center_y()
            .child(glyph(Icon::Search, 17., t.muted))
            .child(
                text_input(&s.node_search, t.font(BODY))
                    .key("node-search")
                    .label(t.lang.text("Find a node or source"))
                    .placeholder(t.lang.text("Find a node or source"), t.muted)
                    .color(t.ink)
                    .on_edit(|s: &mut State| &mut s.node_search)
                    .grow(1.)
                    .min_w(0.)
                    .px(8.)
                    .h(36.)
                    .border(1., t.edge)
                    .radius(4.)
                    .fill(t.base),
            ),
    );
    let valid = s
        .node_filter
        .as_ref()
        .filter(|id| sources.iter().any(|x| x.id == **id));
    let active = valid.and_then(|id| sources.iter().find(|x| x.id == *id));
    let text_label = active
        .map(|x| display_label(&x.label, 40))
        .unwrap_or_else(|| t.lang.text("All sources").into());
    let mut filters = row()
        .w_full()
        .h(35.)
        .center_y()
        .gap(8.)
        .child(copy(t, "Source", SMALL, t.muted))
        .child(
            row()
                .key("node-filter-menu")
                .min_h(33.)
                .px(8.)
                .gap(6.)
                .center_y()
                .radius(4.)
                .focusable(true)
                .focus_ring(2., 0., t.accent)
                .role("button")
                .label(t.lang.text("Filter by source"))
                .hover(t.hover)
                .child(txt(t, text_label, EMPH, t.ink))
                .child(glyph(Icon::Down, 14., t.muted))
                .on_press(|s: &mut State| s.node_filter_open = !s.node_filter_open),
        );
    if active.is_some() {
        filters = filters.child(button(
            "clear-node-filter",
            "Clear",
            None,
            t,
            true,
            false,
            |s, _| {
                s.node_filter = None;
                s.node_filter_open = false;
            },
        ));
    }
    out = out.child(filters);
    if s.node_filter_open {
        let mut menu = col()
            .key("source-filter-options")
            .on_escape(|s: &mut State, tx| {
                s.node_filter_open = false;
                tx.focus("node-filter-menu", true);
            })
            .w_full()
            .gap(2.)
            .child(button(
                "node-filter-all",
                "All sources",
                None,
                t,
                true,
                active.is_none(),
                |s, _| {
                    s.node_filter = None;
                    s.node_filter_open = false;
                },
            ));
        for src in sources {
            let id = src.id.clone();
            menu = menu.child(
                row()
                    .key(format!("node-filter-{id}"))
                    .min_h(32.)
                    .px(7.)
                    .center_y()
                    .role("button")
                    .label(src.label.clone())
                    .focusable(true)
                    .focus_ring(2., 0., t.accent)
                    .hover(t.hover)
                    .child(txt(t, display_label(&src.label, 48), BODY, t.ink))
                    .on_press(move |s: &mut State| {
                        s.node_filter = Some(id.clone());
                        s.node_filter_open = false;
                    }),
            );
        }
        out = out.child(menu);
    }
    let query = s.node_search.text.trim().to_lowercase();
    let live_columns = matches!(&s.live_selection, crate::live_selection::Status::Active(_));
    out = out.child(line(t)).child(
        row()
            .w_full()
            .gap(8.)
            .child(copy(t, "Node", SMALL, t.muted).grow(1.))
            .child(copy(t, "Source", SMALL, t.muted).grow(1.))
            .child(el().w(if live_columns { 160. } else { 80. })),
    );
    let matched: Vec<_> = sources
        .iter()
        .enumerate()
        .filter(|(_, src)| valid.is_none_or(|id| **id == src.id))
        .flat_map(|(source_index, src)| {
            let matches_source = query.is_empty() || src.label.to_lowercase().contains(&query);
            let query = &query;
            src.nodes
                .iter()
                .enumerate()
                .filter(move |(_, n)| matches_source || n.label.to_lowercase().contains(query))
                .map(move |(node_index, _)| (source_index, node_index))
        })
        .collect();
    if matched.is_empty() {
        out = out.child(copy(t, "No matching nodes.", BODY, t.muted));
    } else {
        // An active screen reader or UI automation client can enumerate every row,
        // including offscreen controls. Keep the same keys and focus paths in either mode.
        let windowed = matched.len() >= NODE_WINDOW_THRESHOLD && !a11y_active;
        let list = col()
            .key("node-list")
            .role("list")
            .w_full()
            .min_w(0.)
            .gap(PAGE_GAP);
        let list = if windowed {
            let sources = Rc::new(sources.clone());
            let entries = Rc::new(
                matched
                    .into_iter()
                    .map(|(si, ni)| {
                        let src = &sources[si];
                        let node = &src.nodes[ni];
                        (si, ni, format!("row-node-{}-{}", src.id, node.id))
                    })
                    .collect::<Vec<_>>(),
            );
            let keys = entries.clone();
            list
                .growth(rune::GrowthSpec::default())
                .virtual_rows_key_with(
                    entries.len(),
                    NODE_ROW_MIN_HEIGHT,
                    move |_: &State, i, emit| emit(&keys[i].2),
                    move |s: &State, i| {
                        let (si, ni, _) = entries[i];
                        let src = &sources[si];
                        node_row(s, t, src, &src.nodes[ni], live_columns).role("listitem")
                    },
                )
                .virtual_overscan(1.0, 0.25)
                .virtual_fill(rune::VirtualFill::Lazy)
        } else {
            list.children(matched.into_iter().map(|(si, ni)| {
                let src = &sources[si];
                node_row(s, t, src, &src.nodes[ni], live_columns).role("listitem")
            }))
        };
        // Use Rune's logical row Tab traversal, not a roving group (one Tab stop).
        // When all buttons are disabled, skip the list instead of mounting rows to find a stop.
        let mut tab_region = col().key("node-tab-container").w_full().min_w(0.);
        if windowed && s.ready() {
            tab_region = tab_region
                .selection_group(true)
                .caret_browsing(true)
                .caret_row_stops(true);
        }
        out = out.child(tab_region.child(list));
    }
    out.child(line(t)).child(
        copy(
            t,
            if live_columns { "Save for next launch. Use now changes only new connections." }
                else { "Saved preference; the running exit is not verified here." },
            SMALL,
            t.muted,
        )
        .wrap(),
    )
}
fn node_row(s: &State, t: Tone, src: &Source, n: &Node, live_columns: bool) -> El {
    let picked = s.source_selection.as_ref().is_some_and(|p| {
        p.state == "available" && p.source_id == src.id && p.node_id == n.id
    });
    let id = src.id.clone();
    let node = n.id.clone();
    let key = format!("node-{id}-{node}");
    let target = crate::live_selection::Key {
        source_id: id.clone(),
        node_id: node.clone(),
    };
    let live = matches!(&s.live_selection,
        crate::live_selection::Status::Active(snapshot) if snapshot.current == target);
    let live_slot = match s.live_selection.apply(&target) {
        Some(action) => button(
            &format!("apply-{key}"),
            "Use now",
            Some(Icon::Arrow),
            t,
            s.ready(),
            false,
            move |s, _| s.use_running_exit(action.clone()),
        ),
        None if live => row()
            .gap(4.)
            .center_y()
            .child(glyph(Icon::Cable, 13., t.accent))
            .child(copy(t, "Running", SMALL, t.accent)),
        None => el(),
    };
    row()
        .key(format!("row-{key}"))
        .w_full()
        .min_h(NODE_ROW_MIN_HEIGHT)
        .gap(8.)
        .center_y()
        .child(
            row()
                .grow(1.)
                .min_w(0.)
                .gap(8.)
                .center_y()
                .child(glyph(
                    if picked { Icon::Check } else { Icon::Node },
                    17.,
                    if picked { t.accent } else { t.muted },
                ))
                .child(txt(t, display_label(&n.label, 55), EMPH, t.ink).min_w(0.).wrap()),
        )
        .child(
            txt(t, display_label(&src.label, 35), BODY, t.muted)
                .grow(1.)
                .min_w(0.),
        )
        .child(
            row()
                .w(if live_columns { 160. } else { 80. })
                .gap(4.)
                .center_y()
                .child(if live_columns { live_slot.grow(1.).min_w(0.) } else { el() })
                .child(button(
                    &key,
                    if picked { "Saved" } else { "Save" },
                    None,
                    t,
                    s.ready() && !picked,
                    false,
                    move |s, _| s.select_node(&id, &node),
                )),
        )
}

/// Real samples on a 60-second elapsed-time axis. Never connect a hidden interval or invent zeros.
fn trace(s: &State, t: Tone, width: f32) -> El {
    let latest = s.history.back().map(|x| x.0).unwrap_or_else(Instant::now);
    let w = width.clamp(250., 1400.);
    let h = 102.;
    let col = t.edge;
    let entries: Vec<_> = s
        .history
        .iter()
        .filter(|(at, _)| latest.saturating_duration_since(*at) <= Duration::from_secs(60))
        .collect();
    let max = entries
        .iter()
        .map(|(_, rate)| u64::max(rate.download_bps, rate.upload_bps))
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let mut shape = Shape::new();
    for y in [1., 51., 101.] {
        shape = shape.segment([0., y], [w, y], 0.6, LineCap::Butt, col);
    }
    for download in [true, false] {
        let mut last = None;
        for (at, rate) in &entries {
            let age = latest.saturating_duration_since(*at).as_secs_f32();
            let value = if download {
                rate.download_bps
            } else {
                rate.upload_bps
            };
            let p = [
                (w - 3.) * (1. - age / 60.) + 1.,
                (h - 6.) * (1. - value as f32 / max) + 3.,
            ];
            let color = if download { t.accent } else { t.muted };
            if let Some((old, prev)) = last {
                if at.saturating_duration_since(old) <= Duration::from_secs(6) {
                    if download {
                        shape = shape.segment(prev, p, 2., LineCap::Round, color);
                    } else {
                        let distance = (p[0] - prev[0]).hypot(p[1] - prev[1]);
                        let n = (distance / 5.).ceil().clamp(1., 60.) as usize;
                        for k in (0..n).step_by(2) {
                            let a = k as f32 / n as f32;
                            let b = ((k + 1) as f32 / n as f32).min(1.);
                            let at = |r: f32| {
                                [
                                    prev[0] + (p[0] - prev[0]) * r,
                                    prev[1] + (p[1] - prev[1]) * r,
                                ]
                            };
                            shape = shape.segment(at(a), at(b), 1.3, LineCap::Butt, color);
                        }
                    }
                }
            } else {
                shape = shape.segment([p[0] - 1., p[1]], p, 2.1, LineCap::Round, color);
            }
            last = Some((*at, p));
        }
    }
    el().key("traffic-history")
        .w(w)
        .h(h)
        .shape(shape)
        .role("img")
        .label(
            t.lang
                .text("Observed download and upload over the last minute"),
        )
}
pub(super) fn overview(s: &State, t: Tone, width: f32) -> El {
    let observed = s.telemetry_state == Some(TelemetryState::Observed);
    let listener = s
        .status
        .as_ref()
        .filter(|r| r.ok)
        .and_then(|r| r.local_listener.as_ref())
        .filter(|l| l.known());
    let primary = match listener {
        Some(l) if l.on() => {
            let session = l.session.clone().expect("verified session");
            button(
                "power",
                "Stop local proxy",
                Some(Icon::Stop),
                t,
                s.ready(),
                true,
                move |s, _| {
                    s.dispatch(
                        Job::LocalStop,
                        Call::plain("listener-stop").option("--if-session", &session),
                    )
                },
            )
        }
        Some(l)
            if matches!(l.state.as_str(), "stopped" | "failed" | "owner_lost")
                && has_profile(s) =>
        {
            button(
                "power",
                "Start local proxy",
                Some(Icon::Play),
                t,
                s.ready(),
                true,
                |s, _| s.dispatch(Job::LocalStart, Call::plain("listener-start")),
            )
        }
        _ if !has_profile(s) => new_source(s, t),
        _ => button(
            "inspect-status",
            "Check status",
            Some(Icon::Sync),
            t,
            s.ready(),
            false,
            |s, _| s.refresh(),
        ),
    };
    let mut out = page().child(header(t, "Overview", primary));
    if let Some(l) = listener.filter(|l| l.on()) {
        let mut address = format!("127.0.0.1:{}", l.port.unwrap_or(0));
        if let Some(name) = &l.browser_profile {
            address.push_str(" · ");
            address.push_str(name);
        }
        out = out.child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(glyph(Icon::Split, 16., t.accent))
                .child(txt(t, address, EMPH, t.ink))
                .child(copy(t, "Only explicitly connected apps", SMALL, t.muted)),
        );
    }
    if let Some(notice) = source_notice(s, t) {
        out = out.child(
            row()
                .center_y()
                .gap(9.)
                .child(txt(t, notice, EMPH, t.muted).grow(1.))
                .child(button(
                    "change-exit",
                    "Choose an exit",
                    Some(Icon::Arrow),
                    t,
                    true,
                    false,
                    |s, _| s.open_screen(Screen::Nodes),
                )),
        );
    }
    out = out.child(line(t));
    if let Some(rate) = s
        .traffic
        .as_ref()
        .filter(|_| observed)
        .and_then(|r| r.rate.as_ref())
    {
        let meter = |icon: Icon, label: &str, value: u64| {
            row()
                .grow(1.)
                .gap(7.)
                .center_y()
                .child(glyph(icon, 16., t.muted))
                .child(
                    col()
                        .gap(3.)
                        .child(copy(t, label, SMALL, t.muted))
                        .child(txt(t, format!("{}/s", telemetry::bytes(value)), RATE, t.ink)),
                )
        };
        out = out
            .child(
                row()
                    .w_full()
                    .gap(8.)
                    .center_y()
                    .child(copy(t, "Local listener observed", H2, t.ink).grow(1.))
                    .child(copy(t, "Last 60 s", SMALL, t.muted)),
            )
            .child(
                row()
                    .w_full()
                    .gap(18.)
                    .child(meter(Icon::Down, "Download", rate.download_bps))
                    .child(meter(Icon::Up, "Upload", rate.upload_bps)),
            )
            .child(if s.history.len() >= 2 {
                col().w_full().gap(3.).child(trace(s, t, width)).child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(copy(t, "−60 s", SMALL, t.muted))
                        .child(copy(t, "Now", SMALL, t.muted)),
                )
            } else {
                copy(t, "Collecting the first samples…", SMALL, t.muted)
            })
            .child(copy(
                t,
                "Only traffic that enters the local listener is measured.",
                SMALL,
                t.muted,
            ));
    } else {
        let label = match s.telemetry_state {
            Some(TelemetryState::NotEnabled) => "Engine diagnostics are not enabled.",
            Some(TelemetryState::Stopped) => "The local Slyne listener has stopped.",
            Some(TelemetryState::Unavailable) => "No verified local listener data.",
            _ => "Checking listener observations",
        };
        out = out.child(
            col()
                .w_full()
                .gap(8.)
                .py(20.)
                .child(glyph(Icon::Activity, 23., t.muted))
                .child(copy(t, label, H2, t.ink))
                .child(copy(
                    t,
                    "No machine-wide traffic is measured.",
                    BODY,
                    t.muted,
                )),
        );
    }
    out.child(line(t)).child(
        row()
            .w_full()
            .gap(9.)
            .center_y()
            .child(glyph(Icon::Activity, 18., t.muted))
            .child(copy(t, "Connections & logs", EMPH, t.ink).grow(1.))
            .child(button(
                "open-activity",
                "View activity",
                Some(Icon::Arrow),
                t,
                true,
                false,
                |s, _| s.open_screen(Screen::Activity),
            )),
    )
}
