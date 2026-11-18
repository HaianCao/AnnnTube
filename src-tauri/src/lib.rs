mod compress;
mod db;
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
            let db_file = db::db_path(&app.handle());
            if let Some(parent) = db_file.parent() {
                let thumbs = parent.join("thumbs");
                let _ = std::fs::create_dir_all(&thumbs);
                server::set_thumbs_dir(thumbs);
            }
            let conn = db::init_db_at(&db_file)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            app.manage(db::DbState(Mutex::new(conn)));
            compress::reconcile_jobs(&app.handle());
            Ok(())
        })
        .on_window_event(|_window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                compress::kill_active_ffmpeg_on_exit();
            }
        })
        .invoke_handler(tauri::generate_handler![
            scanner::check_ffmpeg,
            scanner::scan_videos,
            scanner::storage_stats,
            scanner::clear_thumbs_cache,
            scanner::clear_work_cache,
            scanner::import_videos,
            scanner::delete_video,
            scanner::reveal_in_folder,
            db::save_progress,
            db::clear_progress,
            db::mark_watched,
            db::add_history,
            db::list_history,
            db::clear_history,
            db::get_progress,
            db::get_setting,
            db::set_setting,
            db::reset_database,
            db::app_paths,
            server::stream_url,
            server::thumb_url,
            compress::list_jobs,
            compress::start_compress,
            compress::pause_compress,
            compress::resume_compress,
            compress::cancel_compress,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
