//! The window renders and requests changes to an owned local selector, never routes traffic itself.
use crate::cli::{Call, Cli};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const CAP: usize = 128;
const SCOPE: &str = "relay_loopback";

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub source_id: String,
    pub node_id: String,
}

fn lower_hex(text: &str, limit: usize) -> bool {
    text.len() == limit
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Key {
    fn valid(&self) -> bool {
        !self.source_id.is_empty()
            && self.source_id.len() <= 48
            && self
                .source_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && lower_hex(&self.node_id, 32)
    }
}

#[derive(Deserialize)]
pub struct Wire {
    pub ok: bool,
    schema: Option<u8>,
    scope: Option<String>,
    state: Option<String>,
    session_id: Option<String>,
    current: Option<Key>,
    loaded: Option<Vec<Key>>,
    current_still_configured: Option<bool>,
    applied_live: Option<bool>,
    persisted: Option<bool>,
    error: Option<String>,
}

impl Wire {
    fn identifies_scope(&self) -> bool {
        self.ok && self.schema == Some(1) && self.scope.as_deref() == Some(SCOPE)
            && self.persisted == Some(false)
    }

    fn state(&self) -> &str {
        self.state.as_deref().unwrap_or_default()
    }

    fn confirms_apply(&self, request: &Apply) -> bool {
        self.identifies_scope() && self.state() == "active" && self.applied_live == Some(true)
            && self.session_id.as_deref() == Some(&request.if_session)
            && self.current.as_ref() == Some(&request.target)
    }
}

#[derive(Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    NotChecked,
    Checking,
    Applying,
    Unavailable,
    NotEnabled,
    Stopped,
    Unverified,
    Active(Snapshot),
}

#[derive(Debug, PartialEq)]
pub struct Snapshot {
    session: String,
    pub current: Key,
    loaded: BTreeSet<Key>,
    pub configured: Option<bool>,
}

impl Status {
    fn checked(wire: Result<Wire, &'static str>) -> Self {
        let Ok(w) = wire else { return Self::Unavailable };
        if !w.identifies_scope() || w.applied_live != Some(false) {
            return Self::Unavailable;
        }
        match w.state() {
            "not_enabled" => Self::NotEnabled,
            "stopped" => Self::Stopped,
            "unverified" => Self::Unverified,
            "active" => {
                let (Some(session), Some(current), Some(loaded)) = (w.session_id, w.current, w.loaded) else {
                    return Self::Unverified
                };
                if !lower_hex(&session, 64) || !current.valid()
                    || !(1..=CAP).contains(&loaded.len()) || loaded.iter().any(|m| !m.valid())
                {
                    return Self::Unverified;
                }
                let count = loaded.len();
                let loaded: BTreeSet<_> = loaded.into_iter().collect();
                if loaded.len() != count || !loaded.contains(&current) {
                    return Self::Unverified;
                }
                Self::Active(Snapshot { session, current, loaded, configured: w.current_still_configured })
            }
            _ => Self::Unverified,
        }
    }

    pub fn apply(&self, target: &Key) -> Option<Apply> {
        let Self::Active(snapshot) = self else { return None };
        if snapshot.configured.is_none() || target == &snapshot.current || !snapshot.loaded.contains(target) {
            return None;
        }
        Some(Apply { if_session: snapshot.session.clone(), if_current: snapshot.current.clone(), target: target.clone() })
    }

    fn matches(&self, request: &Apply) -> bool {
        matches!(self, Self::Active(s) if s.session == request.if_session && s.current == request.target)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Apply {
    if_session: String,
    if_current: Key,
    pub target: Key,
}

pub enum Work {
    Check,
    Apply(Apply),
}

pub struct Finished {
    pub status: Status,
    pub note: &'static str,
}

impl Work {
    pub fn pending(&self) -> Status {
        match self {
            Self::Check => Status::Checking,
            Self::Apply(_) => Status::Applying,
        }
    }

    pub fn run(self, cli: &Cli) -> Finished {
        match self {
            Self::Check => Finished { status: Status::checked(cli.live_call(Call::plain("node-status"))), note: "" },
            Self::Apply(request) => {
                let reply = Call::json("node-apply", &request).and_then(|call| cli.live_call(call));
                let status = Status::checked(cli.live_call(Call::plain("node-status")));
                let note = match &reply {
                    Ok(w) if w.confirms_apply(&request) && status.matches(&request) => "Applied to new connections.",
                    Ok(w) if !w.ok => failure(w.error.as_deref()),
                    _ => "Change not confirmed. Check the running exit.",
                };
                Finished { status, note }
            }
        }
    }
}

fn failure(code: Option<&str>) -> &'static str {
    match code {
        Some("live_node_session_changed" | "live_node_selection_changed" | "live_node_session_stopped") =>
            "Running selection changed. Review it before trying again.",
        Some("node_not_loaded_in_running_session" | "live_node_target_no_longer_configured") =>
            "This node changed. Reopen the local listener to load it.",
        _ => "Change not confirmed. Check the running exit.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(s: &str, tail: char) -> Key {
        Key { source_id: s.into(), node_id: std::iter::repeat_n(tail, 32).collect() }
    }

    fn wire(current: &Key, targets: &[Key]) -> Wire {
        serde_json::from_value(json!({
            "ok":true,"schema":1,"scope":SCOPE,"state":"active",
            "session_id":"a".repeat(64),"current":current,"loaded":targets,
            "current_still_configured":true,"applied_live":false,"persisted":false
        })).unwrap()
    }

    #[test]
    fn exact_source_identity_and_cas_targets() {
        let a = key("a", 'a');
        let b = key("b", 'b');
        let status = Status::checked(Ok(wire(&a, &[a.clone(), b.clone()])));
        assert!(status.apply(&a).is_none());
        assert!(status.apply(&key("a", 'b')).is_none());
        let request = status.apply(&b).unwrap();
        assert_eq!(request.if_current, a);
        assert_eq!(request.target, b);
        assert!(Status::checked(Ok(wire(&b, &[a, b.clone()]))).matches(&request));
    }

    #[test]
    fn rejects_bad_scope_stale_session_and_wrong_apply_confirmation() {
        let a = key("a", 'a');
        let b = key("b", 'b');
        let mut wrong_scope = wire(&a, &[a.clone(), b.clone()]);
        wrong_scope.scope = Some("other".into());
        assert_eq!(Status::checked(Ok(wrong_scope)), Status::Unavailable);
        assert_eq!(Status::checked(Ok(wire(&a, &[a.clone(), a.clone()]))), Status::Unverified);
        let request = Status::checked(Ok(wire(&a, &[a.clone(), b.clone()]))).apply(&b).unwrap();
        let mut m = wire(&a, &[a.clone(), b.clone()]);
        m.applied_live = Some(true);
        assert!(!m.confirms_apply(&request));
        m.current = Some(b);
        assert!(m.confirms_apply(&request));
        m.session_id = Some("b".repeat(64));
        assert!(!m.confirms_apply(&request));
    }
}
