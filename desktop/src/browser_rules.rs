//! A browser policy belongs to one explicit profile, not to every browser or the OS.
//! Its revision is a conditional-write token; a trace is a preview, never a live receipt.
use super::*;
use crate::cli::Reply;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub kind: String,
    pub domain: String,
    pub route: String,
}
#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub id: String,
    pub revision: String,
    pub rules: Vec<Rule>,
}
#[derive(Debug, Default, Deserialize)]
pub struct Wire {
    pub profiles: Option<Vec<Profile>>,
    pub profile: Option<Value>,
    pub revision: Option<String>,
    pub deleted: Option<String>,
    pub default_route: Option<String>,
    pub applied_live: Option<bool>,
    pub rule: Option<String>,
    pub exit: Option<String>,
    pub hostname: Option<String>,
    pub matched_domain: Option<String>,
    pub error: Option<String>,
    pub handoff: Option<Handoff>,
}
#[derive(Debug, Deserialize)]
pub struct Handoff {
    id: String,
    revision: String,
    listener_session: String,
    kind: String,
    config_url: String,
}

struct HandoffRequest {
    id: String,
    revision: String,
    session: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Op {
    List,
    Save,
    Delete,
    Trace,
}
#[derive(Default)]
pub struct Model {
    profiles: Option<Vec<Profile>>,
    draft_id: rune::TextEdit,
    explicit_reload: Option<String>,
    rev: Option<String>,
    rows: Vec<Rule>,
    dirty: bool,
    changed_elsewhere: bool,
    source_menu: bool,
    tools: bool,
    editor: bool,
    pos: Option<usize>,
    domain: rune::TextEdit,
    suffix: bool,
    direct: bool,
    lookup: rune::TextEdit,
    result: Option<(String, String, String, Option<String>)>,
    remove_confirm: bool,
    page: usize,
    requested_id: String,
    requested_host: String,
    handoff_requested: Option<HandoffRequest>,
}
const LIMIT: usize = 10;
fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn domain_ok(d: &str) -> bool {
    let d = d.trim_end_matches('.');
    d.len() <= 253
        && d.contains('.')
        && !d.ends_with(".localhost")
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.bytes().next().unwrap().is_ascii_alphanumeric()
                && l.as_bytes()[l.len() - 1].is_ascii_alphanumeric()
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && d.rsplit('.')
            .next()
            .is_some_and(|x| x.bytes().any(|b| b.is_ascii_alphabetic()))
}
fn typed(r: &Reply) -> bool {
    r.ok && r.schema == Some(1)
        && r.scope.as_deref() == Some("explicit_browser_profile")
        && r.browser_wire.applied_live == Some(false)
        && r.browser_wire.default_route.as_deref() == Some("direct")
}
fn valid(p: &Profile) -> bool {
    id_ok(&p.id)
        && p.revision.len() == 64
        && p.revision.bytes().all(|b| b.is_ascii_hexdigit())
        && p.rules.len() <= 512
        && p.rules.iter().all(|r| {
            matches!(r.kind.as_str(), "exact" | "suffix")
                && matches!(r.route.as_str(), "direct" | "proxy")
                && domain_ok(&r.domain)
        })
}
impl Model {
    fn select(&mut self, p: Option<&Profile>) {
        self.draft_id = rune::TextEdit::new(p.map(|v| v.id.as_str()).unwrap_or(""));
        self.rev = p.map(|v| v.revision.clone());
        self.rows = p.map(|v| v.rules.clone()).unwrap_or_default();
        self.dirty = false;
        self.changed_elsewhere = false;
        self.source_menu = false;
        self.tools = false;
        self.remove_confirm = false;
        self.editor = false;
        self.pos = None;
        self.lookup = rune::TextEdit::new("");
        self.result = None;
        self.page = 0;
    }
    fn pending(&self) -> bool {
        self.dirty || self.editor || (self.rev.is_none() && !self.draft_id.text.is_empty())
    }
    fn begin_rule(&mut self, i: Option<usize>) {
        self.pos = i;
        let rule = i.and_then(|i| self.rows.get(i));
        self.domain = rune::TextEdit::new(rule.map(|x| x.domain.as_str()).unwrap_or(""));
        self.suffix = rule.is_some_and(|r| r.kind == "suffix");
        self.direct = rule.is_some_and(|r| r.route == "direct");
        self.editor = true;
        self.remove_confirm = false;
        self.result = None;
    }
    fn accept_rule(&mut self) -> bool {
        let d = self
            .domain
            .text
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if !domain_ok(&d) || d.ends_with('.') {
            return false;
        }
        let rule = Rule {
            kind: if self.suffix { "suffix" } else { "exact" }.into(),
            domain: d,
            route: if self.direct { "direct" } else { "proxy" }.into(),
        };
        if self
            .rows
            .iter()
            .enumerate()
            .any(|(i, x)| Some(i) != self.pos && x.kind == rule.kind && x.domain == rule.domain)
        {
            return false;
        }
        match self.pos {
            Some(i) if i < self.rows.len() => self.rows[i] = rule,
            None if self.rows.len() < 512 => self.rows.push(rule),
            _ => return false,
        };
        self.dirty = true;
        self.editor = false;
        self.result = None;
        true
    }
    pub fn finish(&mut self, op: Op, res: Result<&Reply, &'static str>) -> &'static str {
        let Ok(r) = res else {
            return "Could not read browser policy. Your draft was kept.";
        };
        if !typed(r) {
            return match r.browser_wire.error.as_deref() {
                Some("browser_profile_revision_conflict" | "browser_profile_not_found") => {
                    self.changed_elsewhere = true;
                    "The saved profile changed elsewhere. Your draft was kept."
                }
                Some("invalid_browser_profile_id" | "invalid_browser_profile_rules") => {
                    "Check the profile name and domain rules."
                }
                _ => "Could not read browser policy. Your draft was kept.",
            };
        }
        let w = &r.browser_wire;
        match op {
            Op::List => {
                let Some(list) = w
                    .profiles
                    .as_ref()
                    .filter(|a| a.len() <= 64 && a.iter().all(valid))
                else {
                    return "Unverified browser policy response.";
                };
                self.profiles = Some(list.clone());
                let reload = self.explicit_reload.take();
                let preferred = reload.as_deref().unwrap_or(&self.draft_id.text);
                let exact = list.iter().find(|p| p.id == preferred);
                let next = exact.or_else(|| list.first());
                if reload.is_none() && self.pending() {
                    // Compare with the loaded draft's base, not a fallback
                    // profile. A concurrent deletion must not discard a draft.
                    self.changed_elsewhere = exact.map(|p| p.revision.as_str()) != self.rev.as_deref();
                } else if reload.is_some()
                    || next.map(|p| (p.id.as_str(), p.revision.as_str()))
                        != self.rev.as_deref().map(|r| (self.draft_id.text.as_str(), r))
                {
                    self.select(next);
                } else {
                    self.changed_elsewhere = false;
                }
                ""
            }
            Op::Save => {
                let Some(p) = w
                    .profile
                    .as_ref()
                    .and_then(|v| serde_json::from_value::<Profile>(v.clone()).ok())
                    .filter(|p| valid(p) && p.id == self.requested_id)
                else {
                    return "Unverified browser policy response.";
                };
                let list = self.profiles.get_or_insert_with(Vec::new);
                list.retain(|old| old.id != p.id);
                list.push(p.clone());
                list.sort_by(|a, b| a.id.cmp(&b.id));
                self.select(Some(&p));
                "Browser rules saved. Not applied to running browsers."
            }
            Op::Delete => {
                if w.deleted.as_deref() != Some(self.requested_id.as_str()) {
                    return "Unverified browser policy response.";
                }
                let list = self.profiles.get_or_insert_with(Vec::new);
                list.retain(|p| p.id != self.requested_id);
                let p = list.first().cloned();
                self.select(p.as_ref());
                "Browser profile removed."
            }
            Op::Trace => {
                let Some(rev) = self.rev.as_ref() else {
                    return "Unverified browser policy response.";
                };
                let Some((rule, exit)) = w.rule.as_ref().zip(w.exit.as_ref()) else {
                    return "Unverified browser policy response.";
                };
                if r.live
                    || w.revision.as_ref() != Some(rev)
                    || w.profile.as_ref().and_then(|x| x.as_str())
                        != Some(self.requested_id.as_str())
                    || w.hostname.as_deref() != Some(self.requested_host.as_str())
                    || !matches!(rule.as_str(), "exact" | "suffix" | "default")
                    || !matches!(exit.as_str(), "direct" | "selected_node")
                {
                    return "Unverified browser policy response.";
                }
                if self
                    .lookup
                    .text
                    .trim()
                    .trim_end_matches('.')
                    .to_ascii_lowercase()
                    != self.requested_host
                {
                    return "";
                }
                self.result = Some((
                    self.requested_host.clone(),
                    rule.clone(),
                    exit.clone(),
                    w.matched_domain.clone(),
                ));
                ""
            }
        }
    }
}
fn run(s: &mut State, op: Op) {
    if !s.ready() {
        return;
    }
    let b = &mut s.browser;
    let id = b.draft_id.text.trim().to_string();
    b.requested_id = id.clone();
    let call = match op {
        Op::List => Ok(Call::plain("browser-profiles")),
        Op::Save => {
            if !id_ok(&id) || b.editor || b.changed_elsewhere {
                return;
            }
            Call::json(
                "browser-profile-save",
                json!({"id":id,"if_revision":b.rev,"rules":&b.rows}),
            )
        }
        Op::Delete => {
            if !b.remove_confirm || b.rev.is_none() {
                return;
            }
            Call::json(
                "browser-profile-delete",
                json!({"id":id,"if_revision":b.rev}),
            )
        }
        Op::Trace => {
            b.result = None;
            let host = b
                .lookup
                .text
                .trim()
                .trim_end_matches('.')
                .to_ascii_lowercase();
            if b.pending() || b.changed_elsewhere || !domain_ok(&host) {
                return;
            }
            b.requested_host = host.clone();
            Call::json("browser-profile-trace", json!({"id":id,"hostname":host}))
        }
    };
    match call {
        Ok(c) => s.dispatch(Job::Browser(op), c),
        Err(e) => s.message = e,
    }
}
pub fn open(s: &mut State) {
    s.domain_tab = true;
    if s.ready() && !s.render_fixture {
        run(s, Op::List);
    }
}
fn field(
    edit: &rune::TextEdit,
    t: Tone,
    key: &str,
    label: &str,
    get: impl Fn(&mut State) -> &mut rune::TextEdit + 'static,
) -> El {
    text_input(edit, t.font(BODY))
        .key(key.to_owned())
        .h(35.)
        .grow(1.)
        .min_w(0.)
        .px(8.)
        .label(t.lang.text(label))
        .placeholder(t.lang.text(label), t.muted)
        .color(t.ink)
        .fill(t.base)
        .border(1., t.edge)
        .radius(4.)
        .on_edit(get)
}
fn icon_action(
    t: Tone,
    key: &str,
    title: &str,
    icon: Icon,
    enabled: bool,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let label = t.lang.text(title);
    let btn = row()
        .key(key.to_owned())
        .size(32., 32.)
        .center()
        .radius(4.)
        .role("button")
        .label(label)
        .help(label)
        .focusable(enabled)
        .disabled(!enabled)
        .focus_ring(2., 0., t.accent)
        .child(glyph(icon, 16., if enabled { t.muted } else { t.dim }));
    if enabled {
        btn.hover(t.hover).on_press(action)
    } else {
        btn
    }
}
fn capsule(
    t: Tone,
    key: &str,
    display: &str,
    active: bool,
    enabled: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button(key, display, None, t, enabled, active, f)
}
fn editor(s: &State, t: Tone) -> El {
    let b = &s.browser;
    let mut e = col()
        .key("browser-domain-editor")
        .w_full()
        .gap(8.)
        .on_escape(|s: &mut State, tx| {
            s.browser.editor = false;
            tx.focus("browser-add-rule", true);
        })
        .child(
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .child(copy(
                    t,
                    if b.pos.is_some() {
                        "Edit rule"
                    } else {
                        "New rule"
                    },
                    EMPH,
                    t.ink,
                ))
                .child(field(
                    &b.domain,
                    t,
                    "browser-domain",
                    "Hostname, not URL",
                    |s| &mut s.browser.domain,
                )),
        );
    e = e.child(
        row()
            .w_full()
            .gap(6.)
            .center_y()
            .child(capsule(
                t,
                "match-exact",
                "Exact",
                !b.suffix,
                s.ready(),
                |s, _| s.browser.suffix = false,
            ))
            .child(capsule(
                t,
                "match-suffix",
                "With subdomains",
                b.suffix,
                s.ready(),
                |s, _| s.browser.suffix = true,
            ))
            .child(glyph(Icon::Arrow, 15., t.muted))
            .child(capsule(
                t,
                "send-proxy",
                "Proxy",
                !b.direct,
                s.ready(),
                |s, _| s.browser.direct = false,
            ))
            .child(capsule(
                t,
                "send-direct",
                "Direct",
                b.direct,
                s.ready(),
                |s, _| s.browser.direct = true,
            )),
    );
    e.child(
        row()
            .w_full()
            .gap(6.)
            .child(button(
                "browser-rule-done",
                "Keep rule",
                Some(Icon::Check),
                t,
                s.ready() && domain_ok(b.domain.text.trim()),
                true,
                |s, _| {
                    if !s.browser.accept_rule() {
                        s.message = "Duplicate or invalid domain rule.";
                    } else {
                        s.message = "Draft changed. Save the profile when ready.";
                    }
                },
            ))
            .child(button(
                "browser-rule-cancel",
                "Cancel",
                None,
                t,
                !s.busy,
                false,
                |s, _| s.browser.editor = false,
            )),
    )
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Runtime<'a> {
    Unverified,
    Idle,
    Failed,
    Changing,
    OtherProfile(&'a str),
    NoBrowserProfile,
    Current { session: &'a str },
    Older { session: &'a str },
}

fn runtime<'a>(
    listener: Option<&'a crate::cli::LocalListener>,
    profile: &str,
    saved_revision: &str,
) -> Runtime<'a> {
    let Some(l) = listener.filter(|l| l.known()) else {
        return Runtime::Unverified;
    };
    if l.on() {
        let Some(loaded_profile) = l.browser_profile.as_deref() else {
            return Runtime::NoBrowserProfile;
        };
        if loaded_profile != profile {
            return Runtime::OtherProfile(loaded_profile);
        }
        let Some(revision) = l.browser_revision.as_deref().filter(|v| {
            v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
        }) else {
            return Runtime::Unverified;
        };
        let session = l.session.as_deref().expect("on requires a verified session");
        return if revision == saved_revision {
            Runtime::Current { session }
        } else {
            Runtime::Older { session }
        };
    }
    match (l.state.as_str(), l.running) {
        ("stopped" | "owner_lost", false) => Runtime::Idle,
        ("failed", false) => Runtime::Failed,
        ("starting" | "stopping", false) => Runtime::Changing,
        _ => Runtime::Unverified,
    }
}

fn local_runtime<'a>(s: &'a State, profile: &str, revision: &str) -> Runtime<'a> {
    runtime(
        s.status
            .as_ref()
            .filter(|r| r.ok)
            .and_then(|r| r.local_listener.as_ref()),
        profile,
        revision,
    )
}

fn current_policy(s: &State, profile: &str, revision: &str) -> bool {
    s.screen == super::Screen::Rules
        && s.domain_tab
        && s.browser.draft_id.text == profile
        && s.browser.rev.as_deref() == Some(revision)
}

fn request_handoff(s: &mut State, id: &str, revision: &str, session: &str) {
    if !s.ready()
        || s.browser.pending()
        || s.browser.changed_elsewhere
        || !current_policy(s, id, revision)
        || local_runtime(s, id, revision) != (Runtime::Current { session })
    {
        return;
    }
    match Call::json(
        "browser-profile-handoff",
        json!({"id":id,"if_revision":revision,"if_session":session}),
    ) {
        Ok(call) => {
            s.browser.handoff_requested = Some(HandoffRequest {
                id: id.into(),
                revision: revision.into(),
                session: session.into(),
            });
            s.dispatch(Job::BrowserHandoff, call);
        }
        Err(e) => s.message = e,
    }
}

fn matches_handoff(h: &Handoff, request: &HandoffRequest) -> bool {
    const PREFIX: &str = "data:application/x-ns-proxy-autoconfig;base64,";
    h.id == request.id
        && h.revision == request.revision
        && h.listener_session == request.session
        && h.kind == "inline_pac_url"
        && h.config_url.len() <= 24 * 1024
        && h.config_url.strip_prefix(PREFIX).is_some_and(|payload| {
            !payload.is_empty()
                && payload.len() % 4 == 0
                && payload.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        })
}

pub(crate) fn finish_handoff(
    s: &mut State,
    result: Result<&Reply, &'static str>,
    tx: &mut Tx,
) -> &'static str {
    let Some(request) = s.browser.handoff_requested.take() else {
        return "Browser configuration could not be verified.";
    };
    let Ok(reply) = result else {
        return "Browser configuration could not be verified.";
    };
    if !typed(reply) {
        return match reply.browser_wire.error.as_deref() {
            Some("listener_operation_busy") => "Another proxy operation is in progress. Try again shortly.",
            Some("browser_inline_config_too_large") => "Too many rules for an inline browser configuration.",
            Some("browser_listener_not_verified" | "listener_session_changed"
                | "browser_profile_changed" | "browser_listener_profile_changed"
                | "browser_profile_not_found") => "The browser rules or listener changed. Refresh before copying.",
            _ => "Browser configuration could not be verified.",
        };
    }
    let Some(handoff) = reply.browser_wire.handoff.as_ref().filter(|h| matches_handoff(h, &request)) else {
        return "Browser configuration could not be verified.";
    };
    if !s.foreground || !current_policy(s, &request.id, &request.revision)
        || s.browser.pending() || s.browser.changed_elsewhere
        || local_runtime(s, &request.id, &request.revision) != (Runtime::Current { session: &request.session })
    {
        return "The browser rules or listener changed. Refresh before copying.";
    }
    // Do not report anything as copied until the native clipboard acknowledges.
    // The URL never goes into a view, a notification, or the desktop event log.
    tx.copy_then(handoff.config_url.clone(), |s: &mut State, saved, _| {
        s.message = if saved.is_ok() {
            "Browser configuration copied. No browser settings were changed."
        } else {
            "The clipboard could not be written. No browser settings were changed."
        };
    });
    "Copying browser configuration…"
}

fn runtime_bar(s: &State, t: Tone, revision: &str) -> El {
    let b = &s.browser;
    let id = b.draft_id.text.as_str();
    let state = local_runtime(s, id, revision);
    let startable = matches!(state, Runtime::Idle | Runtime::Failed);
    let ready = s.ready();
    let detail = match state {
        Runtime::Current { .. } if b.changed_elsewhere => "An older version is still running",
        Runtime::Current { .. } if b.pending() => "Saved version loaded; draft not applied",
        Runtime::Current { .. } => "This version is loaded locally",
        Runtime::Unverified => "Local rule version is unverified",
        Runtime::Older { .. } => "An older version is still running",
        Runtime::Idle => "Saved rules are not running",
        Runtime::Failed => "Local proxy did not start",
        Runtime::Changing => "Local proxy is changing state…",
        Runtime::OtherProfile(_) => "Another browser profile is loaded",
        Runtime::NoBrowserProfile => "Proxy running without a browser profile",
    };
    let mut status = col()
        .key("browser-local-summary")
        .grow(1.)
        .min_w(0.)
        .gap(3.)
        .child(copy(t, "Local browser proxy · Last check", SMALL, t.muted))
        .child(copy(t, detail, EMPH, t.ink).wrap().key("browser-local-state"));
    if let Runtime::OtherProfile(name) = state {
        status = status.child(
            txt(t, name.to_owned(), SMALL, t.muted).wrap().key("browser-running-other-name"),
        );
    }
    let mut bar = row()
        .key("browser-local-controls")
        .w_full()
        .center_y()
        .gap(8.)
        .child(status);
    if startable && !has_profile(s) {
        bar = bar.child(button(
            "browser-add-source",
            "Add a proxy source first",
            Some(Icon::Sources),
            t,
            ready,
            false,
            |s, _| s.open_screen(super::Screen::Sources),
        ));
    } else if startable {
        let id = id.to_owned();
        let rev = revision.to_owned();
        bar = bar.child(button(
            "browser-start-proxy",
            "Start proxy with these rules",
            Some(Icon::Play),
            t,
            ready && !b.pending() && !b.changed_elsewhere,
            true,
            move |s, _| {
                if s.ready()
                    && current_policy(s, &id, &rev)
                    && !s.browser.pending()
                    && !s.browser.changed_elsewhere
                    && has_profile(s)
                    && matches!(local_runtime(s, &id, &rev), Runtime::Idle | Runtime::Failed)
                {
                    s.dispatch(
                        Job::LocalStart,
                        Call::plain("listener-start")
                            .option("--browser-profile", &id)
                            .option("--if-profile-revision", &rev),
                    );
                }
            },
        ));
    } else if let Runtime::Current { session } | Runtime::Older { session } = state {
        let id = id.to_owned();
        let rev = revision.to_owned();
        let session = session.to_owned();
        bar = bar.child(button(
            "browser-stop-proxy",
            if matches!(state, Runtime::Older { .. }) {
                "Stop the older session"
            } else {
                "Stop this browser proxy"
            },
            Some(Icon::Stop),
            t,
            ready,
            false,
            move |s, _| {
                if !s.ready() || !current_policy(s, &id, &rev) {
                    return;
                }
                // Also guard against actions held from a prior rendered view. The
                // companion repeats the session check under the lifecycle lock.
                if matches!(
                    local_runtime(s, &id, &rev),
                    Runtime::Current { session: now } | Runtime::Older { session: now }
                        if now == session
                ) {
                    s.dispatch(
                        Job::LocalStop,
                        Call::plain("listener-stop").option("--if-session", &session),
                    );
                }
            },
        ));
    }
    bar = bar.child(icon_action(
        t,
        "browser-check-proxy",
        "Check rules and local status",
        Icon::Sync,
        ready,
        |s, _| run(s, Op::List),
    ));
    let mut block = col()
        .key("browser-proxy-runtime")
        .w_full()
        .gap(4.)
        .padding(9.)
        .border(1., t.edge)
        .radius(5.)
        .fill(t.layer)
        .child(bar);
    if matches!(state, Runtime::Current { .. } | Runtime::Older { .. }) {
        block = block.child(
            copy(t, "Stopping disconnects apps using this local proxy.", SMALL, t.muted)
                .wrap()
                .key("browser-stop-scope"),
        );
    }
    if let Runtime::Current { session } = state
        && !b.pending()
        && !b.changed_elsewhere
    {
        let (id, rev, session) = (id.to_owned(), revision.to_owned(), session.to_owned());
        block = block.child(
            row().key("browser-handoff").w_full().gap(8.).center_y()
                .child(button(
                    "browser-copy-handoff",
                    "Copy browser config",
                    Some(Icon::Browser),
                    t, ready, false,
                    move |s, _| request_handoff(s, &id, &rev, &session),
                ))
                .child(copy(t, "For an isolated Chromium profile", SMALL, t.muted).wrap()),
        );
    }
    block
}

pub fn view(s: &State, t: Tone) -> El {
    let b = &s.browser;
    let ready = s.ready();
    let mut out = col().key("browser-policy-workspace").w_full().gap(11.);
    if b.profiles.is_none() {
        return out
            .child(copy(t, "Browser profiles", H2, t.ink).key("browser-waiting-title"))
            .child(
                copy(
                    t,
                    "Only a browser explicitly configured to use its profile follows these rules.",
                    BODY,
                    t.muted,
                )
                .wrap()
                .key("browser-waiting-scope"),
            )
            .child(button(
                "browser-reload",
                "Read profiles",
                Some(Icon::Sync),
                t,
                ready,
                true,
                |s, _| run(s, Op::List),
            ));
    }
    let list = b.profiles.as_ref().expect("checked");
    let pending = b.pending();
    let saved = b.rev.is_some();
    let mut bar = row()
        .key("browser-profile-header")
        .w_full()
        .gap(6.)
        .center_y()
        .child(copy(t, "Browser profiles", H2, t.ink).grow(1.).min_w(0.));
    if list.len() > 1 || (!list.is_empty() && !saved) {
        bar = bar.child(button(
            "browser-choose",
            "Choose profile",
            Some(Icon::Down),
            t,
            ready && !pending,
            false,
            |s, _| s.browser.source_menu = !s.browser.source_menu,
        ));
    }
    if saved {
        bar = bar
            .child(icon_action(
                t,
                "browser-new",
                "New profile",
                Icon::Plus,
                ready && !pending,
                |s, _| s.browser.select(None),
            ))
            .child(icon_action(
                t,
                "browser-tools",
                "Profile actions",
                Icon::More,
                ready && !pending,
                |s, _| {
                    s.browser.tools = !s.browser.tools;
                    s.browser.remove_confirm = false;
                },
            ));
    }
    out = out.child(bar).child(
        copy(
            t,
            "Only a browser explicitly configured to use its profile follows these rules.",
            SMALL,
            t.muted,
        )
        .wrap()
        .key("browser-limited-scope"),
    );
    if b.tools && saved {
        out = out.child(
            row()
                .key("browser-profile-actions")
                .w_full()
                .gap(8.)
                .child(button(
                    "browser-reload",
                    "Read profiles",
                    Some(Icon::Sync),
                    t,
                    ready && !pending,
                    false,
                    |s, _| run(s, Op::List),
                ))
                .child(button(
                    "browser-delete",
                    "Remove profile",
                    None,
                    t,
                    ready && !pending,
                    false,
                    |s, _| s.browser.remove_confirm = true,
                )),
        );
    }
    if b.source_menu {
        let mut menu = col()
            .key("browser-profiles-menu")
            .w_full()
            .gap(2.)
            .on_escape(|s: &mut State, tx| {
                s.browser.source_menu = false;
                tx.focus("browser-choose", true);
            });
        for p in list {
            let p = p.clone();
            menu = menu.child(
                row()
                    .key(format!("browser-choice-{}", p.id))
                    .w_full()
                    .min_h(34.)
                    .px(7.)
                    .center_y()
                    .hover(t.hover)
                    .role("button")
                    .focusable(ready && !pending)
                    .focus_ring(2., 0., t.accent)
                    .label(p.id.clone())
                    .child(txt(t, p.id.clone(), EMPH, t.ink))
                    .on_press(move |s: &mut State| {
                        if !s.browser.pending() && !s.busy {
                            s.browser.select(Some(&p));
                        }
                    }),
            );
        }
        out = out.child(menu);
    }
    let mut info = row()
        .key("browser-profile-info")
        .w_full()
        .gap(8.)
        .center_y();
    if saved {
        info = info.child(txt(t, b.draft_id.text.clone(), H2, t.ink).grow(1.).min_w(0.));
    } else {
        info = info.child(field(&b.draft_id, t, "browser-id", "Profile ID", |s| {
            &mut s.browser.draft_id
        }));
    }
    if pending || !saved {
        info = info.child(button(
            "browser-save",
            "Save profile",
            Some(Icon::Check),
            t,
            ready
                && !b.editor
                && !b.changed_elsewhere
                && id_ok(b.draft_id.text.trim())
                && (b.dirty || !saved),
            true,
            |s, _| run(s, Op::Save),
        ));
    } else {
        info = info.child(copy(t, "Saved", SMALL, t.muted));
    }
    out = out.child(info);
    if let Some(revision) = b.rev.as_deref() {
        out = out.child(runtime_bar(s, t, revision));
    }
    if !saved && !b.draft_id.text.is_empty() && !id_ok(b.draft_id.text.trim()) {
        out = out.child(
            copy(
                t,
                "Use letters, digits, hyphens or underscores for the profile ID.",
                SMALL,
                t.muted,
            )
            .wrap()
            .key("browser-invalid-id"),
        );
    }
    if b.changed_elsewhere || pending {
        out = out.child(
            row()
                .key("browser-draft-status")
                .w_full()
                .center_y()
                .gap(6.)
                .child(
                    copy(
                        t,
                        if b.changed_elsewhere {
                            "Changed elsewhere; your draft was kept."
                        } else {
                            "Unsaved draft"
                        },
                        SMALL,
                        t.muted,
                    )
                    .grow(1.),
                )
                .child(button(
                    "browser-discard",
                    "Discard draft and reload",
                    None,
                    t,
                    ready,
                    false,
                    |s, _| {
                        s.browser.dirty = false;
                        s.browser.editor = false;
                        let latest = s
                            .browser
                            .rev
                            .clone()
                            .map(|_| s.browser.draft_id.text.clone());
                        s.browser.select(None);
                        s.browser.explicit_reload = latest;
                        run(s, Op::List);
                    },
                )),
        );
    }
    out = out.child(line(t).key("browser-rule-top-line")).child(
        row()
            .key("browser-rule-header")
            .w_full()
            .gap(8.)
            .center_y()
            .child(copy(t, "Destination rules", EMPH, t.ink).grow(1.))
            .child(button(
                "browser-add-rule",
                "Add rule",
                Some(Icon::Plus),
                t,
                ready && !b.editor && b.rows.len() < 512,
                false,
                |s, tx| {
                    s.browser.begin_rule(None);
                    tx.focus("browser-domain", true);
                },
            )),
    );
    if b.editor {
        out = out.child(editor(s, t));
    }
    let start = b.page.saturating_mul(LIMIT).min(b.rows.len());
    for (i, r) in b.rows.iter().enumerate().skip(start).take(LIMIT) {
        let kind = if r.kind == "exact" {
            "Exact"
        } else {
            "With subdomains"
        };
        let route = if r.route == "direct" {
            "Direct"
        } else {
            "Proxy"
        };
        let key = format!("browser-rule-{i}");
        out = out.child(
            row()
                .key(format!("browser-row-{}-{}", r.kind, r.domain))
                .w_full()
                .gap(6.)
                .center_y()
                .min_h(36.)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(txt(t, r.domain.clone(), EMPH, t.ink).wrap())
                        .child(copy(t, kind, SMALL, t.muted)),
                )
                .child(copy(t, route, EMPH, t.ink))
                .child(icon_action(
                    t,
                    &key,
                    "Edit rule",
                    Icon::Edit,
                    ready && !b.editor,
                    move |s, _| s.browser.begin_rule(Some(i)),
                ))
                .child(icon_action(
                    t,
                    &format!("browser-remove-{i}"),
                    "Remove rule",
                    Icon::Trash,
                    ready && !b.editor,
                    move |s, _| {
                        if i < s.browser.rows.len() {
                            s.browser.rows.remove(i);
                            s.browser.page = s
                                .browser
                                .page
                                .min(s.browser.rows.len().saturating_sub(1) / LIMIT);
                            s.browser.dirty = true;
                            s.browser.result = None;
                        }
                    },
                )),
        );
    }
    if b.rows.len() > LIMIT {
        out = out.child(
            row()
                .key("browser-page-controls")
                .gap(6.)
                .child(button(
                    "browser-prev",
                    "Previous",
                    None,
                    t,
                    b.page > 0,
                    false,
                    |s, _| s.browser.page = s.browser.page.saturating_sub(1),
                ))
                .child(txt(
                        t,
                    format!("{} / {}", b.page + 1, b.rows.len().div_ceil(LIMIT)),
                    SMALL,
                    t.muted,
                ))
                .child(button(
                    "browser-next",
                    "Next",
                    None,
                    t,
                    start + LIMIT < b.rows.len(),
                    false,
                    |s, _| s.browser.page += 1,
                )),
        );
    }
    out = out
        .child(
            row()
                .key("browser-default-route")
                .w_full()
                .min_h(32.)
                .gap(8.)
                .center_y()
                .child(copy(t, "All other domains", BODY, t.muted).grow(1.))
                .child(copy(t, "Direct", BODY, t.muted)),
        )
        .child(
            copy(
                t,
                "Exact host, then longest suffix; unmatched sites go direct.",
                SMALL,
                t.muted,
            )
            .wrap(),
        )
        .child(line(t).key("browser-trace-divider"));
    if saved {
        out = out.child(
            row()
                .key("browser-trace-controls")
                .w_full()
                .gap(8.)
                .center_y()
                .child(field(
                    &b.lookup,
                    t,
                    "browser-host",
                    "Hostname to preview",
                    |s| {
                        s.browser.result = None;
                        &mut s.browser.lookup
                    },
                ))
                .child(button(
                    "browser-trace",
                    "Preview route",
                    Some(Icon::Arrow),
                    t,
                    ready && !pending && !b.changed_elsewhere && domain_ok(b.lookup.text.trim()),
                    false,
                    |s, _| run(s, Op::Trace),
                )),
        );
        if let Some((host, rule, exit, matched)) = &b.result {
            let display = if rule == "default" {
                "Default"
            } else if rule == "exact" {
                "Exact"
            } else {
                "With subdomains"
            };
            out = out.child(
                row()
                    .key("browser-trace-result")
                    .w_full()
                    .gap(8.)
                    .center_y()
                    .child(copy(t, "Preview, not live", SMALL, t.muted))
                    .child(
                        txt(t, matched.as_deref().unwrap_or(host), BODY, t.ink)
                            .grow(1.)
                            .min_w(0.)
                            .wrap(),
                    )
                    .child(copy(t, display, BODY, t.muted))
                    .child(glyph(Icon::Arrow, 15., t.muted))
                    .child(copy(
                        t,
                        if exit == "direct" { "Direct" } else { "Proxy" },
                        EMPH,
                        t.ink,
                    )),
            );
        }
        if b.remove_confirm {
            out = out.child(
                row()
                    .key("browser-removal-dialog")
                    .w_full()
                    .gap(8.)
                    .child(copy(t, "Remove this saved profile?", EMPH, t.ink).grow(1.))
                    .child(button(
                        "browser-confirm-delete",
                        "Confirm removal",
                        None,
                        t,
                        ready,
                        false,
                        |s, _| run(s, Op::Delete),
                    ))
                    .child(button(
                        "browser-cancel-delete",
                        "Cancel",
                        None,
                        t,
                        ready,
                        false,
                        |s, _| s.browser.remove_confirm = false,
                    )),
            );
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_receipt_matches_exact_request_and_inline_scheme() {
        let req = HandoffRequest {
            id: "work".into(), session: "a".repeat(32), revision: "b".repeat(64),
        };
        let mut report = Handoff {
            id: req.id.clone(), revision: req.revision.clone(), listener_session: req.session.clone(),
            kind: "inline_pac_url".into(),
            config_url: "data:application/x-ns-proxy-autoconfig;base64,cGFj".into(),
        };
        assert!(matches_handoff(&report, &req));
        report.listener_session = "0".repeat(32);
        assert!(!matches_handoff(&report, &req));
        report.listener_session = req.session.clone();
        report.config_url = "file:///tmp/foreign-config.pac".into();
        assert!(!matches_handoff(&report, &req));
    }

    #[test]
    fn loaded_rules_require_scoped_session_and_exact_profile_revision() {
        let mut listener: crate::cli::LocalListener = serde_json::from_value(json!({
            "scope":"managed_loopback", "state":"running", "running":true,
            "app_capture":false, "tun":false, "host":"127.0.0.1", "port":17891,
            "session":"0123456789abcdef0123456789abcdef", "browser_profile":"dev",
            "browser_revision":"a".repeat(64),
        }))
        .unwrap();
        let rev = "a".repeat(64);
        assert!(matches!(runtime(Some(&listener), "dev", &rev), Runtime::Current { .. }));
        assert!(matches!(runtime(Some(&listener), "dev", &"b".repeat(64)), Runtime::Older { .. }));
        assert_eq!(runtime(Some(&listener), "other", &rev), Runtime::OtherProfile("dev"));
        listener.browser_revision = None;
        assert_eq!(runtime(Some(&listener), "dev", &rev), Runtime::Unverified);
        listener.browser_profile = None;
        assert_eq!(runtime(Some(&listener), "dev", &rev), Runtime::NoBrowserProfile);
        listener.browser_profile = Some("dev".into());
        listener.browser_revision = Some(rev.clone());
        listener.session = Some("invalid".into());
        assert_eq!(runtime(Some(&listener), "dev", &rev), Runtime::Unverified);
        listener.running = false;
        listener.state = "stopped".into();
        assert_eq!(runtime(Some(&listener), "dev", &rev), Runtime::Idle);
    }

    #[test]
    fn duplicate_domains_are_scoped_by_match_type() {
        let mut m = Model::default();
        m.begin_rule(None);
        m.domain = rune::TextEdit::new("EXAMPLE.test");
        assert!(m.accept_rule());
        m.begin_rule(None);
        m.domain = rune::TextEdit::new("example.test");
        assert!(!m.accept_rule());
        m.suffix = true;
        assert!(m.accept_rule());
        assert_eq!(m.rows.len(), 2);
        assert!(!domain_ok("http://host.test/"));
        assert!(!domain_ok("127.0.0.1"));
        assert!(!domain_ok("*.example.test"));
    }
    #[test]
    fn no_live_ack_or_cross_scope_accepted() {
        let r:Reply=serde_json::from_value(json!({"schema":1,"ok":true,"scope":"explicit_browser_profile","applied_live":true,"default_route":"direct"})).unwrap();
        assert!(!typed(&r));
    }
    #[test]
    fn stale_revision_keeps_the_draft_until_the_user_discards_it() {
        let old = "a".repeat(64);
        let new = "b".repeat(64);
        let mut m = Model::default();
        m.select(Some(&Profile {
            id: "work".into(),
            revision: old.clone(),
            rules: vec![],
        }));
        m.begin_rule(None);
        m.domain = rune::TextEdit::new("EXAMPLE.test.");
        assert!(m.accept_rule());
        let conflict: Reply = serde_json::from_value(
            json!({"ok":false,"schema":1,"error":"browser_profile_revision_conflict"}),
        )
        .unwrap();
        assert_eq!(
            m.finish(Op::Save, Ok(&conflict)),
            "The saved profile changed elsewhere. Your draft was kept."
        );
        assert!(m.changed_elsewhere && m.pending());
        assert_eq!(m.rev.as_deref(), Some(old.as_str()));
        assert_eq!(m.rows[0].domain, "example.test");
        let list:Reply=serde_json::from_value(json!({"ok":true,"schema":1,"scope":"explicit_browser_profile","applied_live":false,"default_route":"direct","profiles":[{"id":"work","revision":new,"rules":[]}]})).unwrap();
        m.finish(Op::List, Ok(&list));
        assert_eq!(m.rows[0].domain, "example.test");
        m.explicit_reload = Some("work".into());
        m.finish(Op::List, Ok(&list));
        assert_eq!(m.rev.as_deref(), Some(new.as_str()));
        assert!(m.rows.is_empty() && !m.pending() && !m.changed_elsewhere);
    }
}
