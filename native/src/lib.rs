mod commands;
pub mod db;
pub mod iptv;
mod logging;
pub mod playback;

use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::sync::Weak;

use tauri::{Emitter, Manager};
use time::OffsetDateTime;

use commands::iptv::{AppState, SYNC_STATE_CHANGED_EVENT};
use commands::playback::{SharedPlayback, PLAYBACK_STATE_CHANGED_EVENT};
use db::{Database, SystemKeyStore};
use iptv::sync::SourceSyncService;
use iptv::with_database;
use playback::{PlaybackService, PlaybackSession};

const DATABASE_FILE: &str = "vela.sqlite";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            logging::init(&app.path().app_log_dir()?);
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let database = Arc::new(Database::open(
                &data_dir.join(DATABASE_FILE),
                SystemKeyStore::new(&app.config().identifier),
            )?);

            let handle = app.handle().clone();
            let sync = Arc::new(SourceSyncService::new(
                Arc::clone(&database),
                move |change| {
                    if let Err(error) = handle.emit(SYNC_STATE_CHANGED_EVENT, &change) {
                        log::warn!("Cannot emit sync state event: {error}");
                    }
                },
            )?);
            app.manage(AppState {
                database: Arc::clone(&database),
                sync: Arc::clone(&sync),
            });

            app.manage(create_playback(app)?);

            // Cached data is available now; stale sources refresh in the background.
            tauri::async_runtime::spawn(async move {
                // Not during setup: the system may ask for permission to use the key.
                let protection = with_database(&database, Database::protect_stored_credentials);
                if let Err(error) = protection.await {
                    log::error!("Cannot protect stored credentials: {error}");
                }
                sync.refresh_stale_sources(OffsetDateTime::now_utc()).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::iptv::list_sources,
            commands::iptv::list_channels,
            commands::iptv::refresh_source,
            commands::iptv::refresh_all_sources,
            commands::iptv::get_source_connection,
            commands::iptv::create_source,
            commands::iptv::update_source,
            commands::iptv::delete_source,
            commands::playback::play_channel,
            commands::playback::stop_playback,
            commands::playback::get_playback_state,
            commands::playback::set_video_bounds,
            commands::playback::set_volume,
            commands::playback::set_fullscreen,
            commands::playback::is_fullscreen,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vela");
}

fn create_playback(app: &tauri::App) -> tauri::Result<SharedPlayback> {
    let handle = app.handle().clone();
    #[cfg(target_os = "macos")]
    let display = playback::display::DisplayWake::default();
    let session = PlaybackSession::new(move |state| {
        #[cfg(target_os = "macos")]
        display.set_active(state.is_active());
        if let Err(error) = handle.emit(PLAYBACK_STATE_CHANGED_EVENT, state) {
            log::warn!("Cannot emit playback state event: {error}");
        }
    });

    #[cfg(target_os = "macos")]
    {
        let window = app
            .get_webview_window("main")
            .ok_or(tauri::Error::WindowNotFound)?;
        let cache_dir = app.path().app_cache_dir()?;
        // The engine reports to the service that owns it.
        Ok(Arc::new_cyclic(|service: &Weak<PlaybackService>| {
            let service = service.clone();
            let engine = playback::mpv::MpvEngine::new(window, cache_dir, move |request, event| {
                if let Some(service) = service.upgrade() {
                    service.handle_event(request, event);
                }
            });
            PlaybackService::new(Box::new(engine), session)
        }))
    }
    #[cfg(not(target_os = "macos"))]
    Ok(Arc::new(PlaybackService::new(
        Box::new(playback::UnsupportedEngine),
        session,
    )))
}
