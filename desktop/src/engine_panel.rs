//! Explicit selection of a pre-existing local engine. Choosing a file only
//! creates a draft. Only the adjacent Slyne companion receives it, on Save.
use super::*;
use crate::cli::Reply;
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize)]
pub(crate) struct Wire {
    scope: String,
    state: String,
    revision: Option<String>,
    metadata_only: bool,
    compatibility_checked: bool,
    executed: bool,
    applied_live: bool,
    changed: bool,
}
impl Wire {
    fn typed(&self) -> bool {
        self.scope == "explicit_local_engine_setting"
            && self.metadata_only
            && !self.compatibility_checked
            && !self.executed
            && !self.applied_live
    }
    fn revision(&self) -> Option<&str> {
        let revision = self.revision.as_deref()?;
        (revision.len() == 64
            && revision
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
        .then_some(revision)
    }
    fn label(&self) -> Option<&'static str> {
        match self.state.as_str() {
            "not_selected" => Some("No local engine selected"),
            "command_unchecked" => Some("Engine command not checked"),
            "file_present" => Some("Local engine file found"),
            "file_missing" => Some("Saved engine file missing"),
            "file_unreadable" => Some("Saved engine file cannot be read"),
            "file_not_executable" => Some("Saved engine file is not executable"),
            "invalid_path" => Some("Saved engine path is not supported"),
            "invalid_setting" => Some("Engine setting needs attention"),
            _ => None,
        }
    }
}
pub(crate) struct Draft {
    path: String,
    revision: String,
}
fn valid_reply(r: &Reply) -> Option<&Wire> {
    let w = r.engine_setup.as_ref()?;
    (r.ok && r.schema == Some(1) && w.typed() && w.label().is_some()).then_some(w)
}
fn current(s: &State) -> Option<&Wire> {
    valid_reply(s.status.as_ref()?).filter(|w| !w.changed)
}
fn revision(s: &State) -> Option<&str> {
    current(s)?.revision()
}
fn in_panel(s: &State) -> bool {
    s.screen == Screen::Settings && s.section == SettingsSection::Engine
}
pub(super) fn open(s: &mut State) {
    if !in_panel(s) {
        s.open_screen(Screen::Settings);
        s.section = SettingsSection::Engine;
        s.engine_draft = None;
    }
}
pub(super) fn shortcut(s: &State, t: Tone) -> Option<El> {
    let engine = current(s)?;
    if engine.state == "file_present" || live(s) == Live::On {
        return None;
    }
    Some(
        row()
            .key("engine-setup-shortcut")
            .w_full()
            .center_y()
            .gap(9.)
            .child(glyph(Icon::Terminal, 18., t.muted))
            .child(
                copy(t, engine.label()?, EMPH, t.ink)
                    .wrap()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(button(
                "engine-setup-open",
                "Engine settings",
                Some(Icon::Arrow),
                t,
                true,
                false,
                |s, _| open(s),
            )),
    )
}
fn choose(s: &mut State, tx: &mut Tx) {
    if !s.ready() || !in_panel(s) {
        return;
    }
    let Some(expected) = revision(s).map(str::to_owned) else {
        return;
    };
    let lang = Locale::system();
    let options = FileDialogOptions {
        title: lang.text("Choose engine file").into(),
        ..Default::default()
    }
    .add_to_recent(false);
    let options = if cfg!(windows) {
        options.filter(lang.text("Executable files"), &["exe"])
    } else {
        options
    };
    tx.open_file(options, move |s: &mut State, result, tx| {
        if !in_panel(s) || !s.ready() || revision(s) != Some(expected.as_str()) {
            return;
        }
        match result {
            Ok(Some(path)) => {
                let candidate = path.to_str().filter(|path| {
                    Path::new(path).is_absolute()
                        && path.len() <= 4096
                        && !path.chars().any(char::is_control)
                });
                if let Some(candidate) = candidate {
                    s.engine_draft = Some(Draft {
                        path: candidate.into(),
                        revision: expected.clone(),
                    });
                    s.message = "";
                    tx.focus("engine-save", true);
                } else {
                    s.message = "Choose an absolute file path.";
                }
            }
            Ok(None) => (),
            Err(_) => s.message = "Could not open the file chooser.",
        }
    });
}
fn save(s: &mut State, _: &mut Tx) {
    if !s.ready() || !in_panel(s) {
        return;
    }
    let Some(draft) = &s.engine_draft else {
        return;
    };
    if revision(s) != Some(draft.revision.as_str()) {
        s.engine_draft = None;
        s.message = "Engine setting changed. Choose the file again.";
        return;
    }
    match Call::json(
        "engine-set",
        serde_json::json!({"path":draft.path,"if_revision":draft.revision}),
    ) {
        Ok(call) => {
            s.engine_saving_revision = Some(draft.revision.clone());
            s.dispatch(Job::EngineSave, call);
        }
        Err(error) => s.message = error,
    }
}
pub(crate) fn finished(s: &mut State, response: Result<&Reply, &'static str>) -> &'static str {
    let expected = s.engine_saving_revision.take();
    let reply = match response {
        Ok(reply) => reply,
        Err(err) => return err,
    };
    if valid_reply(reply).is_some_and(|w| {
        w.state == "file_present"
            && expected.as_deref().is_some_and(|previous| {
                w.revision()
                    .is_some_and(|revision| (revision != previous) == w.changed)
            })
    }) {
        s.engine_draft = None;
        return "Engine file saved for the next run. Nothing was started.";
    }
    match reply.browser_wire.error.as_deref() {
        Some("engine_selection_changed") => {
            s.engine_draft = None;
            "Engine setting changed. Choose the file again."
        }
        Some("engine_file_missing") => "That file no longer exists.",
        Some("engine_file_unreadable") => "That file could not be read.",
        Some("engine_file_not_executable") => "Choose an executable file.",
        Some("engine_invalid_path") => "Choose a supported local executable file.",
        Some("engine_profile_not_regular") => "This profile is not a regular file. Nothing was changed.",
        _ => "Could not save the engine setting.",
    }
}
pub(super) fn view(s: &State, t: Tone) -> El {
    let (label, configured) = current(s)
        .map(|w| {
            (
                w.label().unwrap_or("Engine status unavailable"),
                w.state == "file_present",
            )
        })
        .unwrap_or(("Engine status unavailable", false));
    let available = s.ready() && revision(s).is_some();
    let mut set = col()
        .key("local-engine-settings")
        .w_full()
        .gap(9.)
        .child(
            row()
                .gap(8.)
                .center_y()
                .child(glyph(Icon::Terminal, 18., t.muted))
                .child(copy(t, "Local engine", H2, t.ink)),
        )
        .child(copy(t, label, EMPH, t.ink).key("engine-file-state"))
        .child(
            copy(
                t,
                if configured {
                    "Only the file was checked. App routing availability is separate."
                } else {
                    "Choose a trusted Mihomo executable already on this computer."
                },
                BODY,
                t.muted,
            )
            .wrap(),
        )
        .child(
            row()
                .gap(7.)
                .child(button(
                    "engine-choose",
                    "Choose engine file",
                    Some(Icon::Import),
                    t,
                    available,
                    true,
                    choose,
                ))
                .child(button(
                    "engine-refresh",
                    "Check status",
                    Some(Icon::Sync),
                    t,
                    s.ready(),
                    false,
                    |s, _| s.refresh(),
                )),
        );
    if let Some(draft) = &s.engine_draft {
        let name = Path::new(&draft.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("—")
            .replace(
                [
                    '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}',
                    '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
                ],
                "",
            );
        set = set.child(
            col()
                .key("engine-selection-draft")
                .w_full()
                .gap(7.)
                .padding(10.)
                .fill(t.layer)
                .border(1., t.edge)
                .radius(7.)
                .child(txt(display_label(&name, 42), EMPH, t.ink).wrap())
                .child(
                    copy(
                        t,
                        "Saving does not start or verify this program.",
                        SMALL,
                        t.muted,
                    )
                    .wrap(),
                )
                .child(
                    row()
                        .gap(7.)
                        .child(button(
                            "engine-save",
                            "Save for next run",
                            Some(Icon::Check),
                            t,
                            available && revision(s) == Some(draft.revision.as_str()),
                            true,
                            save,
                        ))
                        .child(button(
                            "engine-cancel",
                            "Cancel",
                            None,
                            t,
                            !s.busy,
                            false,
                            |s, _| s.engine_draft = None,
                        )),
                ),
        );
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const NEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    fn response(revision: &str, executed: bool, applied_live: bool) -> Reply {
        serde_json::from_value(json!({"schema":1,"ok":true,"engine_setup":{
            "scope":"explicit_local_engine_setting","state":"file_present","revision":revision,
            "metadata_only":true,"compatibility_checked":false,"executed":executed,
            "applied_live":applied_live,"changed":true
        }}))
        .unwrap()
    }
    #[test]
    fn saves_only_on_a_confirmed_metadata_receipt() {
        let mut s = State::default();
        s.engine_draft = Some(Draft {
            path: "/test/fixture-engine".into(),
            revision: OLD.into(),
        });
        for reply in [
            response(NEW, true, false),
            response(NEW, false, true),
            response(OLD, false, false),
        ] {
            s.engine_saving_revision = Some(OLD.into());
            assert_eq!(
                finished(&mut s, Ok(&reply)),
                "Could not save the engine setting."
            );
            assert!(s.engine_draft.is_some());
        }
        s.engine_saving_revision = Some(OLD.into());
        assert_eq!(
            finished(&mut s, Ok(&response(NEW, false, false))),
            "Engine file saved for the next run. Nothing was started."
        );
        assert!(s.engine_draft.is_none());
    }
    #[test]
    fn overview_and_settings_expose_the_localized_setup_without_a_routing_claim() {
        let status = |state: &str| {
            serde_json::from_value(json!({"schema":1,"ok":true,"running":false,"mode":"unavailable",
                "engine_setup":{"scope":"explicit_local_engine_setting","state":state,"revision":OLD,
                "metadata_only":true,"compatibility_checked":false,"executed":false,"applied_live":false,"changed":false}
            })).unwrap()
        };
        let overview = State {
            status: Some(status("not_selected")),
            ..Default::default()
        };
        let mut rt = rune::Runtime::new(
            overview,
            crate::ui::view,
            (675.0, 480.0),
            rune::Env::default(),
        );
        rt.set_languages(["zh-CN", "en"]);
        rt.frame(0.0);
        let tree = rt.accessibility_tree();
        let setup = tree
            .nodes
            .iter()
            .find(|(_, n)| n.author_id() == Some("engine-setup-open"))
            .expect("overview engine shortcut");
        assert_eq!(setup.1.label(), Some("设置引擎"));
        let mut panel = State {
            status: Some(status("file_missing")),
            render_fixture: true,
            ..Default::default()
        };
        open(&mut panel);
        assert!(in_panel(&panel) && live(&panel) == Live::Unavailable);
        panel.engine_draft = Some(Draft {
            path: "/sensitive-prefix/fixture-engine".into(),
            revision: OLD.into(),
        });
        let mut rt =
            rune::Runtime::new(panel, crate::ui::view, (675.0, 480.0), rune::Env::default());
        rt.set_languages(["en"]);
        rt.set_system_dark(true);
        rt.frame(0.0);
        let tree = rt.accessibility_tree();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.author_id() == Some("engine-save")
                    && n.label() == Some("Save for next run"))
        );
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, n)| n.label().is_some_and(|x| x.contains("/sensitive-prefix/")))
        );
    }
    #[test]
    fn legacy_companion_never_claims_engine_readiness() {
        let old: Reply = serde_json::from_value(json!({"schema":1,"ok":true,
            "running":false,"mode":"unavailable"}))
        .unwrap();
        let s = State {
            status: Some(old),
            ..Default::default()
        };
        assert!(current(&s).is_none() && revision(&s).is_none());
    }
}
