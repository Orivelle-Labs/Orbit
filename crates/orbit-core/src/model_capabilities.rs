//! Bounded optional Panel model capabilities. Absence never implies support.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    pub contract: String,
    pub status: String,
    pub upstream_model: String,
    pub fixed_efforts: Vec<String>,
    pub reasoning_modes: Vec<String>,
    pub service_tiers: Vec<String>,
    pub context: ModelContext,
    pub input_modalities: Vec<String>,
    pub tools: ModelTools,
    pub channels: ModelChannels,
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
    pub window: u64,
    pub max_input: u64,
    pub max_output: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexContext {
    pub window: u64,
    pub max_window: u64,
    pub effective_percent: u8,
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
    pub openai_api: ChannelCapabilities,
    pub codex_oauth: ChannelCapabilities,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelCapabilities {
    pub persistent: String,
    pub native_media: String,
}

impl ModelCapabilities {
    pub(crate) fn known(&self) -> bool {
        self.contract == "orivelle.model-capabilities.v1" && self.status == "known"
    }
    fn valid(&self) -> bool {
        let list = |values: &[String], choices: &[&str]| {
            values.len() <= choices.len()
                && values.iter().all(|v| choices.contains(&v.as_str()))
                && values.iter().collect::<BTreeSet<_>>().len() == values.len()
        };
        let channel = |value: &ChannelCapabilities| {
            [&value.persistent, &value.native_media]
                .into_iter()
                .all(|v| matches!(v.as_str(), "supported" | "unsupported" | "unknown"))
        };
        self.contract == "orivelle.model-capabilities.v1"
            && matches!(self.status.as_str(), "known" | "unknown")
            && !self.upstream_model.is_empty()
            && self.upstream_model.len() <= 128
            && self.upstream_model.bytes().all(|b| b.is_ascii_graphic())
            && list(
                &self.fixed_efforts,
                &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
            )
            && list(&self.reasoning_modes, &["fixed", "persistent"])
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
            && self.context.codex.as_ref().is_none_or(|c| {
                c.window > 0
                    && c.window <= c.max_window
                    && c.max_window <= 10_000_000
                    && (1..=100).contains(&c.effective_percent)
            })
            && self.context.api.as_ref().is_none_or(|c| {
                c.window > 0
                    && c.window <= 10_000_000
                    && c.max_input > 0
                    && c.max_output > 0
                    && c.max_input <= c.window
                    && c.max_output <= c.window
            })
            && channel(&self.channels.openai_api)
            && channel(&self.channels.codex_oauth)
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
