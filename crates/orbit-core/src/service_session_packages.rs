use crate::dto::{
    AccountView, ExclusiveAccountView, G02PostpaidView, Money, PackageChainView,
    PackageImageQuotaView, PackageImagesView, PackageModelView, PackagePeriodView,
    PackageReviewView, PackageWindowView, SessionPackageStatusView,
};
use crate::error::{Result, fail};
use serde_json::Value;
use std::collections::HashSet;

const MAX_SAFE_COUNT: u64 = 9_007_199_254_740_991;
// The current collector yields at most 2 main + 20 × 2 additional windows.
// Keep bounded room for growth; reject oversized payloads instead of truncating.
const MAX_EXCLUSIVE_USAGE_WINDOWS: usize = 64;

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
fn unknown(id: &str, revision: u64) -> SessionPackageStatusView {
    SessionPackageStatusView {
        contract: None,
        api_key_id: id.into(),
        binding_revision: revision,
        order_id: None,
        name: None,
        state: "unknown".into(),
        kind: None,
        budget_basis: None,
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
        exclusive: None,
        g02_postpaid: None,
    }
}

fn optional_count(row: &Value, field: &str) -> Option<Option<u64>> {
    let value = row.get(field)?;
    if value.is_null() {
        Some(None)
    } else {
        count(value).map(Some)
    }
}

fn map_exclusive(row: &Value, id: &str, revision: u64) -> Option<SessionPackageStatusView> {
    let mut result = unknown(id, revision);
    result.contract = Some("session-packages-v3".into());
    result.state = text(&row["state"], 64)?;
    result.reason = text(&row["reason"], 128);
    result.next_step = text(&row["next_step"], 2000);
    if matches!(result.state.as_str(), "unavailable" | "model_unavailable")
        && row["order_id"].is_null()
    {
        return Some(result);
    }
    if row["kind"].as_str()? != "exclusive_account" || row["payg_fallback"] != false {
        return None;
    }
    let sources = row["sources"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 6)?;
    if !sources.iter().all(|v| {
        matches!(
            v.as_str(),
            Some(
                "openai_api"
                    | "deepseek_api"
                    | "messages_api"
                    | "openai_subscription"
                    | "codex_images"
                    | "sub2api_images"
            )
        )
    }) {
        return None;
    }
    let wire = row.get("exclusive")?;
    let mut exclusive: ExclusiveAccountView = serde_json::from_value(wire.clone()).ok()?;
    if exclusive.contract != "exclusive-account-v1"
        || !matches!(
            exclusive.state.as_str(),
            "awaiting_assignment"
                | "reserved"
                | "awaiting_acceptance"
                | "active"
                | "closing"
                | "expired"
                | "refunded"
                | "review"
        )
        || (!matches!(result.state.as_str(), "unavailable" | "model_unavailable")
            && result.state != exclusive.state)
        || count(&wire["order_revision"]).is_none_or(|v| v == 0)
    {
        return None;
    }
    exclusive.assignment_revision = optional_count(wire, "assignment_revision")?;
    if exclusive.assignment_revision == Some(0) {
        return None;
    }
    exclusive.delivered_at = nullable_utc(wire, "delivered_at")?;
    exclusive.starts_at = nullable_utc(wire, "starts_at")?;
    exclusive.ends_at = nullable_utc(wire, "ends_at")?;
    exclusive.remaining_seconds = optional_count(wire, "remaining_seconds")?;
    if exclusive.starts_at.is_some() != exclusive.ends_at.is_some()
        || exclusive.assignment_delivered == Some(true)
            && (exclusive.assignment_revision.is_none() || exclusive.delivered_at.is_none())
        || exclusive.state == "active" && exclusive.starts_at.is_none()
        || exclusive
            .starts_at
            .as_ref()
            .zip(exclusive.ends_at.as_ref())
            .is_some_and(|(start, end)| start >= end)
    {
        return None;
    }
    // Deserialization above only keeps the public DTO. Explicit null fields
    // remain mandatory so old/partial caches cannot invent zero readings.
    let usage_wire = wire.get("upstream_usage")?;
    let usage = &mut exclusive.upstream_usage;
    if !matches!(
        usage.status.as_str(),
        "current" | "stale" | "unavailable" | "historical" | "failed"
    ) || usage.windows.len() > MAX_EXCLUSIVE_USAGE_WINDOWS
    {
        return None;
    }
    usage.read_at = nullable_utc(usage_wire, "read_at")?;
    usage.updated_at = nullable_utc(usage_wire, "updated_at")?;
    if exclusive.state != "active" && matches!(usage.status.as_str(), "current" | "stale") {
        return None;
    }
    if (exclusive.delivered_at.is_none()
        || matches!(
            exclusive.state.as_str(),
            "awaiting_assignment" | "reserved" | "awaiting_acceptance"
        ))
        && (!usage.windows.is_empty() || usage.read_at.is_some() || usage.updated_at.is_some())
        || exclusive.state != "active" && !usage.windows.is_empty() && usage.status != "historical"
    {
        return None;
    }
    let windows = usage_wire["windows"].as_array()?;
    let mut seen = HashSet::new();
    for (window, window_wire) in usage.windows.iter_mut().zip(windows) {
        if text(&Value::String(window.id.clone()), 128).is_none()
            || window.label.is_empty()
            || window.label.len() > 1024
            || window.label.chars().count() > 256
            || window.label.chars().any(char::is_control)
            || !seen.insert(window.id.clone())
            || window
                .used_percent
                .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return None;
        }
        window_wire.get("used_percent")?;
        window.resets_at = nullable_utc(window_wire, "resets_at")?;
        window.window_seconds = optional_count(window_wire, "window_seconds")?;
        if window.window_seconds == Some(0) {
            return None;
        }
    }
    let order_usage = &exclusive.order_usage;
    if [
        Some(order_usage.requests),
        order_usage.tokens,
        order_usage.input_tokens,
        order_usage.output_tokens,
        Some(order_usage.unknown_requests),
    ]
    .into_iter()
    .flatten()
    .any(|n| n > MAX_SAFE_COUNT)
        || order_usage.unknown_requests > order_usage.requests
        || match (
            order_usage.tokens,
            order_usage.input_tokens,
            order_usage.output_tokens,
        ) {
            (Some(total), Some(input), Some(output)) => {
                order_usage.unknown_requests != 0 || input.checked_add(output) != Some(total)
            }
            (None, None, None) => order_usage.unknown_requests == 0,
            _ => true,
        }
    {
        return None;
    }
    for field in ["tokens", "input_tokens", "output_tokens"] {
        wire["order_usage"].get(field)?;
    }
    if exclusive.segments.len() > 1000 {
        return None;
    }
    let segment_wires = wire["segments"].as_array()?;
    let mut prior = 0;
    for (segment, segment_wire) in exclusive.segments.iter_mut().zip(segment_wires) {
        if segment.assignment_revision <= prior
            || segment.assignment_revision > MAX_SAFE_COUNT
            || segment.requests > MAX_SAFE_COUNT
            || segment.tokens.is_some_and(|n| n > MAX_SAFE_COUNT)
        {
            return None;
        }
        prior = segment.assignment_revision;
        segment.starts_at = utc(&Value::String(segment.starts_at.clone()))?;
        segment.ends_at = nullable_utc(segment_wire, "ends_at")?;
        segment_wire.get("tokens")?;
        if segment
            .ends_at
            .as_ref()
            .is_some_and(|end| end < &segment.starts_at)
        {
            return None;
        }
    }
    result.order_id = Some(text(&row["order_id"], 128)?);
    result.name = text(&row["name"], 400);
    result.kind = Some("exclusive_account".into());
    result.starts_at = nullable_utc(row, "starts_at")?;
    result.ends_at = nullable_utc(row, "ends_at")?;
    if result.starts_at != exclusive.starts_at || result.ends_at != exclusive.ends_at {
        return None;
    }
    result.payg_fallback = Some(false);
    let models: Vec<PackageModelView> = serde_json::from_value(row.get("models")?.clone()).ok()?;
    let ids = row["model_ids"].as_array()?;
    if models.len() > 100 || ids.len() != models.len() {
        return None;
    }
    let mut model_ids = HashSet::new();
    for model in &models {
        if text(&Value::String(model.id.clone()), 128).is_none()
            || text(&Value::String(model.slug.clone()), 255).is_none()
            || text(&Value::String(model.display_name.clone()), 400).is_none()
            || !model_ids.insert(model.id.clone())
            || !ids.iter().any(|v| v.as_str() == Some(model.id.as_str()))
        {
            return None;
        }
    }
    result.models = models;
    result.exclusive = Some(exclusive);
    Some(result)
}

/// The persisted account cache is also the revision frontier after a restart.
/// Reject lagging Panel replicas instead of persisting an earlier assignment.
pub(crate) fn validate_package_progress(previous: &AccountView, next: &AccountView) -> Result<()> {
    for row in &next.session_packages {
        let Some(prior) = previous
            .session_packages
            .iter()
            .find(|p| p.api_key_id == row.api_key_id)
        else {
            continue;
        };
        if prior.exclusive.is_none() && row.exclusive.is_none() {
            continue;
        }
        if row.binding_revision < prior.binding_revision {
            return Err(fail("connection_conflict"));
        }
        if row.binding_revision != prior.binding_revision || row.order_id.is_none() {
            continue;
        }
        if prior.order_id.is_some() && row.order_id != prior.order_id {
            return Err(fail("connection_conflict"));
        }
        if prior.exclusive.is_some() && row.exclusive.is_none() {
            return Err(fail("connection_conflict"));
        }
        if let (Some(prior), Some(current)) = (&prior.exclusive, &row.exclusive) {
            if current.order_revision < prior.order_revision
                || prior
                    .assignment_revision
                    .zip(current.assignment_revision)
                    .is_some_and(|(a, b)| b < a)
                || current.order_revision == prior.order_revision
                    && prior
                        .assignment_revision
                        .zip(current.assignment_revision)
                        .is_some_and(|(a, b)| a != b)
            {
                return Err(fail("connection_conflict"));
            }
        }
    }
    Ok(())
}

/// Keep the revision frontier private when the current public projection is
/// redacted. A restart after revocation must not permit an old assignment to
/// become current again. These DTOs are already sanitized by the mapper.
pub(crate) fn advance_package_frontier(
    previous: &[SessionPackageStatusView],
    latest: &AccountView,
    next: &AccountView,
) -> Result<Vec<SessionPackageStatusView>> {
    let mut frontier = previous.to_vec();
    for row in &latest.session_packages {
        if row.exclusive.is_some() && !frontier.iter().any(|p| p.api_key_id == row.api_key_id) {
            frontier.push(row.clone());
        }
    }
    let mut historic = latest.clone();
    historic.session_packages = frontier.clone();
    validate_package_progress(&historic, next)?;
    for row in &next.session_packages {
        if let Some(index) = frontier.iter().position(|p| p.api_key_id == row.api_key_id) {
            if row.binding_revision == frontier[index].binding_revision && row.order_id.is_none() {
                continue;
            }
            frontier[index] = row.clone();
        } else if row.exclusive.is_some() {
            frontier.push(row.clone());
        }
    }
    if frontier.len() > 10_000 {
        return Err(fail("invalid_panel_response"));
    }
    Ok(frontier)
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
    let postpaid = row["contract"] == "session-packages-postpaid-status-v1";
    if !postpaid && row.get("g02_postpaid").is_some() {
        return None;
    }
    let count_only = row["contract"] == "image-count-packages-v1";
    if count_only {
        if row["kind"] != "images" || row["budget_basis"] != "image_count_only_v1" {
            return None;
        }
    } else if row.get("budget_basis").is_some_and(|v| !v.is_null()) {
        // New budget semantics cannot be smuggled into a legacy contract.
        return None;
    }
    if row["contract"].as_str() == Some("session-packages-v3") {
        count(&row["binding_revision"])?;
        return map_exclusive(row, id, revision);
    }
    let mut result = unknown(id, revision);
    if postpaid {
        let fact: G02PostpaidView =
            serde_json::from_value(row.get("g02_postpaid")?.clone()).ok()?;
        if fact.contract != "session-packages-postpaid-v1"
            || fact.features != ["automatic_compaction", "hosted_tools"]
            || fact.max_concurrent_tasks != 1
        {
            return None;
        }
        result.g02_postpaid = Some(fact);
    }
    let contract = row["contract"].as_str().filter(|s| {
        matches!(
            *s,
            "session-packages-v1"
                | "session-packages-v2"
                | "image-count-packages-v1"
                | "session-packages-postpaid-status-v1"
        )
    })?;
    if count_only {
        result.budget_basis = Some("image_count_only_v1".into());
    }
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
        )
    })?;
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
            | ("image-count-packages-v1", "images")
            | (
                "session-packages-postpaid-status-v1",
                "tokens" | "amount" | "rate" | "periodic_tokens"
            )
    ) {
        return None;
    }
    // Execution capability and this read-only contract evolve separately.
    // Panel projects the ordinary bounded sources without enabling postpaid.
    let allowed_sources: &[&str] = if kind == "images" {
        &["codex_images", "sub2api_images"]
    } else {
        &[
            "openai_api",
            "openai_subscription",
            "deepseek_api",
            "messages_api",
            "sub2api_responses",
        ]
    };
    let sources = row["sources"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= allowed_sources.len())?;
    let mut seen_sources = HashSet::new();
    if !sources.iter().all(|v| {
        v.as_str()
            .is_some_and(|source| allowed_sources.contains(&source) && seen_sources.insert(source))
    }) {
        return None;
    }
    result.starts_at = Some(utc(&row["starts_at"])?);
    result.ends_at = Some(utc(&row["ends_at"])?);
    if result.starts_at >= result.ends_at {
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
    if contract == "session-packages-v2" || count_only || postpaid {
        if !postpaid {
            result.reason.as_ref()?;
            result.next_step.as_ref()?;
        }
        result.payg_fallback?;
        row.get("models")?;
        if !postpaid {
            row.get("retry_at")?;
        }
        if !postpaid || kind == "periodic_tokens" {
            map_new_kind(row, &mut result)?;
        }
    }
    if count_only
        && (!row["remaining"]["amount"].is_null()
            || !row["remaining"]["tokens"].is_null()
            || result
                .reserved_amount
                .as_ref()
                .and_then(|m| m.amount.as_deref())
                .is_none_or(|v| v != "0.00000000")
            || result.reserved_tokens != Some(0))
    {
        return None;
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

    #[test]
    fn source_input_unavailable_real_panel_projection_survives_mapper_and_native_dto() {
        // Captured from the Panel source-compatibility HTTP regression's real
        // keyProjection, including ordinary, periodic and postpaid contracts.
        let cases: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/source-input-unavailable-status.json"
        )))
        .unwrap();
        let mut mapped = serde_json::Map::new();
        for (name, wire) in cases.as_object().unwrap() {
            let raw = &wire["session_packages"][0];
            let rows = map_session_packages(wire).unwrap();
            assert_eq!(rows.len(), 1, "{name}");
            let row = &rows[0];
            assert_eq!(row.state, "unavailable", "{name}");
            assert_eq!(row.reason.as_deref(), Some("source_input_incompatible"));
            assert_eq!(row.next_step.as_deref(), raw["next_step"].as_str());
            assert!(row.retry_at.is_none());
            assert_eq!(row.order_id.as_deref(), raw["order_id"].as_str());
            assert_eq!(row.payg_fallback, Some(false));
            assert_eq!(row.models.len(), 1);
            assert_eq!(row.reserved_tokens, Some(0));
            assert_eq!(row.remaining_tokens, raw["remaining"]["tokens"].as_u64());
            assert_eq!(row.g02_postpaid.is_some(), name.starts_with("postpaid_"));
            if row.kind.as_deref() == Some("periodic_tokens") {
                assert_eq!(row.period.as_ref().unwrap().remaining, Some(500000));
                assert_eq!(row.window.as_ref().unwrap().remaining, 250000);
            }
            let restored: SessionPackageStatusView =
                serde_json::from_value(serde_json::to_value(row).unwrap()).unwrap();
            assert_eq!(restored.state, "unavailable");
            assert_eq!(restored.reason, row.reason);
            mapped.insert(name.clone(), serde_json::to_value(row).unwrap());

            let mut unknown = wire.clone();
            unknown["session_packages"][0]["contract"] = json!("future-status-v9");
            let rejected = map_session_packages(&unknown).unwrap().remove(0);
            assert_eq!(rejected.state, "unknown");
            assert!(rejected.order_id.is_none());
            assert!(rejected.next_step.is_none());
        }
        if let Ok(output) = std::env::var("ORIVELLE_MAPPED_SOURCE_STATUS_FIXTURE") {
            std::fs::write(
                output,
                serde_json::to_string_pretty(&mapped).unwrap() + "\n",
            )
            .unwrap();
        }
    }

    fn postpaid_fixture() -> Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/session-packages-postpaid-v1.json"
        )))
        .unwrap()
    }
    fn postpaid_wire(row: Value) -> Value {
        json!({"inference_keys":[{"api_key_id":row["api_key_id"]}],"session_packages":[row]})
    }
    #[test]
    fn postpaid_status_preserves_explicit_scope_and_original_period_overage_without_wallet_inference()
     {
        let fixture = postpaid_fixture();
        for (kind, row) in fixture["statuses"].as_object().unwrap() {
            let mapped = map_session_packages(&postpaid_wire(row.clone()))
                .unwrap()
                .remove(0);
            assert_eq!(
                mapped.contract.as_deref(),
                Some("session-packages-postpaid-status-v1")
            );
            assert_eq!(mapped.kind.as_deref(), Some(kind.as_str()));
            assert_eq!(mapped.state, "active");
            assert_eq!(mapped.payg_fallback, Some(false));
            assert_eq!(
                mapped.g02_postpaid.as_ref().unwrap().max_concurrent_tasks,
                1
            );
            let restored: SessionPackageStatusView =
                serde_json::from_value(serde_json::to_value(&mapped).unwrap()).unwrap();
            assert_eq!(
                restored.g02_postpaid.unwrap().features,
                ["automatic_compaction", "hosted_tools"]
            );
            if kind == "periodic_tokens" {
                let period = mapped.period.unwrap();
                assert_eq!(period.consumed, 150);
                assert_eq!(period.limit, Some(100));
                assert_eq!(period.remaining, Some(0));
                let window = mapped.window.unwrap();
                assert_eq!(window.consumed, 150);
                assert_eq!(window.limit, 50);
                assert_eq!(window.remaining, 0);
            }
        }
    }
    #[test]
    fn postpaid_status_rejects_unknown_scope_mixed_legacy_contracts_and_unsupported_sources() {
        let fixture = postpaid_fixture();
        let row = fixture["statuses"]["tokens"].clone();
        for (path, value) in [
            ("/g02_postpaid", Value::Null),
            ("/g02_postpaid/contract", json!("future")),
            ("/g02_postpaid/features", json!(["hosted_tools"])),
            (
                "/g02_postpaid/features",
                json!(["hosted_tools", "automatic_compaction"]),
            ),
            ("/g02_postpaid/max_concurrent_tasks", json!(2)),
            ("/kind", json!("images")),
            ("/kind", json!("exclusive_account")),
            ("/sources", json!(["sub2api_images"])),
            ("/sources", json!(["openai_api", "openai_api"])),
            ("/sources", json!([])),
            ("/contract", json!("session-packages-v1")),
            ("/contract", json!("session-packages-v2")),
            ("/contract", json!("session-packages-v3")),
        ] {
            let mut bad = row.clone();
            *bad.pointer_mut(path).unwrap() = value;
            let mapped = map_session_packages(&postpaid_wire(bad)).unwrap().remove(0);
            assert_eq!(mapped.state, "unknown", "{path}");
            assert!(mapped.g02_postpaid.is_none());
        }
        for field in ["contract", "features", "max_concurrent_tasks"] {
            let mut bad = row.clone();
            bad["g02_postpaid"].as_object_mut().unwrap().remove(field);
            assert_eq!(
                map_session_packages(&postpaid_wire(bad)).unwrap()[0].state,
                "unknown"
            );
        }
        let mut bad = row.clone();
        bad["g02_postpaid"]["future"] = json!(true);
        assert_eq!(
            map_session_packages(&postpaid_wire(bad)).unwrap()[0].state,
            "unknown"
        );
        let mut old = row;
        old["contract"] = json!("session-packages-v1");
        old["sources"] = json!(["openai_api"]);
        old.as_object_mut().unwrap().remove("g02_postpaid");
        let mapped = map_session_packages(&postpaid_wire(old.clone()))
            .unwrap()
            .remove(0);
        assert_eq!(mapped.state, "active");
        assert!(
            serde_json::to_value(mapped)
                .unwrap()
                .get("g02_postpaid")
                .is_none()
        );
        old["sources"] = json!(["openai_subscription"]);
        assert_eq!(
            map_session_packages(&postpaid_wire(old)).unwrap()[0].state,
            "active"
        );
    }

    #[test]
    fn ordinary_panel_status_keeps_bounded_subscription_and_gateway_sources_without_postpaid() {
        // Real safe Panel projections after product save, purchase and Key binding.
        let cases: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/ordinary-package-status.json"
        )))
        .unwrap();
        for (kind, row) in cases.as_object().unwrap() {
            let projected = map_session_packages(&postpaid_wire(row.clone()))
                .unwrap()
                .remove(0);
            assert_eq!(projected.state, "active", "{kind}");
            assert_eq!(projected.kind.as_deref(), Some(kind.as_str()));
            assert_eq!(projected.models.len(), 1);
            assert!(projected.g02_postpaid.is_none());
            assert_eq!(projected.name.as_deref(), row["name"].as_str());
            if kind == "periodic_tokens" {
                assert_eq!(projected.period.as_ref().unwrap().remaining, Some(4400));
                assert_eq!(projected.window.as_ref().unwrap().remaining, 2200);
            } else {
                assert_eq!(projected.remaining_tokens, Some(2200));
            }
            let restored: SessionPackageStatusView =
                serde_json::from_value(serde_json::to_value(projected).unwrap()).unwrap();
            assert_eq!(restored.state, "active");
            assert!(restored.g02_postpaid.is_none());

            for source in [
                "openai_api",
                "openai_subscription",
                "deepseek_api",
                "messages_api",
                "sub2api_responses",
            ] {
                let mut known = row.clone();
                known["sources"] = json!([source]);
                assert_eq!(
                    map_session_packages(&postpaid_wire(known)).unwrap()[0].state,
                    "active",
                    "{kind}: {source}"
                );
            }
            for invalid in [
                json!([]),
                json!(["future_source"]),
                json!(["codex_images"]),
                json!(["openai_subscription", "openai_subscription"]),
                json!(["openai_api", "sub2api_responses", "future_source"]),
            ] {
                let mut bad = row.clone();
                bad["sources"] = invalid;
                assert_eq!(
                    map_session_packages(&postpaid_wire(bad)).unwrap()[0].state,
                    "unknown"
                );
            }
            let mut unknown_contract = row.clone();
            unknown_contract["contract"] = json!("session-packages-v9");
            assert_eq!(
                map_session_packages(&postpaid_wire(unknown_contract)).unwrap()[0].state,
                "unknown"
            );
        }
    }
    #[test]
    fn image_count_contract_keeps_budget_semantics_closed_without_changing_legacy_images() {
        let fixture: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/image-count-packages.json"
        )))
        .unwrap();
        let row = fixture["projection"].clone();
        let wire = |row: Value| json!({"inference_keys":[{"api_key_id":row["api_key_id"]}],"session_packages":[row]});
        let mapped = map_session_packages(&wire(row.clone())).unwrap().remove(0);
        assert_eq!(mapped.kind.as_deref(), Some("images"));
        assert_eq!(mapped.budget_basis.as_deref(), Some("image_count_only_v1"));
        assert!(mapped.remaining_amount.is_none() && mapped.remaining_tokens.is_none());
        assert_eq!(mapped.images.unwrap().advanced.unwrap().remaining, 5);
        for (field, value) in [
            ("kind", json!("tokens")),
            ("budget_basis", Value::Null),
            ("budget_basis", json!("future_basis")),
            ("contract", json!("session-packages-v2")),
            ("contract", json!("image-count-packages-v2")),
        ] {
            let mut bad = row.clone();
            bad[field] = value;
            assert_eq!(
                map_session_packages(&wire(bad)).unwrap()[0].state,
                "unknown",
                "{field}"
            );
        }
        let mut legacy = row;
        legacy["contract"] = json!("session-packages-v2");
        legacy.as_object_mut().unwrap().remove("budget_basis");
        let old = map_session_packages(&wire(legacy)).unwrap().remove(0);
        assert_eq!(old.kind.as_deref(), Some("images"));
        assert!(old.budget_basis.is_none());
    }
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
                    assert_eq!(exclusive.assignment_delivered, Some(true));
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

    fn exclusive_wire() -> Value {
        let fixture: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/exclusive-accounts.json"
        )))
        .unwrap();
        let exclusive = fixture["exclusive_projection"].clone();
        json!({"inference_keys":[{"api_key_id":"key-1"}],"session_packages":[{
            "contract":"session-packages-v3","api_key_id":"key-1","binding_revision":1,
            "order_id":"order-1","name":"Controlled exclusive order","kind":"exclusive_account",
            "state":"active","starts_at":exclusive["starts_at"],"ends_at":exclusive["ends_at"],
            "payg_fallback":false,"sources":["openai_subscription"],"model_ids":["model-1"],
            "models":[{"id":"model-1","slug":"controlled-model","display_name":"Controlled model"}],
            "exclusive":exclusive
        }]})
    }

    #[test]
    fn exclusive_projection_preserves_real_windows_and_independent_zero_order_usage() {
        let mut wire = exclusive_wire();
        wire["session_packages"][0]["exclusive"]["credential"] = json!("must-be-discarded");
        let rows = map_session_packages(&wire).unwrap();
        assert_eq!(rows[0].state, "active");
        let exclusive = rows[0].exclusive.as_ref().unwrap();
        assert_eq!(exclusive.upstream_usage.windows[0].used_percent, Some(35.0));
        assert_eq!(exclusive.order_usage.requests, 0);
        assert_eq!(exclusive.order_usage.tokens, Some(0));
        assert_eq!(rows[0].payg_fallback, Some(false));
        assert!(
            !serde_json::to_string(&rows)
                .unwrap()
                .contains("must-be-discarded")
        );
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"][0]["used_percent"] =
            Value::Null;
        let partial = map_session_packages(&wire).unwrap();
        assert!(
            partial[0]
                .exclusive
                .as_ref()
                .unwrap()
                .upstream_usage
                .windows[0]
                .used_percent
                .is_none()
        );
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"][0]["used_percent"] =
            json!(0);
        assert_eq!(
            map_session_packages(&wire).unwrap()[0]
                .exclusive
                .as_ref()
                .unwrap()
                .upstream_usage
                .windows[0]
                .used_percent,
            Some(0.0)
        );
    }

    #[test]
    fn exclusive_projection_keeps_all_42_windows_and_rejects_oversized_or_ambiguous_sets() {
        let mut wire = exclusive_wire();
        let fixture: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/exclusive-windows.json"
        )))
        .unwrap();
        let windows = fixture["upstream_usage"]["windows"]
            .as_array()
            .unwrap()
            .clone();
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"] = json!(windows);
        let rows = map_session_packages(&wire).unwrap();
        let usage = &rows[0].exclusive.as_ref().unwrap().upstream_usage;
        assert_eq!(usage.windows.len(), 42);
        assert_eq!(usage.windows[0].id, "main:primary");
        assert_eq!(usage.windows[2].used_percent, Some(0.0));
        assert!(usage.windows[3].used_percent.is_none());
        assert_eq!(usage.windows[2].window_seconds, Some(18000));
        assert_eq!(
            usage.windows[2].label,
            windows[2]["label"].as_str().unwrap()
        );
        assert_eq!(usage.windows[41].id, windows[41]["id"].as_str().unwrap());
        let serialized = serde_json::to_value(&rows).unwrap();
        assert_eq!(
            serialized[0]["exclusive"]["upstream_usage"]["windows"]
                .as_array()
                .unwrap()
                .len(),
            42
        );
        for status in ["stale", "failed"] {
            wire["session_packages"][0]["exclusive"]["upstream_usage"]["status"] = json!(status);
            assert_eq!(
                map_session_packages(&wire).unwrap()[0]
                    .exclusive
                    .as_ref()
                    .unwrap()
                    .upstream_usage
                    .windows
                    .len(),
                42
            );
        }
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"][41]["id"] =
            json!("main:primary");
        assert_eq!(map_session_packages(&wire).unwrap()[0].state, "unknown");
        let mut oversized = windows.clone();
        for index in 42..64 {
            oversized.push(json!({"id":format!("future:{index}"),"label":"Additional window","used_percent":null,"resets_at":null,"window_seconds":null}));
        }
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"] = json!(oversized);
        assert_eq!(
            map_session_packages(&wire).unwrap()[0]
                .exclusive
                .as_ref()
                .unwrap()
                .upstream_usage
                .windows
                .len(),
            64
        );
        oversized.push(json!({"id":"future:64","label":"Additional window","used_percent":null,"resets_at":null,"window_seconds":null}));
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"] = json!(oversized);
        assert_eq!(map_session_packages(&wire).unwrap()[0].state, "unknown");
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"] = json!(windows);
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"][2]["label"] =
            json!(format!(
                "名称：{} · 功能：{} · 主要窗口",
                "模".repeat(100),
                "功".repeat(100)
            ));
        assert_eq!(
            map_session_packages(&wire).unwrap()[0]
                .exclusive
                .as_ref()
                .unwrap()
                .upstream_usage
                .windows
                .len(),
            42
        );
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["windows"][2]["label"] =
            json!("模".repeat(257));
        assert_eq!(map_session_packages(&wire).unwrap()[0].state, "unknown");
    }

    #[test]
    fn exclusive_pending_times_stay_null_and_historical_reads_cannot_be_current() {
        let mut wire = exclusive_wire();
        let row = &mut wire["session_packages"][0];
        row["state"] = json!("awaiting_assignment");
        row["starts_at"] = Value::Null;
        row["ends_at"] = Value::Null;
        row["exclusive"]["state"] = row["state"].clone();
        for field in [
            "starts_at",
            "ends_at",
            "delivered_at",
            "remaining_seconds",
            "assignment_revision",
        ] {
            row["exclusive"][field] = Value::Null;
        }
        row["exclusive"]["segments"] = json!([]);
        row["exclusive"]["assignment_delivered"] = json!(false);
        row["exclusive"]["upstream_usage"] =
            json!({"status":"unavailable","read_at":null,"updated_at":null,"windows":[]});
        let pending = map_session_packages(&wire).unwrap();
        assert_eq!(pending[0].state, "awaiting_assignment");
        assert!(pending[0].starts_at.is_none());
        assert!(pending[0].ends_at.is_none());
        let mut wire = exclusive_wire();
        wire["session_packages"][0]["state"] = json!("expired");
        wire["session_packages"][0]["exclusive"]["state"] = json!("expired");
        assert_eq!(map_session_packages(&wire).unwrap()[0].state, "unknown");
        wire["session_packages"][0]["exclusive"]["upstream_usage"]["status"] = json!("historical");
        assert_eq!(map_session_packages(&wire).unwrap()[0].state, "expired");
    }

    #[test]
    fn exclusive_assignment_handoff_is_optional_bool_and_never_inferred_from_order_delivery() {
        for delivered in [Some(true), Some(false), None] {
            let mut wire = exclusive_wire();
            let exclusive = wire["session_packages"][0]["exclusive"]
                .as_object_mut()
                .unwrap();
            if let Some(value) = delivered {
                exclusive.insert("assignment_delivered".into(), json!(value));
            } else {
                exclusive.remove("assignment_delivered");
            }
            let row = map_session_packages(&wire).unwrap().remove(0);
            let mapped = row.exclusive.unwrap();
            assert!(mapped.delivered_at.is_some());
            assert_eq!(mapped.assignment_delivered, delivered);
            let restored: ExclusiveAccountView =
                serde_json::from_str(&serde_json::to_string(&mapped).unwrap()).unwrap();
            assert_eq!(restored.assignment_delivered, delivered);
        }
        for value in [json!("true"), json!(1), json!({})] {
            let mut wire = exclusive_wire();
            wire["session_packages"][0]["exclusive"]["assignment_delivered"] = value;
            assert_eq!(map_session_packages(&wire).unwrap()[0].state, "unknown");
        }
    }

    #[test]
    fn exclusive_unknown_contract_or_incomplete_usage_never_restores_cached_values() {
        for field in [
            "assignment_revision",
            "delivered_at",
            "remaining_seconds",
            "upstream_usage",
            "order_usage",
            "segments",
        ] {
            let mut wire = exclusive_wire();
            wire["session_packages"][0]["exclusive"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            let row = map_session_packages(&wire).unwrap().remove(0);
            assert_eq!(row.state, "unknown", "missing {field}");
            assert!(row.exclusive.is_none());
        }
        let mut wire = exclusive_wire();
        wire["session_packages"][0]["payg_fallback"] = json!(true);
        assert_eq!(map_session_packages(&wire).unwrap()[0].state, "unknown");
    }

    #[test]
    fn persisted_native_revision_frontier_rejects_late_old_assignments() {
        let rows = map_session_packages(&exclusive_wire()).unwrap();
        let account = |rows| {
            serde_json::from_value::<AccountView>(
                json!({"id":"account-1","label":"Member","member":true,"session_packages":rows}),
            )
            .unwrap()
        };
        let previous = account(rows.clone());
        let mut next = previous.clone();
        next.session_packages[0]
            .exclusive
            .as_mut()
            .unwrap()
            .order_revision += 1;
        next.session_packages[0]
            .exclusive
            .as_mut()
            .unwrap()
            .assignment_revision = Some(2);
        assert!(validate_package_progress(&previous, &next).is_ok());
        assert_eq!(
            validate_package_progress(&next, &previous)
                .unwrap_err()
                .code,
            "connection_conflict"
        );
        // JSON persistence uses the same DTO as the cache/IPC, including both revisions.
        let restored: AccountView =
            serde_json::from_str(&serde_json::to_string(&next).unwrap()).unwrap();
        assert!(validate_package_progress(&restored, &previous).is_err());
        let frontier = advance_package_frontier(&[], &restored, &restored).unwrap();
        let mut redacted = restored.clone();
        redacted.session_packages[0] = unknown("key-1", 1);
        redacted.session_packages[0].state = "unavailable".into();
        let retained = advance_package_frontier(&frontier, &restored, &redacted).unwrap();
        let persisted: Vec<SessionPackageStatusView> =
            serde_json::from_str(&serde_json::to_string(&retained).unwrap()).unwrap();
        assert!(advance_package_frontier(&persisted, &redacted, &previous).is_err());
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
