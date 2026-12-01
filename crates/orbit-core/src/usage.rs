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
}
fn decode_package_consumption<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Option<PackageConsumption>, D::Error> {
    let mut value = Option::<PackageConsumption>::deserialize(decoder)?;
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
