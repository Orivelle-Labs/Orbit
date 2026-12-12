//! Normalize Panel declarations and plan a bounded catalog without I/O.
//!
//! The caller supplies the current actor/node-filtered model projection. This
//! module cannot establish a grant, upstream capability, runtime executable
//! selection, organization policy, or actual client loading.

use crate::{
    codex_catalog::{
        self, CatalogPlan, CompiledCatalog, ModelMapping, ModelPurpose, ReasoningConstraint,
    },
    dto::{CodexCatalogBindingView, ModelView, ReasoningPolicyView},
    error::{Result, fail},
    identity::{canonical_origin, sha256},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Stable encrypted snapshot namespace. This is never a client version gate.
pub const PROFILE_ID: &str = "codex-cli-0.163.0-alpha.10.2";
const MAIN_TEMPLATES: [&str; 8] = [
    "gpt-6-astra",
    "gpt-6.1-sol",
    "gpt-6-sol",
    "gpt-6-luna",
    "gpt-5.6-sol",
    "gpt-5.6-terra",
    "gpt-5.6-luna",
    "gpt-5.5",
];

fn alias_valid(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= codex_catalog::MAX_ALIAS_BYTES
        && alias.bytes().all(|c| c.is_ascii_graphic())
}

fn binding_template(binding: &CodexCatalogBindingView) -> Option<&str> {
    match binding {
        CodexCatalogBindingView::Declared {
            verified: false,
            profile_id,
            cli_version,
            source_sha256,
            template_slug,
        } if profile_id == PROFILE_ID
            && cli_version == codex_catalog::LEGACY_SOURCE_CLI_VERSION
            && source_sha256 == codex_catalog::LEGACY_SOURCE_SHA256
            && MAIN_TEMPLATES.contains(&template_slug.as_str()) =>
        {
            Some(template_slug)
        }
        _ => None,
    }
}

/// Invalid optional declarations remain unavailable for catalog use, without
/// suppressing the model's other uses or returning the invalid original value.
pub fn normalize_binding(
    value: Option<&Value>,
    alias: &str,
    category: &str,
    capabilities: &[String],
) -> Option<CodexCatalogBindingView> {
    let value = value.filter(|value| !value.is_null())?;
    let bounded = value.as_object().is_some_and(|object| object.len() == 6)
        && value["state"] == "declared"
        && value["verified"] == false
        && value["profile_id"] == PROFILE_ID
        && value["cli_version"] == codex_catalog::LEGACY_SOURCE_CLI_VERSION
        && value["source_sha256"] == codex_catalog::LEGACY_SOURCE_SHA256
        && value["template_slug"]
            .as_str()
            .is_some_and(|template| MAIN_TEMPLATES.contains(&template));
    if bounded
        && category == "text"
        && alias_valid(alias)
        && capabilities
            .iter()
            .any(|capability| capability == "openai.responses")
    {
        serde_json::from_value(value.clone()).ok()
    } else {
        Some(CodexCatalogBindingView::Unavailable { verified: false })
    }
}

fn effort_valid(effort: &str) -> bool {
    !effort.is_empty()
        && effort.len() <= codex_catalog::MAX_ALIAS_BYTES
        && effort.bytes().all(|c| c.is_ascii_graphic())
}

fn policy_valid(policy: &ReasoningPolicyView) -> bool {
    let valid_list = |values: &[String]| {
        values.len() <= codex_catalog::MAX_REASONING_EFFORTS
            && values.iter().all(|value| effort_valid(value))
            && values.iter().collect::<BTreeSet<_>>().len() == values.len()
    };
    valid_list(&policy.supported_efforts)
        && policy.allowed_efforts.as_ref().is_none_or(|allowed| {
            valid_list(allowed)
                && allowed
                    .iter()
                    .all(|effort| policy.supported_efforts.contains(effort))
        })
        && matches!(
            (policy.state.as_str(), &policy.allowed_efforts),
            ("unrestricted", None) | ("restricted", Some(_))
        )
        && match policy.capability_status.as_str() {
            "supported" => !policy.supported_efforts.is_empty(),
            "unknown" | "not_applicable" => {
                policy.supported_efforts.is_empty() && policy.default_effort.is_none()
            }
            _ => false,
        }
        && policy
            .default_effort
            .as_ref()
            .is_none_or(|effort| effort_valid(effort) && policy.supported_efforts.contains(effort))
}

pub fn normalize_reasoning(value: Option<&Value>) -> Option<ReasoningPolicyView> {
    let value = value.filter(|value| value.as_object().is_some_and(|object| object.len() == 6))?;
    let bounded_list = |value: &Value| {
        value.as_array().is_some_and(|array| {
            array.len() <= codex_catalog::MAX_REASONING_EFFORTS
                && array
                    .iter()
                    .all(|value| value.as_str().is_some_and(effort_valid))
        })
    };
    if !matches!(value["state"].as_str(), Some("unrestricted" | "restricted"))
        || !matches!(
            value["capability_status"].as_str(),
            Some("supported" | "unknown" | "not_applicable")
        )
        || !bounded_list(&value["supported_efforts"])
        || !(value["allowed_efforts"].is_null() || bounded_list(&value["allowed_efforts"]))
        || !(value["default_effort"].is_null()
            || value["default_effort"].as_str().is_some_and(effort_valid))
        || !(value["revision"].is_null() || value["revision"].as_u64().is_some())
    {
        return None;
    }
    let policy: ReasoningPolicyView = serde_json::from_value(value.clone()).ok()?;
    policy_valid(&policy).then_some(policy)
}

/// All identity and revision fields are caller assertions, never UI inputs.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ScopeContext<'a> {
    pub panel_origin: &'a str,
    pub account_id: &'a str,
    pub installation_id: &'a str,
    pub connection_id: &'a str,
    pub connection_revision: u64,
    pub authorization_epoch: u64,
    pub credential_revision: &'a str,
    pub node_id: &'a str,
    /// Legacy credential namespace, authenticated for snapshot compatibility only.
    pub provider_id: &'a str,
    pub catalog_revision: &'a str,
}

pub struct CatalogScope<'a> {
    pub context: ScopeContext<'a>,
    pub models: &'a [ModelView],
}

#[derive(Debug)]
pub struct PlannedCatalog {
    catalog: CompiledCatalog,
    scope_revision: String,
    default_reasoning_effort: Option<String>,
}
impl PlannedCatalog {
    pub fn catalog(&self) -> &CompiledCatalog {
        &self.catalog
    }
    pub fn scope_revision(&self) -> &str {
        &self.scope_revision
    }
    pub fn default_reasoning_effort(&self) -> Option<&str> {
        self.default_reasoning_effort.as_deref()
    }
}

fn effective_efforts(policy: &ReasoningPolicyView) -> Option<Vec<&str>> {
    if !policy_valid(policy) || policy.capability_status != "supported" {
        return None;
    }
    Some(
        policy
            .supported_efforts
            .iter()
            .filter(|effort| {
                policy
                    .allowed_efforts
                    .as_ref()
                    .is_none_or(|allowed| allowed.contains(effort))
            })
            .map(String::as_str)
            .filter(|effort| !matches!(*effort, "persistent" | "ultra"))
            .collect(),
    )
}

fn mapping<'a>(
    alias: &'a str,
    label: &'a str,
    template: &'a str,
    efforts: &'a [&'a str],
    default: Option<&'a str>,
    responses_compatible: bool,
) -> ModelMapping<'a> {
    ModelMapping {
        alias,
        display_name: Some(label),
        template_slug: template,
        purpose: ModelPurpose::Main,
        auxiliary_aliases: &[],
        legacy_source: !responses_compatible,
        reasoning: (!responses_compatible).then_some(ReasoningConstraint {
            allowed_efforts: efforts,
            default_effort: default,
        }),
    }
}

/// Preserve Panel order and include every compatible Responses model in
/// the supplied scope. Unknown/incompatible entries are omitted; the selected
/// default must remain eligible. Limits reject the whole plan, never truncate.
pub fn compile_scope(scope: &CatalogScope<'_>, selected: &str) -> Result<PlannedCatalog> {
    let context = &scope.context;
    if scope.models.len() > codex_catalog::MAX_AUTHORIZED_ALIASES {
        return Err(fail("codex_catalog_limit_exceeded"));
    }
    let opaque = |value: &str| {
        !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
    };
    if ![
        context.account_id,
        context.installation_id,
        context.connection_id,
        context.credential_revision,
        context.node_id,
        context.provider_id,
        context.catalog_revision,
    ]
    .into_iter()
    .all(opaque)
        || context.panel_origin.len() > 2048
        || !canonical_origin(context.panel_origin)
            .is_ok_and(|origin| origin == context.panel_origin)
    {
        return Err(fail("codex_catalog_scope_invalid"));
    }
    let scoped: Vec<_> = scope
        .models
        .iter()
        .filter(|model| {
            model.is_conversation_model()
                && model.support_status != "unsupported"
                && model
                    .capabilities
                    .iter()
                    .any(|capability| capability == "openai.responses")
        })
        .collect();
    let mut unique = BTreeSet::new();
    let mut authorized = Vec::new();
    let mut prepared = Vec::new();
    let mut selected_error = if scoped.is_empty() {
        "codex_models_unavailable"
    } else {
        "codex_binding_unavailable"
    };
    let mut selected_default = None;
    let mut default_alias = selected;
    for model in &scoped {
        if !unique.insert(model.id.as_str()) {
            return Err(fail("codex_catalog_scope_invalid"));
        }
        if !alias_valid(&model.id) {
            if model.id == selected || selected.is_empty() {
                selected_error = "codex_model_id_unsupported";
            }
            continue;
        }
        authorized.push(model.id.as_str());
        let responses_compatible = model.codex_catalog_binding.is_none();
        let template = if responses_compatible {
            // This supplies the pinned client schema, not upstream capabilities.
            "gpt-5.5"
        } else if let Some(template) = model
            .codex_catalog_binding
            .as_ref()
            .and_then(binding_template)
        {
            template
        } else {
            continue;
        };
        let Some(policy) = model
            .reasoning
            .as_ref()
            .filter(|policy| policy_valid(policy))
        else {
            if model.id == selected || selected.is_empty() {
                selected_error = "codex_reasoning_unavailable";
            }
            continue;
        };
        let efforts = if let Some(efforts) = effective_efforts(policy) {
            if efforts.is_empty() && responses_compatible {
                if model.id == selected || selected.is_empty() {
                    selected_error = "codex_reasoning_unavailable";
                }
                continue;
            }
            efforts
                .into_iter()
                .filter(|effort| {
                    model
                        .model_capabilities
                        .as_ref()
                        .filter(|capabilities| capabilities.known())
                        .and_then(|capabilities| capabilities.fixed_efforts.as_ref())
                        .is_none_or(|efforts| efforts.iter().any(|supported| supported == effort))
                })
                .collect::<Vec<_>>()
        } else if responses_compatible {
            // No reasoning declaration means no reasoning parameter or selector.
            vec![]
        } else {
            if model.id == selected || selected.is_empty() {
                selected_error = "codex_reasoning_unavailable";
            }
            continue;
        };
        if responses_compatible && policy.capability_status == "supported" && efforts.is_empty() {
            if model.id == selected || selected.is_empty() {
                selected_error = "codex_reasoning_unavailable";
            }
            continue;
        }
        // This is an explicit local setting constrained by both declarations;
        // a missing upstream default does not imply missing model support.
        let default = if responses_compatible {
            policy
                .default_effort
                .as_deref()
                .filter(|effort| efforts.contains(effort))
                .or_else(|| efforts.first().copied())
                .map(str::to_owned)
        } else {
            Some(
                match codex_catalog::configured_default(
                    template,
                    &efforts,
                    policy.default_effort.as_deref(),
                ) {
                    Ok(default) => default,
                    Err(error)
                        if error.code == "codex_catalog_reasoning_invalid"
                            && model.id != selected =>
                    {
                        selected_error = "codex_catalog_reasoning_invalid";
                        continue;
                    }
                    Err(error) => return Err(error),
                },
            )
        };
        let entry = [mapping(
            &model.id,
            &model.label,
            template,
            &efforts,
            default.as_deref(),
            responses_compatible,
        )];
        let one = codex_catalog::compile(&CatalogPlan {
            source_cli_version: codex_catalog::CATALOG_SOURCE_CLI_VERSION,
            source_sha256: codex_catalog::SOURCE_SHA256,
            authorized_aliases: &[&model.id],
            mappings: &entry,
            default_alias: &model.id,
        });
        match one {
            Ok(_) => {
                if model.id == default_alias || default_alias.is_empty() {
                    default_alias = &model.id;
                    selected_default = Some(default.clone());
                }
            }
            Err(error) if error.code == "codex_catalog_reasoning_invalid" => {
                if model.id == selected {
                    return Err(error);
                }
                continue;
            }
            Err(error) => return Err(error),
        }
        prepared.push((
            model.id.as_str(),
            template,
            efforts,
            default,
            model.label.as_str(),
            responses_compatible,
            model
                .capabilities
                .iter()
                .any(|capability| capability == "vision"),
        ));
        if prepared.len() > codex_catalog::MAX_MODELS {
            return Err(fail("codex_catalog_limit_exceeded"));
        }
    }
    let default_reasoning_effort = selected_default.ok_or_else(|| fail(selected_error))?;
    let mappings: Vec<_> = prepared
        .iter()
        .map(
            |(alias, template, efforts, default, label, compatible, _)| {
                mapping(
                    alias,
                    label,
                    template,
                    efforts,
                    default.as_deref(),
                    *compatible,
                )
            },
        )
        .collect();
    let responses_models: Vec<_> = prepared
        .iter()
        .filter(|(_, _, _, _, _, compatible, _)| *compatible)
        .map(
            |(alias, _, efforts, default, _, _, vision)| codex_catalog::ResponsesModel {
                alias,
                efforts,
                default_effort: default.as_deref(),
                vision: *vision,
                capabilities: scope
                    .models
                    .iter()
                    .find(|m| m.id == *alias)
                    .and_then(|m| m.model_capabilities.as_ref()),
            },
        )
        .collect();
    let catalog = codex_catalog::compile(&CatalogPlan {
        source_cli_version: codex_catalog::CATALOG_SOURCE_CLI_VERSION,
        source_sha256: codex_catalog::SOURCE_SHA256,
        authorized_aliases: &authorized,
        mappings: &mappings,
        default_alias,
    })?
    .with_responses_models(&responses_models)?;
    let inputs: Vec<_> = scoped.iter().map(|model| json!({
        "alias": model.id, "provider_id": model.provider_id,
        "category": model.category, "capabilities": model.capabilities, "revision": model.revision,
        "binding": model.codex_catalog_binding, "reasoning": model.reasoning,
        "model_capabilities": model.model_capabilities,
    })).collect();
    let scope_revision = sha256(
        &serde_json::to_vec(&(
            PROFILE_ID,
            codex_catalog::SOURCE_SHA256,
            context,
            default_alias,
            catalog.sha256(),
            inputs,
        ))
        .map_err(|_| fail("serialization_failed"))?,
    );
    Ok(PlannedCatalog {
        catalog,
        scope_revision,
        default_reasoning_effort,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(template: &str) -> Value {
        json!({"state":"declared","verified":false,"profile_id":PROFILE_ID,
            "cli_version":codex_catalog::LEGACY_SOURCE_CLI_VERSION,
            "source_sha256":codex_catalog::LEGACY_SOURCE_SHA256,"template_slug":template})
    }
    fn policy() -> ReasoningPolicyView {
        ReasoningPolicyView {
            state: "unrestricted".into(),
            capability_status: "supported".into(),
            supported_efforts: ["low", "medium", "high", "xhigh"].map(str::to_owned).into(),
            allowed_efforts: None,
            default_effort: Some("medium".into()),
            revision: Some(7),
        }
    }
    fn model(alias: &str, template: &str) -> ModelView {
        ModelView {
            image_api_parameters: None,
            id: alias.into(),
            label: alias.into(),
            provider_id: "openai".into(),
            revision: format!("revision-{alias}"),
            category: "text".into(),
            capabilities: vec!["openai.responses".into()],
            execution_profile: None,
            image_billing_mode: None,
            image_pricing: None,
            reasoning_efforts: policy().supported_efforts,
            reasoning: Some(policy()),
            model_capabilities: None,
            codex_catalog_binding: serde_json::from_value(declaration(template)).unwrap(),
            support_status: "unverified".into(),
            image_parameters: None,
            sales_price: None,
            pricing_freshness: None,
            official_price: None,
        }
    }
    fn scope(models: &[ModelView]) -> CatalogScope<'_> {
        CatalogScope {
            context: ScopeContext {
                panel_origin: "https://panel.example",
                account_id: "actor-a",
                installation_id: "install-a",
                connection_id: "connection-a",
                connection_revision: 2,
                authorization_epoch: 3,
                credential_revision: "credential-a",
                node_id: "node-a",
                provider_id: "openai",
                catalog_revision: "catalog-a",
            },
            models,
        }
    }
    fn code(models: &[ModelView], selected: &str) -> String {
        compile_scope(&scope(models), selected).unwrap_err().code
    }

    #[test]
    fn optional_wire_binding_is_exact_and_never_echoes_invalid_values() {
        let caps = vec!["openai.responses".into()];
        assert!(normalize_binding(None, "alias", "text", &caps).is_none());
        assert!(normalize_binding(Some(&Value::Null), "alias", "text", &caps).is_none());
        let valid = declaration("gpt-5.5");
        assert_eq!(
            serde_json::to_value(normalize_binding(Some(&valid), "alias", "text", &caps)).unwrap(),
            valid
        );
        for (field, invalid) in [
            ("profile_id", json!("unknown")),
            ("cli_version", json!("later")),
            ("source_sha256", json!("different")),
            ("template_slug", json!("codex-auto-review")),
            ("verified", json!(true)),
            ("future", json!("do-not-echo")),
        ] {
            let mut bad = valid.clone();
            bad[field] = invalid;
            assert_eq!(
                serde_json::to_value(normalize_binding(Some(&bad), "alias", "text", &caps))
                    .unwrap(),
                json!({"state":"unavailable","verified":false})
            );
        }
        for (alias, category, capabilities) in [
            ("bad alias", "text", caps.clone()),
            ("alias", "image", caps.clone()),
            ("alias", "text", vec![]),
        ] {
            assert_eq!(
                serde_json::to_value(normalize_binding(
                    Some(&valid),
                    alias,
                    category,
                    &capabilities
                ))
                .unwrap(),
                json!({"state":"unavailable","verified":false})
            );
        }
    }

    #[test]
    fn reasoning_keeps_real_nullable_integer_revision_and_rejects_malformed_policy() {
        let mut wire = serde_json::to_value(policy()).unwrap();
        for revision in [Value::Null, json!(7)] {
            wire["revision"] = revision.clone();
            assert_eq!(
                serde_json::to_value(normalize_reasoning(Some(&wire))).unwrap(),
                wire
            );
        }
        for (field, invalid) in [
            ("revision", json!("legacy-hash")),
            ("revision", json!(-1)),
            ("state", json!("unconfigured")),
            ("capability_status", json!("future")),
            ("allowed_efforts", json!([])),
            ("supported_efforts", json!(["low", "low"])),
            ("future", json!(true)),
        ] {
            let mut bad = wire.clone();
            bad[field] = invalid;
            assert!(normalize_reasoning(Some(&bad)).is_none());
        }
        wire["capability_status"] = "unknown".into();
        wire["supported_efforts"] = json!([]);
        wire["default_effort"] = Value::Null;
        assert_eq!(
            normalize_reasoning(Some(&wire)).unwrap().capability_status,
            "unknown"
        );
    }

    #[test]
    fn all_eligible_aliases_keep_panel_order_and_the_selected_explicit_default() {
        let mut first = model("first", "gpt-6-astra");
        let policy = first.reasoning.as_mut().unwrap();
        policy.state = "restricted".into();
        policy.allowed_efforts = Some(vec!["xhigh".into(), "low".into()]);
        policy.default_effort = Some("xhigh".into());
        let mut unbound = model("unbound", "gpt-5.5");
        unbound.codex_catalog_binding =
            Some(CodexCatalogBindingView::Unavailable { verified: false });
        let mut other = model("other", "gpt-5.5");
        other.provider_id = "other".into();
        let mut image = model("image", "gpt-5.5");
        image.category = "image".into();
        let models = [first, unbound, other, image, model("last", "gpt-5.5")];
        let planned = compile_scope(&scope(&models), "last").unwrap();
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        assert_eq!(planned.catalog().main_aliases(), ["first", "other", "last"]);
        assert!(planned.catalog().auxiliary_aliases().is_empty());
        assert_eq!(planned.catalog().default_alias(), "last");
        assert_eq!(planned.default_reasoning_effort(), Some("medium"));
        assert_eq!(output["models"][0]["default_reasoning_level"], "xhigh");
        assert_eq!(
            output["models"][0]["supported_reasoning_levels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value["effort"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["low", "xhigh"]
        );
        assert_eq!(code(&models, "unbound"), "codex_binding_unavailable");
        assert_eq!(
            compile_scope(&scope(&models), "other")
                .unwrap()
                .catalog()
                .default_alias(),
            "other"
        );
    }

    #[test]
    fn responses_catalog_uses_authorized_protocols_across_providers_without_template_declarations()
    {
        let mut deepseek = model("custom/deepseek", "gpt-5.5");
        deepseek.provider_id = "deepseek".into();
        deepseek.codex_catalog_binding = None;
        let mut anthropic = deepseek.clone();
        anthropic.id = "custom/claude".into();
        anthropic.provider_id = "anthropic".into();
        anthropic.capabilities.push("vision".into());
        let mut chat_only = deepseek.clone();
        chat_only.id = "chat-only".into();
        chat_only.capabilities = vec!["openai.chat_completions".into()];
        let mut unsupported = deepseek.clone();
        unsupported.id = "unsupported".into();
        unsupported.support_status = "unsupported".into();
        let models = [deepseek, anthropic, chat_only, unsupported];
        let planned = compile_scope(&scope(&models), "custom/deepseek").unwrap();
        assert_eq!(
            planned.catalog().main_aliases(),
            ["custom/deepseek", "custom/claude"]
        );
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        for entry in output["models"].as_array().unwrap() {
            assert_eq!(entry["prefer_websockets"], false);
            assert_eq!(entry["support_verbosity"], false);
            assert_eq!(entry["supports_search_tool"], false);
            assert!(entry["context_window"].is_null());
            assert_eq!(entry["service_tiers"], json!([]));
            assert!(entry["apply_patch_tool_type"].is_null());
        }
        assert_eq!(output["models"][0]["input_modalities"], json!(["text"]));
        assert_eq!(
            output["models"][1]["input_modalities"],
            json!(["text", "image"])
        );
        assert!(compile_scope(&scope(&models), "chat-only").is_err());
        assert!(compile_scope(&scope(&models), "unsupported").is_err());
        assert!(compile_scope(&scope(&models[1..]), "custom/deepseek").is_err());
    }

    #[test]
    fn responses_models_without_reasoning_never_inherit_template_reasoning_choices() {
        for status in ["unknown", "not_applicable"] {
            let mut compatible = model("compatible", "gpt-5.5");
            compatible.provider_id = "anthropic".into();
            compatible.codex_catalog_binding = None;
            let policy = compatible.reasoning.as_mut().unwrap();
            policy.capability_status = status.into();
            policy.supported_efforts.clear();
            policy.default_effort = None;
            let planned = compile_scope(&scope(&[compatible]), "").unwrap();
            assert_eq!(planned.default_reasoning_effort(), None);
            let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
            assert_eq!(output["models"][0]["supported_reasoning_levels"], json!([]));
            assert!(output["models"][0]["default_reasoning_level"].is_null());
        }
    }

    #[test]
    fn responses_reasoning_preserves_model_defined_efforts_and_current_restrictions() {
        let mut compatible = model("compatible", "gpt-5.5");
        compatible.provider_id = "deepseek".into();
        compatible.codex_catalog_binding = None;
        let policy = compatible.reasoning.as_mut().unwrap();
        policy.state = "restricted".into();
        policy.supported_efforts = vec!["low".into(), "persistent".into(), "adaptive".into()];
        policy.allowed_efforts = Some(vec!["persistent".into(), "adaptive".into()]);
        policy.default_effort = Some("adaptive".into());
        let planned = compile_scope(&scope(&[compatible]), "").unwrap();
        assert_eq!(planned.default_reasoning_effort(), Some("adaptive"));
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        assert_eq!(
            output["models"][0]["supported_reasoning_levels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|level| level["effort"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["adaptive"]
        );
    }

    #[test]
    fn public_summary_without_private_route_keeps_evidenced_catalog_fields() {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/gpt63-astra-compat-v1.json"
        ))
        .unwrap();
        let mut public = contract["model_capabilities"].clone();
        public.as_object_mut().unwrap().remove("upstream_model");
        let mut compatible = model("public/customer-alias", "gpt-5.5");
        compatible.codex_catalog_binding = None;
        compatible.model_capabilities = crate::model_capabilities::normalize(Some(&public));
        assert!(
            compatible
                .model_capabilities
                .as_ref()
                .unwrap()
                .upstream_model
                .is_none()
        );
        let planned = compile_scope(&scope(&[compatible.clone()]), &compatible.id).unwrap();
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        assert_eq!(output["models"][0]["slug"], compatible.id);
        assert_eq!(output["models"][0]["context_window"], 272000);
        assert_eq!(
            output["models"][0]["input_modalities"],
            json!(["text", "image", "audio"])
        );
        assert_eq!(output["models"][0]["shell_type"], "unified_exec");
        assert_eq!(output["models"][0]["use_responses_lite"], true);
        assert!(output["models"][0].get("upstream_model").is_none());
    }

    #[test]
    fn evidenced_capabilities_project_media_context_and_client_without_guessing_aliases() {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/gpt63-astra-compat-v1.json"
        ))
        .unwrap();
        let mut compatible = model("customer/production:model@v3", "gpt-5.5");
        compatible.codex_catalog_binding = None;
        compatible.model_capabilities =
            crate::model_capabilities::normalize(Some(&contract["model_capabilities"]));
        assert!(compatible.model_capabilities.is_some());
        let policy = compatible.reasoning.as_mut().unwrap();
        policy.supported_efforts = [
            "low",
            "medium",
            "high",
            "xhigh",
            "max",
            "persistent",
            "ultra",
        ]
        .map(str::to_owned)
        .into();
        let planned = compile_scope(&scope(&[compatible.clone()]), &compatible.id).unwrap();
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        let model = &output["models"][0];
        assert_eq!(model["slug"], compatible.id);
        assert_eq!(model["input_modalities"], json!(["text", "image", "audio"]));
        assert_eq!(model["context_window"], 272000);
        assert_eq!(model["max_context_window"], 872000);
        assert_eq!(model["effective_context_window_percent"], 95);
        assert_eq!(model["shell_type"], "unified_exec");
        assert_eq!(model["use_responses_lite"], true);
        assert_eq!(model["supports_reasoning_effort_updates"], true);
        assert_eq!(model["additional_speed_tiers"], json!(["fast"]));
        let efforts: Vec<_> = model["supported_reasoning_levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|level| level["effort"].as_str().unwrap())
            .collect();
        assert_eq!(efforts, ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(
            compatible
                .model_capabilities
                .as_ref()
                .unwrap()
                .channels
                .as_ref()
                .unwrap()
                .codex_oauth
                .as_ref()
                .unwrap()
                .persistent
                .as_deref(),
            Some("unknown")
        );

        // Channel-level unknown tool support is nullable in Panel's projection.
        let mut projected = contract["model_capabilities"].clone();
        projected["reasoning_modes"] = json!(["fixed"]);
        projected["tools"]["clock"] = Value::Null;
        projected["tools"]["video_read"] = Value::Null;
        assert!(crate::model_capabilities::normalize(Some(&projected)).is_some());
        let mut restricted = compatible.clone();
        restricted
            .model_capabilities
            .as_mut()
            .unwrap()
            .fixed_efforts = Some(vec!["low".into()]);
        restricted.reasoning.as_mut().unwrap().state = "restricted".into();
        restricted.reasoning.as_mut().unwrap().allowed_efforts = Some(vec!["high".into()]);
        assert_eq!(code(&[restricted], ""), "codex_reasoning_unavailable");

        // One unknown field must not discard independent media/client facts.
        // Explicit negatives also survive catalog projection.
        projected["fixed_efforts"] = Value::Null;
        projected["context"]["codex"]["max_window"] = Value::Null;
        projected["input_modalities"] = json!([]);
        projected["service_tiers"] = json!([]);
        projected["codex_client"]["use_responses_lite"] = json!(false);
        let mut partial = compatible.clone();
        partial.model_capabilities = crate::model_capabilities::normalize(Some(&projected));
        let partial = compile_scope(&scope(&[partial.clone()]), &partial.id).unwrap();
        let output: Value = serde_json::from_slice(partial.catalog().bytes()).unwrap();
        assert_eq!(output["models"][0]["context_window"], 272000);
        assert!(output["models"][0]["max_context_window"].is_null());
        assert_eq!(output["models"][0]["input_modalities"], json!([]));
        assert_eq!(output["models"][0]["additional_speed_tiers"], json!([]));
        assert_eq!(output["models"][0]["use_responses_lite"], false);
        assert_eq!(output["models"][0]["shell_type"], "unified_exec");

        // A later declaration revision invalidates catalog scope; missing or
        // unknown declarations never inherit the official API window or media.
        compatible.model_capabilities.as_mut().unwrap().status = "unknown".into();
        let unknown = compile_scope(&scope(&[compatible.clone()]), &compatible.id).unwrap();
        assert_ne!(unknown.scope_revision(), planned.scope_revision());
        let output: Value = serde_json::from_slice(unknown.catalog().bytes()).unwrap();
        assert!(output["models"][0]["context_window"].is_null());
        assert_eq!(output["models"][0]["input_modalities"], json!(["text"]));
        assert_eq!(output["models"][0]["use_responses_lite"], false);
        let mut invalid = contract["model_capabilities"].clone();
        invalid["fixed_efforts"] = json!(["persistent"]);
        assert!(crate::model_capabilities::normalize(Some(&invalid)).is_none());
    }

    #[test]
    fn unknown_and_unconfigured_reasoning_never_become_template_support() {
        for missing in [true, false] {
            let mut invalid = model("unknown", "gpt-5.5");
            if missing {
                invalid.reasoning = None;
            } else {
                let policy = invalid.reasoning.as_mut().unwrap();
                policy.capability_status = "unknown".into();
                policy.supported_efforts.clear();
                policy.default_effort = None;
            }
            let models = [model("good", "gpt-5.5"), invalid];
            assert_eq!(
                compile_scope(&scope(&models), "good")
                    .unwrap()
                    .catalog()
                    .main_aliases(),
                ["good"]
            );
            assert_eq!(code(&models, "unknown"), "codex_reasoning_unavailable");
        }
    }

    #[test]
    fn every_main_template_gets_an_explicit_allowed_default_and_preserves_public_aliases() {
        let models: Vec<_> = MAIN_TEMPLATES
            .iter()
            .enumerate()
            .map(|(index, template)| {
                let mut model = model(&format!("platform/group:model-{index}@v2"), template);
                model.label = format!("平台模型 {index}");
                model.reasoning.as_mut().unwrap().default_effort = None;
                model
            })
            .collect();
        let planned = compile_scope(&scope(&models), "").unwrap();
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        assert_eq!(planned.catalog().main_aliases().len(), MAIN_TEMPLATES.len());
        for (index, model) in models.iter().enumerate() {
            assert_eq!(output["models"][index]["slug"], model.id);
            assert_eq!(output["models"][index]["display_name"], model.label);
            let default = output["models"][index]["default_reasoning_level"]
                .as_str()
                .unwrap();
            assert!(
                model
                    .reasoning
                    .as_ref()
                    .unwrap()
                    .supported_efforts
                    .iter()
                    .any(|effort| effort == default)
            );
        }
    }

    #[test]
    fn configured_defaults_and_multi_agent_efforts_remain_within_current_permissions() {
        let mut invalid = model("invalid", "gpt-5.5");
        let policy = invalid.reasoning.as_mut().unwrap();
        policy.state = "restricted".into();
        policy.allowed_efforts = Some(vec!["high".into()]);
        assert_eq!(
            compile_scope(&scope(&[invalid.clone()]), "")
                .unwrap()
                .default_reasoning_effort(),
            Some("high")
        );
        invalid.reasoning.as_mut().unwrap().default_effort = None;
        assert_eq!(
            compile_scope(&scope(&[invalid.clone()]), "")
                .unwrap()
                .default_reasoning_effort(),
            Some("high")
        );
        invalid.reasoning.as_mut().unwrap().default_effort = Some("high".into());
        assert_eq!(
            compile_scope(&scope(&[invalid]), "invalid")
                .unwrap()
                .default_reasoning_effort(),
            Some("high")
        );
        let mut lost_multi_agent = model("lost", "gpt-6-astra");
        let policy = lost_multi_agent.reasoning.as_mut().unwrap();
        policy.state = "restricted".into();
        policy.allowed_efforts = Some(vec!["low".into()]);
        policy.default_effort = Some("low".into());
        let models = [model("good", "gpt-5.5"), lost_multi_agent];
        assert_eq!(
            compile_scope(&scope(&models), "good")
                .unwrap()
                .catalog()
                .main_aliases(),
            ["good", "lost"]
        );
        let planned = compile_scope(&scope(&models), "lost").unwrap();
        let output: Value = serde_json::from_slice(planned.catalog().bytes()).unwrap();
        assert_eq!(output["models"][1]["default_reasoning_level"], "low");
        assert_eq!(output["models"][1]["multi_agent_reasoning_effort"], "low");
    }

    #[test]
    fn automatic_selection_reports_the_actual_missing_requirement() {
        let mut unknown = model("unknown", "gpt-5.5");
        unknown.reasoning = None;
        assert_eq!(code(&[unknown.clone()], ""), "codex_reasoning_unavailable");
        unknown.codex_catalog_binding = None;
        assert_eq!(code(&[unknown.clone()], ""), "codex_reasoning_unavailable");
        unknown.id = "invalid id".into();
        assert_eq!(code(&[unknown], ""), "codex_model_id_unsupported");
        assert_eq!(code(&[], ""), "codex_models_unavailable");
        let mut denied = model("denied", "gpt-5.5");
        denied.reasoning.as_mut().unwrap().state = "restricted".into();
        denied.reasoning.as_mut().unwrap().allowed_efforts = Some(vec![]);
        assert_eq!(code(&[denied], ""), "codex_catalog_reasoning_invalid");
    }

    #[test]
    fn cached_declarations_are_revalidated_and_old_model_dtos_stay_readable() {
        let original = model("alias", "gpt-5.5");
        let mut wire = serde_json::to_value(&original).unwrap();
        wire.as_object_mut()
            .unwrap()
            .remove("codex_catalog_binding");
        wire.as_object_mut().unwrap().remove("reasoning");
        let old: ModelView = serde_json::from_value(wire).unwrap();
        assert!(old.codex_catalog_binding.is_none() && old.reasoning.is_none());
        assert_eq!(old.reasoning_efforts, original.reasoning_efforts);
        let mut invalid = original;
        invalid.codex_catalog_binding = Some(CodexCatalogBindingView::Declared {
            verified: true,
            profile_id: PROFILE_ID.into(),
            cli_version: codex_catalog::CATALOG_SOURCE_CLI_VERSION.into(),
            source_sha256: codex_catalog::SOURCE_SHA256.into(),
            template_slug: "gpt-5.5".into(),
        });
        assert_eq!(code(&[invalid], "alias"), "codex_binding_unavailable");
    }

    #[test]
    fn fingerprint_binds_all_candidates_scope_and_output_not_only_selected_model() {
        let models = [model("selected", "gpt-5.5"), model("menu", "gpt-5.5")];
        let baseline = compile_scope(&scope(&models), "selected").unwrap();
        let mut late = models.clone();
        late[1].revision = "late".into();
        let changed = compile_scope(&scope(&late), "selected").unwrap();
        assert_eq!(baseline.catalog().sha256(), changed.catalog().sha256());
        assert_ne!(baseline.scope_revision(), changed.scope_revision());
        late[1].codex_catalog_binding = None;
        let changed = compile_scope(&scope(&late), "selected").unwrap();
        assert_ne!(baseline.catalog().sha256(), changed.catalog().sha256());
        assert_ne!(baseline.scope_revision(), changed.scope_revision());
        for field in 0..8 {
            let mut current = scope(&models);
            match field {
                0 => current.context.account_id = "actor-b",
                1 => current.context.installation_id = "install-b",
                2 => current.context.connection_revision += 1,
                3 => current.context.authorization_epoch += 1,
                4 => current.context.credential_revision = "credential-b",
                5 => current.context.node_id = "node-b",
                6 => current.context.catalog_revision = "catalog-b",
                _ => current.context.panel_origin = "https://other.example",
            }
            assert_ne!(
                baseline.scope_revision(),
                compile_scope(&current, "selected")
                    .unwrap()
                    .scope_revision()
            );
        }
    }

    #[test]
    fn ambiguous_scope_and_all_resource_limits_fail_the_whole_plan() {
        let entry = model("alias", "gpt-5.5");
        assert_eq!(
            code(&[entry.clone(), entry], "alias"),
            "codex_catalog_scope_invalid"
        );
        let authorized: Vec<_> = (0..=codex_catalog::MAX_AUTHORIZED_ALIASES)
            .map(|i| model(&format!("model-{i}"), "gpt-5.5"))
            .collect();
        assert_eq!(code(&authorized, "model-0"), "codex_catalog_limit_exceeded");
        let mapped: Vec<_> = (0..=codex_catalog::MAX_MODELS)
            .map(|i| model(&format!("model-{i}"), "gpt-5.5"))
            .collect();
        assert_eq!(code(&mapped, "model-0"), "codex_catalog_limit_exceeded");
        let large: Vec<_> = (0..codex_catalog::MAX_MODELS)
            .map(|i| model(&format!("model-{i}"), "gpt-6-astra"))
            .collect();
        assert_eq!(code(&large, "model-0"), "codex_catalog_limit_exceeded");
        let single = [model("alias", "gpt-5.5")];
        let mut invalid = scope(&single);
        invalid.context.account_id = "";
        assert_eq!(
            compile_scope(&invalid, "alias").unwrap_err().code,
            "codex_catalog_scope_invalid"
        );
    }
}
