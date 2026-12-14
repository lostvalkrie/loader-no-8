pub mod commands;
pub mod models;
pub mod utils;

use commands::converter::{cancel_conversion, probe_local_files, start_conversion};
use commands::downloader::{
    cancel_download, detect_cookie_browsers, fetch_url_metadata, fetch_youtube_picks,
    start_download,
};
use std::sync::Arc;
use tauri::Manager;
use utils::{
    check_dependencies, get_settings, init_app_dirs, open_folder, set_output_dir, update_yt_dlp,
    ProcessManager,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            init_app_dirs(
                app.path().resource_dir().ok(),
                app.path().app_local_data_dir().ok(),
            );
            Ok(())
        })
        .manage(Arc::new(ProcessManager::new()))
        .invoke_handler(tauri::generate_handler![
            check_dependencies,
            update_yt_dlp,
            get_settings,
            set_output_dir,
            open_folder,
            detect_cookie_browsers,
            fetch_url_metadata,
            fetch_youtube_picks,
            start_download,
            cancel_download,
            probe_local_files,
            start_conversion,
            cancel_conversion,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Loader №8 application");
}
