//! Typed, scoped observations from the verified local companion. No endpoints or raw log text.
use crate::cli::Reply;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    NotEnabled,
    Stopped,
    Unavailable,
    Observed,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Rate {
    pub upload_bps: u64,
    pub download_bps: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Connection {
    pub route: String,
    pub rule: String,
    pub upload_bytes: u64,
    pub download_bytes: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EngineEvent {
    pub level: String,
    pub kind: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Traffic,
    EngineLog,
}

pub fn state(reply: &Reply) -> State {
    if !reply.ok || reply.schema != Some(1) || reply.scope.as_deref() != Some("relay_loopback") {
        return State::Unavailable;
    }
    match reply.state {
        Some(State::Observed) if reply.live => State::Observed,
        Some(state @ (State::NotEnabled | State::Stopped | State::Unavailable)) if !reply.live => {
            state
        }
        _ => State::Unavailable,
    }
}

pub fn bytes(x: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = x as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{x} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_attested_loopback_sessions_count_as_live() {
        let parse = |json| serde_json::from_str::<Reply>(json).unwrap();
        assert_eq!(
            state(&parse(
                r#"{"ok":true,"schema":1,"scope":"relay_loopback","state":"observed","live":true}"#
            )),
            State::Observed
        );
        assert_eq!(
            state(&parse(
                r#"{"ok":true,"schema":1,"scope":"other","state":"observed","live":true}"#
            )),
            State::Unavailable
        );
        assert_eq!(
            state(&parse(
                r#"{"ok":true,"schema":1,"scope":"relay_loopback","state":"observed","live":false}"#
            )),
            State::Unavailable
        );
        assert_eq!(
            state(&parse(
                r#"{"ok":true,"schema":1,"scope":"relay_loopback","state":"stopped","live":false}"#
            )),
            State::Stopped
        );
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1536), "1.5 KiB");
    }
}
