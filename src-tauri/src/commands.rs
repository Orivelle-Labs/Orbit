use orbit_core::{
    api_keys::{
        ApiKeyMutation, ApiKeyPage, ApiKeyQuery, ApiKeyView, KeyMutationResult, KeyReference,
        KeyScope, RevealedApiKey,
    },
    clipboard::{ClipboardImage, ImageClipboardSink},
    dto::*,
    error::{Result, fail},
    service::{ImageMaterials, Service},
    updates,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

pub struct Native {
    pub service: Arc<Service>,
    pub image_drops: crate::image_drop::ImageDrops,
    pub downloads: orbit_core::update_download::Downloads,
    pub _instance: orbit_core::runtime_lock::RuntimeLock,
}
#[tauri::command]
pub async fn list_api_keys(native: State<'_, Native>, request: ApiKeyQuery) -> Result<ApiKeyPage> {
    native.service.list_api_keys(&request).await
}
#[tauri::command]
pub async fn get_api_key(native: State<'_, Native>, request: KeyReference) -> Result<ApiKeyView> {
    native.service.get_api_key(&request).await
}
#[tauri::command]
pub async fn mutate_api_key(
    native: State<'_, Native>,
    request: ApiKeyMutation,
) -> Result<KeyMutationResult> {
    native.service.mutate_api_key(&request).await
}
#[tauri::command]
pub async fn recover_api_key_operation(
    native: State<'_, Native>,
    request: KeyScope,
) -> Result<KeyMutationResult> {
    native.service.recover_api_key_operation(&request).await
}
#[tauri::command]
pub async fn select_api_key(
    native: State<'_, Native>,
    request: KeyReference,
) -> Result<BootstrapView> {
    native.service.select_api_key(&request).await
}
#[tauri::command]
pub async fn reveal_api_key(
    native: State<'_, Native>,
    request: KeyReference,
) -> Result<RevealedApiKey> {
    native.service.reveal_api_key(&request).await
}
#[tauri::command]
pub async fn copy_api_key(native: State<'_, Native>, request: KeyReference) -> Result<()> {
    let secret = native.service.reveal_api_key(&request).await?;
    native
        .service
        .commit_api_key_copy(&request, &secret, |token| {
            let mut clipboard =
                arboard::Clipboard::new().map_err(|_| fail("clipboard_unavailable"))?;
            clipboard
                .set_text(token.to_owned())
                .map_err(|_| fail("clipboard_unavailable"))
        })
}
struct NativeImageClipboard;
impl ImageClipboardSink for NativeImageClipboard {
    fn set_image(&mut self, image: ClipboardImage) -> Result<()> {
        let width = image.width();
        let height = image.height();
        let mut clipboard = arboard::Clipboard::new().map_err(|_| fail("clipboard_unavailable"))?;
        clipboard
            .set_image(arboard::ImageData {
                width,
                height,
                bytes: std::borrow::Cow::Owned(image.into_bytes()),
            })
            .map_err(|_| fail("clipboard_unavailable"))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    connection_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListModels {
    connection_id: String,
    #[serde(default)]
    cached: bool,
    #[serde(default)]
    sync_catalog: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshAccount {
    connection_id: String,
    expected_revision: u64,
    #[serde(default)]
    reconcile_images: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelLogin {
    request_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    connection_id: String,
    node_id: String,
    expected_revision: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeProbe {
    connection_id: String,
    expected_revision: u64,
    node_ids: Vec<String>,
    probe_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelNodeProbes {
    probe_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    connection_id: String,
    expected_revision: u64,
    client: ClientKind,
    claude_mapping: Option<ClaudeModelMapping>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewId {
    preview_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    preview_id: String,
    confirmed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchSnapshotRequest {
    snapshot_id: String,
    #[serde(default, deserialize_with = "restore_coordination_selection")]
    coordination: Option<ClaudeRestoreCoordination>,
}
fn restore_coordination_selection<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<ClaudeRestoreCoordination>, D::Error> {
    match String::deserialize(deserializer)?.as_str() {
        "claude_main_preferences_v1" => Ok(Some(ClaudeRestoreCoordination::MainPreferencesV1)),
        "claude_main_settings_v2" => Ok(Some(ClaudeRestoreCoordination::MainSettingsV2)),
        "claude_library_settings_v3" => Ok(Some(ClaudeRestoreCoordination::LibrarySettingsV3)),
        _ => Err(serde::de::Error::custom("unsupported restore coordination")),
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageMaterialRole {
    Mask,
    Markup,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseImageInputs {
    account_id: String,
    connection_id: String,
    input_ids: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageSelection {
    connection_id: String,
    expected_revision: u64,
    remaining: usize,
    drop_id: Option<String>,
    #[serde(default)]
    purpose: Option<ImageMaterialRole>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTask {
    connection_id: String,
    expected_revision: u64,
    model_id: String,
    prompt: String,
    parameters: ImageParameters,
    input_ids: Vec<String>,
    #[serde(default)]
    mask_input_id: Option<String>,
    #[serde(default)]
    markup_input_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    task_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    image_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameImage {
    image_id: String,
    title: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryInput {
    image_id: String,
    connection_id: String,
    expected_revision: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshImageInputs {
    connection_id: String,
    expected_revision: u64,
    input_ids: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteImages {
    image_ids: Vec<String>,
    confirmed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    patch: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    preview_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    version: String,
    confirmed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DownloadUpdate {
    version: String,
    confirmed: bool,
    request_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelUpdateDownload {
    request_id: String,
}
#[derive(Serialize)]
pub struct Saved {
    saved: bool,
}
#[derive(Serialize)]
pub struct Copied {
    copied: bool,
}
#[derive(Serialize)]
pub struct Deleted {
    deleted: u32,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupAction {
    Inspect,
    Download,
    Retry,
    Exit,
}

#[derive(Serialize)]
pub struct StartupNotice {
    reason: &'static str,
    version: Option<String>,
}

// Only the main window can invoke this, and only while startup is blocked.
// The webview never supplies the release URL, version or executable path.
#[tauri::command]
pub async fn startup_upgrade(
    app: AppHandle,
    blocked: State<'_, updates::migration::Blocked>,
    request: StartupAction,
) -> Result<StartupNotice> {
    use updates::migration::Blocked;
    let (reason, version) = match blocked.inner() {
        Blocked::Required { version, .. } => ("required", Some(version.clone())),
        Blocked::Newer => ("newer", None),
        Blocked::Invalid => ("invalid", None),
        Blocked::Unavailable => ("unavailable", None),
    };
    match (request, blocked.inner()) {
        (StartupAction::Inspect, _) => {}
        (StartupAction::Download, Blocked::Required { url, .. }) => {
            app.opener()
                .open_url(url, None::<&str>)
                .map_err(|_| fail("browser_open_failed"))?;
        }
        (StartupAction::Retry, Blocked::Unavailable) => app.restart(),
        (StartupAction::Exit, _) => app.exit(0),
        _ => return Err(fail("invalid_request")),
    }
    Ok(StartupNotice { reason, version })
}

#[tauri::command]
pub async fn bootstrap(
    app: AppHandle,
    startup: State<'_, crate::startup::Startup>,
    request: Empty,
) -> Result<BootstrapView> {
    let _ = request;
    startup.wait().await?;
    let service = app
        .try_state::<Native>()
        .ok_or_else(|| fail("state_unavailable"))?
        .service
        .clone();
    let state = tauri::async_runtime::spawn_blocking(move || service.bootstrap())
        .await
        .map_err(|_| fail("state_unavailable"))??;
    crate::desktop::update_tray(&app, &state);
    Ok(state)
}
#[tauri::command]
pub async fn refresh_account(
    native: State<'_, Native>,
    request: RefreshAccount,
) -> Result<BootstrapView> {
    let state = native
        .service
        .refresh_account(&request.connection_id, request.expected_revision)
        .await?;
    if request.reconcile_images
        && state.active_connection_id.as_deref() == Some(&request.connection_id)
    {
        let service = native.service.clone();
        tauri::async_runtime::spawn(async move {
            let _ = service.reconcile_pending_images().await;
        });
    }
    Ok(state)
}
#[tauri::command]
pub async fn start_login(
    app: AppHandle,
    native: State<'_, Native>,
    request: Empty,
) -> Result<LoginStart> {
    let _ = request;
    let (view, url) = native
        .service
        .start_login(orbit_core::network::PRODUCTION_PANEL_ORIGIN)
        .await?;
    if app.opener().open_url(url, None::<&str>).is_err() {
        let error = fail("browser_unavailable");
        native.service.fail_login(&view.request_id, error.clone())?;
        return Err(error);
    }
    Ok(view)
}
#[tauri::command]
pub fn cancel_login(native: State<'_, Native>, request: CancelLogin) -> Result<BootstrapView> {
    native.service.cancel_login(&request.request_id)
}
#[tauri::command]
pub async fn logout(native: State<'_, Native>, request: Connection) -> Result<BootstrapView> {
    native.service.logout(&request.connection_id).await
}
#[tauri::command]
pub fn select_node(native: State<'_, Native>, request: Node) -> Result<BootstrapView> {
    native.service.select_node(
        &request.connection_id,
        &request.node_id,
        request.expected_revision,
    )
}
#[tauri::command]
pub async fn list_models(native: State<'_, Native>, request: ListModels) -> Result<Vec<ModelView>> {
    if request.cached {
        native.service.cached_models(&request.connection_id)
    } else if request.sync_catalog {
        native
            .service
            .refresh_bound_models(&request.connection_id)
            .await
    } else {
        native.service.list_models(&request.connection_id).await
    }
}
#[tauri::command]
pub async fn probe_nodes(
    native: State<'_, Native>,
    request: NodeProbe,
) -> Result<Vec<NodeLatencyView>> {
    native
        .service
        .probe_nodes(
            &request.connection_id,
            request.expected_revision,
            &request.node_ids,
            &request.probe_id,
        )
        .await
}
#[tauri::command]
pub fn cancel_node_probes(native: State<'_, Native>, request: CancelNodeProbes) -> Result<()> {
    native.service.cancel_node_probes(&request.probe_id)
}
#[tauri::command]
pub async fn preview_client_config(
    native: State<'_, Native>,
    request: Preview,
) -> Result<ConfigPreview> {
    configuration_work(
        native.service.clone(),
        "preview_client_config",
        move |service| {
            service.preview_switch_config(
                &request.connection_id,
                request.expected_revision,
                request.client,
                request.claude_mapping.as_ref(),
            )
        },
    )
    .await
}

async fn configuration_work<T: Send + 'static>(
    service: Arc<Service>,
    operation: &'static str,
    work: impl FnOnce(Arc<Service>) -> Result<T> + Send + 'static,
) -> Result<T> {
    let observer = service.clone();
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || work(service))
        .await
        .unwrap_or_else(|_| Err(fail("state_unavailable")));
    observer.record_configuration_outcome(operation, started.elapsed(), result.as_ref().err());
    result
}
#[tauri::command]
pub fn discard_config_preview(native: State<'_, Native>, request: PreviewId) -> Result<()> {
    native.service.discard_config_preview(&request.preview_id)
}
#[tauri::command]
pub async fn apply_client_config(
    native: State<'_, Native>,
    request: Confirmation,
) -> Result<ConfigResult> {
    configuration_work(
        native.service.clone(),
        "apply_client_config",
        move |service| {
            tauri::async_runtime::block_on(
                service.apply_client_config_refreshed(&request.preview_id, request.confirmed),
            )
        },
    )
    .await
}
#[tauri::command]
pub async fn export_claude_import(
    app: AppHandle,
    native: State<'_, Native>,
    request: Confirmation,
) -> Result<Saved> {
    if !request.confirmed {
        return Err(fail("confirmation_required"));
    }
    let service = native.service.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_file_name("orbit-claude-import-diagnostic.json")
            .add_filter("Claude official V2 body", &["json"])
            .blocking_save_file()
    })
    .await
    .map_err(|_| fail("file_dialog_unavailable"))?;
    let Some(file) = picked else {
        return Ok(Saved { saved: false });
    };
    let path = file.into_path().map_err(|_| fail("invalid_path"))?;
    tauri::async_runtime::spawn_blocking(move || {
        service.export_claude_import(&request.preview_id, request.confirmed, &path)
    })
    .await
    .map_err(|_| fail("file_dialog_unavailable"))??;
    Ok(Saved { saved: true })
}
#[tauri::command]
pub async fn preview_restore(
    native: State<'_, Native>,
    request: SwitchSnapshotRequest,
) -> Result<ConfigPreview> {
    configuration_work(native.service.clone(), "preview_restore", move |service| {
        service.preview_restore_with_coordination(&request.snapshot_id, request.coordination)
    })
    .await
}
#[tauri::command]
pub async fn restore_client_config(
    native: State<'_, Native>,
    request: Confirmation,
) -> Result<ConfigResult> {
    configuration_work(
        native.service.clone(),
        "restore_client_config",
        move |service| service.apply_client_config(&request.preview_id, request.confirmed, true),
    )
    .await
}
#[tauri::command]
pub async fn select_image_inputs(
    app: AppHandle,
    native: State<'_, Native>,
    request: ImageSelection,
) -> Result<Vec<ImageInput>> {
    let service = native.service.clone();
    let frozen = service.connection_view(&request.connection_id)?;
    if frozen.revision != request.expected_revision {
        return Err(fail("connection_conflict"));
    }
    if !(1..=16).contains(&request.remaining)
        || (request.purpose.is_some() && (request.remaining != 1 || request.drop_id.is_some()))
    {
        return Err(fail("image_input_limit_exceeded"));
    }
    let paths = if let Some(drop_id) = request.drop_id {
        native.image_drops.take(&drop_id, &frozen)?
    } else {
        let picked = tauri::async_runtime::spawn_blocking(move || {
            if request.purpose.is_some() {
                app.dialog()
                    .file()
                    .add_filter("PNG", &["png"])
                    .blocking_pick_file()
                    .map(|file| vec![file])
            } else {
                app.dialog()
                    .file()
                    .add_filter("PNG / JPEG / WebP", &["png", "jpg", "jpeg", "webp"])
                    .blocking_pick_files()
            }
        })
        .await
        .map_err(|_| fail("file_dialog_unavailable"))?;
        let Some(files) = picked else {
            return Ok(vec![]);
        };
        files
            .into_iter()
            .map(|file| file.into_path().map_err(|_| fail("invalid_path")))
            .collect::<Result<Vec<_>>>()?
    };
    tauri::async_runtime::spawn_blocking(move || {
        service.import_selected_inputs(&frozen.id, frozen.revision, request.remaining, &paths)
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn release_image_inputs(
    native: State<'_, Native>,
    request: ReleaseImageInputs,
) -> Result<()> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.release_image_inputs(
            &request.account_id,
            &request.connection_id,
            &request.input_ids,
        )
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn list_image_history(
    native: State<'_, Native>,
    request: ImagePageRequest,
) -> Result<ImageHistoryPage> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || service.list_image_history(&request))
        .await
        .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn image_storage_usage(
    native: State<'_, Native>,
    request: Empty,
) -> Result<orbit_core::images::ImageStorageUsage> {
    let _ = request;
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || service.image_storage_usage())
        .await
        .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn use_history_as_input(
    native: State<'_, Native>,
    request: HistoryInput,
) -> Result<ImageInput> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.use_history_as_input(
            &request.image_id,
            &request.connection_id,
            request.expected_revision,
        )
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn refresh_image_inputs(
    native: State<'_, Native>,
    request: RefreshImageInputs,
) -> Result<Vec<ImageInput>> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.refresh_image_inputs(
            &request.connection_id,
            request.expected_revision,
            &request.input_ids,
        )
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn rename_history_image(
    native: State<'_, Native>,
    request: RenameImage,
) -> Result<HistoryImage> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.rename_history_image(&request.image_id, &request.title)
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn create_image_task(native: State<'_, Native>, request: CreateTask) -> Result<TaskView> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.create_image_task_with_materials(
            &request.connection_id,
            request.expected_revision,
            &request.model_id,
            request.prompt,
            request.parameters,
            ImageMaterials {
                input_ids: request.input_ids,
                mask_id: request.mask_input_id,
                markup_id: request.markup_input_id,
            },
        )
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub fn cancel_image_task(native: State<'_, Native>, request: Task) -> Result<TaskView> {
    native.service.cancel_image_task(&request.task_id)
}
#[tauri::command]
pub async fn retry_local_save(native: State<'_, Native>, request: Task) -> Result<TaskView> {
    let service = native.service.clone();
    tauri::async_runtime::spawn_blocking(move || service.retry_local_save(&request.task_id))
        .await
        .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub async fn save_image_as(
    app: AppHandle,
    native: State<'_, Native>,
    request: Image,
) -> Result<Saved> {
    let service = native.service.clone();
    let plan = service.begin_image_export(&request.image_id)?;
    let image = plan.image();
    let name = format!(
        "orbit-{}.{}",
        &image.id[..8],
        orbit_core::images::extension_for_mime(&image.mime)?
    );
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().set_file_name(name).blocking_save_file()
    })
    .await
    .map_err(|_| fail("file_dialog_unavailable"))?;
    let Some(file) = picked else {
        return Ok(Saved { saved: false });
    };
    let path = file.into_path().map_err(|_| fail("invalid_path"))?;
    if service.paths.isolated && !path.starts_with(&service.store.root) {
        return Err(fail("integration_authorization_required"));
    }
    tauri::async_runtime::spawn_blocking(move || plan.read()?.save(&path))
        .await
        .map_err(|_| fail("image_worker_failed"))??;
    Ok(Saved { saved: true })
}
#[tauri::command]
pub async fn copy_image(native: State<'_, Native>, request: Image) -> Result<Copied> {
    let service = native.service.clone();
    if service.paths.isolated {
        return Err(fail("integration_authorization_required"));
    }
    let plan = service.begin_image_export(&request.image_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        plan.decode()?.commit(&mut NativeImageClipboard)?;
        Ok(Copied { copied: true })
    })
    .await
    .map_err(|_| fail("image_worker_failed"))?
}
#[tauri::command]
pub fn delete_history(native: State<'_, Native>, request: DeleteImages) -> Result<Deleted> {
    Ok(Deleted {
        deleted: native
            .service
            .delete_history(&request.image_ids, request.confirmed)?,
    })
}
#[tauri::command]
pub fn update_settings(native: State<'_, Native>, request: Settings) -> Result<SettingsView> {
    native.service.update_settings(request.patch)
}
#[tauri::command]
pub fn prepare_diagnostics(
    native: State<'_, Native>,
    request: Empty,
) -> Result<DiagnosticsPreview> {
    let _ = request;
    native.service.prepare_diagnostics()
}
#[tauri::command]
pub async fn export_diagnostics(
    app: AppHandle,
    native: State<'_, Native>,
    request: Diagnostic,
) -> Result<Saved> {
    let service = native.service.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_file_name("orbit-diagnostics.txt")
            .blocking_save_file()
    })
    .await
    .map_err(|_| fail("file_dialog_unavailable"))?;
    let Some(file) = picked else {
        return Ok(Saved { saved: false });
    };
    let path = file.into_path().map_err(|_| fail("invalid_path"))?;
    if service.paths.isolated && !path.starts_with(&service.store.root) {
        return Err(fail("integration_authorization_required"));
    }
    service.export_diagnostics(&request.preview_id, &path)?;
    Ok(Saved { saved: true })
}
#[tauri::command]
pub async fn check_update(native: State<'_, Native>, request: Empty) -> Result<UpdateView> {
    let _operation = native.service.begin_mutation()?;
    let _ = request;
    updates::check(&native.service.http, &native.service.store).await
}
#[tauri::command]
pub async fn download_update(
    app: AppHandle,
    native: State<'_, Native>,
    request: DownloadUpdate,
) -> Result<UpdateView> {
    let _operation = native.service.begin_mutation()?;
    let download = native.downloads.begin(&request.request_id)?;
    let progress = |event| {
        let _ = app.emit("orbit://update-progress", event);
    };
    download
        .run(
            updates::download(
                &native.service.http,
                &native.service.store,
                &request.version,
                request.confirmed,
                &request.request_id,
                &progress,
            ),
            std::time::Duration::from_secs(15 * 60),
        )
        .await
}
#[tauri::command]
pub fn cancel_update_download(
    native: State<'_, Native>,
    request: CancelUpdateDownload,
) -> Result<()> {
    native.downloads.cancel(&request.request_id)
}
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    native: State<'_, Native>,
    request: Update,
) -> Result<UpdateView> {
    if !request.confirmed {
        return Err(fail("confirmation_required"));
    }
    if updates::compiled_trust().is_none() {
        return Ok(updates::disabled());
    }
    if native.service.paths.isolated {
        return Err(fail("integration_authorization_required"));
    }
    let _installation =
        orbit_core::update_installation::begin(&native.service, std::time::Duration::from_secs(15))
            .await?;
    let artifact = updates::verified_local_candidate(
        &native.service.http,
        &native.service.store,
        &request.version,
    )
    .await?;
    install_verified_candidate(&app, &native.service, artifact).await
}
async fn install_verified_candidate(
    app: &AppHandle,
    service: &Service,
    artifact: updates::VerifiedArtifact,
) -> Result<UpdateView> {
    #[cfg(target_os = "windows")]
    {
        // The NSIS package stamp is applied by the locked bundler. A standalone
        // development executable must never update an unrelated registered install.
        if !matches!(
            tauri::utils::platform::bundle_type(),
            Some(tauri::utils::config::BundleType::Nsis)
        ) {
            return Err(fail("update_installation_unsupported"));
        }
        let current = std::env::current_exe().map_err(|_| fail("update_install_failed"))?;
        updates::windows::launch(&service.store.root, &current, &artifact)?;
        service.stop_claude_mappings();
        app.cleanup_before_exit();
        // Like Tauri's Windows updater, exit only after CreateProcess succeeds.
        // Keep the maintenance and helper locks until the process actually exits.
        std::process::exit(0);
    }
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe().map_err(|_| fail("update_install_failed"))?;
        let current = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or_else(|| fail("update_bundle_invalid"))?;
        let parent = current.parent().ok_or_else(|| fail("invalid_path"))?;
        let staging = parent.join(format!(".orbit-update-{}", orbit_core::identity::uuid()));
        let bundle = updates::extract_macos_artifact(&artifact, &staging)?;
        let prepared = orbit_core::update_recovery::prepare_macos(
            &service.store,
            current,
            &bundle,
            &artifact,
        )?;
        prepared.swap()?;
        app.restart();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, service, artifact);
        Err(fail("platform_unsupported"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn configuration_work_yields_and_records_the_original_error() {
        let root =
            std::env::temp_dir().join(format!("orbit-command-{}", orbit_core::identity::uuid()));
        let store = Arc::new(orbit_core::store::Store::open(&root).unwrap());
        let paths = orbit_core::system::SystemPaths::isolated(&root).unwrap();
        let service = Service::new(store, Arc::new(orbit_core::vault::DeniedVault), paths).unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let entered = started.clone();
        let (release, waiting) = std::sync::mpsc::channel();
        let task = tokio::spawn(configuration_work(
            service.clone(),
            "preview_restore",
            move |_| {
                entered.notify_one();
                waiting
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .unwrap();
                Err::<(), _>(fail("configuration_conflict"))
            },
        ));
        started.notified().await;
        assert!(
            !task.is_finished(),
            "the async runtime must remain responsive while the worker is blocked"
        );
        release.send(()).unwrap();
        assert_eq!(
            task.await.unwrap().unwrap_err().code,
            "configuration_conflict"
        );
        configuration_work(service.clone(), "apply_client_config", move |_| {
            tauri::async_runtime::block_on(async {
                tokio::task::yield_now().await;
                Ok(())
            })
        })
        .await
        .unwrap();
        assert!(
            service
                .prepare_diagnostics()
                .unwrap()
                .text
                .contains("preview_restore: configuration_conflict")
        );
        assert!(
            service
                .prepare_diagnostics()
                .unwrap()
                .text
                .contains("apply_client_config: ok")
        );
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_commands_keep_async_results_and_closed_request_schema() {
        async fn preview_signature(
            native: State<'_, Native>,
            request: SwitchSnapshotRequest,
        ) -> Result<ConfigPreview> {
            preview_restore(native, request).await
        }
        async fn restore_signature(
            native: State<'_, Native>,
            request: Confirmation,
        ) -> Result<ConfigResult> {
            restore_client_config(native, request).await
        }
        let _ = (preview_signature, restore_signature);
        assert!(
            serde_json::from_value::<SwitchSnapshotRequest>(
                serde_json::json!({"backup_group_id":"retired-backup"})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<SwitchSnapshotRequest>(
                serde_json::json!({"snapshot_id":"synthetic-backup"})
            )
            .is_ok()
        );
        assert!(
            serde_json::from_value::<Confirmation>(
                serde_json::json!({"preview_id":"synthetic-preview","confirmed":true})
            )
            .is_ok()
        );
        assert!(
            serde_json::from_value::<SwitchSnapshotRequest>(
                serde_json::json!({"snapshot_id":"synthetic-backup","path":"/unexpected"})
            )
            .is_err()
        );
        assert!(serde_json::from_value::<Confirmation>(serde_json::json!({"preview_id":"synthetic-preview","confirmed":true,"path":"/unexpected"})).is_err());
        let coordinated = serde_json::from_value::<SwitchSnapshotRequest>(serde_json::json!({
            "snapshot_id":"synthetic-backup", "coordination":"claude_main_preferences_v1"
        }))
        .unwrap();
        assert_eq!(
            coordinated.coordination,
            Some(ClaudeRestoreCoordination::MainPreferencesV1)
        );
        for mode in [
            serde_json::Value::Null,
            serde_json::json!("automatic"),
            serde_json::json!(true),
            serde_json::json!({"path":"/unexpected"}),
            serde_json::json!({"claude_main_preferences_v1":null}),
        ] {
            assert!(
                serde_json::from_value::<SwitchSnapshotRequest>(
                    serde_json::json!({"snapshot_id":"synthetic-backup","coordination":mode})
                )
                .is_err()
            );
        }
        assert!(serde_json::from_value::<Confirmation>(serde_json::json!({"preview_id":"synthetic-preview","confirmed":true,"coordination":"claude_main_preferences_v1"})).is_err());
    }

    #[test]
    fn production_panel_login_empty_request_rejects_caller_selected_origin() {
        async fn typed_command(app: AppHandle, native: State<'_, Native>, request: Empty) {
            let _ = start_login(app, native, request).await;
        }
        let _ = typed_command;
        assert!(serde_json::from_value::<Empty>(serde_json::json!({})).is_ok());
        for input in [
            serde_json::json!({"panel_origin":"https://panel.example.test"}),
            serde_json::json!({"panel_origin":orbit_core::network::PRODUCTION_PANEL_ORIGIN}),
            serde_json::json!({"origin":"https://panel.example.test"}),
        ] {
            assert!(serde_json::from_value::<Empty>(input).is_err());
        }
    }
}

#[tauri::command]
pub async fn read_usage_summary(
    native: State<'_, Native>,
    request: orbit_core::usage::UsageQuery,
) -> Result<orbit_core::usage::UsageSummary> {
    native.service.read_usage_summary(&request).await
}
#[tauri::command]
pub async fn list_usage_records(
    native: State<'_, Native>,
    request: orbit_core::usage::UsageQuery,
) -> Result<orbit_core::usage::UsagePage> {
    native.service.list_usage_records(&request).await
}
