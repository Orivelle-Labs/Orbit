//! Bounded optional Panel model capabilities. Absence never implies support.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    pub contract: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_model: Option<String>,
    pub fixed_efforts: Option<Vec<String>>,
    pub reasoning_modes: Option<Vec<String>>,
    pub service_tiers: Option<Vec<String>>,
    pub context: Option<ModelContext>,
    pub input_modalities: Option<Vec<String>>,
    pub tools: Option<ModelTools>,
    pub channels: Option<ModelChannels>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_client: Option<CodexClientCapabilities>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexClientCapabilities {
    pub shell_type: Option<String>,
    pub use_responses_lite: Option<bool>,
    pub supports_reasoning_effort_updates: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelContext {
    pub api: Option<ApiContext>,
    pub codex: Option<CodexContext>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiContext {
    pub window: Option<u64>,
    pub max_input: Option<u64>,
    pub max_output: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexContext {
    pub window: Option<u64>,
    pub max_window: Option<u64>,
    pub effective_percent: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelTools {
    pub function_calling: Option<bool>,
    pub structured_outputs: Option<bool>,
    pub configuration_update: Option<bool>,
    pub steering: Option<bool>,
    pub clock: Option<bool>,
    pub video_read: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChannels {
    pub openai_api: Option<ChannelCapabilities>,
    pub codex_oauth: Option<ChannelCapabilities>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCapabilities {
    pub persistent: Option<String>,
    pub native_media: Option<String>,
}

impl ModelCapabilities {
    pub(crate) fn known(&self) -> bool {
        self.contract == "orivelle.model-capabilities.v1" && self.status == "known"
    }
    fn valid(&self) -> bool {
        let list = |values: &Option<Vec<String>>, choices: &[&str]| {
            values.as_ref().is_none_or(|values| {
                values.len() <= choices.len()
                    && values.iter().all(|v| choices.contains(&v.as_str()))
                    && values.iter().collect::<BTreeSet<_>>().len() == values.len()
            })
        };
        let channel = |value: &ChannelCapabilities| {
            [&value.persistent, &value.native_media]
                .into_iter()
                .all(|v| {
                    v.as_deref()
                        .is_none_or(|v| matches!(v, "supported" | "unsupported" | "unknown"))
                })
        };
        let bound = |value: Option<u64>| value.is_none_or(|v| (1..=10_000_000).contains(&v));
        let ordered = |lower: Option<u64>, upper: Option<u64>| {
            lower.zip(upper).is_none_or(|(lower, upper)| lower <= upper)
        };
        self.contract == "orivelle.model-capabilities.v1"
            && matches!(self.status.as_str(), "known" | "unknown")
            && self.upstream_model.as_deref().is_none_or(|model| {
                !model.is_empty()
                    && model.len() <= 128
                    && model.bytes().all(|b| b.is_ascii_graphic())
            })
            && list(
                &self.fixed_efforts,
                &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
            )
            && list(&self.reasoning_modes, &["fixed", "pro", "persistent"])
            && list(
                &self.service_tiers,
                &[
                    "auto",
                    "default",
                    "standard",
                    "fast",
                    "priority",
                    "batch",
                    "flex",
                    "ultrafast",
                ],
            )
            && list(&self.input_modalities, &["text", "image", "audio"])
            && self.context.as_ref().is_none_or(|context| {
                context.codex.as_ref().is_none_or(|c| {
                    bound(c.window)
                        && bound(c.max_window)
                        && ordered(c.window, c.max_window)
                        && c.effective_percent.is_none_or(|p| (1..=100).contains(&p))
                }) && context.api.as_ref().is_none_or(|c| {
                    bound(c.window)
                        && bound(c.max_input)
                        && bound(c.max_output)
                        && ordered(c.max_input, c.window)
                        && ordered(c.max_output, c.window)
                })
            })
            && self.channels.as_ref().is_none_or(|channels| {
                channels.openai_api.as_ref().is_none_or(channel)
                    && channels.codex_oauth.as_ref().is_none_or(channel)
            })
            && self.codex_client.as_ref().is_none_or(|client| {
                client
                    .shell_type
                    .as_deref()
                    .is_none_or(|s| matches!(s, "unified_exec" | "shell_command"))
            })
    }
}

pub(crate) fn normalize(value: Option<&Value>) -> Option<ModelCapabilities> {
    let value = value.filter(|v| v.is_object())?;
    // The optional contract is small. Do not retain unbounded future metadata.
    if serde_json::to_vec(value).ok()?.len() > 16 * 1024 {
        return None;
    }
    let capabilities: ModelCapabilities = serde_json::from_value(value.clone()).ok()?;
    capabilities.valid().then_some(capabilities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_pro_mode_retains_independent_capabilities_without_inventing_model_support() {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/gpt63-astra-compat-v1.json"
        ))
        .unwrap();
        let mut value = contract["model_capabilities"].clone();
        value["reasoning_modes"] = serde_json::json!(["fixed", "pro"]);
        let model = normalize(Some(&value)).unwrap();
        assert_eq!(
            model.reasoning_modes,
            Some(vec!["fixed".into(), "pro".into()])
        );
        assert!(model.codex_client.is_some());
        assert!(model.context.unwrap().codex.is_some());
        assert!(
            model
                .input_modalities
                .unwrap()
                .contains(&"audio".to_owned())
        );
        value["reasoning_modes"] = serde_json::json!(["fixed", "invalid-mode"]);
        assert!(normalize(Some(&value)).is_none());
        assert_eq!(
            contract["model_capabilities"]["reasoning_modes"],
            serde_json::json!(["fixed", "persistent"])
        );
    }

    #[test]
    fn public_summaries_preserve_capabilities_without_private_route_identity() {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/gpt63-astra-compat-v1.json"
        ))
        .unwrap();
        let mut value = contract["model_capabilities"].clone();
        value.as_object_mut().unwrap().remove("upstream_model");
        value["context"]["codex"]["max_window"] = Value::Null;
        value["channels"]["codex_oauth"]["native_media"] = serde_json::json!("unknown");
        value["service_tiers"] = serde_json::json!([]);
        value["tools"]["clock"] = serde_json::json!(false);
        value["codex_client"]["supports_reasoning_effort_updates"] = serde_json::json!(false);
        let model = normalize(Some(&value)).unwrap();
        assert!(model.known());
        assert!(model.upstream_model.is_none());
        assert_eq!(
            model
                .context
                .as_ref()
                .unwrap()
                .codex
                .as_ref()
                .unwrap()
                .window,
            Some(272000)
        );
        assert_eq!(
            model
                .context
                .as_ref()
                .unwrap()
                .codex
                .as_ref()
                .unwrap()
                .max_window,
            None
        );
        assert!(
            model
                .input_modalities
                .as_ref()
                .unwrap()
                .contains(&"audio".to_owned())
        );
        assert_eq!(
            model.codex_client.as_ref().unwrap().use_responses_lite,
            Some(true)
        );
        assert_eq!(
            model
                .channels
                .as_ref()
                .unwrap()
                .codex_oauth
                .as_ref()
                .unwrap()
                .native_media
                .as_deref(),
            Some("unknown")
        );
        assert_eq!(model.service_tiers, Some(vec![]));
        assert_eq!(model.tools.as_ref().unwrap().clock, Some(false));
        assert_eq!(
            model
                .codex_client
                .as_ref()
                .unwrap()
                .supports_reasoning_effort_updates,
            Some(false)
        );
        assert!(
            serde_json::to_value(&model)
                .unwrap()
                .get("upstream_model")
                .is_none()
        );

        value["status"] = serde_json::json!("unknown");
        let unknown = normalize(Some(&value)).unwrap();
        assert!(!unknown.known());
        assert_eq!(unknown.context, model.context);
        assert_eq!(unknown.input_modalities, model.input_modalities);
        assert_eq!(unknown.codex_client, model.codex_client);
    }

    #[test]
    fn supplied_legacy_route_identity_still_requires_bounded_ascii() {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/gpt63-astra-compat-v1.json"
        ))
        .unwrap();
        let original = contract["model_capabilities"].clone();
        assert!(normalize(Some(&original)).unwrap().upstream_model.is_some());
        for invalid in [
            "".to_owned(),
            "x".repeat(129),
            "private route".to_owned(),
            "模型".to_owned(),
        ] {
            let mut value = original.clone();
            value["upstream_model"] = serde_json::json!(invalid);
            assert!(normalize(Some(&value)).is_none());
        }
        let mut boundary = original;
        boundary["upstream_model"] = serde_json::json!("x".repeat(128));
        assert!(normalize(Some(&boundary)).is_some());
    }

    #[test]
    fn partial_unknown_fields_preserve_independent_evidence_and_known_negatives() {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/gpt63-astra-compat-v1.json"
        ))
        .unwrap();
        let mut value = contract["model_capabilities"].clone();
        value["fixed_efforts"] = Value::Null;
        value["reasoning_modes"] = serde_json::json!([]);
        value["context"]["codex"]["max_window"] = Value::Null;
        value["tools"]["clock"] = serde_json::json!(false);
        value["tools"]["video_read"] = Value::Null;
        value["channels"]["codex_oauth"] = Value::Null;
        value["channels"]["openai_api"]["persistent"] = Value::Null;
        let model = normalize(Some(&value)).unwrap();
        assert!(model.known());
        assert_eq!(model.fixed_efforts, None);
        assert_eq!(model.reasoning_modes, Some(vec![]));
        assert_eq!(
            model
                .context
                .as_ref()
                .unwrap()
                .codex
                .as_ref()
                .unwrap()
                .window,
            Some(272000)
        );
        assert_eq!(
            model
                .context
                .as_ref()
                .unwrap()
                .codex
                .as_ref()
                .unwrap()
                .max_window,
            None
        );
        assert_eq!(model.tools.as_ref().unwrap().clock, Some(false));
        assert_eq!(model.tools.as_ref().unwrap().video_read, None);
        assert!(
            model
                .input_modalities
                .as_ref()
                .unwrap()
                .contains(&"audio".to_owned())
        );
        assert!(model.channels.as_ref().unwrap().codex_oauth.is_none());
        assert_eq!(
            serde_json::to_value(&model).unwrap()["reasoning_modes"],
            serde_json::json!([])
        );

        for key in [
            "context",
            "tools",
            "channels",
            "codex_client",
            "input_modalities",
            "service_tiers",
        ] {
            value[key] = Value::Null;
        }
        assert!(normalize(Some(&value)).is_some());
        value["service_tiers"] = serde_json::json!(["invented-tier"]);
        assert!(normalize(Some(&value)).is_none());
    }
}
