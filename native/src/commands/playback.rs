//! Thin Tauri commands over playback. Stream URLs never leave the backend: the
//! frontend names a channel and receives states.

use std::sync::Arc;

use tauri::{State, WebviewWindow};

use super::iptv::{AppState, CommandError};
use crate::iptv::{with_database, ChannelId, ChannelRepository, IptvError};
use crate::playback::{PlaybackService, PlaybackState, VideoBounds};

/// Emitted with the new `PlaybackState` whenever it changes.
pub const PLAYBACK_STATE_CHANGED_EVENT: &str = "playback://state-changed";

pub type SharedPlayback = Arc<PlaybackService>;

/// Starts playing a cached channel. Stream failures arrive as state changes.
#[tauri::command]
pub async fn play_channel(
    state: State<'_, AppState>,
    playback: State<'_, SharedPlayback>,
    channel_id: String,
) -> Result<(), CommandError> {
    let channel_id = ChannelId::from(channel_id);
    let channel = with_database(&state.database, move |database| {
        ChannelRepository::new(database).get_channel(&channel_id)
    })
    .await
    .and_then(|channel| channel.ok_or(IptvError::ChannelNotFound));
    let playback = Arc::clone(&playback);
    match channel {
        Ok(channel) => run_blocking(move || playback.play(&channel)).await,
        Err(error) => {
            // The user moved on from the previous channel, so it must not go on.
            run_blocking(move || playback.stop()).await?;
            Err(error.into())
        }
    }
}

#[tauri::command]
pub async fn stop_playback(playback: State<'_, SharedPlayback>) -> Result<(), CommandError> {
    let playback = Arc::clone(&playback);
    run_blocking(move || playback.stop()).await
}

#[tauri::command]
pub fn get_playback_state(playback: State<'_, SharedPlayback>) -> PlaybackState {
    playback.state()
}

/// Places the video behind the given area of the page, or hides it.
#[tauri::command]
pub fn set_video_bounds(playback: State<'_, SharedPlayback>, bounds: Option<VideoBounds>) {
    playback.set_video_bounds(bounds);
}

/// Sets the volume from 0 to 100.
#[tauri::command]
pub async fn set_volume(
    playback: State<'_, SharedPlayback>,
    volume: f64,
) -> Result<(), CommandError> {
    let playback = Arc::clone(&playback);
    run_blocking(move || playback.set_volume(volume)).await
}

#[tauri::command]
pub fn set_fullscreen(window: WebviewWindow, is_fullscreen: bool) -> Result<(), CommandError> {
    window.set_fullscreen(is_fullscreen).map_err(window_error)
}

/// The user can also leave fullscreen through the operating system.
#[tauri::command]
pub fn is_fullscreen(window: WebviewWindow) -> Result<bool, CommandError> {
    window.is_fullscreen().map_err(window_error)
}

fn window_error(error: tauri::Error) -> CommandError {
    IptvError::Unknown(format!("window error: {error}")).into()
}

/// The engine may wait for the main thread, so it must not run on it nor stall
/// the async runtime.
async fn run_blocking(task: impl FnOnce() + Send + 'static) -> Result<(), CommandError> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| IptvError::Unknown(format!("playback task failed: {error}")).into())
}
