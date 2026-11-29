use crate::dto::{Money, SessionPackageStatusView};
use crate::error::{Result, fail};
use serde_json::Value;

/// Closed, read-only projection. Never copy financial/internal account payloads.
pub(crate) fn map_session_packages(value: &Value) -> Result<Vec<SessionPackageStatusView>> {
    let Some(rows) = value.get("session_packages") else {
        return Ok(vec![]);
    };
    let rows = rows.as_array().filter(|r| r.len() <= 1000).ok_or_else(|| fail("invalid_panel_response"))?;
    let keys = value["inference_keys"].as_array().ok_or_else(|| fail("invalid_panel_response"))?;
    rows.iter().map(|row| {
        let id = row["api_key_id"].as_str().filter(|s| !s.is_empty() && s.len() <= 128)
            .filter(|id| keys.iter().any(|key| key["api_key_id"].as_str() == Some(id)))
            .ok_or_else(|| fail("account_scope_mismatch"))?;
        let mut result = SessionPackageStatusView {
            api_key_id: id.into(), binding_revision: row["binding_revision"].as_u64().unwrap_or(0),
            order_id: None, name: None, state: "unknown".into(), kind: None,
            starts_at: None, ends_at: None, remaining_tokens: None, remaining_amount: None,
            reserved_tokens: None, reserved_amount: None, concurrency: None, rpm: None,
            available_concurrency: None, remaining_rpm: None, reserved_generations: None,
        };
        if row["contract"].as_str() != Some("session-packages-v1") || row["binding_revision"].as_u64().is_none() {
            return Ok(result);
        }
        let Some(state) = row["state"].as_str().filter(|s| matches!(*s,
            "active" | "upcoming" | "expired" | "exhausted" | "refunded" | "review" | "unavailable" | "model_unavailable")) else {
            return Ok(result);
        };
        if matches!(state, "unavailable" | "model_unavailable") && row["order_id"].is_null() {
            result.state = state.into();
            return Ok(result);
        }
        let valid_kind = row["kind"].as_str().filter(|k| matches!(*k, "tokens" | "amount" | "rate"));
        let sources = row["sources"].as_array().filter(|a| !a.is_empty() && a.len() <= 3);
        if valid_kind.is_none() || !sources.is_some_and(|a| a.iter().all(|v| matches!(v.as_str(), Some("openai_api" | "deepseek_api" | "messages_api")))) {
            return Ok(result);
        }
        let utc = |field: &str| -> Option<String> {
            let parsed = chrono::DateTime::parse_from_rfc3339(row[field].as_str()?).ok()?;
            (parsed.offset().local_minus_utc() == 0).then(|| parsed.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        };
        let starts = utc("starts_at");
        let ends = utc("ends_at");
        if starts.is_none() || ends.is_none() || starts >= ends {
            return Ok(result);
        }
        let currency = row["currency"].as_str().filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()));
        let money = |amount: &Value| -> Option<Money> {
            let text = amount.as_str()?;
            let parts: Vec<_> = text.split('.').collect();
            if text.is_empty() || text.len() > 32 || parts.len() > 2 || parts.iter().any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
                || (parts.len() == 2 && parts[1].len() > 8) {
                return None;
            }
            Some(Money { amount: Some(text.into()), currency: Some(currency?.into()), status: "known".into() })
        };
        result.order_id = row["order_id"].as_str().filter(|s| !s.is_empty() && s.len() <= 128).map(str::to_owned);
        if result.order_id.is_none() { return Ok(result); }
        result.name = row["name"].as_str().filter(|s| s.len() <= 400).map(str::to_owned);
        result.kind = valid_kind.map(str::to_owned);
        result.state = state.into();
        result.starts_at = starts;
        result.ends_at = ends;
        result.remaining_tokens = row["remaining"]["tokens"].as_u64();
        result.remaining_amount = money(&row["remaining"]["amount"]);
        result.reserved_tokens = row["reserved"]["tokens"].as_u64();
        result.reserved_amount = money(&row["reserved"]["amount"]);
        result.concurrency = row["concurrency"].as_u64();
        result.rpm = row["rpm"].as_u64();
        result.available_concurrency = row["remaining"]["concurrency"].as_u64();
        result.remaining_rpm = row["remaining"]["rpm"].as_u64();
        result.reserved_generations = row["reserved"]["generations"].as_u64();
        if (valid_kind == Some("tokens") && result.remaining_tokens.is_none())
            || (valid_kind == Some("amount") && result.remaining_amount.is_none())
            || (valid_kind == Some("rate") && (result.concurrency.is_none_or(|v| v == 0) || result.rpm.is_none_or(|v| v == 0)
                || result.available_concurrency.is_none() || result.remaining_rpm.is_none() || result.reserved_generations.is_none())) {
            result.state = "unknown".into();
        }
        Ok(result)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wire() -> Value {
        json!({"inference_keys":[{"api_key_id":"key-1"}],"session_packages":[{
            "contract":"session-packages-v1","api_key_id":"key-1","binding_revision":2,
            "order_id":"order-1","name":"A session","state":"active","kind":"amount","currency":"CNY",
            "starts_at":"2026-11-29T00:00:00Z","ends_at":"2026-11-29T01:00:00Z",
            "remaining":{"tokens":null,"amount":"6.90000000"},"reserved":{"tokens":1200,"amount":"0.10000000"},
            "sources":["openai_api"],"internal_cost":"must never project"}]})
    }

    #[test]
    fn maps_only_authorized_read_only_status_and_decimal_currency() {
        let rows = map_session_packages(&wire()).unwrap();
        assert_eq!(rows[0].state, "active");
        assert_eq!(rows[0].remaining_amount.as_ref().unwrap().amount.as_deref(), Some("6.90000000"));
        let safe = serde_json::to_string(&rows).unwrap();
        assert!(!safe.contains("internal_cost"));
        let mut foreign = wire(); foreign["session_packages"][0]["api_key_id"] = json!("foreign-key");
        assert!(map_session_packages(&foreign).is_err());
    }

    #[test]
    fn unknown_variants_remain_unknown_and_legacy_has_no_invented_package() {
        let mut unknown = wire(); unknown["session_packages"][0]["contract"] = json!("future-v9");
        assert_eq!(map_session_packages(&unknown).unwrap()[0].state, "unknown");
        assert!(map_session_packages(&json!({})).unwrap().is_empty());
        let mut invalid = wire(); invalid["session_packages"][0]["remaining"]["amount"] = json!(0);
        assert_eq!(map_session_packages(&invalid).unwrap()[0].state, "unknown");
    }
}
