mod commands;
pub mod db;
pub mod iptv;

use std::sync::Arc;

use tauri::{Emitter, Manager};
use time::OffsetDateTime;

use commands::iptv::{AppState, SYNC_STATE_CHANGED_EVENT};
use db::Database;
use iptv::sync::SourceSyncService;

const DATABASE_FILE: &str = "vela.sqlite";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let database = Arc::new(Database::open(&data_dir.join(DATABASE_FILE))?);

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
                database,
                sync: Arc::clone(&sync),
            });

            // Cached data is available now; stale sources refresh in the background.
            tauri::async_runtime::spawn(async move {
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vela");
}
