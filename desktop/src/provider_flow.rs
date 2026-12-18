//! User-initiated, one-use source address entry. Never store it in an inventory, a log,
//! an argument, a persistent control, or a visual preview. The real client validates TLS.
use super::*;
use crate::cli::Reply;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Caps {
    pub https_import: bool,
    pub https_refresh: bool,
    pub address_stored: Option<bool>,
}
#[derive(Default)]
pub struct Model {
    pub caps: Option<Caps>,
    pub expanded: Option<String>,
    pub pending: Option<String>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Operation {
    Add,
    Refresh,
}
fn permitted(s: &State, op: Operation) -> bool {
    s.provider.caps.is_some_and(|c| {
        c.address_stored == Some(false)
            && if op == Operation::Add {
                c.https_import
            } else {
                c.https_refresh
            }
    })
}
pub(crate) fn clear_input(s: &mut State) {
    s.subscription = rune::SecretInput::new("");
    s.provider.expanded = None;
}
fn send(s: &mut State, op: Operation, id: Option<String>) {
    if !s.ready() || !permitted(s, op) {
        return;
    }
    let source_id = match (op, id) {
        (Operation::Refresh, Some(id))
            if s.provider.expanded.as_ref() == Some(&id)
                && s.sources
                    .as_ref()
                    .is_some_and(|a| a.iter().any(|x| x.id == id)) =>
        {
            id
        }
        (Operation::Add, None) if crate::valid_source_label(s.source_label.text.trim()) => {
            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            format!("source-{epoch:x}")
        }
        _ => return,
    };
    let secret = s.subscription.take_secret(); // clears UI even on a validation or network error.
    let result = secret.expose_secret(|value| {
        let value = value.trim();
        if value.len() > 8192
            || value.chars().any(char::is_control)
            || !value
                .get(..8)
                .is_some_and(|v| v.eq_ignore_ascii_case("https://"))
        {
            return Err("Use an HTTPS address without embedded credentials or fragments.");
        }
        #[derive(Serialize)]
        struct Request<'a> {
            source_id: &'a str,
            source: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            label: Option<&'a str>,
        }
        let label = if op == Operation::Add {
            Some(s.source_label.text.trim())
        } else {
            None
        };
        Call::json(
            if op == Operation::Add {
                "source-import"
            } else {
                "source-refresh"
            },
            Request {
                source_id: &source_id,
                source: value,
                label,
            },
        )
    });
    match result {
        Ok(call) => {
            s.provider.pending = Some(source_id);
            s.dispatch(Job::Remote(op), call);
        }
        Err(e) => s.message = e,
    }
}
pub fn confirmed(model: &Model, r: &Reply) -> bool {
    r.ok && r.address_stored == Some(false)
        && model.pending.is_some()
        && r.refreshed_source_id.as_ref() == model.pending.as_ref()
        && r.sources
            .as_ref()
            .is_some_and(|xs| xs.iter().any(|x| Some(&x.id) == model.pending.as_ref()))
}
pub fn result(s: &mut State, op: Operation, result: Result<&Reply, &'static str>) -> &'static str {
    if let Ok(r) = result
        && confirmed(&s.provider, r)
    {
        s.source_focus = s.provider.pending.clone();
        s.provider.expanded = None;
        s.plan_details_for = None;
        if op == Operation::Add {
            s.source_form = false;
            s.source_label = rune::TextEdit::new("");
        }
        return "Source refreshed. Address not saved.";
    }
    let code = result
        .ok()
        .and_then(|r| r.browser_wire.error.as_deref())
        .unwrap_or("");
    match code {
        "source_changed_during_refresh" => {
            "The source changed during refresh. Your newer settings were kept."
        }
        "source_requires_https_without_userinfo_or_fragment"
        | "invalid_provider_url"
        | "source_requires_https" => {
            "Use an HTTPS address without embedded credentials or fragments."
        }
        "no_supported_nodes"
        | "provider_body_too_large"
        | "provider_body_unreadable_or_too_large" => {
            "The response did not contain a usable source. Nothing was replaced."
        }
        "provider_request_failed" | "source_not_found" | "source_refresh_failed" => {
            "Refresh failed. Previously saved source data was not replaced."
        }
        status if status.starts_with("provider_http_error_") => {
            "Refresh failed. Previously saved source data was not replaced."
        }
        _ => "Could not verify this refresh. Reload the source list to check.",
    }
}
fn address(s: &State, t: Tone) -> El {
    secret_input(&s.subscription, t.font(BODY))
        .key("source-address")
        .label(t.lang.text("Private HTTPS subscription address"))
        .color(t.ink)
        .on_secret_edit(|s: &mut State| &mut s.subscription)
        .h(35.)
        .w_full()
        .px(8.)
        .fill(t.base)
        .border(1., t.edge)
        .radius(4.)
        .disabled(s.busy)
}
pub fn add(s: &State, t: Tone) -> Option<El> {
    if !permitted(s, Operation::Add) {
        return None;
    }
    Some(
        col()
            .key("source-url-add")
            .w_full()
            .gap(7.)
            .child(copy(t, "Private HTTPS subscription address", EMPH, t.ink))
            .child(address(s, t))
            .child(
                copy(
                    t,
                    "Used once; the subscription address is not saved.",
                    SMALL,
                    t.muted,
                )
                .wrap(),
            )
            .child(button(
                "source-url-submit",
                "Add from address",
                Some(Icon::Plus),
                t,
                s.ready()
                    && !s.subscription.is_empty()
                    && crate::valid_source_label(s.source_label.text.trim()),
                true,
                |s, _| send(s, Operation::Add, None),
            )),
    )
}
pub fn refresh(s: &State, t: Tone, id: &str) -> Option<El> {
    if !permitted(s, Operation::Refresh) {
        return None;
    }
    let open = s.provider.expanded.as_deref() == Some(id);
    let selected = id.to_owned();
    let button_ = button(
        "source-update-address",
        if open {
            "Cancel refresh"
        } else {
            "Refresh from address"
        },
        Some(if open { Icon::Up } else { Icon::Sync }),
        t,
        s.ready(),
        false,
        move |s, tx| {
            clear_input(s);
            if !open {
                s.provider.expanded = Some(selected.clone());
                tx.focus("source-address", true);
            }
        },
    );
    let mut e = col()
        .key("source-url-refresh")
        .w_full()
        .gap(7.)
        .child(button_);
    if open {
        let id = id.to_owned();
        e = e
            .child(copy(t, "Private HTTPS subscription address", EMPH, t.ink))
            .child(address(s, t))
            .child(
                copy(
                    t,
                    "Used once; the subscription address is not saved.",
                    SMALL,
                    t.muted,
                )
                .wrap(),
            )
            .child(button(
                "source-url-submit",
                "Refresh now",
                Some(Icon::Sync),
                t,
                s.ready() && !s.subscription.is_empty(),
                true,
                move |s, _| send(s, Operation::Refresh, Some(id.clone())),
            ));
    }
    Some(e)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipts_must_match_source_and_promise_not_to_save_address() {
        let m = Model {
            pending: Some("a".into()),
            ..Default::default()
        };
        let reply = |id: &str, stored: bool| {
            serde_json::from_value::<Reply>(serde_json::json!({"ok":true,"address_stored":stored,"refreshed_source_id":id,"sources":[{"id":"a","label":"One","nodes":[]}]})).unwrap()
        };
        assert!(confirmed(&m, &reply("a", false)));
        assert!(!confirmed(&m, &reply("b", false)));
        assert!(!confirmed(&m, &reply("a", true)));
    }
}
