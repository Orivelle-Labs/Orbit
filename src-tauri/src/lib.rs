mod commands;
mod desktop;
mod image_drop;
mod menubar;
mod menubar_geometry;
#[cfg(all(target_os = "macos", feature = "native-acceptance"))]
mod native_acceptance;
mod startup;
use menubar::menubar_control;
#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
)))]
compile_error!("Orbit desktop supports only macOS arm64 and Windows x64.");
use commands::*;
use orbit_core::{
    error::fail,
    service::Service,
    store::Store,
    system::SystemPaths,
    updates::migration,
    vault::{DeniedVault, Vault},
};
use std::{path::PathBuf, sync::Arc};
use tauri::{Emitter, Manager};
#[cfg(feature = "system-integration")]
const BUNDLED_HELPER: &[u8] = include_bytes!(env!("ORBIT_BUNDLED_HELPER_FILE"));

fn prepare_native(
    app: tauri::AppHandle,
    root: PathBuf,
    home: Option<PathBuf>,
    authorized: bool,
) -> orbit_core::error::Result<Native> {
    let instance = orbit_core::runtime_lock::RuntimeLock::acquire(&root)
        .inspect_err(|error| eprintln!("Orbit runtime lock setup: {}", error.code))?;
    if authorized && let Err(blocked) = tauri::async_runtime::block_on(migration::preflight(&root))
    {
        app.manage(blocked);
        return Err(fail("startup_upgrade_blocked"));
    }
    let executable = std::env::current_exe().map_err(|_| fail("update_recovery_invalid"))?;
    let bundle = executable
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"));
    match orbit_core::update_recovery::boot_for_activation(
        &root,
        bundle,
        env!("CARGO_PKG_VERSION"),
        authorized,
    )? {
        orbit_core::update_recovery::BootDisposition::Ready => {}
        orbit_core::update_recovery::BootDisposition::RestartRequired => {
            // Recovery closed all DB handles and restored the old bundle.
            // Do not expose a Service from this already mapped new binary.
            return Err(fail("update_restart_required"));
        }
    }
    let store = Arc::new(
        if authorized {
            Store::open_for_startup(&root)
        } else {
            Store::open(&root)
        }
        .inspect_err(|error| eprintln!("Orbit data store setup: {}", error.code))?,
    );
    let paths = if authorized {
        SystemPaths::native(
            &root,
            home.as_deref()
                .ok_or_else(|| fail("local_storage_unavailable"))?,
        )?
    } else {
        SystemPaths::isolated(&root)?
    };
    #[cfg(windows)]
    orbit_core::updates::windows::cleanup(&root);
    let vault: Arc<dyn Vault> = Arc::new(DeniedVault);
    #[cfg(feature = "system-integration")]
    let (paths, vault, ready) = if authorized {
        let mut paths = paths;
        let hash = env!("ORBIT_BUNDLED_HELPER_SHA256");
        let activation = orbit_core::vault::DeviceVault::activate(&store, BUNDLED_HELPER, hash)?;
        if activation.ready {
            orbit_core::update_recovery::finish_activation(
                &store,
                bundle,
                env!("CARGO_PKG_VERSION"),
                hash,
            )?;
        }
        paths.helper_expected_sha256 = activation.helper_hash;
        (paths, activation.vault, activation.ready)
    } else {
        (paths, vault, false)
    };
    let service = Service::new(store, vault, paths)?;
    #[cfg(feature = "system-integration")]
    if authorized {
        migration::finish(&service.store, ready, env!("ORBIT_BUNDLED_HELPER_SHA256"))?;
    }
    Ok(Native {
        service,
        downloads: Default::default(),
        image_drops: Default::default(),
        _instance: instance,
    })
}
fn observe_native(app: &tauri::AppHandle, service: Arc<Service>) -> orbit_core::error::Result<()> {
    let activation = Arc::downgrade(&service);
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let Some(service) = activation.upgrade() else {
                break;
            };
            let _ = tauri::async_runtime::spawn_blocking(move || {
                service.reconcile_client_activations()
            })
            .await;
        }
    });
    let images = Arc::downgrade(&service);
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let Some(service) = images.upgrade() else {
                break;
            };
            let _ = service.reconcile_pending_images().await;
        }
    });
    let model_sync = Arc::downgrade(&service);
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let Some(service) = model_sync.upgrade() else {
                break;
            };
            let _ = service.synchronize_models().await;
        }
    });
    let handle = app.clone();
    service.observe(Arc::new(move |state| {
        desktop::update_tray(&handle, &state);
        let _ = handle.emit("orbit://state", state);
    }))?;
    let handle = app.clone();
    service.observe_authorization(Arc::new(move |event| {
        let _ = handle.emit("orbit://authorization", event);
    }))?;
    tauri::async_runtime::spawn(async move {
        let observer = service.clone();
        let runtime = tokio::runtime::Handle::current();
        let result = tauri::async_runtime::spawn_blocking(move || {
            let _runtime = runtime.enter();
            service.reconcile_claude_mappings()
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            let _ = observer.note_claude_mapping_unavailable();
        }
    });
    Ok(())
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            desktop::open_main(app);
        }))
        .manage(desktop::Lifecycle::default())
        .on_menu_event(desktop::menu_event)
        .register_uri_scheme_protocol("asset", |context, request| {
            let asset = if context.webview_label() == "main"
                && request.method() == tauri::http::Method::GET
                && request.uri().query().is_none()
            {
                context.app_handle().try_state::<Native>().and_then(|n| {
                    n.service
                        .read_preview_media_asset(request.uri().path())
                        .ok()
                })
            } else {
                None
            };
            tauri::http::Response::builder()
                .status(if asset.is_some() { 200 } else { 404 })
                .header(
                    "Content-Type",
                    asset.as_ref().map(|(_, mime)| *mime).unwrap_or("image/png"),
                )
                .header("Cache-Control", "no-store, max-age=0")
                .header("X-Content-Type-Options", "nosniff")
                .body(asset.map(|(bytes, _)| bytes).unwrap_or_default())
                .unwrap()
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let authorized = cfg!(feature = "system-integration");
            let root = if authorized {
                app.path().app_data_dir().map_err(|_| {
                    eprintln!("Orbit could not resolve the app data directory.");
                    fail("local_storage_unavailable")
                })?
            } else {
                let identifier = &app.config().identifier;
                let directory = if identifier == "io.orivelle.orbit" {
                    "gui".to_owned()
                } else {
                    format!("gui-{identifier}")
                };
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../runtime")
                    .join(directory)
            };
            let home = if authorized {
                Some(
                    app.path()
                        .home_dir()
                        .map_err(|_| fail("local_storage_unavailable"))?,
                )
            } else {
                None
            };
            // Both platforms may need a bounded network check before native
            // startup. Keep the UI responsive and the Service inaccessible.
            app.manage(startup::Startup::default());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let worker = handle.clone();
                let result = tauri::async_runtime::spawn_blocking(move || {
                    prepare_native(worker, root, home, authorized)
                })
                .await
                .map_err(|_| fail("state_unavailable"))
                .and_then(|result| result);
                let result = match result {
                    Ok(native) => {
                        let service = native.service.clone();
                        handle.manage(native);
                        observe_native(&handle, service)
                    }
                    Err(error) => Err(error),
                };
                handle.state::<startup::Startup>().finish(result);
            });
            desktop::launch_main(app)?;
            if let Err(error) = desktop::setup(app) {
                eprintln!("Orbit tray setup failed: {error}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            menubar_control,
            bootstrap,
            startup_upgrade,
            refresh_account,
            start_login,
            cancel_login,
            logout,
            select_node,
            list_api_keys,
            get_api_key,
            mutate_api_key,
            recover_api_key_operation,
            select_api_key,
            reveal_api_key,
            copy_api_key,
            list_models,
            read_usage_summary,
            list_usage_records,
            probe_nodes,
            cancel_node_probes,
            preview_client_config,
            discard_config_preview,
            apply_client_config,
            export_claude_import,
            preview_restore,
            restore_client_config,
            select_image_inputs,
            release_image_inputs,
            list_image_history,
            image_storage_usage,
            use_history_as_input,
            rename_history_image,
            refresh_image_inputs,
            create_image_task,
            cancel_image_task,
            retry_local_save,
            save_image_as,
            copy_image,
            delete_history,
            update_settings,
            prepare_diagnostics,
            export_diagnostics,
            check_update,
            download_update,
            cancel_update_download,
            install_update
        ])
        .on_window_event(|window, event| {
            #[cfg(all(target_os = "macos", feature = "native-acceptance"))]
            match event {
                tauri::WindowEvent::Focused(focused) => native_acceptance::record(
                    window.app_handle(),
                    &format!("{}:focused:{focused}", window.label()),
                ),
                tauri::WindowEvent::Resized(_) => native_acceptance::record(
                    window.app_handle(),
                    &format!("{}:resized", window.label()),
                ),
                _ => {}
            }
            match event {
                tauri::WindowEvent::Focused(false) if window.label() == menubar::LABEL => {
                    menubar::blur(window.app_handle());
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    if window.label() == menubar::LABEL {
                        api.prevent_close();
                        menubar::hide(window.app_handle());
                    }
                    if window.label() == "main" {
                        api.prevent_close();
                        desktop::close_main(window.app_handle());
                    }
                }
                tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. })
                    if window.label() == "main" && !paths.is_empty() =>
                {
                    if let Some(native) = window.try_state::<Native>()
                        && let Ok(Some(connection)) = native.service.image_drop_connection()
                        && let Ok(offer) = native.image_drops.offer(&connection, paths)
                    {
                        native.image_drops.expire_later();
                        let _ = window.emit("orbit://image-inputs", offer);
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("Orbit startup failed");
    app.run(|app, event| match event {
        tauri::RunEvent::Ready => desktop::ready(app),
        tauri::RunEvent::ExitRequested { code, api, .. } => {
            desktop::exit_requested(app, code, &api);
        }
        tauri::RunEvent::Exit => {
            #[cfg(target_os = "macos")]
            menubar::stop_watching_outside_clicks();
            if let Some(native) = app.try_state::<Native>() {
                native.service.release_image_drafts_on_exit();
                native.service.stop_claude_mappings();
            }
        }
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => desktop::open_main(app),
        _ => {}
    });
}
