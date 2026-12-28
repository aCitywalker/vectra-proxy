// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|a| a == "--restore-proxy") {
        if let Err(err) = vectra_lib::run_cli_restore_proxy() {
            eprintln!("Vectra proxy recovery failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    if std::env::args().any(|a| a == "--uninstall-cleanup") {
        if let Err(err) = vectra_lib::run_cli_uninstall_cleanup() {
            eprintln!("Vectra uninstall cleanup failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    vectra_lib::run()
}
