//! Plan allowance from optional provider-reported metadata. Never uses Relay traffic counters.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::File,
    io::Read,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX: u64 = 4096;
const LAST_UTC_SECOND: u64 = 253_402_300_799;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Report {
    upload_bytes: Option<u64>,
    download_bytes: Option<u64>,
    total_bytes: Option<u64>,
    remaining_bytes: Option<u64>,
    remaining_basis: Option<String>,
    expires_at_unix: Option<u64>,
    resets_at_unix: Option<u64>,
    observed_at_unix: Option<u64>,
}
impl Report {
    pub fn view(&self) -> Value {
        let state = if self.remaining_bytes.is_some() && self.expires_at_unix.is_some() {
            "reported"
        } else if self.upload_bytes.is_some()
            || self.download_bytes.is_some()
            || self.total_bytes.is_some()
            || self.remaining_bytes.is_some()
            || self.expires_at_unix.is_some()
            || self.resets_at_unix.is_some()
        {
            "partial"
        } else {
            "unknown"
        };
        let mut value = serde_json::to_value(self).expect("serializable report");
        value["state"] = Value::String(state.into());
        value["basis"] = Value::String("provider_metadata".into());
        value
    }
}
fn uint(text: Option<&str>) -> Option<u64> {
    let text = text?.trim();
    if text.is_empty() || !text.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}
fn timestamp(value: Option<u64>) -> Option<u64> {
    value.filter(|n| (1..=LAST_UTC_SECOND).contains(n))
}
fn from_fields(field: impl Fn(&str) -> Option<u64>) -> Report {
    let upload_bytes = field("upload_bytes");
    let download_bytes = field("download_bytes");
    let total_bytes = field("total_bytes");
    let reported = field("remaining_bytes").filter(|r| total_bytes.is_none_or(|t| *r <= t));
    let mut remaining_bytes = reported;
    let mut remaining_basis = reported.map(|_| "reported".to_string());
    if remaining_bytes.is_none() && field("remaining_bytes").is_none() {
        if let (Some(up), Some(down), Some(total)) = (upload_bytes, download_bytes, total_bytes)
            && let Some(used) = up.checked_add(down)
        {
            remaining_bytes = Some(total.saturating_sub(used));
            remaining_basis = Some("calculated_from_reported_fields".to_owned());
        }
    }
    Report {
        upload_bytes,
        download_bytes,
        total_bytes,
        remaining_bytes,
        remaining_basis,
        expires_at_unix: timestamp(field("expires_at_unix")),
        resets_at_unix: timestamp(field("resets_at_unix")),
        observed_at_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs()),
    }
}

#[derive(Deserialize)]
struct Export {
    upload_bytes: Option<Value>,
    download_bytes: Option<Value>,
    total_bytes: Option<Value>,
    remaining_bytes: Option<Value>,
    expires_at_unix: Option<Value>,
    resets_at_unix: Option<Value>,
}
fn parse(raw: &str) -> Report {
    let raw = raw.trim();
    if raw.starts_with('{') {
        let Ok(fields) = serde_json::from_str::<Export>(raw) else {
            return from_fields(|_| None);
        };
        return from_fields(|name| {
            match name {
                "upload_bytes" => fields.upload_bytes.as_ref(),
                "download_bytes" => fields.download_bytes.as_ref(),
                "total_bytes" => fields.total_bytes.as_ref(),
                "remaining_bytes" => fields.remaining_bytes.as_ref(),
                "expires_at_unix" => fields.expires_at_unix.as_ref(),
                "resets_at_unix" => fields.resets_at_unix.as_ref(),
                _ => None,
            }
            .and_then(Value::as_u64)
        });
    }
    let Some((header, data)) = raw.lines().next().and_then(|line| line.split_once(':')) else {
        return from_fields(|_| None);
    };
    if !header.eq_ignore_ascii_case("subscription-userinfo") || raw.lines().count() != 1 {
        return from_fields(|_| None);
    }
    let get = |key: &str| {
        let mut found = None;
        for part in data.split(';') {
            if let Some((k, v)) = part.split_once('=')
                && k.trim().eq_ignore_ascii_case(key)
            {
                if found.is_some() {
                    return None;
                }
                found = Some(v);
            }
        }
        uint(found)
    };
    from_fields(|name| match name {
        "upload_bytes" => get("upload"),
        "download_bytes" => get("download"),
        "total_bytes" => get("total").filter(|n| *n > 0),
        "expires_at_unix" => get("expire"),
        _ => None,
    })
}
/// Deliberately retain no raw HTTP header, extra fields or URL. A successful
/// response with absent/ambiguous/oversized metadata is an observation of unknown.
pub(crate) fn from_response(headers: &reqwest::header::HeaderMap) -> Report {
    let mut values = headers.get_all("subscription-userinfo").iter();
    let Some(value) = values.next() else { return from_fields(|_| None); };
    if values.next().is_some() || value.as_bytes().len() as u64 > MAX {
        return from_fields(|_| None);
    }
    match value.to_str() {
        Ok(data) => parse(&format!("Subscription-Userinfo:{data}")),
        Err(_) => from_fields(|_| None),
    }
}
pub fn read(path: &Path) -> Result<Report> {
    ensure!(
        crate::sources::local_file(path) && path.is_file(),
        "metadata_requires_absolute_local_file"
    );
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
        .map_err(|_| anyhow::anyhow!("provider_metadata_unreadable"))?;
    ensure!(bytes.len() as u64 <= MAX, "provider_metadata_too_large");
    Ok(match std::str::from_utf8(&bytes) {
        Ok(raw) => parse(raw),
        Err(_) => from_fields(|_| None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quota_and_expiry_independent_and_invalid_is_not_zero() {
        let pass = parse(
            "Subscription-Userinfo: upload=1024; download=2048; total=4096; expire=2000000000",
        );
        let pass = pass.view();
        assert_eq!(pass["remaining_bytes"], 1024);
        assert_eq!(pass["expires_at_unix"], 2000000000);
        assert_eq!(pass["state"], "reported");
        assert_eq!(pass["remaining_basis"], "calculated_from_reported_fields");
        let partial = parse("Subscription-Userinfo: upload=0; total=4096; expire=0").view();
        assert_eq!(partial["state"], "partial");
        assert!(partial["remaining_bytes"].is_null());
        assert!(partial["expires_at_unix"].is_null());
        let invalid = parse("body not metadata").view();
        assert_eq!(invalid["state"], "unknown");
        assert!(invalid["total_bytes"].is_null());
        let overflow =
            parse(r#"{"upload_bytes":18446744073709551615,"download_bytes":1,"total_bytes":8000}"#)
                .view();
        assert!(overflow["remaining_bytes"].is_null());
        let over =
            parse(r#"{"upload_bytes":5000,"download_bytes":5000,"total_bytes":8000}"#).view();
        assert_eq!(over["remaining_bytes"], 0);
    }
}
