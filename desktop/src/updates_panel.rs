use super::{
    Call, FileDialogOptions, Job, Reply, State, Tx,
    icons::Icon,
    ui::{self, Tone},
};
use rune::{El, TextStyle, col, text};
use serde::Deserialize;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Op {
    Check,
    Stage,
}
#[derive(Default, Debug, Deserialize)]
pub(crate) struct Wire {
    update_state: Option<String>,
    current_version: Option<String>,
    available_version: Option<String>,
    staged_installer: Option<String>,
    auto_install: Option<bool>,
}
#[derive(Default)]
pub(super) struct Model {
    state: Option<Phase>,
    available: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Unsupported,
    Unconfigured,
    Current,
    Older,
    Available,
    Verified,
    Failed,
}

fn version(s: &str) -> Option<(u8, u8, u16)> {
    let p: Vec<_> = s.split('.').collect();
    if p.len() != 3
        || !p.iter().all(|s| {
            !s.is_empty()
                && s.bytes().all(|c| c.is_ascii_digit())
                && (s.len() == 1 || !s.starts_with('0'))
        })
    {
        return None;
    }
    Some((p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?))
}
fn receipt(op: Op, previous: Option<&str>, r: &Reply) -> Option<(Phase, Option<String>)> {
    let w = &r.updater_wire;
    if !r.ok || r.schema != Some(1) || w.auto_install != Some(false) {
        return None;
    }
    let current = w.current_version.as_deref()?;
    if current != env!("CARGO_PKG_VERSION") {
        return None;
    }
    let installed = version(current)?;
    let offered = w.available_version.as_deref().map(version);
    let phase = match (op, w.update_state.as_deref()?, offered) {
        (Op::Check, "unsupported_install", None) => Phase::Unsupported,
        (Op::Check, "not_configured", None) => Phase::Unconfigured,
        (Op::Check, "current", Some(Some(v))) if v == installed => Phase::Current,
        (Op::Check, "feed_is_older", Some(Some(v))) if v < installed => Phase::Older,
        (Op::Check, "available", Some(Some(v))) if v > installed => Phase::Available,
        (Op::Stage, "verified", Some(Some(v)))
            if v > installed && previous == w.available_version.as_deref() =>
        {
            let offered = w.available_version.as_deref()?;
            let name = format!("relay-rs-{offered}-windows-x64-desktop-preview.msi");
            let mut parts = w.staged_installer.as_deref()?.rsplit(['/', '\\']);
            if parts.next()? != name || parts.next()? != "verified-updates" {
                return None;
            }
            Phase::Verified
        }
        _ => return None,
    };
    if phase != Phase::Verified && w.staged_installer.is_some() {
        return None;
    }
    Some((phase, w.available_version.clone()))
}
impl Model {
    fn can_stage(&self) -> bool {
        self.state == Some(Phase::Available)
    }
    pub(super) fn finish(
        &mut self,
        op: Op,
        response: Result<&Reply, &'static str>,
    ) -> &'static str {
        let verified = response
            .ok()
            .and_then(|r| receipt(op, self.available.as_deref(), r));
        (self.state, self.available) = match verified {
            Some((state, available)) => (Some(state), available),
            None => (Some(Phase::Failed), None),
        };
        ""
    }
}
fn choose(s: &mut State, tx: &mut Tx) {
    if !s.ready() || !s.updater.can_stage() {
        return;
    }
    let title = crate::locale::Locale::system().text("Verify installer");
    tx.open_file(
        FileDialogOptions {
            title: title.into(),
            ..Default::default()
        }
        .add_to_recent(false),
        |s: &mut State, value, _| match value {
            Ok(Some(path)) if path.is_absolute() => {
                if !s.ready() || !s.updater.can_stage() {
                    return;
                }
                match path
                    .to_str()
                    .and_then(|p| Call::json("update-stage", serde_json::json!({"path":p})).ok())
                {
                    Some(call) => s.dispatch(Job::Update(Op::Stage), call),
                    None => s.message = "Choose an absolute file path.",
                }
            }
            Ok(Some(_)) => s.message = "Choose an absolute file path.",
            Ok(None) => (),
            Err(_) => s.message = "Could not open the file chooser.",
        },
    );
}
pub(super) fn view(s: &State, t: Tone) -> El {
    let note = match s.updater.state {
        None => "Check your trusted preview feed. Installing an update is always manual.",
        Some(Phase::Unsupported) => {
            "Verified staging is available only for the Windows x64 preview."
        }
        Some(Phase::Unconfigured) => {
            "No trusted update feed configured. No network request was made."
        }
        Some(Phase::Current) => "This version matches the trusted feed.",
        Some(Phase::Older) => "The trusted feed is older. No downgrade is offered.",
        Some(Phase::Available) => "A newer version is available. Choose its installer to verify.",
        Some(Phase::Verified) => "Installer verified and staged. Open it yourself to install.",
        Some(Phase::Failed) => "Could not verify the update. Nothing was installed.",
    };
    let mut list = col()
        .gap(10.)
        .child(
            text(format!(
                "{} {}",
                t.lang.text("Installed version"),
                env!("CARGO_PKG_VERSION")
            ))
            .font(t.font(TextStyle::new(15., 630.)))
            .color(t.ink),
        )
        .child(
            text(t.lang.text(note))
                .font(t.font(TextStyle::new(13., 450.)))
                .color(t.muted)
                .wrap(),
        );
    if let Some(version) = &s.updater.available {
        let hint = if s.updater.state == Some(Phase::Verified) {
            format!("verified-updates/relay-rs-{version}-windows-x64-desktop-preview.msi")
        } else {
            format!("{} {version}", t.lang.text("Feed version"))
        };
        list = list.child(
            text(hint)
                .font(t.font(TextStyle::new(13., 540.)))
                .color(t.ink)
                .wrap(),
        );
    }
    let check = ui::button(
        "check-update",
        "Check for updates",
        Some(Icon::Sync),
        t,
        s.ready(),
        false,
        |s, _| s.dispatch(Job::Update(Op::Check), Call::plain("update-check")),
    );
    list = list.child(check);
    if s.updater.can_stage() {
        list = list.child(ui::button(
            "stage-update",
            "Verify installer",
            Some(Icon::Check),
            t,
            s.ready(),
            true,
            choose,
        ));
    }
    list
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn response(phase: &str, offered: Option<&str>, staged: Option<&str>, auto: bool) -> Reply {
        serde_json::from_value(json!({"ok":true,"schema":1,"update_state":phase,"available_version":offered,"current_version":env!("CARGO_PKG_VERSION"),"staged_installer":staged,"auto_install":auto})).unwrap()
    }
    #[test]
    fn explicit_signed_receipts_only() {
        let current = env!("CARGO_PKG_VERSION");
        let (major, minor, patch) = version(current).expect("valid packaged MSI version");
        let (a, b, c) = if let Some(next) = patch.checked_add(1) {
            (major, minor, next)
        } else if let Some(next) = minor.checked_add(1) {
            (major, next, 0)
        } else {
            (major.checked_add(1).expect("newer MSI version"), 0, 0)
        };
        let offered = format!("{a}.{b}.{c}");
        let path = format!(
            r"C:\Private\verified-updates\relay-rs-{offered}-windows-x64-desktop-preview.msi"
        );
        let mut model = Model::default();
        let same_version = response("available", Some(current), None, false);
        assert!(receipt(Op::Check, None, &same_version).is_none());
        model.finish(
            Op::Check,
            Ok(&response("available", Some(&offered), None, false)),
        );
        assert!(model.can_stage());
        let r = response("verified", Some(&offered), Some(&path), false);
        assert!(receipt(Op::Check, Some(&offered), &r).is_none());
        model.finish(Op::Stage, Ok(&r));
        assert_eq!(model.state, Some(Phase::Verified));
        assert!(!model.can_stage());
    }
    #[test]
    fn reject_unknown_unsafe_or_inconsistent_update_shapes() {
        for bad in [
            response("available", Some("1.0.0"), None, true),
            response("available", Some("0.01.2"), None, false),
            response("available", Some("0.0.1"), None, false),
            response("unsupported_install", Some("0.2.3"), None, false),
            response("verified", Some("0.2.4"), Some("/tmp/bad"), false),
        ] {
            assert!(receipt(Op::Check, None, &bad).is_none());
            assert!(receipt(Op::Stage, Some("0.2.3"), &bad).is_none());
        }
        assert!(
            receipt(
                Op::Check,
                None,
                &response("unsupported_install", None, None, false)
            )
            .is_some()
        );
    }
}
