#[macro_use]
mod errors;
mod compress;
mod db;
mod platform;
mod plugins;
mod scanner;
mod server;
mod updater;
mod utils;

use std::sync::Mutex;
use tauri::Manager;

pub fn run() {
    server::start_server();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let db_file = db::db_path(app.handle());
            if let Some(parent) = db_file.parent() {
                let thumbs = parent.join("thumbs");
                let _ = std::fs::create_dir_all(&thumbs);
                server::set_thumbs_dir(thumbs);
            }
            let conn = db::init_db_at(&db_file).map_err(std::io::Error::other)?;
            if let Ok(v) = conn.query_row(
                "SELECT value FROM settings WHERE key=?1",
                [plugins::providers::SEARCH_LIMIT_KEY],
                |r| r.get::<_, String>(0),
            ) {
                plugins::providers::set_search_limit(&v);
            }
            if let Ok(v) = conn.query_row(
                "SELECT value FROM settings WHERE key=?1",
                [plugins::UI_LANG_KEY],
                |r| r.get::<_, String>(0),
            ) {
                plugins::set_ui_language(&v);
            }
            // Details of online videos nothing refers to any more.
            if let Err(e) = db::prune_old_online_meta(&conn) {
                eprintln!("[db] pruning online video details failed: {e}");
            }
            app.manage(db::DbState(Mutex::new(conn)));
            compress::reconcile_jobs(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { .. } => {
                compress::kill_active_ffmpeg_on_exit();
                let _ = plugins::cancel_download(None);
            }
            tauri::WindowEvent::Resized(_) => platform::webview_memory::on_window_resized(window),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            platform::get_capabilities,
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
            plugins::set_registry_url,
            plugins::auto_update_extensions,
            plugins::uninstall_marketplace_extension,
            plugins::plugin_engine_status,
            plugins::install_ytdlp_engine,
            updater::check_app_update,
            updater::install_app_update,
            plugins::update_ytdlp_engine,
            plugins::plugin_search,
            plugins::plugin_recommendations,
            plugins::hide_recommendation,
            plugins::unhide_recommendation,
            plugins::list_hidden_recommendations,
            plugins::plugin_related,
            plugins::plugin_collection,
            plugins::plugin_link_kind,
            plugins::plugin_search_collections,
            plugins::plugin_resolve,
            plugins::plugin_download,
            plugins::cancel_download,
            plugins::logs::plugin_logs,
            plugins::logs::clear_plugin_logs,
            plugins::settings::plugin_settings,
            plugins::settings::set_plugin_settings,
            plugins::open_external_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
