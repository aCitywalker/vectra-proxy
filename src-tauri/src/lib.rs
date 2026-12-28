pub mod commands;
pub mod config;
pub mod core;
pub mod database;
pub mod platform;
pub mod proxy;
pub mod utils;

use crate::config::downloader::SubscriptionDownloader;
use crate::config::manager::ConfigManager;
use crate::database::{DataPaths, Database};
use crate::platform::create_default_secret_store;
use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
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
                db,
                paths,
                secrets,
                SubscriptionDownloader::default(),
            ));

            app.manage(config_manager);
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vectra application");
}
