// Frontend boundary to the Rust playback commands and events. Stream URLs never
// cross it: the frontend names a channel and receives states.

export const PLAYBACK_FAILURES = {
  unsupportedUrl: "unsupported_url",
  unreachable: "unreachable",
  unsupportedFormat: "unsupported_format",
  ended: "ended",
  engine: "engine",
} as const;

export type PlaybackFailure = (typeof PLAYBACK_FAILURES)[keyof typeof PLAYBACK_FAILURES];

export type PlaybackStateDto =
  | { status: "idle" }
  | { status: "loading"; channel_id: string }
  | { status: "playing"; channel_id: string }
  | { status: "reconnecting"; channel_id: string }
  | { status: "failed"; channel_id: string; reason: PlaybackFailure };

/** Area for the native video view, in CSS pixels from the top left of the page. */
export interface VideoBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const PLAYBACK_STATE_CHANGED_EVENT = "playback://state-changed";

export interface PlaybackApi {
  playChannel(channelId: string): Promise<void>;
  stopPlayback(): Promise<void>;
  getPlaybackState(): Promise<PlaybackStateDto>;
  /** Places the native video behind the page, or hides it with null. */
  setVideoBounds(bounds: VideoBounds | null): Promise<void>;
  /** From 0 to 100. */
  setVolume(volume: number): Promise<void>;
  setFullscreen(isFullscreen: boolean): Promise<void>;
  isFullscreen(): Promise<boolean>;
  /** Also fires once a fullscreen transition has finished, unlike the DOM event. */
  onWindowResized(handler: () => void): Promise<() => void>;
  onPlaybackStateChanged(handler: (state: PlaybackStateDto) => void): Promise<() => void>;
}
