#[macro_use]
mod errors;
mod backup;
mod captions;
mod cleanup;
mod compress;
mod db;
mod hls;
mod pair;
mod platform;
mod playlists;
mod plugins;
mod scanner;
mod server;
mod updater;
mod utils;

use std::sync::Mutex;
use tauri::Manager;

pub fn run() {
    server::start_server();
    let builder = tauri::Builder::default();
    // First of all plugins: a second copy only brings the first one's window up
    // and ends. Two running copies would clean up each other's unfinished work.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }));
    builder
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
            if let Some(v) = db::setting(&conn, plugins::providers::SEARCH_LIMIT_KEY) {
                plugins::providers::set_search_limit(&v);
            }
            if let Some(v) = db::setting(&conn, plugins::UI_LANG_KEY) {
                plugins::set_ui_language(&v);
            }
            // Details of online videos nothing refers to any more.
            if let Err(e) = db::prune_old_online_meta(&conn) {
                eprintln!("[db] pruning online video details failed: {e}");
            }
            cleanup::compact_db(&conn);
            app.manage(db::DbState(Mutex::new(conn)));
            plugins::clear_cookie_files(app.handle());
            plugins::prepare_engine_temp(app.handle());
            compress::reconcile_jobs(app.handle());
            cleanup::run(app.handle());
            backup::keep_backups(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // A source's sign-in window: closing it leaves the app running.
            _ if window.label() != "main" => {}
            // Nor does such a window keep the app running.
            tauri::WindowEvent::Destroyed => {
                plugins::close_sign_in_popups();
                window.app_handle().exit(0);
            }
            tauri::WindowEvent::CloseRequested { .. } => {
                compress::kill_active_ffmpeg_on_exit();
                let _ = plugins::cancel_download(None);
            }
            tauri::WindowEvent::Resized(_) => {
                platform::webview_memory::on_window_resized(window);
                #[cfg(desktop)]
                platform::mini_window::on_window_shown(window);
                #[cfg(windows)]
                platform::window_corners::follow(window);
            }
            // Not every system resizes a window that comes back.
            #[cfg(desktop)]
            tauri::WindowEvent::Focused(true) => platform::mini_window::on_window_shown(window),
            #[cfg(windows)]
            tauri::WindowEvent::Moved(_) => platform::window_corners::follow(window),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            platform::get_capabilities,
            #[cfg(desktop)]
            platform::mini_window::set_mini_window,
            #[cfg(windows)]
            platform::window_corners::set_window_corner,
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
            pair::show_pairing_code,
            pair::read_pairing_code,
            pair::join_pairing,
            pair::accept_pairing,
            pair::stop_pairing,
            backup::export_backup,
            backup::read_backup,
            backup::restore_backup,
            backup::backup_schedule,
            backup::set_backup_schedule,
            playlists::list_playlists,
            playlists::create_playlist,
            playlists::rename_playlist,
            playlists::delete_playlist,
            playlists::add_to_playlist,
            playlists::remove_from_playlist,
            playlists::move_playlist,
            playlists::move_in_playlist,
            server::stream_url,
            server::thumb_url,
            server::remote_proxy_url,
            server::subtitle_url,
            compress::list_jobs,
            compress::start_compress,
            compress::pause_compress,
            compress::resume_compress,
            compress::cancel_compress,
            captions::start_captions,
            captions::captions_at,
            captions::stop_captions,
            captions::captions_sound,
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
            plugins::search_suggestions,
            plugins::plugin_recommendations,
            plugins::hide_recommendation,
            plugins::unhide_recommendation,
            plugins::list_hidden_recommendations,
            plugins::plugin_related,
            plugins::plugin_collection,
            plugins::plugin_link_kind,
            plugins::follow_collection,
            plugins::unfollow_collection,
            plugins::list_follows,
            plugins::mark_follows_seen,
            plugins::check_follows,
            plugins::plugin_search_collections,
            plugins::plugin_resolve,
            plugins::plugin_download,
            plugins::cancel_download,
            plugins::logs::plugin_logs,
            plugins::logs::clear_plugin_logs,
            plugins::plugin_account,
            plugins::plugin_sign_in,
            plugins::plugin_cancel_sign_in,
            plugins::plugin_sign_out,
            plugins::plugin_check_browser,
            plugins::settings::plugin_settings,
            plugins::settings::set_plugin_settings,
            plugins::open_external_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
