pub mod commands;
pub mod config;
pub mod core;
pub mod database;
pub mod platform;
pub mod proxy;
pub mod utils;

use crate::config::downloader::SubscriptionDownloader;
use crate::config::manager::ConfigManager;
use crate::core::proxy_core::{
    ConnectionStateSnapshot, CoreEventSink, ProxyCore, TrafficEventPayload,
};
use crate::core::sub_updater::{
    AutoUpdateStatusSnapshot, ProfileUpdateEvent, SubUpdateEventSink, SubscriptionUpdateScheduler,
};
use crate::core::sysproxy_mgr::SystemProxyManager;
use crate::database::{DataPaths, Database};
use crate::platform::create_default_secret_store;
use crate::proxy::process::CoreLogLine;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

#[cfg(target_os = "windows")]
use crate::platform::windows::tray::{
    hide_main_window_to_tray, setup_system_tray, show_main_window, update_tray_for_state,
    UiVisibility,
};

struct TauriEventSink {
    app: AppHandle,
    #[cfg(target_os = "windows")]
    ui_visible: Arc<UiVisibility>,
}

impl CoreEventSink for TauriEventSink {
    fn emit_state(&self, state: &ConnectionStateSnapshot) {
        #[cfg(target_os = "windows")]
        update_tray_for_state(&self.app, state);
        let _ = self.app.emit("vectra://state-changed", state);
    }

    fn emit_traffic(&self, traffic: &TrafficEventPayload) {
        // Skip pushing 1Hz traffic telemetry to hidden WebView2 window to save CPU & RAM
        #[cfg(target_os = "windows")]
        if !self.ui_visible.is_visible() {
            return;
        }
        let _ = self.app.emit("vectra://traffic", traffic);
    }

    fn emit_log(&self, log: &CoreLogLine) {
        #[cfg(target_os = "windows")]
        if !self.ui_visible.is_visible() {
            return;
        }
        let _ = self.app.emit("vectra://log", log);
    }

    fn emit_delay_update(&self, snapshot: &crate::core::delay_tester::ProfileDelayTaskSnapshot) {
        let _ = self.app.emit("vectra://delay-update", snapshot);
    }

    fn emit_selection_changed(
        &self,
        snapshot: &crate::core::auto_selector::ProfileSelectionSnapshot,
    ) {
        let _ = self.app.emit("vectra://selection-changed", snapshot);
    }
}

struct TauriSubUpdateEventSink {
    app: AppHandle,
}

impl SubUpdateEventSink for TauriSubUpdateEventSink {
    fn emit_profile_update(&self, event: &ProfileUpdateEvent) {
        let _ = self.app.emit("vectra://profile-update", event);
    }

    fn emit_auto_update_status(&self, status: &AutoUpdateStatusSnapshot) {
        let _ = self.app.emit("vectra://auto-update-status", status);
    }
}

/// Standalone emergency recovery CLI (`Vectra.exe --restore-proxy`):
/// restores pre-Vectra Windows system proxy immediately without spinning up WebView2.
pub fn run_cli_restore_proxy() -> Result<(), String> {
    let app_data = std::env::var("APPDATA")
        .map(PathBuf::from)
        .map_err(|e| format!("无法读取 APPDATA 环境变量: {e}"))?;
    let root = app_data.join("app.vectra.proxy");
    let paths = DataPaths::with_bundled_core_dir(&root, DataPaths::detect_bundled_core_dir())
        .map_err(|e| e.to_string())?;
    let db = Arc::new(Database::open(&paths.db_path).map_err(|e| e.to_string())?);
    let mgr = SystemProxyManager::new(db);
    mgr.force_restore_manual().map_err(|e| e.to_string())?;
    Ok(())
}

/// Standalone installer/uninstaller cleanup CLI (`Vectra.exe --uninstall-cleanup`):
/// safely stops ONLY Vectra's own Mihomo process, restores Vectra-owned Windows system proxy
/// to its pre-Vectra snapshot, and removes Vectra's Wintun virtual adapter without touching
/// user subscriptions or database files.
pub fn run_cli_uninstall_cleanup() -> Result<(), String> {
    let app_data = std::env::var("APPDATA")
        .map(PathBuf::from)
        .map_err(|e| format!("无法读取 APPDATA 环境变量: {e}"))?;
    let root = app_data.join("app.vectra.proxy");
    if !root.exists() {
        return Ok(());
    }
    let paths = DataPaths::with_bundled_core_dir(&root, DataPaths::detect_bundled_core_dir())
        .map_err(|e| e.to_string())?;
    if paths.db_path.exists() {
        if let Ok(db) = Database::open(&paths.db_path) {
            let db = Arc::new(db);
            let proc_mgr = crate::proxy::process::MihomoProcessManager::new(Arc::clone(&db), paths);
            let _ = proc_mgr.cleanup_stale_process();
            let sp_mgr = SystemProxyManager::new(db);
            let _ = sp_mgr.disable_if_owned();
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = crate::platform::windows::tun::cleanup_stale_vectra_tun_phantom();
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let launch_silent = std::env::args().any(|a| a == "--silent");

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--silent"]),
        ));

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Wake and focus existing Vectra instance instead of spawning duplicate processes
            #[cfg(target_os = "windows")]
            show_main_window(app);
        }));
    }

    let app = builder
        .setup(move |app| {
            let app_data_root = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("无法获取应用数据目录: {e}"))?;

            let paths = DataPaths::with_bundled_core_dir(
                &app_data_root,
                DataPaths::detect_bundled_core_dir(),
            )
            .map_err(|e| e.to_string())?;
            let db = Arc::new(Database::open(&paths.db_path).map_err(|e| e.to_string())?);
            let secrets: Arc<dyn platform::SecretStore> = Arc::from(create_default_secret_store());
            let config_manager = Arc::new(ConfigManager::new(
                Arc::clone(&db),
                paths.clone(),
                Arc::clone(&secrets),
                SubscriptionDownloader::default(),
            ));

            #[cfg(target_os = "windows")]
            let ui_visible = Arc::new(UiVisibility::new(!launch_silent));
            #[cfg(target_os = "windows")]
            app.manage(Arc::clone(&ui_visible));

            let sink: Arc<dyn CoreEventSink> = Arc::new(TauriEventSink {
                app: app.handle().clone(),
                #[cfg(target_os = "windows")]
                ui_visible: Arc::clone(&ui_visible),
            });

            let proxy_core = ProxyCore::new(
                Arc::clone(&db),
                paths,
                secrets,
                Arc::clone(&config_manager),
                sink,
            );

            let sub_update_sink: Arc<dyn SubUpdateEventSink> = Arc::new(TauriSubUpdateEventSink {
                app: app.handle().clone(),
            });
            let sub_scheduler = SubscriptionUpdateScheduler::new(
                Arc::clone(&db),
                Arc::clone(&config_manager),
                Arc::clone(&proxy_core),
                sub_update_sink,
            );
            sub_scheduler.start();

            // Set up Windows System Tray
            #[cfg(target_os = "windows")]
            {
                let init_state = proxy_core.get_state();
                setup_system_tray(app.handle(), &init_state)?;
                if launch_silent {
                    hide_main_window_to_tray(app.handle());
                }
            }

            // Auto-connect on startup if user enabled `autoConnectOnStart`
            if let Ok(settings) = config_manager.get_settings() {
                if settings.auto_connect_on_start {
                    let core_for_auto = Arc::clone(&proxy_core);
                    tauri::async_runtime::spawn(async move {
                        let _ = core_for_auto.connect().await;
                    });
                }
            }

            app.manage(config_manager);
            app.manage(proxy_core);
            app.manage(sub_scheduler);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let close_to_tray = window
                    .app_handle()
                    .try_state::<Arc<ConfigManager>>()
                    .and_then(|mgr| mgr.get_settings().ok())
                    .map(|s| s.close_to_tray)
                    .unwrap_or(true);
                if close_to_tray {
                    api.prevent_close();
                    #[cfg(target_os = "windows")]
                    hide_main_window_to_tray(window.app_handle());
                }
            }
            WindowEvent::Resized(_) => {
                if window.is_minimized().unwrap_or(false) {
                    let min_to_tray = window
                        .app_handle()
                        .try_state::<Arc<ConfigManager>>()
                        .and_then(|mgr| mgr.get_settings().ok())
                        .map(|s| s.minimize_to_tray)
                        .unwrap_or(false);
                    if min_to_tray {
                        #[cfg(target_os = "windows")]
                        hide_main_window_to_tray(window.app_handle());
                    }
                }
            }
            WindowEvent::Focused(true) => {
                #[cfg(target_os = "windows")]
                if let Some(vis) = window.app_handle().try_state::<Arc<UiVisibility>>() {
                    vis.set_visible(true);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::get_app_meta,
            commands::app::get_platform_capabilities,
            commands::profiles::list_profiles,
            commands::profiles::add_remote_profile,
            commands::profiles::import_local_profile,
            commands::profiles::edit_profile,
            commands::profiles::update_profile,
            commands::profiles::update_all_profiles,
            commands::profiles::set_active_profile,
            commands::profiles::delete_profile,
            commands::profiles::get_profile_nodes_preview,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::settings::reset_settings,
            commands::settings::get_auto_update_status,
            commands::settings::export_settings_file,
            commands::settings::import_settings_file,
            commands::settings::export_full_backup_file,
            commands::settings::import_full_backup_file,
            commands::settings::get_data_dir,
            commands::settings::open_data_dir,
            commands::selections::get_proxy_selections,
            commands::selections::save_proxy_selection,
            commands::logs::list_operation_logs,
            commands::logs::clear_operation_logs,
            commands::core::get_core_install_info,
            commands::core::install_official_core,
            commands::core::install_local_core,
            commands::core::check_active_config,
            commands::core::connect_proxy,
            commands::core::disconnect_proxy,
            commands::core::restart_proxy,
            commands::core::get_connection_state,
            commands::core::get_traffic_snapshot,
            commands::core::get_live_proxy_groups,
            commands::core::select_live_proxy,
            commands::core::test_live_node_delay,
            commands::core::test_live_group_delays,
            commands::core::set_live_proxy_mode,
            commands::core::get_live_connections,
            commands::core::close_live_connection,
            commands::core::close_all_live_connections,
            commands::core::get_live_rules,
            commands::core::get_core_logs,
            commands::core::clear_core_logs,
            commands::core::get_delay_test_snapshots,
            commands::core::start_profile_delay_test,
            commands::core::test_profile_node_delay,
            commands::core::cancel_profile_delay_test,
            commands::core::get_selection_states,
            commands::core::set_selection_mode,
            commands::core::trigger_auto_select_now,
            commands::system::get_system_proxy_status,
            commands::system::set_system_proxy_enabled,
            commands::system::restore_system_proxy_manual,
            commands::system::get_autostart_enabled,
            commands::system::set_autostart_enabled,
            commands::system::get_tun_environment,
            commands::system::install_wintun_driver,
            commands::system::set_tun_mode_enabled,
            commands::system::relaunch_as_admin,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Vectra application");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            if let Some(scheduler) = app_handle.try_state::<Arc<SubscriptionUpdateScheduler>>() {
                scheduler.shutdown_sync();
            }
            if let Some(core) = app_handle.try_state::<Arc<ProxyCore>>() {
                core.shutdown_sync();
            }
        }
    });
}
