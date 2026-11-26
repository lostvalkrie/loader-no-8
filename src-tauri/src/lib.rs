pub mod commands;
pub mod models;
pub mod utils;

use std::sync::Arc;
use tauri::Manager;
use commands::converter::{cancel_conversion, probe_local_files, start_conversion};
use commands::downloader::{cancel_download, fetch_url_metadata, start_download};
use utils::{check_dependencies, get_settings, init_resource_dir, open_folder, set_output_dir, ProcessManager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            if let Ok(resource_dir) = app.path().resource_dir() {
                init_resource_dir(resource_dir);
            }
            Ok(())
        })
        .manage(Arc::new(ProcessManager::new()))
        .invoke_handler(tauri::generate_handler![
            check_dependencies,
            get_settings,
            set_output_dir,
            open_folder,
            fetch_url_metadata,
            start_download,
            cancel_download,
            probe_local_files,
            start_conversion,
            cancel_conversion,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Loader №8 application");
}
