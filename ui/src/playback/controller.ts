// State and actions of the player. The stream, its URL and the video itself stay
// in the backend; this module only knows which channel plays and how it is going.

import {
  PLAYBACK_FAILURES,
  type PlaybackApi,
  type PlaybackFailure,
  type PlaybackStateDto,
  type VideoBounds,
} from "../api/playback.ts";
import { describeError } from "../sources/format.ts";

export interface PlayableChannel {
  id: string;
  name: string;
}

export type PlaybackState =
  | { status: "idle" }
  | { status: "loading" | "playing" | "reconnecting"; channel: PlayableChannel }
  | { status: "failed"; channel: PlayableChannel; message: string };

/** Player settings, independent of what is playing. */
export interface PlayerControls {
  /** From 0 to 100. Kept while muted. */
  volume: number;
  isMuted: boolean;
  isFullscreen: boolean;
}

type Listener = (state: PlaybackState) => void;
type ControlsListener = (controls: PlayerControls) => void;

export class PlaybackController {
  private state: PlaybackState = { status: "idle" };
  private controls: PlayerControls = { volume: 100, isMuted: false, isFullscreen: false };
  /** The window reports fullscreen only once its transition has started. */
  private hasWindowEnteredFullscreen = false;
  private readonly listeners = new Set<Listener>();
  private readonly controlsListeners = new Set<ControlsListener>();
  private isSendingVolume = false;
  private sentVolume: number | null = null;
  private readonly api: PlaybackApi;
  private sentBounds = "null";
  private request = 0;
  private queue: Promise<void> = Promise.resolve();

  constructor(api: PlaybackApi) {
    this.api = api;
  }

  getState(): PlaybackState {
    return this.state;
  }

  getControls(): PlayerControls {
    return this.controls;
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  subscribeControls(listener: ControlsListener): () => void {
    this.controlsListeners.add(listener);
    return () => this.controlsListeners.delete(listener);
  }

  /** Follows backend events. Playback left over from before a page reload is
   * stopped, because this page has no player for it. */
  async listen(): Promise<() => void> {
    const unlistenState = await this.api.onPlaybackStateChanged((state) => this.handleEvent(state));
    const unlistenResize = await this.api.onWindowResized(() => void this.syncFullscreen());
    // The backend may keep the volume of before a page reload.
    await this.sendVolume();
    if ((await this.api.getPlaybackState()).status !== "idle") {
      await this.api.setVideoBounds(null);
      await this.api.stopPlayback();
    }
    return () => {
      unlistenState();
      unlistenResize();
    };
  }

  async play(channel: PlayableChannel): Promise<void> {
    if (this.isActive(channel.id)) return;
    this.update({ status: "loading", channel });
    await this.enqueue(
      () => this.api.playChannel(channel.id),
      (message) => this.update({ status: "failed", channel, message }),
    );
  }

  async stop(): Promise<void> {
    if (this.state.status === "idle") return;
    this.update({ status: "idle" });
    void this.setFullscreen(false);
    await this.enqueue(
      () => this.api.stopPlayback(),
      (message) => console.error("Cannot stop playback", message),
    );
  }

  /** Changing the volume also unmutes, unless it is lowered to zero. */
  setVolume(volume: number): void {
    const clamped = Math.min(100, Math.max(0, volume));
    this.updateControls({ volume: clamped, isMuted: clamped === 0 });
    void this.sendVolume();
  }

  toggleMute(): void {
    const isMuted = !this.controls.isMuted;
    // Unmuting at zero would stay silent.
    const volume = !isMuted && this.controls.volume === 0 ? 50 : this.controls.volume;
    this.updateControls({ volume, isMuted });
    void this.sendVolume();
  }

  async setFullscreen(isFullscreen: boolean): Promise<void> {
    if (isFullscreen === this.controls.isFullscreen) return;
    if (isFullscreen && this.state.status === "idle") return;
    this.hasWindowEnteredFullscreen = false;
    this.updateControls({ isFullscreen });
    try {
      await this.api.setFullscreen(isFullscreen);
    } catch (error) {
      console.error("Cannot change fullscreen", describeError(error).message);
      this.updateControls({ isFullscreen: false });
    }
  }

  /** Follows window size changes: the user may have left fullscreen through
   * the operating system. */
  private async syncFullscreen(): Promise<void> {
    if (!this.controls.isFullscreen) return;
    const isWindowFullscreen = await this.api.isFullscreen().catch(() => true);
    if (isWindowFullscreen) this.hasWindowEnteredFullscreen = true;
    else if (this.hasWindowEnteredFullscreen) this.updateControls({ isFullscreen: false });
  }

  /** Whether the channel is loading, playing or being recovered. A failed one can be retried. */
  isActive(channelId: string): boolean {
    return this.state.status !== "failed" && this.activeChannelId() === channelId;
  }

  /** Reports where the video goes; repeated bounds are not sent again. */
  setVideoBounds(bounds: VideoBounds | null): void {
    const signature = JSON.stringify(bounds);
    if (signature === this.sentBounds) return;
    this.sentBounds = signature;
    this.api.setVideoBounds(bounds).catch((error: unknown) => {
      console.error("Cannot place the video", describeError(error).message);
    });
  }

  /** Runs backend commands one at a time, because concurrent ones may finish in any
   * order. A command replaced by a newer one before its turn is skipped. */
  private enqueue(command: () => Promise<void>, onError: (message: string) => void): Promise<void> {
    const request = ++this.request;
    this.queue = this.queue.then(async () => {
      if (request !== this.request) return;
      try {
        await command();
      } catch (error) {
        if (request === this.request) onError(describeError(error).message);
      }
    });
    return this.queue;
  }

  private activeChannelId(): string | null {
    return this.state.status === "idle" ? null : this.state.channel.id;
  }

  /** Events of a channel that was already replaced or stopped are ignored. Idle is
   * skipped too: only this controller stops playback, and it knows already. */
  private handleEvent(event: PlaybackStateDto): void {
    if (event.status === "idle" || this.state.status === "idle") return;
    const { channel } = this.state;
    if (event.channel_id !== channel.id) return;
    if (event.status === "failed") {
      this.update({ status: "failed", channel, message: describePlaybackFailure(event.reason) });
    } else {
      this.update({ status: event.status, channel });
    }
  }

  /** One request at a time, then only the latest value: concurrent ones may be
   * applied in any order. */
  private async sendVolume(): Promise<void> {
    if (this.isSendingVolume) return;
    this.isSendingVolume = true;
    while (this.sentVolume !== this.audibleVolume()) {
      this.sentVolume = this.audibleVolume();
      try {
        await this.api.setVolume(this.sentVolume);
      } catch (error) {
        console.error("Cannot change the volume", describeError(error).message);
      }
    }
    this.isSendingVolume = false;
  }

  private audibleVolume(): number {
    return this.controls.isMuted ? 0 : this.controls.volume;
  }

  private updateControls(patch: Partial<PlayerControls>): void {
    this.controls = { ...this.controls, ...patch };
    for (const listener of this.controlsListeners) listener(this.controls);
  }

  private update(state: PlaybackState): void {
    this.state = state;
    for (const listener of this.listeners) listener(state);
  }
}

export function describePlaybackFailure(reason: PlaybackFailure): string {
  switch (reason) {
    case PLAYBACK_FAILURES.unreachable:
      return "This channel could not be opened. It may be offline or not available in your region.";
    case PLAYBACK_FAILURES.unsupportedFormat:
      return "This channel uses a format Vela cannot play.";
    case PLAYBACK_FAILURES.unsupportedUrl:
      return "This channel does not have a valid stream address.";
    case PLAYBACK_FAILURES.ended:
      return "The channel stopped sending video.";
    case PLAYBACK_FAILURES.engine:
      return "Vela could not start the player.";
  }
}
