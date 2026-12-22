import assert from "node:assert/strict";
import { test } from "node:test";

import type { PlaybackApi, PlaybackStateDto, VideoBounds } from "../api/playback.ts";
import { PlaybackController, type PlaybackState } from "./controller.ts";

const ONE = { id: "one", name: "One" };
const TWO = { id: "two", name: "Two" };

class FakePlaybackApi implements PlaybackApi {
  calls: string[] = [];
  backendState: PlaybackStateDto = { status: "idle" };
  emit: (state: PlaybackStateDto) => void = () => {};
  playError: { kind: string; message: string } | null = null;
  /** While set, playChannel waits for it, as the backend does for a busy database. */
  playGate: Promise<void> | null = null;

  async playChannel(channelId: string): Promise<void> {
    this.calls.push(`play:${channelId}`);
    if (this.playGate) await this.playGate;
    this.calls.push(`done:${channelId}`);
    if (this.playError) throw this.playError;
  }

  stopPlayback(): Promise<void> {
    this.calls.push("stop");
    return Promise.resolve();
  }

  getPlaybackState(): Promise<PlaybackStateDto> {
    return Promise.resolve(this.backendState);
  }

  setVideoBounds(bounds: VideoBounds | null): Promise<void> {
    this.calls.push(`bounds:${bounds ? `${bounds.x},${bounds.y},${bounds.width},${bounds.height}` : "null"}`);
    return Promise.resolve();
  }

  isWindowFullscreen = false;

  volumeGate: Promise<void> = Promise.resolve();
  resize: () => void = () => {};

  setVolume(volume: number): Promise<void> {
    this.calls.push(`volume:${volume}`);
    return this.volumeGate;
  }

  onWindowResized(handler: () => void): Promise<() => void> {
    this.resize = handler;
    return Promise.resolve(() => {});
  }

  setFullscreen(isFullscreen: boolean): Promise<void> {
    this.calls.push(`fullscreen:${isFullscreen}`);
    return Promise.resolve();
  }

  isFullscreen(): Promise<boolean> {
    return Promise.resolve(this.isWindowFullscreen);
  }

  onPlaybackStateChanged(handler: (state: PlaybackStateDto) => void): Promise<() => void> {
    this.emit = handler;
    return Promise.resolve(() => {});
  }
}

async function setup(): Promise<{ api: FakePlaybackApi; controller: PlaybackController; states: PlaybackState[] }> {
  const api = new FakePlaybackApi();
  const controller = new PlaybackController(api);
  await controller.listen();
  api.calls = [];
  const states: PlaybackState[] = [];
  controller.subscribe((state) => states.push(state));
  return { api, controller, states };
}

/** Lets every pending promise callback run. */
function settle(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}

/** Makes playChannel hang until the returned function is called. */
function closeGate(api: FakePlaybackApi): () => void {
  let open = () => {};
  api.playGate = new Promise((resolve) => {
    open = resolve;
  });
  return () => open();
}

test("playing a channel goes from loading to playing", async () => {
  const { api, controller, states } = await setup();

  await controller.play(ONE);
  api.emit({ status: "playing", channel_id: "one" });

  assert.deepStrictEqual(states, [
    { status: "loading", channel: ONE },
    { status: "playing", channel: ONE },
  ]);
  assert.deepStrictEqual(api.calls, ["play:one", "done:one"]);
});

test("playing the active channel again does nothing, but a failed one is retried", async () => {
  const { api, controller } = await setup();

  await controller.play(ONE);
  await controller.play(ONE);
  assert.deepStrictEqual(api.calls, ["play:one", "done:one"]);

  api.emit({ status: "failed", channel_id: "one", reason: "unreachable" });
  await controller.play(ONE);
  assert.deepStrictEqual(api.calls, ["play:one", "done:one", "play:one", "done:one"]);
});

test("an interrupted channel stays active while the backend recovers it", async () => {
  const { api, controller } = await setup();

  await controller.play(ONE);
  api.emit({ status: "playing", channel_id: "one" });
  api.emit({ status: "reconnecting", channel_id: "one" });

  assert.deepStrictEqual(controller.getState(), { status: "reconnecting", channel: ONE });
  assert.strictEqual(controller.isActive("one"), true);
});

test("events of a replaced channel are ignored", async () => {
  const { api, controller } = await setup();

  await controller.play(ONE);
  await controller.play(TWO);
  api.emit({ status: "playing", channel_id: "one" });

  assert.deepStrictEqual(controller.getState(), { status: "loading", channel: TWO });
});

test("a late idle event does not cancel the next channel", async () => {
  const { api, controller } = await setup();

  await controller.play(ONE);
  await controller.stop();
  await controller.play(TWO);
  api.emit({ status: "idle" });

  assert.deepStrictEqual(controller.getState(), { status: "loading", channel: TWO });
});

test("stream failures are described without backend details", async () => {
  const { api, controller } = await setup();

  await controller.play(ONE);
  api.emit({ status: "failed", channel_id: "one", reason: "unsupported_format" });

  assert.deepStrictEqual(controller.getState(), {
    status: "failed",
    channel: ONE,
    message: "This channel uses a format Vela cannot play.",
  });
});

test("a rejected command fails the channel", async () => {
  const { api, controller } = await setup();
  api.playError = { kind: "channel_not_found", message: "channel not found" };

  await controller.play(ONE);

  assert.deepStrictEqual(controller.getState(), {
    status: "failed",
    channel: ONE,
    message: "This channel is no longer available. Refresh the source and try again.",
  });
});

test("stopping ignores later events and is not repeated", async () => {
  const { api, controller } = await setup();

  await controller.play(ONE);
  await controller.stop();
  await controller.stop();
  api.emit({ status: "playing", channel_id: "one" });

  assert.deepStrictEqual(controller.getState(), { status: "idle" });
  assert.deepStrictEqual(api.calls, ["play:one", "done:one", "stop"]);
});

test("stop waits for a slow play, so the channel never outlives it", async () => {
  const { api, controller } = await setup();
  const openGate = closeGate(api);

  const playing = controller.play(ONE);
  await Promise.resolve();
  const stopping = controller.stop();
  openGate();
  await Promise.all([playing, stopping]);

  assert.deepStrictEqual(api.calls, ["play:one", "done:one", "stop"]);
  assert.deepStrictEqual(controller.getState(), { status: "idle" });
});

test("switching quickly skips channels that were already replaced", async () => {
  const { api, controller } = await setup();
  const openGate = closeGate(api);

  const first = controller.play(ONE);
  await Promise.resolve();
  const others = [controller.play(TWO), controller.play({ id: "three", name: "Three" })];
  openGate();
  await Promise.all([first, ...others]);

  assert.deepStrictEqual(api.calls, ["play:one", "done:one", "play:three", "done:three"]);
});

test("video bounds are sent only when they change", async () => {
  const { api, controller } = await setup();
  const bounds = { x: 1, y: 2, width: 3, height: 4 };

  controller.setVideoBounds(null);
  controller.setVideoBounds(bounds);
  controller.setVideoBounds({ ...bounds });
  controller.setVideoBounds(null);

  assert.deepStrictEqual(api.calls, ["bounds:1,2,3,4", "bounds:null"]);
});

test("playback left over from a page reload is stopped", async () => {
  const api = new FakePlaybackApi();
  api.backendState = { status: "playing", channel_id: "one" };

  await new PlaybackController(api).listen();

  assert.deepStrictEqual(api.calls, ["volume:100", "bounds:null", "stop"]);
});

test("muting keeps the volume and changing it unmutes", async () => {
  const { api, controller } = await setup();

  controller.setVolume(40);
  await settle();
  controller.toggleMute();
  await settle();
  assert.deepStrictEqual(controller.getControls(), { volume: 40, isMuted: true, isFullscreen: false });
  controller.setVolume(60);
  await settle();

  assert.deepStrictEqual(controller.getControls(), { volume: 60, isMuted: false, isFullscreen: false });
  assert.deepStrictEqual(api.calls, ["volume:40", "volume:0", "volume:60"]);
});

test("while a volume change is pending only the latest one follows", async () => {
  const { api, controller } = await setup();
  let release = () => {};
  api.volumeGate = new Promise((resolve) => {
    release = resolve;
  });

  controller.setVolume(80);
  controller.setVolume(50);
  controller.setVolume(20);
  controller.toggleMute();
  release();
  await settle();

  assert.deepStrictEqual(api.calls, ["volume:80", "volume:0"]);
});

test("control changes do not notify playback listeners", async () => {
  const { controller, states } = await setup();

  controller.setVolume(40);

  assert.deepStrictEqual(states, []);
});

test("unmuting at zero volume becomes audible", async () => {
  const { api, controller } = await setup();

  controller.setVolume(0);
  await settle();
  controller.toggleMute();
  await settle();

  assert.deepStrictEqual(api.calls, ["volume:0", "volume:50"]);
});

test("fullscreen needs a channel and ends when playback stops", async () => {
  const { controller } = await setup();

  await controller.setFullscreen(true);
  assert.strictEqual(controller.getControls().isFullscreen, false);

  await controller.play(ONE);
  await controller.setFullscreen(true);
  assert.strictEqual(controller.getControls().isFullscreen, true);

  await controller.stop();
  assert.strictEqual(controller.getControls().isFullscreen, false);
});

test("leaving fullscreen through the system is followed, its transition is not", async () => {
  const { api, controller } = await setup();
  await controller.play(ONE);
  await controller.setFullscreen(true);

  api.resize();
  await settle();
  assert.strictEqual(controller.getControls().isFullscreen, true);

  api.isWindowFullscreen = true;
  api.resize();
  await settle();
  api.isWindowFullscreen = false;
  api.resize();
  await settle();
  assert.strictEqual(controller.getControls().isFullscreen, false);
});
