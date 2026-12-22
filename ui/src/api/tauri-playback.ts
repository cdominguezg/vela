import { invoke } from "@tauri-apps/api/core";
import { listen, TauriEvent } from "@tauri-apps/api/event";

import { PLAYBACK_STATE_CHANGED_EVENT, type PlaybackApi, type PlaybackStateDto } from "./playback.ts";

export function createTauriPlaybackApi(): PlaybackApi {
  return {
    playChannel: (channelId) => invoke<void>("play_channel", { channelId }),
    stopPlayback: () => invoke<void>("stop_playback"),
    getPlaybackState: () => invoke<PlaybackStateDto>("get_playback_state"),
    setVideoBounds: (bounds) => invoke<void>("set_video_bounds", { bounds }),
    setVolume: (volume) => invoke<void>("set_volume", { volume }),
    setFullscreen: (isFullscreen) => invoke<void>("set_fullscreen", { isFullscreen }),
    isFullscreen: () => invoke<boolean>("is_fullscreen"),
    onWindowResized: (handler) => listen(TauriEvent.WINDOW_RESIZED, () => handler()),
    onPlaybackStateChanged: (handler) =>
      listen<PlaybackStateDto>(PLAYBACK_STATE_CHANGED_EVENT, (event) => handler(event.payload)),
  };
}
