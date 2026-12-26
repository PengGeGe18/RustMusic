mod commands;
mod crypto;
mod download;
mod history;
mod http;
mod lrc;
mod lyrics;
mod model;
mod settings;
mod sources;
mod util;

use commands::AppState;
use download::DownloadManager;
use tauri::Manager;
use tokio::sync::Mutex;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let new_dir = settings::data_dir();
            // 首次运行且旧版配置存在时沿用旧目录（settings.json / history.json 兼容）
            let dir = if !settings::settings_path(&new_dir).exists() {
                if let Some(legacy) = settings::legacy_data_dir() {
                    if settings::settings_path(&legacy).exists() {
                        legacy
                    } else {
                        new_dir
                    }
                } else {
                    new_dir
                }
            } else {
                new_dir
            };
            let loaded = settings::load(&dir);
            if let Some(home) = dirs::home_dir() {
                let _ = app.asset_protocol_scope().allow_directory(&home, true);
            }
            let _ = app.asset_protocol_scope().allow_directory(&dir, true);
            app.manage(AppState {
                data_dir: dir,
                settings: Mutex::new(loaded),
                downloads: DownloadManager::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_version,
            commands::get_sources,
            commands::search_source,
            commands::probe_rows,
            commands::filter_rows,
            commands::direct_url,
            commands::get_settings,
            commands::save_settings,
            commands::data_dir,
            commands::app_paths,
            commands::history_list,
            commands::history_append,
            commands::history_clear,
            commands::history_remove,
            commands::history_rename,
            commands::start_download,
            commands::pause_download,
            commands::resume_download,
            commands::cancel_download,
            commands::dl_pct,
            commands::migrate_tagged_lrc,
            commands::find_local,
            commands::resolve_locals,
            commands::list_downloaded,
            commands::delete_files,
            commands::reveal_in_folder,
            commands::open_folder,
            commands::ensure_dir,
            commands::open_url,
            commands::read_lyric,
            commands::load_lyric_for,
            commands::read_lyric_by_path,
            commands::rename_file,
            commands::promote_stream,
            commands::remove_partial,
            commands::organize_lyrics,
            commands::cache_info,
            commands::clear_cache,
            commands::copy_text,
            commands::build_label,
            commands::song_summary,
        ])
        .run(tauri::generate_context!())
        .expect("启动 RustMusic 失败");
}
