pub mod commands;
pub mod config;
pub mod core;
pub mod database;
pub mod platform;
pub mod proxy;
pub mod utils;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::app::get_app_meta,
            commands::app::get_platform_capabilities,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vectra application");
}
