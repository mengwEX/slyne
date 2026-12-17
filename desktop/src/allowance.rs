//! Provider metadata only. This projection never derives a plan from Relay's own traffic.
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Plan {
    pub basis: String,
    pub state: String,
    pub remaining_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expires_at_unix: Option<u64>,
    pub resets_at_unix: Option<u64>,
    pub observed_at_unix: Option<u64>,
    pub remaining_basis: Option<String>,
}

impl Plan {
    pub fn verified(&self) -> bool {
        self.basis == "provider_metadata" && matches!(self.state.as_str(), "reported" | "partial")
    }

    pub fn remaining(&self) -> Option<u64> {
        if !self.verified()
            || !matches!(
                self.remaining_basis.as_deref(),
                Some("reported" | "calculated_from_reported_fields")
            )
        {
            return None;
        }
        self.remaining_bytes
            .filter(|x| self.total_bytes.is_none_or(|total| *x <= total))
    }
}

/// Format only the UTC dates representable by the provider contract. Explicit UTC avoids
/// ambiguous interpretation on systems with very different timezones or missing tzdata.
pub fn utc(seconds: Option<u64>) -> Option<String> {
    let s = seconds.filter(|s| (1..=253_402_300_799).contains(s))?;
    let days = s / 86400;
    let shifted = days + 719468;
    let era = shifted / 146097;
    let day = shifted % 146097;
    let yr = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let doy = day - (365 * yr + yr / 4 - yr / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yr + era * 400 + u64::from(m <= 2);
    Some(format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        s % 86400 / 3600,
        s % 3600 / 60
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timezone_is_explicit_and_unsupported_dates_are_missing() {
        assert_eq!(utc(Some(1)).as_deref(), Some("1970-01-01 00:00 UTC"));
        assert_eq!(
            utc(Some(951_827_696)).as_deref(),
            Some("2000-02-29 12:34 UTC")
        );
        assert_eq!(
            utc(Some(2_000_000_000)).as_deref(),
            Some("2033-05-18 03:33 UTC")
        );
        assert_eq!(
            utc(Some(253_402_300_799)).as_deref(),
            Some("9999-12-31 23:59 UTC")
        );
        for input in [None, Some(0), Some(u64::MAX)] {
            assert_eq!(utc(input), None);
        }
    }

    #[test]
    fn never_infer_unknown_or_untrusted_remaining_from_total_or_use() {
        let mut a:Plan=serde_json::from_str(r#"{"state":"partial","basis":"provider_metadata","total_bytes":500,"remaining_bytes":0,"remaining_basis":"reported"}"#).unwrap();
        assert_eq!(a.remaining(), Some(0));
        a.remaining_basis = None;
        assert_eq!(a.remaining(), None);
        a.remaining_basis = Some("reported".into());
        a.basis = "engine".into();
        assert_eq!(a.remaining(), None);
        a.basis = "provider_metadata".into();
        a.remaining_bytes = Some(501);
        assert_eq!(a.remaining(), None);
        a.state = "unknown".into();
        a.remaining_bytes = Some(12);
        assert_eq!(a.remaining(), None);
    }
}
