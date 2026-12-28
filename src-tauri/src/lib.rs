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
use crate::database::{DataPaths, Database};
use crate::platform::create_default_secret_store;
use crate::proxy::process::CoreLogLine;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, RunEvent};

struct TauriEventSink {
    app: AppHandle,
}

impl CoreEventSink for TauriEventSink {
    fn emit_state(&self, state: &ConnectionStateSnapshot) {
        let _ = self.app.emit("vectra://state-changed", state);
    }

    fn emit_traffic(&self, traffic: &TrafficEventPayload) {
        let _ = self.app.emit("vectra://traffic", traffic);
    }

    fn emit_log(&self, log: &CoreLogLine) {
        let _ = self.app.emit("vectra://log", log);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_data_root = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("无法获取应用数据目录: {e}"))?;

            let paths = DataPaths::from_root(&app_data_root).map_err(|e| e.to_string())?;
            let db = Arc::new(Database::open(&paths.db_path).map_err(|e| e.to_string())?);
            let secrets: Arc<dyn platform::SecretStore> = Arc::from(create_default_secret_store());
            let config_manager = Arc::new(ConfigManager::new(
                Arc::clone(&db),
                paths.clone(),
                Arc::clone(&secrets),
                SubscriptionDownloader::default(),
            ));

            let sink: Arc<dyn CoreEventSink> = Arc::new(TauriEventSink {
                app: app.handle().clone(),
            });
            let proxy_core = ProxyCore::new(
                db,
                paths,
                secrets,
                Arc::clone(&config_manager),
                sink,
            );

            app.manage(config_manager);
            app.manage(proxy_core);
            Ok(())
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
            commands::settings::export_settings_file,
            commands::settings::import_settings_file,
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
        ])
        .build(tauri::generate_context!())
        .expect("error while building Vectra application");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            if let Some(core) = app_handle.try_state::<Arc<ProxyCore>>() {
                core.shutdown_sync();
            }
        }
    });
}
