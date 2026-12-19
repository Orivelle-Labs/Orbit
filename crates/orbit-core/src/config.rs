use crate::{
    dto::{
        ClaudeModelMapping, ClaudeRestoreCoordination, ClientKind, CodexCatalogBindingView,
        ReasoningPolicyView,
    },
    error::{Result, fail},
    identity::{HelperBinding, Installation, sha256, uuid},
    store::Store,
    system::{ClaudeConfigurationTarget, CodexConfigurationTarget},
    vault::Vault,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    AeadCore, KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, OsRng, Payload},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item};

pub const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CodexModelInput {
    pub(crate) id: String,
    pub(crate) provider_id: String,
    pub(crate) revision: String,
    pub(crate) category: String,
    pub(crate) capabilities: Vec<String>,
    pub(crate) binding: Option<CodexCatalogBindingView>,
    pub(crate) reasoning: Option<ReasoningPolicyView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model_capabilities: Option<crate::model_capabilities::ModelCapabilities>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CodexContext {
    pub(crate) panel_origin: String,
    pub(crate) account_id: String,
    pub(crate) installation_id: String,
    pub(crate) connection_id: String,
    pub(crate) connection_revision: u64,
    pub(crate) authorization_epoch: u64,
    pub(crate) credential_revision: String,
    pub(crate) credential_reference: String,
    pub(crate) credential_expires_at: Option<i64>,
    pub(crate) api_key_id: Option<String>,
    pub(crate) node_id: String,
    pub(crate) node_revision: String,
    pub(crate) edge_base_url: String,
    pub(crate) provider_id: String,
    pub(crate) catalog_revision: String,
    pub(crate) models: Vec<CodexModelInput>,
    pub(crate) profile_id: String,
    pub(crate) source_sha256: String,
    pub(crate) scope_revision: String,
    pub(crate) catalog_sha256: String,
    pub(crate) catalog_size: u64,
    pub(crate) aliases: Vec<String>,
    pub(crate) default_alias: String,
    pub(crate) default_reasoning_effort: Option<String>,
    pub(crate) catalog_path: String,
    pub(crate) config_path: String,
    // Legacy runtime-only contexts deserialize without a new receipt and fail
    // closed. They are never promoted into an installed-target qualification.
    #[serde(default)]
    pub(crate) configuration_target: Option<CodexConfigurationTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeModelInput {
    pub id: String,
    pub provider_id: String,
    pub revision: String,
    pub category: String,
    pub capabilities: Vec<String>,
    pub support_status: String,
    pub reasoning: Option<ReasoningPolicyView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeFileDigest {
    pub path: String,
    pub before_sha256: Option<String>,
    pub before_size: Option<u64>,
    pub after_sha256: String,
    pub after_size: u64,
}
impl ClaudeFileDigest {
    pub fn from_change(file: &FileChange) -> Result<Self> {
        let after = file
            .after
            .as_ref()
            .ok_or_else(|| fail("invalid_configuration"))?;
        Ok(Self {
            path: file.path.clone(),
            before_sha256: file.before.as_ref().map(|bytes| sha256(bytes)),
            before_size: file.before.as_ref().map(|bytes| bytes.len() as u64),
            after_sha256: sha256(after),
            after_size: after.len() as u64,
        })
    }
    fn matches_before(&self, bytes: Option<&[u8]>) -> bool {
        self.before_size == bytes.map(|bytes| bytes.len() as u64)
            && self.before_sha256 == bytes.map(sha256)
    }
    fn matches_after(&self, bytes: Option<&[u8]>) -> bool {
        bytes.is_some_and(|bytes| {
            bytes.len() as u64 == self.after_size && sha256(bytes) == self.after_sha256
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeActiveSource {
    pub profile_id: String,
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// Frozen Service assertions authenticated inside the existing v3 operation.
/// This is not IPC proof: a current full installed-target/authority guard is
/// required at every use, including recovery. Original bytes live only in the
/// encrypted FileChanges rather than being copied into this context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeContext {
    pub contract_version: u32,
    pub panel_origin: String,
    pub account_id: String,
    pub installation_id: String,
    pub connection_id: String,
    pub connection_revision: u64,
    pub authorization_epoch: u64,
    pub credential_revision: String,
    pub credential_reference: String,
    pub credential_expires_at: Option<i64>,
    pub api_key_id: Option<String>,
    pub node_id: String,
    pub node_revision: String,
    pub claude_base_url: String,
    pub provider_id: String,
    pub catalog_revision: String,
    pub models: Vec<ClaudeModelInput>,
    pub selected_model_id: String,
    pub selected_model_revision: String,
    pub scope_revision: String,
    pub configuration_target: ClaudeConfigurationTarget,
    pub policy_revision: String,
    pub local_policy_revision: String,
    pub profile_id: String,
    pub binding_id: String,
    pub helper_path: String,
    /// Original apply order: new profile, metadata, then main deployment mode.
    pub files: Vec<ClaudeFileDigest>,
    pub active_source: Option<ClaudeActiveSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapping: Option<crate::claude_mapping::MappingPlan>,
}
#[derive(Clone, Serialize, Deserialize, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct FileChange {
    pub path: String,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}
#[derive(Clone, Serialize, Deserialize, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct ClaudeMainPreferencesRestoreV1 {
    original_main_before: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    preserve_main_settings: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    library: Option<ClaudeLibraryRestore>,
}

#[derive(Clone, Serialize, Deserialize, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct ClaudeLibraryRestore {
    original_metadata_before: Option<Vec<u8>>,
}

impl ClaudeMainPreferencesRestoreV1 {
    fn mode(&self) -> ClaudeRestoreCoordination {
        if self.library.is_some() {
            ClaudeRestoreCoordination::LibrarySettingsV3
        } else if self.preserve_main_settings {
            ClaudeRestoreCoordination::MainSettingsV2
        } else {
            ClaudeRestoreCoordination::MainPreferencesV1
        }
    }
}

#[derive(Default)]
struct OperationOptions<'a> {
    enable_binding: Option<String>,
    disable_bindings: Vec<String>,
    codex_context: Option<CodexContext>,
    claude_context: Option<ClaudeContext>,
    restore: bool,
    preferences_restore: Option<ClaudePreferencesRestoreSeed<'a>>,
}

struct ClaudePreferencesRestoreSeed<'a> {
    source: &'a Journal,
    grants_after: Vec<HelperBinding>,
    proof: ClaudeMainPreferencesRestoreV1,
}

#[derive(Clone, Serialize, Deserialize, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
struct Operation {
    files: Vec<FileChange>,
    #[zeroize(skip)]
    enable_binding: Option<String>,
    #[zeroize(skip)]
    disable_bindings: Vec<String>,
    #[zeroize(skip)]
    #[serde(default)]
    grants_before: Vec<HelperBinding>,
    #[zeroize(skip)]
    #[serde(default)]
    grants_after: Vec<HelperBinding>,
    #[serde(default)]
    restore: bool,
    #[zeroize(skip)]
    #[serde(default)]
    source_journal_id: Option<String>,
    #[zeroize(skip)]
    #[serde(default)]
    source_journal_sha256: Option<String>,
    #[zeroize(skip)]
    #[serde(default)]
    source_journal_phase: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    codex_catalog_sync: bool,
    // The original file stays in files.before. Only a sync that incorporated
    // unrelated external edits needs an additional restoration target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    codex_restore_config: Option<Vec<u8>>,
    #[zeroize(skip)]
    #[serde(default)]
    codex_context: Option<CodexContext>,
    #[zeroize(skip)]
    #[serde(default)]
    claude_context: Option<ClaudeContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claude_main_preferences_restore_v1: Option<ClaudeMainPreferencesRestoreV1>,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JournalPurpose {
    #[default]
    Historical,
    Switch,
    SwitchRestore,
    // Retired backup operations deserialize only to block unsafe legacy replay.
    #[serde(other)]
    Retired,
}
impl JournalPurpose {
    fn is_historical(&self) -> bool {
        *self == Self::Historical
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Journal {
    pub id: String,
    pub client: ClientKind,
    pub account_id: String,
    #[serde(default)]
    pub account_label: String,
    pub installation: Installation,
    pub created_at: String,
    pub expires_at: String,
    pub phase: String,
    #[serde(default, skip_serializing_if = "JournalPurpose::is_historical")]
    pub(crate) purpose: JournalPurpose,
    pub paths: Vec<String>,
    #[serde(default)]
    pub target_version: Option<String>,
    #[serde(default)]
    pub target_bundle_id: Option<String>,
    #[serde(default)]
    pub target_policy_revision: Option<String>,
    pub nonce: String,
    #[serde(default)]
    pub ciphertext: String,
}
impl Journal {
    pub(crate) fn requires_recovery(&self) -> bool {
        matches!(self.phase.as_str(), "publishing" | "conflict")
    }
    pub(crate) fn require_unexpired(&self) -> Result<()> {
        if self.purpose != JournalPurpose::Switch
            && chrono::DateTime::parse_from_rfc3339(&self.expires_at)
                .map_err(|_| fail("backup_invalid"))?
                <= chrono::Utc::now()
        {
            return Err(fail("backup_expired"));
        }
        Ok(())
    }
}
impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Journal")
            .field("id", &self.id)
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}
type CodexGuard<'a> = dyn Fn(Option<&CodexContext>, bool) -> Result<()> + 'a;
type ClaudeGuard<'a> = dyn Fn(&ClaudeContext, bool) -> Result<()> + 'a;

pub struct ConfigEngine<'a> {
    pub store: &'a Store,
    pub vault: &'a dyn Vault,
    pub allowed_roots: Vec<PathBuf>,
    pub(crate) policy_guard: Option<&'a dyn Fn() -> Result<()>>,
    pub(crate) context_guard: Option<&'a CodexGuard<'a>>,
    pub(crate) claude_context_guard: Option<&'a ClaudeGuard<'a>>,
}
pub fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(fail("configuration_unreadable")),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > MAX_CONFIG_BYTES
    {
        return Err(fail("configuration_unreadable"));
    }
    let mut bytes = Vec::new();
    #[cfg(windows)]
    let opened = crate::windows_fs::file(path).map_err(|_| fail("configuration_unreadable"));
    #[cfg(not(windows))]
    let opened = File::open(path).map_err(|_| fail("configuration_unreadable"));
    opened?
        .take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| fail("configuration_unreadable"))?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(fail("configuration_unreadable"));
    }
    Ok(Some(bytes))
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or_else(|| fail("invalid_path"))?;
    #[cfg(windows)]
    let _scope =
        crate::windows_fs::lock_directory(parent).map_err(|_| fail("configuration_conflict"))?;
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(fail("configuration_conflict"));
    }
    #[cfg(windows)]
    let mut staged = crate::windows_fs::private_tempfile(parent)?;
    #[cfg(not(windows))]
    let mut staged = {
        let file =
            tempfile::NamedTempFile::new_in(parent).map_err(|_| fail("local_save_failed"))?;
        crate::store::private_file(file.path())?;
        file
    };
    staged
        .write_all(bytes)
        .and_then(|_| staged.as_file().sync_all())
        .map_err(|_| fail("local_save_failed"))?;
    staged
        .persist(path)
        .map_err(|_| fail("local_save_failed"))?;
    #[cfg(unix)]
    File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(|_| fail("local_save_failed"))?;
    Ok(())
}
fn equal_current(file: &FileChange, expected: &Option<Vec<u8>>) -> Result<bool> {
    Ok(read_file(Path::new(&file.path))? == *expected)
}
impl ConfigEngine<'_> {
    /// Read authenticated binding identity without authorizing configuration writes.
    pub(crate) fn key_binding(
        &self,
        journal: &Journal,
        binding: &HelperBinding,
    ) -> Result<(Option<String>, String, Option<ClaudeModelMapping>)> {
        let operation = self.decrypt(journal)?;
        if journal.phase != "committed"
            || journal.purpose == JournalPurpose::Retired
            || operation.restore
            || operation.enable_binding.as_deref() != Some(binding.id.as_str())
            || !binding.enabled
            || binding.client != journal.client
            || binding.account_id != journal.account_id
            || binding.origin != journal.installation.origin
            || binding.installation_id != journal.installation.id
        {
            return Err(fail("binding_disabled"));
        }
        match journal.client {
            ClientKind::Codex => {
                let context = operation
                    .codex_context
                    .clone()
                    .ok_or_else(|| fail("backup_invalid"))?;
                if context.account_id != journal.account_id
                    || context.panel_origin != journal.installation.origin
                    || context.installation_id != journal.installation.id
                    || context.credential_reference != binding.secret_reference
                    || context.credential_revision != binding.credential_revision
                    || context.authorization_epoch != binding.authorization_epoch
                    || context.provider_id != binding.provider_id
                {
                    return Err(fail("account_scope_mismatch"));
                }
                Ok((context.api_key_id, context.credential_revision, None))
            }
            ClientKind::Claude => {
                let context = operation
                    .claude_context
                    .clone()
                    .ok_or_else(|| fail("backup_invalid"))?;
                if context.account_id != journal.account_id
                    || context.panel_origin != journal.installation.origin
                    || context.installation_id != journal.installation.id
                    || context.binding_id != binding.id
                    || context.credential_reference != binding.secret_reference
                    || context.credential_revision != binding.credential_revision
                    || context.authorization_epoch != binding.authorization_epoch
                    || context.provider_id != binding.provider_id
                {
                    return Err(fail("account_scope_mismatch"));
                }
                let mapping = context.mapping.as_ref().map(|plan| ClaudeModelMapping {
                    sonnet: plan.upstream_model("claude-sonnet-5").unwrap_or("").into(),
                    opus: plan.upstream_model("claude-opus-5").unwrap_or("").into(),
                    haiku: plan.upstream_model("claude-haiku-4-5").unwrap_or("").into(),
                });
                Ok((context.api_key_id, context.credential_revision, mapping))
            }
        }
    }
    fn check_context(&self, journal: &Journal, operation: &Operation) -> Result<()> {
        self.check_context_for(journal, operation, false)
    }
    fn check_context_for(
        &self,
        journal: &Journal,
        operation: &Operation,
        restoring: bool,
    ) -> Result<()> {
        if journal.purpose == JournalPurpose::Retired {
            return Err(fail("configuration_recovery_required"));
        }
        if journal.client == ClientKind::Claude {
            return self.check_claude_context(journal, operation, restoring);
        }
        if operation.claude_context.is_some()
            || operation.claude_main_preferences_restore_v1.is_some()
        {
            return Err(fail("backup_invalid"));
        }
        if operation.codex_catalog_sync {
            self.codex_sync_original(journal, operation)?;
        }
        if let Some(context) = &operation.codex_context {
            let target = context
                .configuration_target
                .as_ref()
                .ok_or_else(|| fail("codex_catalog_context_unverified"))?;
            target.validate_root()?;
            if context.panel_origin != journal.installation.origin
                || context.installation_id != journal.installation.id
                || context.account_id != journal.account_id
                || journal.paths
                    != operation
                        .files
                        .iter()
                        .map(|file| file.path.clone())
                        .collect::<Vec<_>>()
                || operation.files.len() != 2
                || operation.files[0].path != context.catalog_path
                || operation.files[1].path != context.config_path
                || context.catalog_path == context.config_path
                || Path::new(&context.config_path) != target.config_root.join("config.toml")
                || Path::new(&context.catalog_path)
                    != target.config_root.join("orivelle-orbit.models.json")
                || context.models.len() > crate::codex_catalog::MAX_AUTHORIZED_ALIASES
                || context.aliases.is_empty()
                || context.aliases.len() > crate::codex_catalog::MAX_MODELS
            {
                return Err(fail("codex_catalog_context_unverified"));
            }
            if !operation.restore {
                let catalog = operation.files[0]
                    .after
                    .as_ref()
                    .ok_or_else(|| fail("backup_invalid"))?;
                if catalog.len() as u64 != context.catalog_size
                    || catalog.len() > crate::codex_catalog::MAX_OUTPUT_BYTES
                    || sha256(catalog) != context.catalog_sha256
                {
                    return Err(fail("backup_invalid"));
                }
                let bytes = operation.files[1]
                    .after
                    .as_ref()
                    .ok_or_else(|| fail("backup_invalid"))?;
                let document = crate::codex_config::document(Some(bytes))
                    .map_err(|_| fail("backup_invalid"))?;
                if document.get("model").and_then(Item::as_str)
                    != Some(context.default_alias.as_str())
                    || document.get("model_catalog_json").and_then(Item::as_str)
                        != Some(context.catalog_path.as_str())
                    || document
                        .get("model_reasoning_effort")
                        .and_then(Item::as_str)
                        != context.default_reasoning_effort.as_deref()
                {
                    return Err(fail("backup_invalid"));
                }
            }
        }
        if let Some(guard) = self.context_guard {
            return guard(
                operation.codex_context.as_ref(),
                operation.restore || restoring,
            );
        }
        #[cfg(test)]
        return Ok(());
        #[cfg(not(test))]
        Err(fail("codex_catalog_context_unverified"))
    }

    fn check_claude_source(&self, context: &ClaudeContext) -> Result<Option<Vec<u8>>> {
        let Some(source) = &context.active_source else {
            return Ok(None);
        };
        if source.profile_id == context.profile_id
            || Path::new(&source.path)
                != context
                    .configuration_target
                    .config_root
                    .join("configLibrary")
                    .join(format!("{}.json", source.profile_id))
            || !uuid::Uuid::parse_str(&source.profile_id)
                .is_ok_and(|id| id.to_string() == source.profile_id)
        {
            return Err(fail("claude_configuration_context_unverified"));
        }
        self.validate_claude_path(Path::new(&source.path), context)?;
        let bytes =
            read_file(Path::new(&source.path))?.ok_or_else(|| fail("configuration_conflict"))?;
        if bytes.len() as u64 != source.size || sha256(&bytes) != source.sha256 {
            return Err(fail("configuration_conflict"));
        }
        Ok(Some(bytes))
    }

    fn claude_binding_matches(context: &ClaudeContext, binding: &HelperBinding) -> bool {
        binding.id == context.binding_id
            && binding.client == ClientKind::Claude
            && binding.origin == context.panel_origin
            && binding.account_id == context.account_id
            && binding.installation_id == context.installation_id
            && binding.provider_id == context.provider_id
            && binding.credential_revision == context.credential_revision
            && binding.secret_reference == context.credential_reference
            && binding.expires_at == context.credential_expires_at
            && binding.authorization_epoch == context.authorization_epoch
    }

    fn check_claude_context(
        &self,
        journal: &Journal,
        operation: &Operation,
        restoring: bool,
    ) -> Result<()> {
        let context = operation
            .claude_context
            .as_ref()
            .ok_or_else(|| fail("claude_configuration_context_unverified"))?;
        let target = &context.configuration_target;
        let preferences_proof = operation.claude_main_preferences_restore_v1.as_ref();
        if preferences_proof.is_some_and(|proof| {
            !operation.restore || (proof.library.is_some() && !proof.preserve_main_settings)
        }) {
            return Err(fail("backup_invalid"));
        }
        let restoring = operation.restore || restoring;
        let digest = |value: &str| {
            value.len() == 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        };
        if context.contract_version != 1
            || operation.codex_context.is_some()
            || context.panel_origin != journal.installation.origin
            || context.installation_id != journal.installation.id
            || context.account_id != journal.account_id
            || crate::identity::canonical_origin(&context.panel_origin)? != context.panel_origin
            || journal.target_version.as_deref() != Some(target.app_version.as_str())
            || journal.target_bundle_id.as_deref() != Some(target.bundle_id.as_str())
            || journal.target_policy_revision.as_deref() != Some(context.policy_revision.as_str())
            || !digest(&context.policy_revision)
            || !digest(&context.local_policy_revision)
            || !digest(&context.scope_revision)
            || [
                context.account_id.as_str(),
                context.connection_id.as_str(),
                context.credential_revision.as_str(),
                context.credential_reference.as_str(),
                context.node_id.as_str(),
                context.node_revision.as_str(),
                context.provider_id.as_str(),
                context.catalog_revision.as_str(),
                context.selected_model_id.as_str(),
                context.selected_model_revision.as_str(),
            ]
            .iter()
            .any(|value| {
                value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control)
            })
            || context.models.is_empty()
            || context.models.len() > 4096
            || context
                .models
                .iter()
                .filter(|model| {
                    model.id == context.selected_model_id
                        && model.revision == context.selected_model_revision
                })
                .count()
                != 1
            || context.files.len() != 3
            || operation.files.len() != 3
            || context.files[0].before_sha256.is_some()
            || context.files[0].before_size.is_some()
            || context.files[0].path
                != target
                    .config_root
                    .join("configLibrary")
                    .join(format!("{}.json", context.profile_id))
                    .to_string_lossy()
            || context.files[1].path
                != target
                    .config_root
                    .join("configLibrary")
                    .join("_meta.json")
                    .to_string_lossy()
            || context.files[2].path
                != target
                    .config_root
                    .join("claude_desktop_config.json")
                    .to_string_lossy()
            || journal.paths
                != operation
                    .files
                    .iter()
                    .map(|file| file.path.clone())
                    .collect::<Vec<_>>()
            || (!operation.restore
                && operation.enable_binding.as_deref() != Some(context.binding_id.as_str()))
            || (!operation.restore && operation.disable_bindings.contains(&context.binding_id))
            || (operation.restore
                && (operation.enable_binding.is_some()
                    || operation.disable_bindings != [context.binding_id.clone()]))
        {
            return Err(fail("claude_configuration_context_unverified"));
        }
        target.validate_root()?;
        if !operation.restore {
            let ids = operation
                .disable_bindings
                .iter()
                .chain(operation.enable_binding.iter())
                .collect::<std::collections::BTreeSet<_>>();
            if ids.len() != operation.disable_bindings.len() + 1
                || ids.len() != operation.grants_before.len()
                || ids.len() != operation.grants_after.len()
            {
                return Err(fail("backup_invalid"));
            }
            for (before, after) in operation.grants_before.iter().zip(&operation.grants_after) {
                if !ids.contains(&before.id)
                    || !Self::same_grant_identity(before, after)
                    || before.expires_at != after.expires_at
                    || before.client != ClientKind::Claude
                    || before.origin != context.panel_origin
                    || before.account_id != context.account_id
                    || before.installation_id != context.installation_id
                    || after.enabled != (after.id == context.binding_id)
                    || before.id == context.binding_id
                        && (before.enabled || !Self::claude_binding_matches(context, before))
                {
                    return Err(fail("backup_invalid"));
                }
            }
        }
        for (index, file) in operation.files.iter().enumerate() {
            let expected = &context.files[if operation.restore { 2 - index } else { index }];
            let coordinated_main = preferences_proof.filter(|_| index == 0);
            let library = preferences_proof.and_then(|proof| proof.library.as_ref());
            let bounded = |bytes: &Option<Vec<u8>>| {
                bytes
                    .as_ref()
                    .is_none_or(|b| b.len() as u64 <= MAX_CONFIG_BYTES)
            };
            if file.path != expected.path
                || !digest(&expected.after_sha256)
                || expected.after_size > MAX_CONFIG_BYTES
                || expected
                    .before_sha256
                    .as_deref()
                    .is_some_and(|value| !digest(value))
                || expected
                    .before_size
                    .is_some_and(|size| size > MAX_CONFIG_BYTES)
                || expected.before_sha256.is_some() != expected.before_size.is_some()
                || if let Some(proof) = coordinated_main {
                    !expected.matches_before(proof.original_main_before.as_deref())
                        || (!proof.preserve_main_settings && proof.original_main_before.is_none())
                        || (library.is_none() && (file.before.is_none() || file.after.is_none()))
                        || !bounded(&file.before)
                        || !bounded(&file.after)
                } else if let Some(proof) = library.filter(|_| index == 1) {
                    !expected.matches_before(proof.original_metadata_before.as_deref())
                        || !bounded(&file.before)
                        || !bounded(&file.after)
                } else if operation.restore {
                    !expected.matches_before(file.after.as_deref())
                        || (!expected.matches_before(file.before.as_deref())
                            && !expected.matches_after(file.before.as_deref()))
                } else {
                    !expected.matches_before(file.before.as_deref())
                        || !expected.matches_after(file.after.as_deref())
                }
            {
                return Err(fail("backup_invalid"));
            }
            self.validate_claude_path(Path::new(&file.path), context)?;
        }
        let guard = self
            .claude_context_guard
            .ok_or_else(|| fail("claude_configuration_context_unverified"))?;
        guard(context, restoring)?;
        let source = self.check_claude_source(context)?;
        let original_before = |index: usize| -> Option<&[u8]> {
            if index == 2
                && let Some(proof) = preferences_proof
            {
                return proof.original_main_before.as_deref();
            }
            if index == 1
                && let Some(library) = preferences_proof.and_then(|p| p.library.as_ref())
            {
                return library.original_metadata_before.as_deref();
            }
            if operation.restore {
                operation.files[2 - index].after.as_deref()
            } else {
                operation.files[index].before.as_deref()
            }
        };
        let plan = crate::claude_config::LibraryPlan {
            app_version: &target.app_version,
            source_member_sha256: &target.source_member_sha256,
            user_root: &target.config_root,
            profile_id: &context.profile_id,
            gateway_base_url: &context.claude_base_url,
            helper: Path::new(&context.helper_path),
            binding_id: &context.binding_id,
            model_id: &context.selected_model_id,
            mapping: context.mapping.as_ref(),
            profile_before: original_before(0),
            metadata_before: original_before(1),
            main_before: original_before(2),
            active_profile: context.active_source.as_ref().zip(source.as_deref()).map(
                |(active, bytes)| crate::claude_config::ActiveProfile {
                    id: &active.profile_id,
                    bytes,
                },
            ),
        };
        let matches = |compiled: &crate::claude_config::CompiledLibrary| -> Result<bool> {
            Ok(compiled
                .files()
                .iter()
                .map(ClaudeFileDigest::from_change)
                .collect::<Result<Vec<_>>>()?
                == context.files)
        };
        // Restore may reconstruct an older JSON encoding or helper timeout. Only the
        // compiler whose entire output matches the authenticated three-file group is eligible.
        let mut verified = None;
        for compile in [
            crate::claude_config::compile,
            crate::claude_config::compile_legacy_json,
            crate::claude_config::compile_legacy_helper_timeout,
        ] {
            if let Ok(compiled) = compile(&plan)
                && matches(&compiled)?
            {
                verified = Some(compiled);
                break;
            }
        }
        let compiled = verified.ok_or_else(|| fail("backup_invalid"))?;
        if let Some(proof) = preferences_proof {
            let main = &operation.files[0];
            let applied_main = compiled.files()[2]
                .after
                .as_deref()
                .ok_or_else(|| fail("backup_invalid"))?;
            let derived = if let Some(library) = &proof.library {
                let metadata = &operation.files[1];
                let applied = compiled.files()[1]
                    .after
                    .as_deref()
                    .ok_or_else(|| fail("backup_invalid"))?;
                let derived_index = crate::claude_config::restore_index(
                    library.original_metadata_before.as_deref(),
                    applied,
                    metadata.before.as_deref(),
                    &context.profile_id,
                )
                .map_err(|_| fail("backup_invalid"))?;
                if metadata.after != derived_index {
                    return Err(fail("backup_invalid"));
                }
                crate::claude_config::restore_switch_main(
                    proof.original_main_before.as_deref(),
                    applied_main,
                    main.before.as_deref(),
                )
                .map_err(|_| fail("backup_invalid"))?
            } else {
                Some(
                    crate::claude_config::restore_main_settings(
                        proof.original_main_before.as_deref(),
                        applied_main,
                        main.before
                            .as_deref()
                            .ok_or_else(|| fail("backup_invalid"))?,
                        proof.preserve_main_settings,
                    )
                    .map_err(|_| fail("backup_invalid"))?,
                )
            };
            if main.after != derived
                || operation.source_journal_phase.as_deref() != Some("committed")
            {
                return Err(fail("backup_invalid"));
            }
            self.claude_restore_source(journal, operation)?;
        }
        if !restoring {
            let mut binding = self
                .store
                .get::<HelperBinding>("binding", &context.binding_id)?
                .ok_or_else(|| fail("binding_disabled"))?;
            if !Self::claude_binding_matches(context, &binding) {
                return Err(fail("configuration_conflict"));
            }
            binding.enabled = true;
            let secret_expiry = self.claude_grant_usable(&binding)?;
            self.check_policy()?;
            guard(context, false)?;
            let latest = self
                .store
                .get::<HelperBinding>("binding", &context.binding_id)?
                .ok_or_else(|| fail("binding_disabled"))?;
            if !Self::claude_binding_matches(context, &latest) {
                return Err(fail("configuration_conflict"));
            }
            if !self.claude_grant_scope_current(&latest)?
                || secret_expiry.is_some_and(|at| at <= chrono::Utc::now().timestamp())
            {
                return Err(fail("binding_disabled"));
            }
        }
        self.check_policy()?;
        target.validate_root()?;
        self.check_claude_source(context)?;
        Ok(())
    }

    fn validate_claude_path(&self, path: &Path, context: &ClaudeContext) -> Result<()> {
        let target = &context.configuration_target;
        target.validate_root()?;
        if !path.is_absolute()
            || !path.components().all(|component| {
                matches!(
                    component,
                    std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                        | std::path::Component::Normal(_)
                )
            })
            || path.parent().is_none_or(|parent| {
                parent != target.config_root && parent != target.config_root.join("configLibrary")
            })
            || !self.allowed_roots.iter().any(|root| {
                *root == target.config_root
                    || root
                        .canonicalize()
                        .is_ok_and(|root| target.config_root.starts_with(root))
            })
        {
            return Err(fail("path_outside_scope"));
        }
        if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(fail("configuration_conflict"));
        }
        Ok(())
    }

    fn same_grant_identity(left: &HelperBinding, right: &HelperBinding) -> bool {
        left.id == right.id
            && left.client == right.client
            && left.origin == right.origin
            && left.account_id == right.account_id
            && left.installation_id == right.installation_id
            && left.provider_id == right.provider_id
            && left.credential_revision == right.credential_revision
            && left.secret_reference == right.secret_reference
            && left.authorization_epoch == right.authorization_epoch
    }

    fn claude_grant_scope_current(&self, binding: &HelperBinding) -> Result<bool> {
        if self
            .store
            .meta(&crate::identity::credential_disabled_reference(
                &binding.secret_reference,
            ))?
            .as_deref()
            == Some("1")
        {
            return Ok(false);
        }
        crate::update_recovery::ensure_ready(&self.store.root)?;
        Ok(!binding
            .expires_at
            .is_some_and(|at| at <= chrono::Utc::now().timestamp())
            && self
                .store
                .meta(&format!(
                    "installation_forgetting/{}",
                    binding.installation_id
                ))?
                .as_deref()
                != Some("1")
            && self
                .store
                .meta(&crate::identity::authorization_epoch_reference(
                    &binding.origin,
                    &binding.installation_id,
                    &binding.account_id,
                ))?
                .and_then(|value| value.parse::<u64>().ok())
                == Some(binding.authorization_epoch))
    }

    /// Claude checks time after the Vault returns, since a system prompt may
    /// outlive a short grant. This returns no credential and changes no grant.
    fn claude_grant_usable(&self, binding: &HelperBinding) -> Result<Option<i64>> {
        crate::identity::validate_uuid(&binding.id)?;
        if !binding.enabled
            || binding.client != ClientKind::Claude
            || crate::identity::canonical_origin(&binding.origin)? != binding.origin
            || binding.account_id.is_empty()
            || binding.provider_id.is_empty()
            || binding.credential_revision.is_empty()
            || !self.claude_grant_scope_current(binding)?
        {
            return Err(fail("binding_disabled"));
        }
        let bytes = self.vault.get(&binding.secret_reference)?;
        let secret: crate::identity::InferenceSecret =
            serde_json::from_slice(&bytes).map_err(|_| fail("credential_missing"))?;
        if secret.origin != binding.origin
            || secret.account_id != binding.account_id
            || secret.installation_id != binding.installation_id
            || secret.provider_id != binding.provider_id
            || secret.credential_revision != binding.credential_revision
            || secret.authorization_epoch != binding.authorization_epoch
            || secret
                .expires_at
                .is_some_and(|at| at <= chrono::Utc::now().timestamp())
            || !secret.token.starts_with("orv_sk_")
            || secret.token.len() > 4096
            || secret.token.chars().any(char::is_whitespace)
            || !self.claude_grant_scope_current(binding)?
        {
            return Err(fail("binding_disabled"));
        }
        Ok(secret.expires_at)
    }
    fn check_policy(&self) -> Result<()> {
        if let Some(guard) = self.policy_guard {
            return guard();
        }
        #[cfg(test)]
        return Ok(());
        #[cfg(not(test))]
        Err(fail("managed_policy_unverified"))
    }
    fn validate_path(&self, path: &Path, context: Option<&CodexContext>) -> Result<()> {
        if !path.is_absolute() {
            return Err(fail("invalid_path"));
        }
        let requested_parent = path.parent().ok_or_else(|| fail("invalid_path"))?;
        let parent = match requested_parent.canonicalize() {
            Ok(parent) => parent,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let target = context
                    .and_then(|context| context.configuration_target.as_ref())
                    .ok_or_else(|| fail("invalid_path"))?;
                target.validate_root()?;
                if requested_parent != target.config_root
                    || !["config.toml", "orivelle-orbit.models.json"]
                        .iter()
                        .any(|name| path == target.config_root.join(name))
                    || !self.allowed_roots.iter().any(|root| {
                        *root == target.config_root
                            || root
                                .canonicalize()
                                .is_ok_and(|allowed| target.config_root.starts_with(allowed))
                    })
                {
                    return Err(fail("path_outside_scope"));
                }
                return Ok(());
            }
            Err(_) => return Err(fail("invalid_path")),
        };
        if !self
            .allowed_roots
            .iter()
            .any(|root| root.canonicalize().is_ok_and(|r| parent.starts_with(r)))
        {
            return Err(fail("path_outside_scope"));
        }
        if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(fail("configuration_conflict"));
        }
        Ok(())
    }
    fn lock(&self, client: ClientKind) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(
                self.store
                    .root
                    .join("locks")
                    .join(format!("{}.lock", client.as_str())),
            )
            .map_err(|_| fail("configuration_busy"))?;
        file.try_lock_exclusive()
            .map_err(|_| fail("configuration_busy"))?;
        Ok(file)
    }
    fn cipher(&self, installation: &Installation) -> Result<XChaCha20Poly1305> {
        self.check_policy()?;
        let key = self.vault.get(&installation.backup_reference)?;
        self.check_policy()?;
        XChaCha20Poly1305::new_from_slice(&key).map_err(|_| fail("vault_unavailable"))
    }
    fn aad(journal: &Journal) -> String {
        let mut aad = if let Some(revision) = &journal.target_policy_revision {
            format!(
                "orbit-config-v3\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
                journal.id,
                journal.installation.origin,
                journal.installation.id,
                journal.client.as_str(),
                journal.account_id,
                journal.target_version.as_deref().unwrap_or(""),
                journal.target_bundle_id.as_deref().unwrap_or(""),
                revision
            )
        } else {
            format!(
                "orbit-config-v2\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
                journal.id,
                journal.installation.origin,
                journal.installation.id,
                journal.client.as_str(),
                journal.account_id,
                journal.target_version.as_deref().unwrap_or(""),
                journal.target_bundle_id.as_deref().unwrap_or("")
            )
        };
        if !journal.purpose.is_historical() {
            aad.push_str(match journal.purpose {
                JournalPurpose::Switch => "switch",
                JournalPurpose::SwitchRestore => "switch_restore",
                JournalPurpose::Retired => "retired",
                JournalPurpose::Historical => unreachable!(),
            });
        }
        aad
    }
    fn decrypt(&self, journal: &Journal) -> Result<Operation> {
        let nonce = URL_SAFE_NO_PAD
            .decode(&journal.nonce)
            .map_err(|_| fail("backup_invalid"))?;
        if nonce.len() != 24 {
            return Err(fail("backup_invalid"));
        }
        let ciphertext = URL_SAFE_NO_PAD
            .decode(&journal.ciphertext)
            .map_err(|_| fail("backup_invalid"))?;
        let plain = zeroize::Zeroizing::new(
            self.cipher(&journal.installation)?
                .decrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: &ciphertext,
                        aad: Self::aad(journal).as_bytes(),
                    },
                )
                .map_err(|_| fail("backup_invalid"))?,
        );
        serde_json::from_slice(&plain).map_err(|_| fail("backup_invalid"))
    }
    pub fn prepare(
        &self,
        client: ClientKind,
        account: &str,
        installation: &Installation,
        files: Vec<FileChange>,
        enable_binding: Option<String>,
        disable_bindings: Vec<String>,
    ) -> Result<Journal> {
        self.prepare_operation(
            client,
            account,
            installation,
            files,
            OperationOptions {
                enable_binding,
                disable_bindings,
                ..Default::default()
            },
        )
    }
    pub(crate) fn prepare_codex(
        &self,
        account: &str,
        installation: &Installation,
        files: Vec<FileChange>,
        enable_binding: Option<String>,
        disable_bindings: Vec<String>,
        context: CodexContext,
    ) -> Result<Journal> {
        self.prepare_operation(
            ClientKind::Codex,
            account,
            installation,
            files,
            OperationOptions {
                enable_binding,
                disable_bindings,
                codex_context: Some(context),
                ..Default::default()
            },
        )
    }
    pub(crate) fn prepare_claude(
        &self,
        account: &str,
        installation: &Installation,
        files: Vec<FileChange>,
        disable_bindings: Vec<String>,
        context: ClaudeContext,
    ) -> Result<Journal> {
        self.prepare_operation(
            ClientKind::Claude,
            account,
            installation,
            files,
            OperationOptions {
                enable_binding: Some(context.binding_id.clone()),
                disable_bindings,
                claude_context: Some(context),
                ..Default::default()
            },
        )
    }
    fn prepare_operation(
        &self,
        client: ClientKind,
        account: &str,
        installation: &Installation,
        files: Vec<FileChange>,
        options: OperationOptions<'_>,
    ) -> Result<Journal> {
        self.check_policy()?;
        let OperationOptions {
            enable_binding,
            disable_bindings,
            codex_context,
            claude_context,
            restore,
            preferences_restore,
        } = options;
        if files.is_empty() || files.len() > 8 {
            return Err(fail("invalid_configuration"));
        }
        if client == ClientKind::Claude && claude_context.is_none()
            || client == ClientKind::Codex && claude_context.is_some()
            || client == ClientKind::Claude && codex_context.is_some()
        {
            return Err(fail("claude_configuration_context_unverified"));
        }
        for file in &files {
            if file
                .before
                .as_ref()
                .is_some_and(|bytes| bytes.len() as u64 > MAX_CONFIG_BYTES)
                || file
                    .after
                    .as_ref()
                    .is_some_and(|bytes| bytes.len() as u64 > MAX_CONFIG_BYTES)
            {
                return Err(fail("invalid_configuration"));
            }
            if let Some(context) = &claude_context {
                self.validate_claude_path(Path::new(&file.path), context)?;
            } else {
                self.validate_path(Path::new(&file.path), codex_context.as_ref())?;
            }
            if !equal_current(file, &file.before)? {
                return Err(fail("configuration_conflict"));
            }
        }
        let now = chrono::Utc::now();
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let mut journal = Journal {
            id: uuid(),
            client,
            account_id: account.into(),
            account_label: account.into(),
            installation: installation.clone(),
            created_at: now.to_rfc3339(),
            expires_at: (now + chrono::Duration::minutes(5)).to_rfc3339(),
            phase: "prepared".into(),
            purpose: JournalPurpose::Historical,
            paths: files.iter().map(|f| f.path.clone()).collect(),
            target_version: claude_context
                .as_ref()
                .map(|context| context.configuration_target.app_version.clone()),
            target_bundle_id: claude_context
                .as_ref()
                .map(|context| context.configuration_target.bundle_id.clone()),
            target_policy_revision: claude_context
                .as_ref()
                .map(|context| context.policy_revision.clone()),
            nonce: URL_SAFE_NO_PAD.encode(nonce),
            ciphertext: String::new(),
        };
        let operation = Operation {
            files,
            enable_binding,
            disable_bindings,
            grants_before: Vec::new(),
            grants_after: Vec::new(),
            restore,
            source_journal_id: None,
            source_journal_sha256: None,
            source_journal_phase: None,
            codex_catalog_sync: false,
            codex_restore_config: None,
            codex_context,
            claude_context,
            claude_main_preferences_restore_v1: None,
        };
        let mut operation = operation;
        for id in operation
            .disable_bindings
            .iter()
            .chain(operation.enable_binding.iter())
        {
            let Some(before) = self.store.get::<HelperBinding>("binding", id)? else {
                if client == ClientKind::Claude && restore {
                    continue;
                }
                return Err(fail("binding_disabled"));
            };
            if client == ClientKind::Claude
                && (before.client != client
                    || before.account_id != account
                    || before.origin != installation.origin
                    || before.installation_id != installation.id)
            {
                return Err(fail("account_scope_mismatch"));
            }
            let mut after = before.clone();
            after.enabled = operation.enable_binding.as_ref() == Some(id);
            operation.grants_before.push(before);
            operation.grants_after.push(after);
        }
        if let Some(seed) = preferences_restore {
            if client != ClientKind::Claude || !restore || seed.source.phase != "committed" {
                return Err(fail("backup_invalid"));
            }
            operation.source_journal_id = Some(seed.source.id.clone());
            operation.source_journal_sha256 = Some(Self::source_journal_sha256(seed.source)?);
            operation.source_journal_phase = Some(seed.source.phase.clone());
            operation.grants_after = seed.grants_after;
            operation.grants_before = operation
                .grants_after
                .iter()
                .map(|binding| self.store.get::<HelperBinding>("binding", &binding.id))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect();
            operation.claude_main_preferences_restore_v1 = Some(seed.proof);
        }
        self.check_context(&journal, &operation)?;
        self.persist_operation(&mut journal, &operation)?;
        Ok(journal)
    }
    fn persist_operation(&self, journal: &mut Journal, operation: &Operation) -> Result<()> {
        self.seal_operation(journal, operation)?;
        self.store
            .put("journal", &journal.id, &journal.account_id, journal)
    }
    fn seal_operation(&self, journal: &mut Journal, operation: &Operation) -> Result<()> {
        // A rewritten encrypted operation always gets a fresh nonce.
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        journal.nonce = URL_SAFE_NO_PAD.encode(nonce);
        let plain = zeroize::Zeroizing::new(
            serde_json::to_vec(&operation).map_err(|_| fail("serialization_failed"))?,
        );
        journal.ciphertext = URL_SAFE_NO_PAD.encode(
            self.cipher(&journal.installation)?
                .encrypt(
                    &nonce,
                    Payload {
                        msg: &plain,
                        aad: Self::aad(journal).as_bytes(),
                    },
                )
                .map_err(|_| fail("backup_invalid"))?,
        );
        self.check_policy()?;
        Ok(())
    }
    pub fn freeze_target(
        &self,
        journal: &mut Journal,
        version: Option<String>,
        bundle_id: Option<String>,
    ) -> Result<()> {
        let operation = self.decrypt(journal)?;
        journal.target_version = version;
        journal.target_bundle_id = bundle_id;
        self.persist_operation(journal, &operation)
    }
    pub(crate) fn mark_switch(&self, journal: &mut Journal) -> Result<()> {
        let operation = self.decrypt(journal)?;
        journal.purpose = if operation.restore {
            JournalPurpose::SwitchRestore
        } else {
            JournalPurpose::Switch
        };
        self.persist_operation(journal, &operation)
    }

    /// Read the authenticated ownership of a committed switch without requiring
    /// its old model permissions to remain valid. Current bytes are checked by
    /// prepare_codex_sync before any refresh transaction can be published.
    pub(crate) fn codex_switch_context(&self, journal: &Journal) -> Result<(CodexContext, String)> {
        if journal.client != ClientKind::Codex
            || journal.purpose != JournalPurpose::Switch
            || journal.phase != "committed"
        {
            return Err(fail("configuration_recovery_required"));
        }
        let original = self.decrypt(journal)?;
        self.check_context_for(journal, &original, true)?;
        if original.restore || original.codex_catalog_sync {
            return Err(fail("backup_invalid"));
        }
        Ok((
            original
                .codex_context
                .clone()
                .ok_or_else(|| fail("backup_invalid"))?,
            original
                .enable_binding
                .clone()
                .ok_or_else(|| fail("binding_disabled"))?,
        ))
    }

    pub(crate) fn verify_codex_switch_files(&self, journal: &Journal) -> Result<()> {
        let operation = self.decrypt(journal)?;
        for (index, file) in operation.files.iter().enumerate() {
            let bytes = read_file(Path::new(&file.path))?;
            Self::check_codex_switch_file(index, file, &bytes)?;
        }
        Ok(())
    }

    fn check_codex_switch_file(
        index: usize,
        previous: &FileChange,
        current: &Option<Vec<u8>>,
    ) -> Result<()> {
        if previous.after == *current
            || index == 1
                && crate::codex_config::same_route(previous.after.as_deref(), current.as_deref())
                    .unwrap_or(false)
        {
            return Ok(());
        }
        Err(fail("configuration_conflict"))
    }

    pub(crate) fn prepare_codex_sync(
        &self,
        source: &Journal,
        files: Vec<FileChange>,
        context: CodexContext,
    ) -> Result<Journal> {
        let (previous, _) = self.codex_switch_context(source)?;
        self.verify_codex_switch_files(source)?;
        if previous.connection_id != context.connection_id
            || previous.panel_origin != context.panel_origin
            || previous.account_id != context.account_id
            || previous.installation_id != context.installation_id
            || previous.node_id != context.node_id
            || previous.edge_base_url != context.edge_base_url
            || previous.provider_id != context.provider_id
            || previous.credential_reference != context.credential_reference
            || previous.credential_revision != context.credential_revision
            || previous.authorization_epoch != context.authorization_epoch
        {
            return Err(fail("codex_catalog_scope_changed"));
        }
        let mut journal = self.prepare_codex(
            &source.account_id,
            &source.installation,
            files,
            None,
            vec![],
            context,
        )?;
        let mut operation = self.decrypt(&journal)?;
        journal.purpose = JournalPurpose::Switch;
        journal.account_label = source.account_label.clone();
        operation.source_journal_id = Some(source.id.clone());
        operation.source_journal_sha256 = Some(Self::source_journal_sha256(source)?);
        operation.codex_catalog_sync = true;
        self.check_context(&journal, &operation)?;
        self.persist_operation(&mut journal, &operation)?;
        Ok(journal)
    }

    fn codex_sync_original(&self, journal: &Journal, operation: &Operation) -> Result<Operation> {
        let source: Journal = self
            .store
            .get(
                "journal",
                operation
                    .source_journal_id
                    .as_deref()
                    .ok_or_else(|| fail("backup_invalid"))?,
            )?
            .ok_or_else(|| fail("backup_invalid"))?;
        if journal.client != ClientKind::Codex
            || operation.restore
            || source.client != journal.client
            || source.purpose != JournalPurpose::Switch
            || source.phase != "committed"
            || source.account_id != journal.account_id
            || source.installation.id != journal.installation.id
            || source.installation.origin != journal.installation.origin
            || source.paths != journal.paths
            || operation.source_journal_sha256.as_deref()
                != Some(Self::source_journal_sha256(&source)?.as_str())
        {
            return Err(fail("backup_invalid"));
        }
        let original = self.decrypt(&source)?;
        let current: Journal = self
            .store
            .get("journal", &source.id)?
            .ok_or_else(|| fail("backup_invalid"))?;
        if Self::source_journal_sha256(&current)? != Self::source_journal_sha256(&source)? {
            return Err(fail("backup_invalid"));
        }
        if original.restore
            || original.codex_catalog_sync
            || original.files.len() != operation.files.len()
            || original
                .files
                .iter()
                .zip(&operation.files)
                .any(|(old, new)| old.path != new.path)
        {
            return Err(fail("configuration_conflict"));
        }
        for (index, (old, new)) in original.files.iter().zip(&operation.files).enumerate() {
            Self::check_codex_switch_file(index, old, &new.before)?;
        }
        Ok(original)
    }
    pub(crate) fn freeze_policy(&self, journal: &mut Journal, revision: &str) -> Result<()> {
        if revision.len() != 64
            || !revision
                .bytes()
                .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
        {
            return Err(fail("managed_policy_unverified"));
        }
        let operation = self.decrypt(journal)?;
        journal.target_policy_revision = Some(revision.into());
        self.persist_operation(journal, &operation)
    }
    pub(crate) fn codex_context(&self, journal: &Journal) -> Result<Option<CodexContext>> {
        Ok(self.decrypt(journal)?.codex_context.clone())
    }
    pub(crate) fn claude_operation(&self, journal: &Journal) -> Result<(ClaudeContext, bool)> {
        let (context, restoring, _) = self.claude_operation_details(journal)?;
        Ok((context, restoring))
    }
    pub(crate) fn claude_operation_details(
        &self,
        journal: &Journal,
    ) -> Result<(ClaudeContext, bool, bool)> {
        let operation = self.decrypt(journal)?;
        self.check_context_for(journal, &operation, true)?;
        let context = operation
            .claude_context
            .clone()
            .ok_or_else(|| fail("claude_configuration_context_unverified"))?;
        Ok((
            context,
            operation.restore,
            operation.claude_main_preferences_restore_v1.is_some(),
        ))
    }
    #[cfg(test)]
    pub(crate) fn freeze_codex_context(
        &self,
        journal: &mut Journal,
        context: CodexContext,
    ) -> Result<()> {
        let mut operation = self.decrypt(journal)?;
        operation.codex_context = Some(context);
        self.check_context(journal, &operation)?;
        self.persist_operation(journal, &operation)
    }
    #[cfg(test)]
    pub(crate) fn synthetic_files(&self, journal: &Journal) -> Result<Vec<FileChange>> {
        Ok(self.decrypt(journal)?.files.clone())
    }
    #[cfg(test)]
    pub(crate) fn synthetic_without_context(&self, journal: &mut Journal) -> Result<()> {
        let mut operation = self.decrypt(journal)?;
        operation.codex_context = None;
        self.persist_operation(journal, &operation)
    }
    #[cfg(test)]
    pub(crate) fn synthetic_without_configuration_target(
        &self,
        journal: &mut Journal,
    ) -> Result<()> {
        let mut operation = self.decrypt(journal)?;
        operation
            .codex_context
            .as_mut()
            .unwrap()
            .configuration_target = None;
        self.persist_operation(journal, &operation)
    }
    fn publish(&self, journal: &mut Journal, operation: &Operation) -> Result<()> {
        if journal.client == ClientKind::Claude {
            let result = self.publish_claude(journal, operation);
            if result
                .as_ref()
                .is_err_and(|error| error.code == "configuration_conflict")
            {
                journal.phase = "conflict".into();
                self.store
                    .put("journal", &journal.id, &journal.account_id, journal)?;
            }
            return result;
        }

        self.check_policy()?;
        self.check_context(journal, operation)?;
        let source = operation.source_journal_id.as_deref();
        if let Some(id) = source {
            let source = self
                .store
                .get::<Journal>("journal", id)?
                .ok_or_else(|| fail("backup_invalid"))?;
            if source.client != journal.client
                || source.account_id != journal.account_id
                || source.installation.id != journal.installation.id
                || source.installation.origin != journal.installation.origin
                || !["publishing", "conflict", "committed"].contains(&source.phase.as_str())
            {
                return Err(fail("backup_invalid"));
            }
        }
        let mut grants = Vec::new();
        for desired in &operation.grants_after {
            let mut current = self
                .store
                .get::<HelperBinding>("binding", &desired.id)?
                .ok_or_else(|| fail("binding_disabled"))?;
            if current.client != desired.client
                || current.origin != desired.origin
                || current.account_id != desired.account_id
                || current.installation_id != desired.installation_id
                || current.provider_id != desired.provider_id
                || current.credential_revision != desired.credential_revision
                || current.secret_reference != desired.secret_reference
                || current.authorization_epoch != desired.authorization_epoch
            {
                return Err(fail("configuration_conflict"));
            }
            current.enabled = desired.enabled;
            current.expires_at = match (current.expires_at, desired.expires_at) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            self.check_policy()?;
            if current.enabled
                && crate::identity::bound_helper_token(
                    &current,
                    current.client,
                    &current.id,
                    self.store,
                    self.vault,
                    chrono::Utc::now().timestamp(),
                )
                .is_err()
            {
                if operation.restore {
                    current.enabled = false;
                } else {
                    return Err(fail("credential_missing"));
                }
            }
            if current.enabled {
                self.vault.prepare_helper(self.store, &current)?;
            }
            grants.push(current);
        }
        // Inspect every file before any repair write. External changes stop the whole recovery.
        for file in &operation.files {
            self.validate_path(Path::new(&file.path), operation.codex_context.as_ref())?;
            if !equal_current(file, &file.before)? && !equal_current(file, &file.after)? {
                journal.phase = "conflict".into();
                self.store
                    .put("journal", &journal.id, &journal.account_id, journal)?;
                return Err(fail("configuration_conflict"));
            }
        }
        journal.phase = "publishing".into();
        self.check_policy()?;
        self.store
            .put("journal", &journal.id, &journal.account_id, journal)?;
        if operation.files.iter().any(|file| file.after.is_some())
            && let Some(target) = operation
                .codex_context
                .as_ref()
                .and_then(|context| context.configuration_target.as_ref())
        {
            self.check_policy()?;
            self.check_context(journal, operation)?;
            target.ensure_root()?;
        }
        for file in &operation.files {
            self.check_policy()?;
            self.check_context(journal, operation)?;
            if equal_current(file, &file.after)? {
                continue;
            }
            if !equal_current(file, &file.before)? {
                journal.phase = "conflict".into();
                self.store
                    .put("journal", &journal.id, &journal.account_id, journal)?;
                return Err(fail("configuration_conflict"));
            }
            self.check_policy()?;
            self.check_context(journal, operation)?;
            match &file.after {
                Some(bytes) => atomic_write(Path::new(&file.path), bytes)?,
                None => {
                    if Path::new(&file.path).exists() {
                        fs::remove_file(&file.path).map_err(|_| fail("local_save_failed"))?;
                    }
                }
            }
            if !equal_current(file, &file.after)? {
                return Err(fail("configuration_readback_failed"));
            }
        }
        for id in &operation.disable_bindings {
            if let Some(mut b) = self.store.get::<HelperBinding>("binding", id)? {
                b.enabled = false;
                self.check_policy()?;
                self.check_context(journal, operation)?;
                self.store.put("binding", id, &b.account_id, &b)?;
            }
        }
        if operation.grants_after.is_empty()
            && let Some(id) = &operation.enable_binding
        {
            self.check_policy()?;
            let mut b = self
                .store
                .get::<HelperBinding>("binding", id)?
                .ok_or_else(|| fail("binding_disabled"))?;
            b.enabled = true;
            self.vault.prepare_helper(self.store, &b)?;
            self.check_policy()?;
            self.check_context(journal, operation)?;
            self.store.put("binding", id, &b.account_id, &b)?;
        }
        for grant in grants {
            self.check_policy()?;
            self.check_context(journal, operation)?;
            self.store
                .put("binding", &grant.id, &grant.account_id, &grant)?;
        }
        journal.phase = "committed".into();
        self.check_policy()?;
        self.check_context(journal, operation)?;
        if operation.codex_catalog_sync {
            // Publish against the last saved bytes, then atomically replace the
            // switch receipt while retaining the user's true pre-Orbit bytes.
            // A crash before this DB commit leaves the publishing transaction
            // and its authenticated source available for normal recovery.
            let original = self.codex_sync_original(journal, operation)?;
            let mut committed = operation.clone();
            let config = &original.files[1];
            let restore = crate::codex_config::restore(
                original
                    .codex_restore_config
                    .as_deref()
                    .or(config.before.as_deref()),
                config.after.as_deref(),
                operation.files[1].before.as_deref(),
            )?;
            committed.codex_restore_config =
                restore.filter(|bytes| Some(bytes) != config.before.as_ref());
            for (file, previous) in committed.files.iter_mut().zip(&original.files) {
                file.before = previous.before.clone();
            }
            committed.enable_binding = original.enable_binding.clone();
            committed.disable_bindings = original.disable_bindings.clone();
            committed.grants_before = original.grants_before.clone();
            committed.grants_after = original.grants_after.clone();
            committed.source_journal_id = None;
            committed.source_journal_sha256 = None;
            committed.codex_catalog_sync = false;
            self.seal_operation(journal, &committed)?;
            self.check_policy()?;
            self.check_context(journal, &committed)?;
            self.codex_sync_original(journal, operation)?;
        }
        self.store.commit_configuration(journal, source)?;
        Ok(())
    }

    fn claude_group(&self, operation: &Operation, all_after: bool) -> Result<()> {
        let context = operation
            .claude_context
            .as_ref()
            .ok_or_else(|| fail("claude_configuration_context_unverified"))?;
        self.check_claude_source(context)?;
        for file in &operation.files {
            self.validate_claude_path(Path::new(&file.path), context)?;
            let current = read_file(Path::new(&file.path))?;
            if current != file.after && (all_after || current != file.before) {
                return Err(fail("configuration_conflict"));
            }
        }
        Ok(())
    }

    fn claude_boundary(
        &self,
        journal: &Journal,
        operation: &Operation,
        all_after: bool,
    ) -> Result<()> {
        self.check_policy()?;
        self.check_context(journal, operation)?;
        self.claude_restore_source(journal, operation)?;
        self.claude_group(operation, all_after)
    }

    fn source_journal_sha256(source: &Journal) -> Result<String> {
        let mut immutable = source.clone();
        // Completion atomically marks the source restored. All other source
        // metadata and the authenticated ciphertext stay frozen throughout.
        immutable.phase.clear();
        Ok(sha256(
            &serde_json::to_vec(&immutable).map_err(|_| fail("backup_invalid"))?,
        ))
    }

    fn claude_restore_source(&self, journal: &Journal, operation: &Operation) -> Result<()> {
        if !operation.restore {
            return if operation.source_journal_id.is_none()
                && operation.source_journal_sha256.is_none()
                && operation.source_journal_phase.is_none()
            {
                Ok(())
            } else {
                Err(fail("backup_invalid"))
            };
        }
        let source = operation
            .source_journal_id
            .as_ref()
            .map(|id| self.store.get::<Journal>("journal", id))
            .transpose()?
            .flatten()
            .ok_or_else(|| fail("configuration_conflict"))?;
        if source.client != journal.client
            || source.account_id != journal.account_id
            || source.installation.id != journal.installation.id
            || source.installation.origin != journal.installation.origin
            || !(["publishing", "conflict", "committed"].contains(&source.phase.as_str())
                && operation.source_journal_phase.as_deref() == Some(source.phase.as_str())
                || journal.phase == "committed" && source.phase == "restored")
            || operation.source_journal_sha256.as_deref()
                != Some(Self::source_journal_sha256(&source)?.as_str())
        {
            return Err(fail("configuration_conflict"));
        }
        // A new restore cannot outlive its selected source. Once publication
        // starts, elapsed retention must not strand a partial restoration.
        if journal.phase == "prepared" {
            source.require_unexpired()?;
        }
        Ok(())
    }

    fn publish_claude(&self, journal: &mut Journal, operation: &Operation) -> Result<()> {
        self.claude_boundary(journal, operation, false)?;
        if let Some(id) = &operation.source_journal_id {
            let source = self
                .store
                .get::<Journal>("journal", id)?
                .ok_or_else(|| fail("backup_invalid"))?;
            if !operation.restore
                || source.client != journal.client
                || source.account_id != journal.account_id
                || source.installation.id != journal.installation.id
                || source.installation.origin != journal.installation.origin
                || !["publishing", "conflict", "committed"].contains(&source.phase.as_str())
            {
                return Err(fail("backup_invalid"));
            }
            let original = self.decrypt(&source)?;
            if original.restore
                || original.claude_context != operation.claude_context
                || serde_json::to_vec(&original.grants_before).ok()
                    != serde_json::to_vec(&operation.grants_after).ok()
            {
                return Err(fail("backup_invalid"));
            }
        } else if operation.restore {
            return Err(fail("backup_invalid"));
        }
        journal.phase = "publishing".into();
        self.claude_boundary(journal, operation, false)?;
        self.store
            .put("journal", &journal.id, &journal.account_id, journal)?;
        if operation.files.iter().any(|file| file.after.is_some()) {
            let target = &operation
                .claude_context
                .as_ref()
                .ok_or_else(|| fail("claude_configuration_context_unverified"))?
                .configuration_target;
            target.ensure_root(&|| self.claude_boundary(journal, operation, false))?;
        }
        for file in &operation.files {
            // A third state in any member, including an already-written one,
            // stops the group before this next write or deletion.
            self.claude_boundary(journal, operation, false)?;
            if equal_current(file, &file.after)? {
                continue;
            }
            self.claude_boundary(journal, operation, false)?;
            match &file.after {
                Some(bytes) => atomic_write(Path::new(&file.path), bytes)?,
                None => {
                    if Path::new(&file.path)
                        .try_exists()
                        .map_err(|_| fail("configuration_conflict"))?
                    {
                        fs::remove_file(&file.path).map_err(|_| fail("local_save_failed"))?;
                        #[cfg(unix)]
                        File::open(
                            Path::new(&file.path)
                                .parent()
                                .ok_or_else(|| fail("invalid_path"))?,
                        )
                        .and_then(|parent| parent.sync_all())
                        .map_err(|_| fail("local_save_failed"))?;
                    }
                }
            }
            if !equal_current(file, &file.after)? {
                return Err(fail("configuration_readback_failed"));
            }
        }
        self.claude_boundary(journal, operation, true)?;
        for desired in &operation.grants_after {
            // Do not cache grant authority across file writes or Vault calls.
            self.claude_boundary(journal, operation, true)?;
            let Some(current) = self.store.get::<HelperBinding>("binding", &desired.id)? else {
                if operation.restore {
                    continue;
                }
                return Err(fail("binding_disabled"));
            };
            if !Self::same_grant_identity(&current, desired) {
                if operation.restore {
                    // A replacement grant is external authority, not a backup.
                    continue;
                }
                return Err(fail("configuration_conflict"));
            }
            let mut next = current.clone();
            next.enabled = desired.enabled;
            next.expires_at = match (current.expires_at, desired.expires_at) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            let mut secret_expiry = None;
            if next.enabled {
                match self.claude_grant_usable(&next) {
                    Ok(expiry) => secret_expiry = expiry,
                    Err(_) if operation.restore => next.enabled = false,
                    Err(error) => return Err(error),
                }
            }
            // Vault is an external boundary. Check the full source/authority and
            // all final bytes again, then read the row to avoid a stale snapshot.
            self.claude_boundary(journal, operation, true)?;
            let latest = self.store.get::<HelperBinding>("binding", &desired.id)?;
            if latest.as_ref().is_none_or(|latest| {
                !Self::same_grant_identity(latest, &current)
                    || latest.enabled != current.enabled
                    || latest.expires_at != current.expires_at
            }) {
                if operation.restore {
                    continue;
                }
                return Err(fail("configuration_conflict"));
            }
            // The epoch/forget fence is checked a final time even for restore;
            // invalid old authority restores bytes while remaining disabled.
            if next.enabled {
                match self.claude_grant_usable(&next) {
                    Ok(expiry) => {
                        secret_expiry = match (secret_expiry, expiry) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (Some(a), None) | (None, Some(a)) => Some(a),
                            (None, None) => None,
                        };
                        self.vault.prepare_helper(self.store, &next)?;
                    }
                    Err(_) if operation.restore => next.enabled = false,
                    Err(error) => return Err(error),
                }
            }
            self.claude_boundary(journal, operation, true)?;
            let final_current = self.store.get::<HelperBinding>("binding", &desired.id)?;
            if final_current.as_ref().is_none_or(|latest| {
                !Self::same_grant_identity(latest, &current)
                    || latest.enabled != current.enabled
                    || latest.expires_at != current.expires_at
            }) {
                if operation.restore {
                    continue;
                }
                return Err(fail("configuration_conflict"));
            }
            if next.enabled
                && (!self.claude_grant_scope_current(&next)?
                    || secret_expiry.is_some_and(|at| at <= chrono::Utc::now().timestamp()))
            {
                if operation.restore {
                    next.enabled = false;
                } else {
                    return Err(fail("binding_disabled"));
                }
            }
            self.store
                .put("binding", &next.id, &next.account_id, &next)?;
        }
        self.claude_boundary(journal, operation, true)?;
        journal.phase = "committed".into();
        self.store
            .commit_configuration(journal, operation.source_journal_id.as_deref())?;
        Ok(())
    }
    pub fn apply(&self, id: &str) -> Result<Journal> {
        Ok(self.apply_with_claude_mode(id, None)?.0)
    }
    pub(crate) fn apply_claude_with_restore_mode(
        &self,
        id: &str,
        coordination: Option<ClaudeRestoreCoordination>,
    ) -> Result<(Journal, bool)> {
        self.apply_with_claude_mode(id, Some(coordination))
    }
    fn apply_with_claude_mode(
        &self,
        id: &str,
        expected_mode: Option<Option<ClaudeRestoreCoordination>>,
    ) -> Result<(Journal, bool)> {
        self.check_policy()?;
        let mut journal = self
            .store
            .get::<Journal>("journal", id)?
            .ok_or_else(|| fail("preview_expired"))?;
        if journal.phase != "prepared" {
            return Err(fail("configuration_conflict"));
        }
        let operation = self.decrypt(&journal)?;
        let mode = operation
            .claude_main_preferences_restore_v1
            .as_ref()
            .map(|proof| proof.mode());
        if expected_mode
            .is_some_and(|expected| journal.client != ClientKind::Claude || expected != mode)
        {
            return Err(fail("backup_invalid"));
        }
        self.check_context(&journal, &operation)?;
        let _lock = self.lock(journal.client)?;
        for file in &operation.files {
            if !equal_current(file, &file.before)? {
                return Err(fail("configuration_conflict"));
            }
        }
        self.publish(&mut journal, &operation)?;
        Ok((journal, mode.is_some()))
    }
    pub fn recover(&self, id: &str) -> Result<Journal> {
        self.check_policy()?;
        let mut journal = self
            .store
            .get::<Journal>("journal", id)?
            .ok_or_else(|| fail("backup_invalid"))?;
        let operation = self.decrypt(&journal)?;
        self.check_context(&journal, &operation)?;
        let _lock = self.lock(journal.client)?;
        if journal.phase == "conflict" {
            return Err(fail("configuration_conflict"));
        }
        if journal.phase == "committed" {
            if journal.client == ClientKind::Claude {
                self.claude_boundary(&journal, &operation, true)?;
            } else {
                for file in &operation.files {
                    if !equal_current(file, &file.after)? {
                        return Err(fail("configuration_conflict"));
                    }
                }
                self.check_policy()?;
                self.check_context(&journal, &operation)?;
            }
            self.store
                .commit_configuration(&journal, operation.source_journal_id.as_deref())?;
            return Ok(journal);
        }
        if journal.phase != "publishing" {
            return Err(fail("preview_expired"));
        }
        self.publish(&mut journal, &operation)?;
        Ok(journal)
    }
    pub fn prepare_restore(&self, id: &str) -> Result<Journal> {
        self.check_policy()?;
        let journal = self
            .store
            .get::<Journal>("journal", id)?
            .filter(|j| ["publishing", "conflict", "committed"].contains(&j.phase.as_str()))
            .ok_or_else(|| fail("backup_invalid"))?;
        journal.require_unexpired()?;
        let original = self.decrypt(&journal)?;
        self.check_context_for(&journal, &original, true)?;
        let mut files = Vec::new();
        for (index, file) in original.files.iter().enumerate() {
            let current = read_file(Path::new(&file.path))?;
            let after = if journal.client == ClientKind::Codex
                && journal.purpose == JournalPurpose::Switch
                && journal.phase == "committed"
                && index == 1
            {
                crate::codex_config::restore(
                    original
                        .codex_restore_config
                        .as_deref()
                        .or(file.before.as_deref()),
                    file.after.as_deref(),
                    current.as_deref(),
                )?
            } else if journal.client == ClientKind::Codex
                && journal.purpose == JournalPurpose::Switch
                && journal.phase == "committed"
                && index == 0
                && current == file.before
            {
                // Another switcher may already have restored the original catalog.
                current.clone()
            } else {
                if current != file.after && (journal.phase == "committed" || current != file.before)
                {
                    return Err(fail("configuration_conflict"));
                }
                file.before.clone()
            };
            files.push(FileChange {
                path: file.path.clone(),
                before: current,
                after,
            });
        }
        if journal.client == ClientKind::Claude {
            if original.restore {
                return Err(fail("backup_invalid"));
            }
            files.reverse();
        }
        let mut restored = self.prepare_operation(
            journal.client,
            &journal.account_id,
            &journal.installation,
            files,
            OperationOptions {
                disable_bindings: original.enable_binding.clone().into_iter().collect(),
                codex_context: original.codex_context.clone(),
                claude_context: original.claude_context.clone(),
                restore: true,
                ..Default::default()
            },
        )?;
        let mut operation = self.decrypt(&restored)?;
        operation.restore = true;
        operation.source_journal_id = Some(journal.id.clone());
        if journal.client == ClientKind::Claude {
            let source = self
                .store
                .get::<Journal>("journal", &journal.id)?
                .ok_or_else(|| fail("backup_invalid"))?;
            operation.source_journal_sha256 = Some(Self::source_journal_sha256(&source)?);
            operation.source_journal_phase = Some(source.phase);
        }
        operation.grants_after = original.grants_before.clone();
        operation.codex_context = original.codex_context.clone();
        operation.grants_before = if journal.client == ClientKind::Claude {
            operation
                .grants_after
                .iter()
                .map(|binding| self.store.get::<HelperBinding>("binding", &binding.id))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect()
        } else {
            operation
                .grants_after
                .iter()
                .map(|binding| {
                    self.store
                        .get::<HelperBinding>("binding", &binding.id)?
                        .ok_or_else(|| fail("binding_disabled"))
                })
                .collect::<Result<Vec<_>>>()?
        };
        restored.account_label = journal.account_label;
        restored.target_version = journal.target_version;
        restored.target_bundle_id = journal.target_bundle_id;
        if journal.purpose == JournalPurpose::Switch {
            restored.purpose = JournalPurpose::SwitchRestore;
        }
        if journal.client == ClientKind::Claude {
            restored.target_policy_revision = journal.target_policy_revision;
            self.check_context(&restored, &operation)?;
        }
        self.persist_operation(&mut restored, &operation)?;
        Ok(restored)
    }

    #[cfg(test)]
    pub(crate) fn prepare_claude_preferences_restore(&self, id: &str) -> Result<Journal> {
        Ok(self.prepare_claude_preferences_restore_details(id)?.0)
    }

    #[cfg(test)]
    pub(crate) fn prepare_claude_preferences_restore_details(
        &self,
        id: &str,
    ) -> Result<(Journal, ClaudeContext, Option<String>)> {
        self.prepare_claude_settings_restore_details(
            id,
            ClaudeRestoreCoordination::MainPreferencesV1,
        )
    }

    pub(crate) fn prepare_claude_settings_restore_details(
        &self,
        id: &str,
        coordination: ClaudeRestoreCoordination,
    ) -> Result<(Journal, ClaudeContext, Option<String>)> {
        let preserve_main_settings = coordination != ClaudeRestoreCoordination::MainPreferencesV1;
        let library = coordination == ClaudeRestoreCoordination::LibrarySettingsV3;
        self.check_policy()?;
        let selected = self
            .store
            .get::<Journal>("journal", id)?
            .ok_or_else(|| fail("backup_invalid"))?;
        // This fixed mode is never a fallback for other clients or an
        // incomplete publication, and rejects them before accessing the Vault.
        if selected.client != ClientKind::Claude || selected.phase != "committed" {
            return Err(fail("configuration_conflict"));
        }
        selected.require_unexpired()?;
        let source = self
            .store
            .get::<Journal>("journal", id)?
            .ok_or_else(|| fail("configuration_conflict"))?;
        if source.phase != "committed"
            || Self::source_journal_sha256(&source)? != Self::source_journal_sha256(&selected)?
        {
            return Err(fail("configuration_conflict"));
        }
        let original = self.decrypt(&selected)?;
        self.check_context_for(&selected, &original, true)?;
        if original.restore || original.claude_main_preferences_restore_v1.is_some() {
            return Err(fail("backup_invalid"));
        }
        let original_main_before = &original.files[2].before;
        if !preserve_main_settings && original_main_before.is_none() {
            return Err(fail("configuration_conflict"));
        }
        let context = original
            .claude_context
            .as_ref()
            .ok_or_else(|| fail("backup_invalid"))?;
        let mut files = Vec::new();
        for (index, file) in original.files.iter().enumerate() {
            let current = read_file(Path::new(&file.path))?;
            let applied = file
                .after
                .as_deref()
                .ok_or_else(|| fail("backup_invalid"))?;
            let after = if library && index == 1 {
                crate::claude_config::restore_index(
                    file.before.as_deref(),
                    applied,
                    current.as_deref(),
                    &context.profile_id,
                )?
            } else if library && index == 2 {
                crate::claude_config::restore_switch_main(
                    original_main_before.as_deref(),
                    applied,
                    current.as_deref(),
                )?
            } else if index == 2 {
                Some(crate::claude_config::restore_main_settings(
                    original_main_before.as_deref(),
                    applied,
                    current
                        .as_deref()
                        .ok_or_else(|| fail("configuration_conflict"))?,
                    preserve_main_settings,
                )?)
            } else {
                if current != file.after {
                    return Err(fail("configuration_conflict"));
                }
                file.before.clone()
            };
            files.push(FileChange {
                path: file.path.clone(),
                before: current,
                after,
            });
        }
        files.reverse();
        let mut restored = self.prepare_operation(
            ClientKind::Claude,
            &selected.account_id,
            &selected.installation,
            files,
            OperationOptions {
                disable_bindings: original.enable_binding.clone().into_iter().collect(),
                claude_context: original.claude_context.clone(),
                restore: true,
                preferences_restore: Some(ClaudePreferencesRestoreSeed {
                    source: &source,
                    grants_after: original.grants_before.clone(),
                    proof: ClaudeMainPreferencesRestoreV1 {
                        original_main_before: original_main_before.clone(),
                        preserve_main_settings,
                        library: library.then(|| ClaudeLibraryRestore {
                            original_metadata_before: original.files[1].before.clone(),
                        }),
                    },
                }),
                ..Default::default()
            },
        )?;
        if selected.purpose == JournalPurpose::Switch {
            self.mark_switch(&mut restored)?;
        }
        // Authenticate the complete newly frozen operation and recheck its
        // source and current bytes after the final backup-key return.
        let operation = self.decrypt(&restored)?;
        self.check_context_for(&restored, &operation, true)?;
        self.claude_group(&operation, false)?;
        // Read only this non-secret owned field from the already authenticated
        // original input. Unknown preference values are skipped, not converted
        // through floating point, and no additional Vault read is needed.
        #[derive(Deserialize)]
        struct OriginalMainMode {
            #[serde(rename = "deploymentMode")]
            deployment_mode: Option<String>,
        }
        let proof = operation
            .claude_main_preferences_restore_v1
            .as_ref()
            .ok_or_else(|| fail("backup_invalid"))?;
        let original_main = proof.original_main_before.as_deref().unwrap_or(b"{}");
        let original_mode: OriginalMainMode = serde_json::from_slice(
            original_main
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(original_main),
        )
        .map_err(|_| fail("backup_invalid"))?;
        let context = operation
            .claude_context
            .clone()
            .ok_or_else(|| fail("backup_invalid"))?;
        Ok((restored, context, original_mode.deployment_mode))
    }
}
pub fn codex_patch(
    original: Option<&[u8]>,
    base_url: &str,
    model: &str,
    helper: &Path,
    binding: &str,
) -> Result<Vec<u8>> {
    crate::codex_config::patch(original, base_url, model, helper, binding, None)
}
pub fn codex_catalog_patch(
    original: Option<&[u8]>,
    base_url: &str,
    model: &str,
    helper: &Path,
    binding: &str,
    catalog_path: &Path,
    default_effort: Option<&str>,
) -> Result<Vec<u8>> {
    crate::codex_config::patch(
        original,
        base_url,
        model,
        helper,
        binding,
        Some((catalog_path, default_effort)),
    )
}
#[derive(Default)]
pub(crate) struct ConfigurationFileRevisions {
    pub files: Option<String>,
    pub route: Option<String>,
    pub legacy_route: Option<String>,
}
pub fn codex_configuration_revision(config: &Path, catalog: &Path) -> Result<Option<String>> {
    Ok(codex_file_revisions(config, catalog)?.files)
}
pub(crate) fn codex_file_revisions(
    config: &Path,
    catalog: &Path,
) -> Result<ConfigurationFileRevisions> {
    let files = [(config, read_file(config)?), (catalog, read_file(catalog)?)];
    if files.iter().all(|(_, bytes)| bytes.is_none()) {
        return Ok(ConfigurationFileRevisions::default());
    }
    let framed: Vec<_> = files
        .iter()
        .map(|(path, bytes)| {
            (
                path.to_string_lossy(),
                bytes.is_some(),
                bytes.as_ref().map(|bytes| sha256(bytes)),
            )
        })
        .collect();
    let full =
        sha256(&serde_json::to_vec(&(1u32, &framed)).map_err(|_| fail("serialization_failed"))?);
    let bytes = files[0].1.as_deref();
    let legacy_route = crate::codex_config::applied_slot(bytes)
        .and_then(|slot| crate::codex_config::routing_revision(bytes, &slot))
        .ok()
        .map(|route| {
            serde_json::to_vec(&(&framed[0].0, route, &framed[1])).map(|bytes| sha256(&bytes))
        })
        .transpose()
        .map_err(|_| fail("serialization_failed"))?;
    let route = crate::codex_config::applied_slot(bytes)
        .and_then(|slot| crate::codex_config::integration_revision(bytes, &slot))
        .ok()
        .map(|route| {
            serde_json::to_vec(&(2u32, &framed[0].0, route, &framed[1])).map(|bytes| sha256(&bytes))
        })
        .transpose()
        .map_err(|_| fail("serialization_failed"))?;
    Ok(ConfigurationFileRevisions {
        files: Some(full),
        route,
        legacy_route,
    })
}
pub fn claude_import_diagnostic(
    base_url: &str,
    helper: &Path,
    binding: &str,
    model: &str,
) -> Result<serde_json::Value> {
    crate::identity::validate_uuid(binding)?;
    let command = helper.to_str().ok_or_else(|| fail("invalid_path"))?;
    if !helper.is_absolute()
        || command.contains('"')
        || command.contains('%')
        || command.chars().any(char::is_control)
    {
        return Err(fail("invalid_configuration"));
    }
    let url = url::Url::parse(base_url).map_err(|_| fail("invalid_remote_url"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || model.is_empty()
        || model.len() > 256
        || model.chars().any(char::is_control)
    {
        return Err(fail("invalid_configuration"));
    }
    let mut credential = serde_json::json!({"kind":"helper-script","args":["claude",binding],"ttlSec":3600,"timeoutSec":5,"silentRefreshEnabled":true,"authScheme":"bearer"});
    #[cfg(windows)]
    {
        credential["commandWindows"] = serde_json::json!(command);
    }
    #[cfg(not(windows))]
    {
        credential["command"] = serde_json::json!(command);
    }
    Ok(
        serde_json::json!({"$schemaVersion":2,"inference":{"provider":"gateway","baseUrl":base_url,"credential":credential},"models":{"list":[model],"discoveryEnabled":false}}),
    )
}
pub fn configuration_hash(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(sha256)
}
pub fn codex_redacted_diff(before: Option<&[u8]>, after: &[u8]) -> Result<String> {
    fn field(doc: &DocumentMut, path: &[&str]) -> Option<String> {
        let mut item = doc.as_item();
        for part in path {
            item = item.get(part)?;
        }
        let mut value = item.as_value()?.clone();
        value.decor_mut().clear();
        Some(value.to_string())
    }
    fn safe(path: &[&str], value: Option<String>, previous: bool) -> String {
        match value {
            None => "<absent>".into(),
            Some(value) => {
                if previous
                    && path.contains(&"auth")
                    && path.last().is_some_and(|p| ["command", "args"].contains(p))
                {
                    return "<redacted previous helper value>".into();
                }
                if previous && path.last() == Some(&"model_catalog_json") {
                    return "<redacted previous catalog path>".into();
                }
                if previous && path.contains(&"http_headers") {
                    return "<redacted previous header>".into();
                }
                if previous && path.last() == Some(&"base_url") {
                    let wrapped = format!("value={value}");
                    let suspicious = wrapped
                        .parse::<DocumentMut>()
                        .ok()
                        .and_then(|d| d.get("value").and_then(Item::as_str).map(str::to_owned))
                        .and_then(|s| url::Url::parse(&s).ok())
                        .is_none_or(|u| {
                            !u.username().is_empty()
                                || u.password().is_some()
                                || u.query().is_some()
                                || u.fragment().is_some()
                        });
                    if suspicious {
                        return "<redacted previous URL value>".into();
                    }
                }
                if path
                    .iter()
                    .any(|p| ["env_key", "experimental_bearer_token"].contains(p))
                    || value.contains("orv_sk_")
                    || value.contains("sk-")
                    || value.to_ascii_lowercase().contains("bearer ")
                {
                    "<redacted>".into()
                } else {
                    value
                }
            }
        }
    }
    let before = crate::codex_config::document(before)?;
    let after = crate::codex_config::document(Some(after))?;
    let slot = after
        .get("model_provider")
        .and_then(Item::as_str)
        .ok_or_else(|| fail("invalid_configuration"))?;
    let mut paths: Vec<Vec<&str>> = vec![
        vec!["model"],
        vec!["model_provider"],
        vec!["model_catalog_json"],
        vec!["model_reasoning_effort"],
        vec!["model_providers", slot, "name"],
        vec!["model_providers", slot, "base_url"],
        vec!["model_providers", slot, "wire_api"],
        vec![
            "model_providers",
            slot,
            "http_headers",
            crate::codex_config::SEARCH_HEADER,
        ],
        vec!["model_providers", slot, "env_key"],
        vec!["model_providers", slot, "experimental_bearer_token"],
        vec!["model_providers", slot, "requires_openai_auth"],
        vec!["model_providers", slot, "auth", "command"],
        vec!["model_providers", slot, "auth", "args"],
        vec!["model_providers", slot, "auth", "timeout_ms"],
        vec!["model_providers", slot, "auth", "refresh_interval_ms"],
    ];
    if let Some(name) = after.get("profile").and_then(Item::as_str) {
        for key in crate::codex_config::ROUTING {
            paths.push(vec!["profiles", name, key]);
        }
    }
    let mut out = String::new();
    for path in paths {
        let old = field(&before, &path);
        let new = field(&after, &path);
        if old != new {
            out.push_str(&format!(
                "{}\n- {}\n+ {}\n",
                path.join("."),
                safe(&path, old, true),
                safe(&path, new, false)
            ));
        }
    }
    Ok(out)
}
#[cfg(test)]
#[cfg(any(target_os = "macos", windows))]
#[path = "config_claude_tests.rs"]
mod claude_transaction_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::FakeVault;
    #[test]
    fn legacy_backup_requires_new_guarded_preview_but_can_restore_exact_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("owned")).unwrap();
        let vault = FakeVault::default();
        let install = Installation::create("https://panel.test", &vault).unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, b"original").unwrap();
        let legacy = ConfigEngine {
            store: &store,
            vault: &vault,
            allowed_roots: vec![dir.path().to_path_buf()],
            policy_guard: None,
            context_guard: None,
            claude_context_guard: None,
        };
        let journal = legacy
            .prepare(
                ClientKind::Codex,
                "synthetic",
                &install,
                vec![FileChange {
                    path: path.display().to_string(),
                    before: Some(b"original".to_vec()),
                    after: Some(b"changed".to_vec()),
                }],
                None,
                vec![],
            )
            .unwrap();
        assert!(journal.target_policy_revision.is_none());
        legacy.apply(&journal.id).unwrap();
        let clear = || Ok(());
        let current = ConfigEngine {
            store: &store,
            vault: &vault,
            allowed_roots: vec![dir.path().to_path_buf()],
            policy_guard: Some(&clear),
            context_guard: None,
            claude_context_guard: None,
        };
        let mut restore = current.prepare_restore(&journal.id).unwrap();
        current
            .freeze_policy(&mut restore, &"a".repeat(64))
            .unwrap();
        assert_eq!(
            restore.target_policy_revision.as_deref(),
            Some("a".repeat(64).as_str())
        );
        current.apply(&restore.id).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"original");
    }
    #[test]
    fn policy_and_identity_metadata_are_authenticated_and_v3_cannot_downgrade_to_v2() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("owned")).unwrap();
        let vault = FakeVault::default();
        let install = Installation::create("https://panel.test", &vault).unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, b"original").unwrap();
        let guard = || Ok(());
        let engine = ConfigEngine {
            store: &store,
            vault: &vault,
            allowed_roots: vec![dir.path().to_path_buf()],
            policy_guard: Some(&guard),
            context_guard: None,
            claude_context_guard: None,
        };
        let mut journal = engine
            .prepare(
                ClientKind::Codex,
                "synthetic",
                &install,
                vec![FileChange {
                    path: path.display().to_string(),
                    before: Some(b"original".to_vec()),
                    after: Some(b"changed".to_vec()),
                }],
                None,
                vec![],
            )
            .unwrap();
        engine
            .freeze_target(
                &mut journal,
                Some("synthetic-version".into()),
                Some("synthetic.bundle".into()),
            )
            .unwrap();
        engine.freeze_policy(&mut journal, &"a".repeat(64)).unwrap();
        assert!(engine.decrypt(&journal).is_ok());
        for field in ["policy", "downgrade", "version", "bundle"] {
            let mut changed = journal.clone();
            match field {
                "policy" => changed.target_policy_revision = Some("b".repeat(64)),
                "downgrade" => changed.target_policy_revision = None,
                "version" => changed.target_version = Some("other".into()),
                "bundle" => changed.target_bundle_id = Some("other".into()),
                _ => unreachable!(),
            }
            assert_eq!(
                engine.decrypt(&changed).err().unwrap().code,
                "backup_invalid"
            );
        }
        assert_eq!(fs::read(path).unwrap(), b"original");
    }
    #[test]
    fn encrypted_multi_file_recovery_stops_on_external_modification() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("owned")).unwrap();
        let vault = FakeVault::default();
        let installation = Installation::create("https://panel.test", &vault).unwrap();
        let a = dir.path().join("a.toml");
        let b = dir.path().join("b.json");
        fs::write(&a, b"secret-original").unwrap();
        fs::write(&b, b"original-b").unwrap();
        let engine = ConfigEngine {
            store: &store,
            vault: &vault,
            allowed_roots: vec![dir.path().to_path_buf()],
            policy_guard: None,
            context_guard: None,
            claude_context_guard: None,
        };
        let j = engine
            .prepare(
                ClientKind::Codex,
                "a",
                &installation,
                vec![
                    FileChange {
                        path: a.display().to_string(),
                        before: Some(b"secret-original".to_vec()),
                        after: Some(b"new-a".to_vec()),
                    },
                    FileChange {
                        path: b.display().to_string(),
                        before: Some(b"original-b".to_vec()),
                        after: Some(b"new-b".to_vec()),
                    },
                ],
                None,
                vec![],
            )
            .unwrap();
        assert!(
            !serde_json::to_string(&j)
                .unwrap()
                .contains("secret-original")
        );
        let mut authorized = j.clone();
        authorized.phase = "publishing".into();
        store
            .put(
                "journal",
                &authorized.id,
                &authorized.account_id,
                &authorized,
            )
            .unwrap();
        fs::write(&a, b"new-a").unwrap();
        fs::write(&b, b"external-b").unwrap();
        assert_eq!(
            engine.recover(&j.id).unwrap_err().code,
            "configuration_conflict"
        );
        assert_eq!(fs::read(&a).unwrap(), b"new-a");
        assert_eq!(fs::read(&b).unwrap(), b"external-b");
    }
    #[test]
    fn restore_preserves_exact_original_and_toml_unowned_fields() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("owned")).unwrap();
        let vault = FakeVault::default();
        let install = Installation::create("https://panel.test", &vault).unwrap();
        let path = dir.path().join("config.toml");
        let original = b"# user comment\nweb_search = 'disabled'\n";
        fs::write(&path, original).unwrap();
        let helper = dir.path().join("orbit-helper");
        let patched = codex_patch(
            Some(original),
            "https://edge.test/v1",
            "model",
            &helper,
            &uuid(),
        )
        .unwrap();
        assert!(
            std::str::from_utf8(&patched)
                .unwrap()
                .contains("# user comment")
        );
        assert!(!std::str::from_utf8(&patched).unwrap().contains("api_key"));
        let engine = ConfigEngine {
            store: &store,
            vault: &vault,
            allowed_roots: vec![dir.path().to_path_buf()],
            policy_guard: None,
            context_guard: None,
            claude_context_guard: None,
        };
        let j = engine
            .prepare(
                ClientKind::Codex,
                "a",
                &install,
                vec![FileChange {
                    path: path.display().to_string(),
                    before: Some(original.to_vec()),
                    after: Some(patched),
                }],
                None,
                vec![],
            )
            .unwrap();
        engine.apply(&j.id).unwrap();
        let restore = engine.prepare_restore(&j.id).unwrap();
        engine.apply(&restore.id).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    fn grant(
        vault: &FakeVault,
        install: &Installation,
        name: &str,
        enabled: bool,
    ) -> HelperBinding {
        let binding = HelperBinding {
            id: uuid(),
            client: ClientKind::Codex,
            origin: install.origin.clone(),
            account_id: "a".into(),
            installation_id: install.id.clone(),
            provider_id: "openai".into(),
            credential_revision: name.into(),
            secret_reference: format!("fixture-{name}"),
            enabled,
            expires_at: None,
            authorization_epoch: 1,
        };
        vault
            .put(
                &binding.secret_reference,
                &serde_json::to_vec(&crate::identity::InferenceSecret {
                    origin: install.origin.clone(),
                    account_id: "a".into(),
                    installation_id: install.id.clone(),
                    provider_id: "openai".into(),
                    credential_revision: name.into(),
                    token: "orv_sk_public_synthetic".into(),
                    expires_at: None,
                    authorization_epoch: 1,
                })
                .unwrap(),
            )
            .unwrap();
        binding
    }
    #[test]
    fn restores_original_grant_without_reviving_logged_out_authorization() {
        for revoked in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path()).unwrap();
            let vault = FakeVault::default();
            let install = Installation::create("https://panel.test", &vault).unwrap();
            let a = grant(&vault, &install, "key-a", true);
            let b = grant(&vault, &install, "key-b", false);
            store
                .set_meta(
                    &crate::identity::authorization_epoch_reference(
                        &install.origin,
                        &install.id,
                        "a",
                    ),
                    "1",
                )
                .unwrap();
            for binding in [&a, &b] {
                store.put("binding", &binding.id, "a", binding).unwrap();
            }
            let path = dir.path().join("config.toml");
            fs::write(&path, b"model='a'\n").unwrap();
            let engine = ConfigEngine {
                store: &store,
                vault: &vault,
                allowed_roots: vec![dir.path().to_path_buf()],
                policy_guard: None,
                context_guard: None,
                claude_context_guard: None,
            };
            let applied = engine
                .prepare(
                    ClientKind::Codex,
                    "a",
                    &install,
                    vec![FileChange {
                        path: path.display().to_string(),
                        before: Some(b"model='a'\n".to_vec()),
                        after: Some(b"model='b'\n".to_vec()),
                    }],
                    Some(b.id.clone()),
                    vec![a.id.clone()],
                )
                .unwrap();
            engine.apply(&applied.id).unwrap();
            assert!(
                !store
                    .get::<HelperBinding>("binding", &a.id)
                    .unwrap()
                    .unwrap()
                    .enabled
            );
            if revoked {
                vault.delete(&a.secret_reference).unwrap();
            }
            let restore = engine.prepare_restore(&applied.id).unwrap();
            engine.apply(&restore.id).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"model='a'\n");
            assert_eq!(
                store
                    .get::<HelperBinding>("binding", &a.id)
                    .unwrap()
                    .unwrap()
                    .enabled,
                !revoked
            );
            assert!(
                !store
                    .get::<HelperBinding>("binding", &b.id)
                    .unwrap()
                    .unwrap()
                    .enabled
            );
        }
    }
    #[test]
    fn prepared_preview_is_never_auto_published_by_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let vault = FakeVault::default();
        let install = Installation::create("https://panel.test", &vault).unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, b"model='original'\n").unwrap();
        let engine = ConfigEngine {
            store: &store,
            vault: &vault,
            allowed_roots: vec![dir.path().to_path_buf()],
            policy_guard: None,
            context_guard: None,
            claude_context_guard: None,
        };
        let preview = engine
            .prepare(
                ClientKind::Codex,
                "a",
                &install,
                vec![FileChange {
                    path: path.display().to_string(),
                    before: Some(b"model='original'\n".to_vec()),
                    after: Some(b"model='new'\n".to_vec()),
                }],
                None,
                vec![],
            )
            .unwrap();
        assert_eq!(
            engine.recover(&preview.id).unwrap_err().code,
            "preview_expired"
        );
        assert_eq!(fs::read(path).unwrap(), b"model='original'\n");
    }
    #[test]
    fn preview_diff_contains_actual_owned_changes_and_redacts_old_secrets() {
        let original=b"model='old'\n[model_providers.orivelle_orbit]\ncustom_unowned='keep'\nexperimental_bearer_token='original-secret'\n[model_providers.orivelle_orbit.auth]\ncwd='/user/owned'\n";
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("orbit-credential-helper");
        let after = codex_patch(
            Some(original),
            "https://edge.test/v1",
            "new",
            &helper,
            &uuid(),
        )
        .unwrap();
        let diff = codex_redacted_diff(Some(original), &after).unwrap();
        assert!(diff.contains("auth.command"));
        assert!(diff.contains("orbit-credential-helper"));
        assert!(diff.contains("auth.args"));
        assert!(diff.contains("model_providers.orivelle_orbit_2.auth.command"));
        assert!(!diff.contains("experimental_bearer_token"));
        assert!(!diff.contains("original-secret"));
        let after = std::str::from_utf8(&after).unwrap();
        let document = after.parse::<DocumentMut>().unwrap();
        assert_eq!(
            document["model_providers"]["orivelle_orbit_2"]["auth"]["command"].as_str(),
            helper.to_str(),
        );
        let original_document = std::str::from_utf8(original)
            .unwrap()
            .parse::<DocumentMut>()
            .unwrap();
        assert_eq!(
            document["model_providers"]["orivelle_orbit"].to_string(),
            original_document["model_providers"]["orivelle_orbit"].to_string()
        );
    }
}
