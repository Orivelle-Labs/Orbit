use crate::dto::{
    ExclusivePackageView, Money, PackageChainView, PackageImageQuotaView, PackageImagesView,
    PackageModelView, PackagePeriodView, PackageReviewView, PackageWindowView,
    SessionPackageStatusView,
};
use crate::error::{Result, fail};
use serde_json::Value;
use std::collections::HashSet;

const MAX_SAFE_COUNT: u64 = 9_007_199_254_740_991;

fn text(value: &Value, max: usize) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control))
        .map(str::to_owned)
}
fn utc(value: &Value) -> Option<String> {
    let parsed = chrono::DateTime::parse_from_rfc3339(value.as_str()?).ok()?;
    (parsed.offset().local_minus_utc() == 0)
        .then(|| parsed.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}
fn count(value: &Value) -> Option<u64> {
    value.as_u64().filter(|n| *n <= MAX_SAFE_COUNT)
}
fn nullable_utc(row: &Value, field: &str) -> Option<Option<String>> {
    let value = row.get(field)?;
    if value.is_null() {
        Some(None)
    } else {
        utc(value).map(Some)
    }
}
fn optional_utc(value: &Option<String>) -> Option<Option<String>> {
    match value {
        None => Some(None),
        Some(value) => utc(&Value::String(value.clone())).map(Some),
    }
}
fn unknown(id: &str, revision: u64) -> SessionPackageStatusView {
    SessionPackageStatusView {
        contract: None,
        api_key_id: id.into(),
        binding_revision: revision,
        order_id: None,
        name: None,
        state: "unknown".into(),
        kind: None,
        starts_at: None,
        ends_at: None,
        remaining_tokens: None,
        remaining_amount: None,
        reserved_tokens: None,
        reserved_amount: None,
        concurrency: None,
        rpm: None,
        available_concurrency: None,
        remaining_rpm: None,
        reserved_generations: None,
        reason: None,
        next_step: None,
        retry_at: None,
        payg_fallback: None,
        models: vec![],
        period: None,
        window: None,
        images: None,
        review: None,
        chain: None,
        budget_basis: None,
        exclusive: None,
    }
}
fn map_exclusive(row: &Value, result: &mut SessionPackageStatusView) -> Option<()> {
    let wire = row.get("exclusive")?;
    let mut value: ExclusivePackageView = serde_json::from_value(wire.clone()).ok()?;
    if value.contract != "exclusive-account-v1"
        || value.order_revision == 0
        || value.order_revision > MAX_SAFE_COUNT
        || value
            .assignment_revision
            .is_some_and(|n| n == 0 || n > MAX_SAFE_COUNT)
        || !matches!(
            value.state.as_str(),
            "awaiting_assignment"
                | "reserved"
                | "awaiting_acceptance"
                | "active"
                | "closing"
                | "expired"
                | "refunded"
                | "review"
        )
        || (!matches!(result.state.as_str(), "model_unavailable" | "unavailable")
            && value.state != result.state)
        || row["payg_fallback"].as_bool() != Some(false)
    {
        return None;
    }
    value.delivered_at = nullable_utc(wire, "delivered_at")?;
    value.starts_at = nullable_utc(wire, "starts_at")?;
    value.ends_at = nullable_utc(wire, "ends_at")?;
    if value.starts_at != result.starts_at
        || value.ends_at != result.ends_at
        || value.remaining_seconds.is_some_and(|n| n > MAX_SAFE_COUNT)
        || value.assignment_delivered
            && (value.assignment_revision.is_none() || value.delivered_at.is_none())
        || value.state == "active" && (!value.assignment_delivered || value.starts_at.is_none())
    {
        return None;
    }
    let upstream = &mut value.upstream_usage;
    if !matches!(
        upstream.status.as_str(),
        "current" | "stale" | "failed" | "unavailable" | "historical"
    ) || upstream.windows.len() > 32
    {
        return None;
    }
    upstream.read_at = nullable_utc(&wire["upstream_usage"], "read_at")?;
    upstream.updated_at = nullable_utc(&wire["upstream_usage"], "updated_at")?;
    if (matches!(
        value.state.as_str(),
        "awaiting_assignment" | "reserved" | "awaiting_acceptance"
    ) || value.delivered_at.is_none())
        && (!upstream.windows.is_empty()
            || upstream.read_at.is_some()
            || upstream.updated_at.is_some())
        || value.state != "active"
            && !upstream.windows.is_empty()
            && upstream.status != "historical"
    {
        return None;
    }
    let mut seen = HashSet::new();
    for window in &mut upstream.windows {
        if text(&Value::String(window.id.clone()), 128).is_none()
            || !seen.insert(window.id.clone())
            || text(&Value::String(window.label.clone()), 200).is_none()
            || window
                .used_percent
                .is_some_and(|n| !n.is_finite() || n < 0.0)
            || window
                .window_seconds
                .is_some_and(|n| n == 0 || n > MAX_SAFE_COUNT)
        {
            return None;
        }
        window.resets_at = optional_utc(&window.resets_at)?;
    }
    let usage = &value.order_usage;
    if [usage.requests, usage.unknown_requests]
        .iter()
        .any(|n| *n > MAX_SAFE_COUNT)
        || usage.unknown_requests > usage.requests
        || [usage.tokens, usage.input_tokens, usage.output_tokens]
            .iter()
            .any(|n| n.is_some_and(|n| n > MAX_SAFE_COUNT))
        || match (usage.tokens, usage.input_tokens, usage.output_tokens) {
            (Some(total), Some(input), Some(output)) => {
                usage.unknown_requests != 0 || input.checked_add(output) != Some(total)
            }
            (None, None, None) => usage.unknown_requests == 0,
            _ => true,
        }
        || value.segments.len() > 1000
    {
        return None;
    }
    let mut previous_revision = 0;
    for segment in &mut value.segments {
        if segment.assignment_revision <= previous_revision
            || segment.assignment_revision > MAX_SAFE_COUNT
            || segment.requests > MAX_SAFE_COUNT
            || segment.tokens.is_some_and(|n| n > MAX_SAFE_COUNT)
        {
            return None;
        }
        previous_revision = segment.assignment_revision;
        segment.starts_at = utc(&Value::String(segment.starts_at.clone()))?;
        segment.ends_at = optional_utc(&segment.ends_at)?;
    }
    result.exclusive = Some(value);
    Some(())
}

fn valid_quota(q: &PackageImageQuotaView) -> bool {
    q.limit > 0
        && [q.limit, q.consumed, q.reserved, q.remaining]
            .iter()
            .all(|n| *n <= MAX_SAFE_COUNT)
        && q.remaining <= q.limit
}
fn map_new_kind(row: &Value, result: &mut SessionPackageStatusView) -> Option<()> {
    let review: PackageReviewView = serde_json::from_value(row.get("review")?.clone()).ok()?;
    if [review.generations, review.tokens, review.images]
        .iter()
        .any(|n| *n > MAX_SAFE_COUNT)
    {
        return None;
    }
    let mut chain: PackageChainView = serde_json::from_value(row.get("chain")?.clone()).ok()?;
    if text(&Value::String(chain.id.clone()), 128).is_none()
        || text(&Value::String(chain.current_order_id.clone()), 128).is_none()
        || chain.pending.len() > 1000
    {
        return None;
    }
    let mut seen = HashSet::new();
    for pending in &mut chain.pending {
        if !seen.insert(pending.order_id.clone())
            || text(&Value::String(pending.order_id.clone()), 128).is_none()
        {
            return None;
        }
        pending.starts_at = utc(&Value::String(pending.starts_at.clone()))?;
        pending.ends_at = utc(&Value::String(pending.ends_at.clone()))?;
        if pending.starts_at >= pending.ends_at {
            return None;
        }
    }
    if result.kind.as_deref() == Some("periodic_tokens") {
        // serde Option accepts absent fields, whereas the wire contract requires
        // explicit null for a constraint which does not apply.
        let period_wire = row.get("period")?;
        period_wire.get("limit")?;
        period_wire.get("remaining")?;
        let mut period: PackagePeriodView = serde_json::from_value(period_wire.clone()).ok()?;
        period.starts_at = utc(&Value::String(period.starts_at.clone()))?;
        period.ends_at = utc(&Value::String(period.ends_at.clone()))?;
        if Some(&period.id) != result.order_id.as_ref()
            || Some(&period.starts_at) != result.starts_at.as_ref()
            || Some(&period.ends_at) != result.ends_at.as_ref()
            || period.index > MAX_SAFE_COUNT
            || period.consumed > MAX_SAFE_COUNT
            || period.reserved > MAX_SAFE_COUNT
            || period.limit.is_some_and(|n| n == 0 || n > MAX_SAFE_COUNT)
            || period.remaining.is_some_and(|n| n > MAX_SAFE_COUNT)
            || period.limit.is_none() != period.remaining.is_none()
            || period
                .limit
                .zip(period.remaining)
                .is_some_and(|(limit, remaining)| remaining > limit)
        {
            return None;
        }
        let window_wire = row.get("window")?;
        if !window_wire.is_null() {
            window_wire.get("next_recovery_at")?;
            let mut window: PackageWindowView = serde_json::from_value(window_wire.clone()).ok()?;
            window.starts_at = utc(&Value::String(window.starts_at.clone()))?;
            window.ends_at = utc(&Value::String(window.ends_at.clone()))?;
            window.next_recovery_at = nullable_utc(window_wire, "next_recovery_at")?;
            if text(&Value::String(window.id.clone()), 128).is_none()
                || window.index > MAX_SAFE_COUNT
                || window.limit == 0
                || [
                    window.limit,
                    window.consumed,
                    window.reserved,
                    window.remaining,
                ]
                .iter()
                .any(|n| *n > MAX_SAFE_COUNT)
                || window.remaining > window.limit
                || window.starts_at < period.starts_at
                || window.ends_at > period.ends_at
                || window.starts_at >= window.ends_at
                || window
                    .next_recovery_at
                    .as_ref()
                    .is_some_and(|n| n != &window.ends_at || n >= &period.ends_at)
            {
                return None;
            }
            result.window = Some(window);
        } else if period.limit.is_none() {
            return None;
        }
        result.period = Some(period);
    } else {
        let images_wire = row.get("images")?;
        images_wire.get("standard")?;
        images_wire.get("advanced")?;
        let images: PackageImagesView = serde_json::from_value(images_wire.clone()).ok()?;
        if images.standard.is_none() && images.advanced.is_none()
            || images.standard.as_ref().is_some_and(|q| !valid_quota(q))
            || images.advanced.as_ref().is_some_and(|q| !valid_quota(q))
        {
            return None;
        }
        result.images = Some(images);
    }
    result.review = Some(review);
    result.chain = Some(chain);
    Some(())
}
fn map_row(row: &Value, id: &str, revision: u64) -> Option<SessionPackageStatusView> {
    let mut result = unknown(id, revision);
    let contract = row["contract"].as_str().filter(|s| {
        matches!(
            *s,
            "session-packages-v1"
                | "session-packages-v2"
                | "session-packages-v3"
                | "image-count-packages-v1"
        )
    })?;
    count(&row["binding_revision"])?;
    let state = row["state"].as_str().filter(|s| {
        matches!(
            *s,
            "active"
                | "upcoming"
                | "expired"
                | "exhausted"
                | "window_exhausted"
                | "refunded"
                | "review"
                | "unavailable"
                | "model_unavailable"
                | "awaiting_assignment"
                | "reserved"
                | "awaiting_acceptance"
                | "closing"
        )
    })?;
    if contract != "session-packages-v3"
        && matches!(
            state,
            "awaiting_assignment" | "reserved" | "awaiting_acceptance" | "closing"
        )
    {
        return None;
    }
    result.contract = Some(contract.into());
    result.state = state.into();
    result.reason = text(&row["reason"], 128)
        .filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    result.next_step = text(&row["next_step"], 2000);
    if matches!(state, "unavailable" | "model_unavailable") && row["order_id"].is_null() {
        // A revoked share is deliberately redacted. Do not recover stale details
        // from another row or an older cached response.
        return Some(result);
    }
    let kind = row["kind"].as_str()?;
    if !matches!(
        (contract, kind),
        ("session-packages-v1", "tokens" | "amount" | "rate")
            | ("session-packages-v2", "periodic_tokens" | "images")
            | ("session-packages-v3", "exclusive_account")
            | ("image-count-packages-v1", "images")
    ) {
        return None;
    }
    let sources = row["sources"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 3)?;
    if !sources.iter().all(|v| {
        if kind == "exclusive_account" {
            matches!(v.as_str(), Some("openai_subscription" | "codex_images"))
        } else if kind == "images" {
            matches!(v.as_str(), Some("codex_images" | "sub2api_images"))
        } else {
            matches!(
                v.as_str(),
                Some("openai_api" | "deepseek_api" | "messages_api")
            )
        }
    }) {
        return None;
    }
    result.starts_at = nullable_utc(row, "starts_at")?;
    result.ends_at = nullable_utc(row, "ends_at")?;
    if result.starts_at.is_none() != result.ends_at.is_none()
        || (result.starts_at.is_some() && result.starts_at >= result.ends_at)
        || (kind != "exclusive_account" && result.starts_at.is_none())
    {
        return None;
    }
    let currency = row["currency"]
        .as_str()
        .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()))?;
    let money = |amount: &Value| -> Option<Money> {
        let text = amount.as_str()?;
        let parts: Vec<_> = text.split('.').collect();
        if text.is_empty()
            || text.len() > 32
            || parts.len() > 2
            || parts
                .iter()
                .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
            || (parts.len() == 2 && parts[1].len() > 8)
        {
            return None;
        }
        Some(Money {
            amount: Some(text.into()),
            currency: Some(currency.into()),
            status: "known".into(),
        })
    };
    result.order_id = Some(text(&row["order_id"], 128)?);
    result.name = text(&row["name"], 400);
    result.kind = Some(kind.into());
    result.remaining_tokens = count(&row["remaining"]["tokens"]);
    result.remaining_amount = money(&row["remaining"]["amount"]);
    result.reserved_tokens = count(&row["reserved"]["tokens"]);
    result.reserved_amount = money(&row["reserved"]["amount"]);
    result.concurrency = count(&row["concurrency"]);
    result.rpm = count(&row["rpm"]);
    result.available_concurrency = count(&row["remaining"]["concurrency"]);
    result.remaining_rpm = count(&row["remaining"]["rpm"]);
    result.reserved_generations = count(&row["reserved"]["generations"]);
    result.payg_fallback = row["payg_fallback"].as_bool();
    result.retry_at = if row.get("retry_at").is_some() {
        nullable_utc(row, "retry_at")?
    } else {
        None
    };
    if let Some(wire) = row.get("models") {
        let mut models: Vec<PackageModelView> = serde_json::from_value(wire.clone()).ok()?;
        for model in &mut models {
            if model.image_stream_identity_contract.as_deref() != Some("indexed-finals-v1") {
                model.image_stream_identity_contract = None;
            }
        }
        let ids = row["model_ids"].as_array()?;
        let mut seen = HashSet::new();
        if models.len() > 100
            || models.len() != ids.len()
            || models.iter().any(|m| {
                !seen.insert(m.id.clone())
                    || !ids.iter().any(|id| id.as_str() == Some(m.id.as_str()))
                    || text(&Value::String(m.id.clone()), 128).is_none()
                    || text(&Value::String(m.slug.clone()), 255).is_none()
                    || text(&Value::String(m.display_name.clone()), 400).is_none()
            })
        {
            return None;
        }
        result.models = models;
    }
    if kind == "tokens" && result.remaining_tokens.is_none()
        || kind == "amount" && result.remaining_amount.is_none()
        || kind == "rate"
            && (result.concurrency.is_none_or(|v| v == 0)
                || result.rpm.is_none_or(|v| v == 0)
                || result.available_concurrency.is_none()
                || result.remaining_rpm.is_none()
                || result.reserved_generations.is_none())
    {
        return None;
    }
    if contract != "session-packages-v1" {
        result.reason.as_ref()?;
        result.next_step.as_ref()?;
        result.payg_fallback?;
        row.get("models")?;
        row.get("retry_at")?;
        if contract == "session-packages-v3" {
            map_exclusive(row, &mut result)?;
        } else {
            if contract == "image-count-packages-v1" {
                if row["budget_basis"].as_str() != Some("image_count_only_v1") {
                    return None;
                }
                result.budget_basis = Some("image_count_only_v1".into());
            }
            map_new_kind(row, &mut result)?;
        }
    }
    Some(result)
}

/// Versioned, closed, read-only projection. Only this account's explicit Key
/// bindings are mapped; metering and money are never authorization decisions.
pub(crate) fn map_session_packages(value: &Value) -> Result<Vec<SessionPackageStatusView>> {
    let Some(rows) = value.get("session_packages") else {
        return Ok(vec![]);
    };
    let rows = rows
        .as_array()
        .filter(|r| r.len() <= 1000)
        .ok_or_else(|| fail("invalid_panel_response"))?;
    let keys = value["inference_keys"]
        .as_array()
        .ok_or_else(|| fail("invalid_panel_response"))?;
    let mut seen = HashSet::new();
    rows.iter()
        .map(|row| {
            let id = row["api_key_id"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .filter(|id| {
                    keys.iter()
                        .any(|key| key["api_key_id"].as_str() == Some(id))
                })
                .filter(|id| seen.insert(id.to_string()))
                .ok_or_else(|| fail("account_scope_mismatch"))?;
            let revision = count(&row["binding_revision"]).unwrap_or(0);
            Ok(map_row(row, id, revision).unwrap_or_else(|| unknown(id, revision)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v3_captured() -> Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/package-status-v3.json"
        )))
        .unwrap()
    }
    #[test]
    fn package_v3_real_panel_cases_and_image_count_contract_preserve_authorized_facts() {
        let captured = v3_captured();
        let mut mapped = serde_json::Map::new();
        for (name, wire) in captured.as_object().unwrap() {
            let rows = map_session_packages(wire).unwrap();
            assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert_ne!(row.state, "unknown", "case={name}");
            if name == "image_count_only" {
                assert_eq!(row.contract.as_deref(), Some("image-count-packages-v1"));
                assert_eq!(row.budget_basis.as_deref(), Some("image_count_only_v1"));
                assert!(row.images.is_some());
            } else {
                assert_eq!(row.kind.as_deref(), Some("exclusive_account"));
                assert_eq!(row.payg_fallback, Some(false));
                let exclusive = row.exclusive.as_ref().unwrap();
                assert_eq!(exclusive.order_usage.tokens, Some(0));
                if name == "active" {
                    assert_eq!(exclusive.upstream_usage.windows[1].used_percent, Some(35.0));
                }
                if name == "awaiting_assignment" {
                    assert!(row.starts_at.is_none() && exclusive.delivered_at.is_none());
                }
                if name == "expired" {
                    assert_eq!(exclusive.upstream_usage.status, "historical");
                }
                if name == "future_handover" {
                    assert_eq!(row.state, "reserved");
                    assert!(exclusive.assignment_delivered);
                }
            }
            mapped.insert(name.clone(), serde_json::to_value(rows).unwrap());
        }
        if let Ok(output) = std::env::var("ORIVELLE_MAPPED_PACKAGE_FIXTURE") {
            std::fs::write(output, serde_json::to_string_pretty(&mapped).unwrap()).unwrap();
        }
    }
    #[test]
    fn package_v3_invalid_contracts_and_fallback_do_not_reveal_or_grant_exclusive_status() {
        let cases = v3_captured();
        for (path, value) in [
            ("/payg_fallback", json!(true)),
            ("/exclusive/contract", json!("unknown-v9")),
            ("/exclusive/order_revision", json!(0)),
            ("/exclusive/assignment_revision", json!(9007199254740992u64)),
            (
                "/exclusive/upstream_usage/windows/0/used_percent",
                json!("35"),
            ),
            ("/exclusive/order_usage/tokens", json!(500)),
        ] {
            let mut wire = cases["active"].clone();
            *wire["session_packages"][0].pointer_mut(path).unwrap() = value;
            let row = map_session_packages(&wire).unwrap().remove(0);
            assert_eq!(row.state, "unknown", "path={path}");
            assert!(row.exclusive.is_none());
        }
        let mut wire = cases["active"].clone();
        wire["session_packages"][0]["exclusive"]["credential"] = json!("private-never-export");
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["internal_identity"] =
            json!("private-never-export");
        assert!(
            !serde_json::to_string(&map_session_packages(&wire).unwrap())
                .unwrap()
                .contains("private-never-export")
        );
        let mut count_only = cases["image_count_only"].clone();
        count_only["session_packages"][0]["budget_basis"] = json!("future_unknown_basis");
        assert_eq!(
            map_session_packages(&count_only).unwrap()[0].state,
            "unknown"
        );
        let mut pre_delivery = cases["awaiting_assignment"].clone();
        pre_delivery["session_packages"][0]["exclusive"]["upstream_usage"] =
            cases["active"]["session_packages"][0]["exclusive"]["upstream_usage"].clone();
        assert_eq!(
            map_session_packages(&pre_delivery).unwrap()[0].state,
            "unknown"
        );
    }

    #[test]
    fn real_panel_projection_covers_every_period_and_image_spec_without_dto_loss() {
        // Captured from actual isolated Panel products, purchases, explicit
        // sharing, Key binding and keyProjection. No credentials or real funds.
        let captured = std::env::var("ORIVELLE_PACKAGE_PROJECTION_FIXTURE")
            .ok()
            .map(|path| std::fs::read_to_string(path).unwrap())
            .unwrap_or_else(|| {
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/contracts/package-status-v2.json"
                ))
                .into()
            });
        let wire: Value = serde_json::from_str(&captured).unwrap();
        let rows = map_session_packages(&wire).unwrap();
        assert_eq!(rows.len(), 6);
        for (index, row) in rows.iter().enumerate() {
            let raw = &wire["session_packages"][index];
            assert_eq!(row.state, "active", "index={index}, raw={raw}");
            assert_eq!(row.contract.as_deref(), Some("session-packages-v2"));
            assert_eq!(row.order_id.as_deref(), raw["order_id"].as_str());
            assert_eq!(row.payg_fallback, raw["payg_fallback"].as_bool());
            assert_eq!(row.models.len(), raw["models"].as_array().unwrap().len());
            assert_eq!(row.next_step.as_deref(), raw["next_step"].as_str());
            if index < 3 {
                let period = row.period.as_ref().unwrap();
                assert_eq!(period.remaining, raw["period"]["remaining"].as_u64());
                assert_eq!(period.limit, raw["period"]["limit"].as_u64());
                assert_eq!(row.window.is_none(), index == 0);
            } else {
                let images = row.images.as_ref().unwrap();
                assert_eq!(images.standard.is_none(), index == 4);
                assert_eq!(images.advanced.is_none(), index == 3);
            }
        }
    }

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
        assert_eq!(
            rows[0].remaining_amount.as_ref().unwrap().amount.as_deref(),
            Some("6.90000000")
        );
        let safe = serde_json::to_string(&rows).unwrap();
        assert!(!safe.contains("internal_cost"));
        let mut foreign = wire();
        foreign["session_packages"][0]["api_key_id"] = json!("foreign-key");
        assert!(map_session_packages(&foreign).is_err());
    }

    #[test]
    fn unknown_variants_remain_unknown_and_legacy_has_no_invented_package() {
        let mut unknown = wire();
        unknown["session_packages"][0]["contract"] = json!("future-v9");
        assert_eq!(map_session_packages(&unknown).unwrap()[0].state, "unknown");
        assert!(map_session_packages(&json!({})).unwrap().is_empty());
        let mut invalid = wire();
        invalid["session_packages"][0]["remaining"]["amount"] = json!(0);
        assert_eq!(map_session_packages(&invalid).unwrap()[0].state, "unknown");
    }

    fn v2(kind: &str) -> Value {
        let mut value = wire();
        let row = &mut value["session_packages"][0];
        row["contract"] = json!("session-packages-v2");
        row["kind"] = json!(kind);
        row["reason"] = json!("package_active");
        row["next_step"] = json!("Use a covered model.");
        row["retry_at"] = Value::Null;
        row["payg_fallback"] = json!(false);
        row["model_ids"] = json!(["model-1"]);
        row["models"] =
            json!([{"id":"model-1","slug":"text-model","display_name":"Covered model"}]);
        row["review"] = json!({"generations":1,"tokens":23,"images":0});
        row["chain"] = json!({"id":"chain-1","current_order_id":"order-1","pending":[{"order_id":"order-2","starts_at":"2026-11-29T01:00:00Z","ends_at":"2026-11-29T02:00:00Z"}]});
        if kind == "periodic_tokens" {
            row["period"] = json!({"id":"order-1","index":0,"starts_at":"2026-11-29T00:00:00Z","ends_at":"2026-11-29T01:00:00Z","limit":1000,"consumed":700,"reserved":23,"remaining":277});
            row["window"] = json!({"id":"window-1","index":1,"starts_at":"2026-11-29T00:10:00Z","ends_at":"2026-11-29T00:20:00Z","limit":100,"consumed":77,"reserved":23,"remaining":0,"next_recovery_at":"2026-11-29T00:20:00Z"});
        } else {
            row["sources"] = json!(["codex_images", "sub2api_images"]);
            row["images"] = json!({"standard":{"limit":20,"consumed":3,"reserved":1,"remaining":16},"advanced":{"limit":4,"consumed":3,"reserved":1,"remaining":0}});
        }
        value
    }

    #[test]
    fn periodic_three_specs_keep_zero_inapplicable_recovery_and_original_period_distinct() {
        for mode in ["total", "window", "both"] {
            let mut value = v2("periodic_tokens");
            if mode == "total" {
                value["session_packages"][0]["window"] = Value::Null;
            }
            if mode == "window" {
                value["session_packages"][0]["period"]["limit"] = Value::Null;
                value["session_packages"][0]["period"]["remaining"] = Value::Null;
            }
            let rows = map_session_packages(&value).unwrap();
            let row = &rows[0];
            assert_eq!(row.state, "active", "{mode}");
            assert_eq!(row.payg_fallback, Some(false));
            assert_eq!(row.models[0].display_name, "Covered model");
            assert_eq!(row.period.as_ref().unwrap().consumed, 700);
            assert_eq!(row.window.is_none(), mode == "total");
            assert_eq!(
                row.period.as_ref().unwrap().limit.is_none(),
                mode == "window"
            );
            if let Some(window) = &row.window {
                assert_eq!(window.remaining, 0);
                assert_eq!(
                    window.next_recovery_at.as_deref(),
                    Some("2026-11-29T00:20:00.000Z")
                );
            }
            assert_eq!(row.chain.as_ref().unwrap().pending[0].order_id, "order-2");
            assert!(
                !serde_json::to_string(row)
                    .unwrap()
                    .contains("internal_cost")
            );
        }
    }

    #[test]
    fn image_three_specs_keep_independent_tiers_and_hold_review_without_money_fabrication() {
        for absent in [None, Some("standard"), Some("advanced")] {
            let mut value = v2("images");
            if let Some(tier) = absent {
                value["session_packages"][0]["images"][tier] = Value::Null;
            }
            let row = map_session_packages(&value).unwrap().remove(0);
            assert_eq!(row.state, "active");
            let images = row.images.unwrap();
            assert_eq!(images.standard.is_none(), absent == Some("standard"));
            assert_eq!(images.advanced.is_none(), absent == Some("advanced"));
            if let Some(advanced) = images.advanced {
                assert_eq!(advanced.remaining, 0);
                assert_eq!(advanced.reserved, 1);
            }
            assert_eq!(row.review.unwrap().tokens, 23);
        }
    }

    #[test]
    fn malformed_new_contracts_mask_all_quotas_and_do_not_leak_or_guess_missing_constraints() {
        for broken in [
            "unknown",
            "missing_window",
            "missing_limit",
            "zero_limit",
            "bad_recovery",
            "unsafe_count",
            "model_scope",
            "missing_fallback",
            "missing_review",
        ] {
            let mut value = v2("periodic_tokens");
            let row = &mut value["session_packages"][0];
            match broken {
                "unknown" => row["contract"] = json!("future-v9"),
                "missing_window" => {
                    row.as_object_mut().unwrap().remove("window");
                }
                "missing_limit" => {
                    row["period"].as_object_mut().unwrap().remove("limit");
                }
                "zero_limit" => row["period"]["limit"] = json!(0),
                "bad_recovery" => row["window"]["next_recovery_at"] = json!("2026-11-29T01:20:00Z"),
                "unsafe_count" => row["period"]["reserved"] = json!(MAX_SAFE_COUNT + 1),
                "model_scope" => row["models"][0]["id"] = json!("foreign-model"),
                "missing_fallback" => {
                    row.as_object_mut().unwrap().remove("payg_fallback");
                }
                "missing_review" => {
                    row.as_object_mut().unwrap().remove("review");
                }
                _ => unreachable!(),
            }
            let mapped = map_session_packages(&value).unwrap().remove(0);
            assert_eq!(mapped.state, "unknown", "{broken}");
            assert!(
                mapped.period.is_none()
                    && mapped.window.is_none()
                    && mapped.models.is_empty()
                    && mapped.payg_fallback.is_none()
            );
        }
        let mut duplicate = v2("images");
        let row = duplicate["session_packages"][0].clone();
        duplicate["session_packages"]
            .as_array_mut()
            .unwrap()
            .push(row);
        assert_eq!(
            map_session_packages(&duplicate).err().unwrap().code,
            "account_scope_mismatch"
        );
    }

    #[test]
    fn image_model_stream_identity_keeps_only_the_known_public_contract() {
        for contract in [None, Some("indexed-finals-v1"), Some("future-v9")] {
            let mut wire = v2("images");
            let model = &mut wire["session_packages"][0]["models"][0];
            if let Some(contract) = contract {
                model["image_stream_identity_contract"] = json!(contract);
            }
            model["internal_attestation_evidence"] = json!("PRIVATE_UPSTREAM_METADATA");
            let row = map_session_packages(&wire).unwrap().remove(0);
            assert_eq!(row.state, "active");
            assert_eq!(
                row.models[0].image_stream_identity_contract.as_deref(),
                contract.filter(|c| *c == "indexed-finals-v1")
            );
            let serialized = serde_json::to_string(&row).unwrap();
            assert!(
                !serialized.contains("PRIVATE_UPSTREAM_METADATA")
                    && !serialized.contains("future-v9")
            );
        }
    }

    #[test]
    fn v1_enrichment_keeps_server_reason_retry_model_and_fallback_with_revocation_redaction() {
        let mut value = v2("periodic_tokens");
        let row = &mut value["session_packages"][0];
        row["contract"] = json!("session-packages-v1");
        row["kind"] = json!("amount");
        row["retry_at"] = json!("2026-11-29T00:20:00Z");
        row["payg_fallback"] = json!(true);
        let mapped = map_session_packages(&value).unwrap().remove(0);
        assert_eq!(mapped.payg_fallback, Some(true));
        assert_eq!(mapped.retry_at.as_deref(), Some("2026-11-29T00:20:00.000Z"));
        assert_eq!(mapped.models.len(), 1);
        value["session_packages"][0] = json!({"contract":"session-packages-v2","api_key_id":"key-1","binding_revision":2,"state":"unavailable","reason":"package_not_authorized","next_step":"Ask the owner to authorize sharing."});
        let revoked = map_session_packages(&value).unwrap().remove(0);
        assert_eq!(revoked.state, "unavailable");
        assert!(
            revoked.order_id.is_none()
                && revoked.models.is_empty()
                && revoked.payg_fallback.is_none()
        );
    }
}
