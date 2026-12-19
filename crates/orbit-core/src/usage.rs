//! Public, read-only usage projections. No pricing or ledger decisions live here.
use crate::error::{Result, fail};
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UsageQuery {
    pub connection_id: String,
    pub expected_revision: u64,
    pub date_from: String,
    pub date_to: String,
    pub timezone: String,
    #[serde(default)]
    pub api_key_id: Option<String>,
    pub outcome: Option<String>,
    pub cursor: Option<String>,
}
impl UsageQuery {
    pub(crate) fn target(&self, summary: bool) -> Result<String> {
        let from = chrono::NaiveDate::parse_from_str(&self.date_from, "%Y-%m-%d")
            .map_err(|_| fail("invalid_usage_query"))?;
        let to = chrono::NaiveDate::parse_from_str(&self.date_to, "%Y-%m-%d")
            .map_err(|_| fail("invalid_usage_query"))?;
        if !(0..90).contains(&(to - from).num_days())
            || self.timezone.is_empty()
            || self.timezone.len() > 128
            || self.cursor.as_ref().is_some_and(|c| c.len() > 2048)
            || self.outcome.as_deref().is_some_and(|s| {
                ![
                    "",
                    "succeeded",
                    "failed",
                    "cancelled",
                    "rejected",
                    "interrupted",
                ]
                .contains(&s)
            })
        {
            return Err(fail("invalid_usage_query"));
        }
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        if let Some(id) = &self.api_key_id {
            crate::api_keys::validate_id(id).map_err(|_| fail("invalid_usage_query"))?;
            query.append_pair("api_key_id", id);
        }
        query
            .append_pair("date_from", &self.date_from)
            .append_pair("date_to", &self.date_to)
            .append_pair("timezone", &self.timezone);
        if !summary {
            if let Some(outcome) = &self.outcome {
                query.append_pair("outcome", outcome);
            }
            if let Some(cursor) = &self.cursor {
                query.append_pair("cursor", cursor);
            }
        }
        Ok(format!(
            "/api/v1/orbit/usage/{}?{}",
            if summary { "summary" } else { "records" },
            query.finish()
        ))
    }
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageQuantity {
    pub value: Option<u64>,
    pub status: String,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageTokens {
    pub state: String,
    pub total: UsageQuantity,
    pub input: UsageQuantity,
    pub cached_input: UsageQuantity,
    pub cache_write: UsageQuantity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_30m: Option<UsageQuantity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_12h: Option<UsageQuantity>,
    pub output: UsageQuantity,
    pub reasoning: UsageQuantity,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageMetrics {
    pub tokens: UsageTokens,
    pub image_count: Option<UsageQuantity>,
    pub reconciliation_pending_count: u64,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageMoney {
    pub amount: Option<String>,
    pub currency: Option<String>,
    #[serde(default)]
    pub known_amount: Option<String>,
    #[serde(default)]
    pub pending_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unverified_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageRange {
    pub date_from: String,
    pub date_to: String,
    pub timezone: String,
    pub defaulted: bool,
    pub max_days: u64,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageCounts {
    pub requests: u64,
    pub succeeded: u64,
    pub failed: u64,
    pub cancelled: u64,
    pub rejected: u64,
    pub interrupted: u64,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageTotals {
    #[serde(flatten)]
    pub counts: UsageCounts,
    pub usage: UsageMetrics,
    pub charges: Vec<UsageMoney>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageDay {
    pub date: String,
    #[serde(flatten)]
    pub counts: UsageCounts,
    pub charges: Vec<UsageMoney>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageSummary {
    pub range: UsageRange,
    pub summary: UsageTotals,
    pub days: Vec<UsageDay>,
    pub has_legacy_semantics: bool,
    pub updated_at: Option<String>,
    pub generated_at: String,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageModel {
    pub display_name: String,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageKey {
    pub name: String,
    pub prefix: String,
}
/// Optional server observations included in the model's token charge.
#[derive(Clone, Deserialize, Serialize)]
pub struct NativeWebSearch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_search: Option<u32>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsageRecord {
    pub id: String,
    pub request_id: String,
    pub result_state: String,
    pub outcome: Option<String>,
    pub result_label: String,
    pub result_note: Option<String>,
    pub recorded_at: String,
    pub provider_model: UsageModel,
    pub api_key: Option<UsageKey>,
    pub usage: UsageMetrics,
    pub total_duration_ms: Option<u64>,
    pub first_byte_duration_ms: Option<u64>,
    pub charge_state: String,
    pub charges: Vec<UsageMoney>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_web_search: Option<NativeWebSearch>,
    #[serde(default, deserialize_with = "decode_package_consumption")]
    pub package_consumption: Option<PackageConsumption>,
    #[serde(default)]
    pub wallet_charge_amount: Option<String>,
}
/// Public settlement facts only. Unknown server fields (including pricing
/// breakdowns and upstream financial evidence) are deliberately not copied.
#[derive(Clone, Deserialize, Serialize)]
pub struct PackageConsumption {
    /// Frozen order name. Older records do not have a name.
    #[serde(default)]
    pub name: Option<String>,
    pub state: String,
    pub order_id: String,
    pub kind: String,
    #[serde(default)]
    pub budget_basis: Option<String>,
    pub tokens: Option<u64>,
    pub amount: Option<String>,
    pub currency: String,
    pub wallet_charge: String,
    #[serde(default)]
    pub assignment_revision: Option<u64>,
    #[serde(default)]
    pub period_id: Option<String>,
    #[serde(default)]
    pub window: Option<PackageConsumptionWindow>,
    #[serde(default)]
    pub image_tier: Option<String>,
    #[serde(default)]
    pub images: Option<PackageConsumptionImages>,
    #[serde(default)]
    pub reserved: Option<PackageConsumptionQuantity>,
    #[serde(default)]
    pub released: Option<PackageConsumptionQuantity>,
    #[serde(default)]
    pub review: Option<PackageConsumptionQuantity>,
    #[serde(flatten)]
    pub postpaid: Option<PostpaidConsumption>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct PostpaidConsumption {
    pub accounting_mode: String,
    pub charged_tokens: Option<u64>,
    pub charged_amount: Option<String>,
}
fn decimal(value: &str) -> Option<String> {
    if value.is_empty() || value.len() > 96 {
        return None;
    }
    let mut parts = value.split('.');
    let whole = parts.next()?;
    let fraction = parts.next();
    if whole.is_empty()
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || fraction.is_some_and(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()))
        || parts.next().is_some()
    {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.unwrap_or("").trim_end_matches('0');
    Some(format!(
        "{}.{}",
        if whole.is_empty() { "0" } else { whole },
        fraction
    ))
}
fn valid_postpaid_consumption(wire: &serde_json::Value) -> bool {
    let mode = wire.get("accounting_mode");
    if mode.is_none() {
        return wire.get("charged_tokens").is_none()
            && wire.get("charged_amount").is_none()
            && wire["state"] != "waived_unknown";
    }
    if mode.and_then(serde_json::Value::as_str) != Some("postpaid_g02")
        || !matches!(
            wire["kind"].as_str(),
            Some("tokens" | "amount" | "rate" | "periodic_tokens")
        )
        || wire["wallet_charge"].as_str().and_then(decimal).as_deref() != Some("0.")
    {
        return false;
    }
    let Some(tokens) = wire.get("charged_tokens") else {
        return false;
    };
    let Some(amount) = wire.get("charged_amount") else {
        return false;
    };
    let Some(actual_tokens) = wire.get("tokens") else {
        return false;
    };
    let Some(actual_amount) = wire.get("amount") else {
        return false;
    };
    if !tokens.is_null() && tokens.as_u64().is_none_or(|n| n > 9_007_199_254_740_991)
        || !amount.is_null() && amount.as_str().and_then(decimal).is_none()
        || !actual_tokens.is_null()
            && actual_tokens
                .as_u64()
                .is_none_or(|n| n > 9_007_199_254_740_991)
        || !actual_amount.is_null() && actual_amount.as_str().and_then(decimal).is_none()
    {
        return false;
    }
    match wire["state"].as_str() {
        Some("review") => tokens.is_null() && amount.is_null(),
        Some("released" | "waived_unknown") => {
            tokens.as_u64() == Some(0) && amount.as_str().and_then(decimal).as_deref() == Some("0.")
        }
        // A Dispatch can contain both successful and failed generations. The
        // public actual sum and the charged sum are independent server facts.
        Some("settled") => !tokens.is_null() && !amount.is_null(),
        _ => false,
    }
}
fn decode_package_consumption<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Option<PackageConsumption>, D::Error> {
    let wire = serde_json::Value::deserialize(decoder)?;
    if wire.is_null() {
        return Ok(None);
    }
    if !valid_postpaid_consumption(&wire) {
        return Err(serde::de::Error::custom(
            "unsupported postpaid package consumption",
        ));
    }
    let mut value: Option<PackageConsumption> =
        Some(serde_json::from_value(wire).map_err(serde::de::Error::custom)?);
    if let Some(row) = value.as_mut()
        && row.name.as_ref().is_some_and(|name| {
            name.trim().is_empty() || name.len() > 1600 || name.chars().any(char::is_control)
        })
    {
        row.name = None;
    }
    if value.as_ref().is_some_and(|row| {
        row.budget_basis
            .as_deref()
            .is_some_and(|basis| basis != "image_count_only_v1" || row.kind != "images")
    }) {
        return Err(serde::de::Error::custom("unsupported package budget basis"));
    }
    Ok(value)
}
#[derive(Clone, Deserialize, Serialize)]
pub struct PackageConsumptionWindow {
    pub id: String,
    pub index: u64,
    pub starts_at: String,
    pub ends_at: String,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct PackageConsumptionImages {
    pub requested: u64,
    pub delivered: u64,
    pub failed: u64,
    pub unknown: u64,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct PackageConsumptionQuantity {
    pub tokens: u64,
    pub amount: String,
    #[serde(default)]
    pub images: Option<u64>,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct UsagePage {
    pub data: Vec<UsageRecord>,
    pub prev_cursor: Option<String>,
    pub next_cursor: Option<String>,
    pub cursor_reset: bool,
    pub range: UsageRange,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn money_completeness_round_trips_without_inventing_legacy_zero_or_rounding_amounts() {
        for wire in [
            serde_json::json!({"amount":"0.00000001","currency":"USD","known_amount":"0.00000001","pending_count":0}),
            serde_json::json!({"amount":"0.00000001","currency":"JPY","known_amount":"0.00000001","pending_count":0,"unverified_count":0}),
            serde_json::json!({"amount":null,"currency":"USD","known_amount":"0.00000001","pending_count":0,"unverified_count":3}),
            serde_json::json!({"amount":"-0.00000001","currency":"EUR","known_amount":"-0.00000001","pending_count":0}),
        ] {
            let money: UsageMoney = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(money).unwrap(), wire);
        }
    }
    fn postpaid_cases() -> serde_json::Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/session-packages-postpaid-v1.json"
        )))
        .unwrap()
    }
    fn consumption_page(fact: serde_json::Value) -> serde_json::Value {
        let mut page: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/public-wire.json")).unwrap();
        page["usage_page_reply"]["data"][0]["package_consumption"] = fact;
        page["usage_page_reply"].clone()
    }
    #[test]
    fn postpaid_usage_keeps_actual_and_charged_separate_through_native_projection() {
        let fixture = postpaid_cases();
        for (name, fact) in fixture["consumptions"].as_object().unwrap() {
            let page: UsagePage = serde_json::from_value(consumption_page(fact.clone())).unwrap();
            let row = page.data[0].package_consumption.as_ref().unwrap();
            let mapped = serde_json::to_value(row).unwrap();
            for key in [
                "state",
                "tokens",
                "amount",
                "accounting_mode",
                "charged_tokens",
                "charged_amount",
            ] {
                assert_eq!(mapped[key], fact[key], "{name}.{key}");
            }
            assert!(mapped.get("reservation_ids").is_none() && mapped.get("breakdown").is_none());
        }
        let mut late = fixture["consumptions"]["waived_unknown"].clone();
        late["tokens"] = serde_json::json!(150);
        late["amount"] = serde_json::json!("0.15000000");
        let page: UsagePage = serde_json::from_value(consumption_page(late)).unwrap();
        let row = page.data[0].package_consumption.as_ref().unwrap();
        assert_eq!(row.tokens, Some(150));
        assert_eq!(row.postpaid.as_ref().unwrap().charged_tokens, Some(0));
        for actual in [Some(200), None] {
            let mut mixed = fixture["consumptions"]["settled"].clone();
            mixed["tokens"] = serde_json::json!(actual);
            mixed["amount"] = serde_json::json!(actual.map(|_| "0.20000000"));
            let page: UsagePage = serde_json::from_value(consumption_page(mixed)).unwrap();
            let row = page.data[0].package_consumption.as_ref().unwrap();
            assert_eq!(row.tokens, actual);
            assert_eq!(row.postpaid.as_ref().unwrap().charged_tokens, Some(150));
        }
    }
    #[test]
    fn postpaid_usage_rejects_unscoped_fields_invalid_charges_and_fabricated_waiver() {
        let fixture = postpaid_cases();
        let success = fixture["consumptions"]["settled"].clone();
        for (key, value) in [
            ("accounting_mode", serde_json::Value::Null),
            ("accounting_mode", serde_json::json!("bounded")),
            ("kind", serde_json::json!("images")),
            ("wallet_charge", serde_json::json!("0.01")),
            ("charged_tokens", serde_json::json!(-1)),
            ("charged_tokens", serde_json::json!(9007199254740992u64)),
            ("charged_tokens", serde_json::Value::Null),
            ("charged_amount", serde_json::json!("-0.15")),
            ("charged_amount", serde_json::json!("not-decimal")),
            ("charged_amount", serde_json::Value::Null),
        ] {
            let mut bad = success.clone();
            bad[key] = value;
            assert!(
                serde_json::from_value::<UsagePage>(consumption_page(bad)).is_err(),
                "{key}"
            );
        }
        for key in ["accounting_mode", "charged_tokens", "charged_amount"] {
            let mut bad = success.clone();
            bad.as_object_mut().unwrap().remove(key);
            assert!(
                serde_json::from_value::<UsagePage>(consumption_page(bad)).is_err(),
                "missing {key}"
            );
        }
        for name in ["pending", "failed", "waived_unknown"] {
            let mut bad = fixture["consumptions"][name].clone();
            bad["charged_tokens"] = serde_json::json!(150);
            assert!(serde_json::from_value::<UsagePage>(consumption_page(bad)).is_err());
        }
        let mut legacy = success;
        for key in ["accounting_mode", "charged_tokens", "charged_amount"] {
            legacy.as_object_mut().unwrap().remove(key);
        }
        let page: UsagePage = serde_json::from_value(consumption_page(legacy.clone())).unwrap();
        let public =
            serde_json::to_value(page.data[0].package_consumption.as_ref().unwrap()).unwrap();
        assert!(public.get("accounting_mode").is_none() && public.get("charged_tokens").is_none());
        legacy["state"] = serde_json::json!("waived_unknown");
        assert!(serde_json::from_value::<UsagePage>(consumption_page(legacy)).is_err());
    }
    #[test]
    fn frozen_package_names_are_optional_and_compatible_with_legacy_public_consumers() {
        let cases: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contracts/package-consumption-names.json"
        )))
        .unwrap();
        let named: PackageConsumption = serde_json::from_value(cases["named"].clone()).unwrap();
        assert_eq!(named.name.as_deref(), Some("已购小额 Token 包"));
        assert_eq!(named.amount.as_deref(), Some("0.15000000"));
        assert_eq!(named.wallet_charge, "0.00000000");
        let serialized = serde_json::to_value(&named).unwrap();
        assert_eq!(serialized["name"], cases["named"]["name"]);
        assert!(serialized.get("breakdown").is_none());
        let legacy: PackageConsumption = serde_json::from_value(cases["legacy"].clone()).unwrap();
        assert!(legacy.name.is_none());
        #[derive(serde::Deserialize)]
        struct LegacyPublicConsumption {
            order_id: String,
            kind: String,
        }
        let old: LegacyPublicConsumption = serde_json::from_value(cases["named"].clone()).unwrap();
        assert_eq!(old.order_id, named.order_id);
        assert_eq!(old.kind, named.kind);
    }

    #[test]
    fn image_count_usage_keeps_unknown_token_value_and_zero_cash_separate_from_budget_basis() {
        let mut page = serde_json::from_str::<serde_json::Value>(include_str!(
            "../tests/fixtures/public-wire.json"
        ))
        .unwrap()["usage_page_reply"]
            .clone();
        let fact = serde_json::json!({"state":"review","order_id":"original-count-order","kind":"images","budget_basis":"image_count_only_v1", "tokens":null,"amount":null,"currency":"CNY","wallet_charge":"0.00000000","image_tier":"advanced", "images":{"requested":4,"delivered":2,"failed":1,"unknown":1}});
        page["data"][0]["package_consumption"] = fact.clone();
        let decoded: UsagePage = serde_json::from_value(page.clone()).unwrap();
        let row = decoded.data[0].package_consumption.as_ref().unwrap();
        assert_eq!(row.budget_basis.as_deref(), Some("image_count_only_v1"));
        assert!(row.tokens.is_none() && row.amount.is_none());
        assert_eq!(row.wallet_charge, "0.00000000");
        assert_eq!(row.images.as_ref().unwrap().unknown, 1);
        for (field, value) in [
            ("kind", serde_json::json!("tokens")),
            ("budget_basis", serde_json::json!("unknown")),
        ] {
            page["data"][0]["package_consumption"] = fact.clone();
            page["data"][0]["package_consumption"][field] = value;
            assert!(serde_json::from_value::<UsagePage>(page.clone()).is_err());
        }
        page["data"][0]["package_consumption"] = fact;
        page["data"][0]["package_consumption"]
            .as_object_mut()
            .unwrap()
            .remove("budget_basis");
        assert!(
            serde_json::from_value::<UsagePage>(page).unwrap().data[0]
                .package_consumption
                .as_ref()
                .unwrap()
                .budget_basis
                .is_none()
        );
    }
    #[test]
    fn exclusive_consumption_keeps_original_assignment_actual_value_and_zero_wallet_without_private_account_fields()
     {
        let wire = serde_json::json!({"state":"settled","order_id":"original-exclusive-order","kind":"exclusive_account","assignment_revision":2,
            "tokens":150,"amount":"0.15000000","currency":"USD","wallet_charge":"0.00000000",
            "account_identity":"private-account","upstream_credential":"private-credential","upstream_cost":"private-cost"});
        let fact: PackageConsumption = serde_json::from_value(wire).unwrap();
        let public = serde_json::to_value(&fact).unwrap();
        assert_eq!(public["order_id"], "original-exclusive-order");
        assert_eq!(public["kind"], "exclusive_account");
        assert_eq!(public["assignment_revision"], 2);
        assert_eq!(public["tokens"], 150);
        assert_eq!(public["amount"], "0.15000000");
        assert_eq!(public["wallet_charge"], "0.00000000");
        assert!(!public.to_string().contains("private"));
        assert!(fact.reserved.is_none() && fact.images.is_none());
    }
    #[test]
    fn package_consumption_preserves_original_windows_partial_images_exact_money_and_only_public_facts()
     {
        let wire = serde_json::json!({"state":"review","order_id":"original-order","kind":"images","tokens":null,"amount":"0.12345678","currency":"CNY","wallet_charge":"0.00000000",
            "period_id":null,"window":null,"image_tier":"advanced","images":{"requested":4,"delivered":2,"failed":1,"unknown":1},
            "reserved":{"tokens":0,"amount":"0.4","images":4},"released":{"tokens":0,"amount":"0.1","images":1},"review":{"tokens":0,"amount":"0.1","images":1},
            "breakdown":[{"upstream_credential":"secret"}],"upstream_cost":"private","private_download_url":"private"});
        let fact: PackageConsumption = serde_json::from_value(wire.clone()).unwrap();
        let public = serde_json::to_value(&fact).unwrap();
        assert_eq!(public["images"], wire["images"]);
        assert_eq!(public["amount"], "0.12345678");
        assert_eq!(public["wallet_charge"], "0.00000000");
        assert!(!public.to_string().contains("private"));
        assert!(!public.to_string().contains("secret"));
        assert!(public.get("breakdown").is_none());
        let old: PackageConsumption = serde_json::from_value(serde_json::json!({"state":"settled","order_id":"old-order","kind":"tokens","tokens":31,"amount":"0.1","currency":"CNY","wallet_charge":"0.00000000"})).unwrap();
        assert!(old.reserved.is_none() && old.period_id.is_none());
    }
    #[test]
    fn cache_lifetimes_round_trip_without_fabricating_legacy_zero() {
        let legacy = serde_json::json!({"state":"complete", "total":{"value":13000,"status":"known"}, "input":{"value":12000,"status":"known"}, "cached_input":{"value":4000,"status":"known"}, "cache_write":{"value":7000,"status":"known"}, "output":{"value":1000,"status":"known"}, "reasoning":{"value":0,"status":"known"}});
        let old: UsageTokens = serde_json::from_value(legacy.clone()).unwrap();
        assert!(old.cache_write_30m.is_none());
        assert!(old.cache_write_12h.is_none());
        assert!(
            serde_json::to_value(&old)
                .unwrap()
                .get("cache_write_30m")
                .is_none()
        );
        let mut split = legacy;
        split["cache_write_30m"] = serde_json::json!({"value":3000,"status":"known"});
        split["cache_write_12h"] = serde_json::json!({"value":4000,"status":"known"});
        let new: UsageTokens = serde_json::from_value(split.clone()).unwrap();
        assert_eq!(new.cache_write_30m.as_ref().unwrap().value, Some(3000));
        assert_eq!(new.cache_write_12h.as_ref().unwrap().value, Some(4000));
        assert_eq!(serde_json::to_value(&new).unwrap(), split);
        split["cache_write_12h"] = serde_json::json!({"value":null,"status":"unknown"});
        let missing: UsageTokens = serde_json::from_value(split).unwrap();
        let quantity = missing.cache_write_12h.unwrap();
        assert!(quantity.value.is_none());
        assert_eq!(quantity.status, "unknown");
    }
    #[test]
    fn package_exclusive_assignment_and_count_only_basis_survive_native_usage_projection() {
        let common = serde_json::json!({"state":"settled","order_id":"order","kind":"images","budget_basis":"image_count_only_v1","tokens":null,"amount":"0.00000000","currency":"USD","wallet_charge":"0.00000000"});
        let images: PackageConsumption = serde_json::from_value(common.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(images).unwrap()["budget_basis"],
            "image_count_only_v1"
        );
        let mut exclusive = common;
        exclusive.as_object_mut().unwrap().remove("budget_basis");
        exclusive["kind"] = serde_json::json!("exclusive_account");
        exclusive["assignment_revision"] = serde_json::json!(2);
        let parsed: PackageConsumption = serde_json::from_value(exclusive).unwrap();
        assert_eq!(parsed.assignment_revision, Some(2));
        assert!(parsed.budget_basis.is_none());
    }
    #[test]
    fn bounded_query_encodes_signed_cursors_without_changing_their_value() {
        let mut q = UsageQuery {
            connection_id: "synthetic".into(),
            expected_revision: 1,
            date_from: "2026-11-01".into(),
            date_to: "2026-11-13".into(),
            timezone: "Asia/Shanghai".into(),
            api_key_id: None,
            outcome: Some("failed".into()),
            cursor: Some("a+/=?&actor=other".into()),
        };
        let target = q.target(false).unwrap();
        assert!(target.contains("cursor=a%2B%2F%3D%3F%26actor%3Dother"));
        assert!(!q.target(true).unwrap().contains("cursor="));
        q.date_to = "2027-11-01".into();
        assert!(q.target(false).is_err());
    }
}
