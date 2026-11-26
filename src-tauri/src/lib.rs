mod compress;
mod db;
mod plugins;
mod scanner;
mod server;
mod utils;

use std::sync::Mutex;
use tauri::Manager;

pub fn run() {
    server::start_server();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let db_file = db::db_path(app.handle());
            if let Some(parent) = db_file.parent() {
                let thumbs = parent.join("thumbs");
                let _ = std::fs::create_dir_all(&thumbs);
                server::set_thumbs_dir(thumbs);
            }
            let conn = db::init_db_at(&db_file).map_err(std::io::Error::other)?;
            app.manage(db::DbState(Mutex::new(conn)));
            compress::reconcile_jobs(app.handle());
            Ok(())
        })
        .on_window_event(|_window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                compress::kill_active_ffmpeg_on_exit();
                let _ = plugins::cancel_download();
            }
        })
        .invoke_handler(tauri::generate_handler![
            scanner::check_ffmpeg,
            scanner::scan_videos,
            scanner::storage_stats,
            scanner::clear_thumbs_cache,
            scanner::clear_work_cache,
            scanner::import_videos,
            scanner::import_subtitle,
            scanner::delete_video,
            scanner::reveal_in_folder,
            db::save_progress,
            db::clear_progress,
            db::mark_watched,
            db::add_history,
            db::list_history,
            db::upsert_media_meta,
            db::list_remote_media,
            db::clear_history,
            db::get_progress,
            db::get_setting,
            db::set_setting,
            db::reset_database,
            db::app_paths,
            server::stream_url,
            server::thumb_url,
            server::remote_proxy_url,
            server::subtitle_url,
            compress::list_jobs,
            compress::start_compress,
            compress::pause_compress,
            compress::resume_compress,
            compress::cancel_compress,
            plugins::list_plugins,
            plugins::set_plugin_enabled,
            plugins::fetch_marketplace_extensions,
            plugins::install_marketplace_extension,
            plugins::uninstall_marketplace_extension,
            plugins::plugin_engine_status,
            plugins::install_ytdlp_engine,
            plugins::update_ytdlp_engine,
            plugins::plugin_search,
            plugins::plugin_recommendations,
            plugins::plugin_resolve,
            plugins::plugin_download,
            plugins::cancel_download,
            plugins::open_external_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
