import assert from "node:assert/strict";
import { test } from "node:test";

import type {
  ChannelSummaryDto,
  IptvApi,
  RefreshResultDto,
  SourceConnectionDto,
  SourceInputDto,
  SourceSummaryDto,
  SyncStateChangedDto,
} from "../api/iptv.ts";
import { LiveTvController } from "./controller.ts";
import { ALL_CHANNELS_KEY, OTHER_KEY } from "./model.ts";

function source(id: string, name: string, overrides: Partial<SourceSummaryDto> = {}): SourceSummaryDto {
  return {
    id,
    name,
    source_type: "m3u",
    url: `http://${id}.example/list.m3u`,
    last_sync_at: "2026-09-05T11:50:00Z",
    sync_state: { status: "idle" },
    ...overrides,
  };
}

function channel(sourceId: string, id: string, name: string, group: string | null): ChannelSummaryDto {
  return { id, source_id: sourceId, external_id: null, name, logo_url: null, group_name: group };
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve(value: T): void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

class FakeApi implements IptvApi {
  sources: SourceSummaryDto[] = [];
  channels = new Map<string, ChannelSummaryDto[]>();
  calls: string[] = [];
  emit: ((event: SyncStateChangedDto) => void) | null = null;
  failChannels = false;

  listSources(): Promise<SourceSummaryDto[]> {
    this.calls.push("listSources");
    return Promise.resolve(this.sources);
  }

  listChannels(sourceId: string): Promise<ChannelSummaryDto[]> {
    this.calls.push(`listChannels:${sourceId}`);
    if (this.failChannels) return Promise.reject({ kind: "database", message: "boom" });
    const pending = this.pendingChannels.get(sourceId);
    if (pending) return pending.promise;
    return Promise.resolve(this.channels.get(sourceId) ?? []);
  }

  getSourceConnection(): Promise<SourceConnectionDto> {
    throw new Error("not used");
  }

  createSource(): Promise<SourceSummaryDto> {
    throw new Error("not used");
  }

  updateSource(_sourceId: string, _input: SourceInputDto): Promise<SourceSummaryDto> {
    throw new Error("not used");
  }

  deleteSource(): Promise<void> {
    throw new Error("not used");
  }

  /** Mirrors the backend: it emits Refreshing and Success before the command resolves. */
  refreshSource(sourceId: string): Promise<RefreshResultDto> {
    this.calls.push(`refreshSource:${sourceId}`);
    const result = { channel_count: 1, last_sync_at: "2026-09-05T12:00:00Z" };
    this.emit?.({ source_id: sourceId, state: { status: "refreshing" } });
    this.emit?.({
      source_id: sourceId,
      state: { status: "success", channel_count: result.channel_count, last_sync_at: result.last_sync_at },
    });
    return Promise.resolve(result);
  }

  pendingChannels: Map<string, Deferred<ChannelSummaryDto[]>> = new Map();

  onSyncStateChanged(handler: (event: SyncStateChangedDto) => void): Promise<() => void> {
    this.emit = handler;
    return Promise.resolve(() => {
      this.emit = null;
    });
  }

  /** Calls that would reach a provider or a stream. Must stay empty in every test. */
  providerCalls(): string[] {
    return this.calls.filter((call) => !/^(listSources|listChannels:|refreshSource:)/.test(call));
  }
}

async function ready(api: FakeApi): Promise<LiveTvController> {
  const controller = new LiveTvController(api);
  await controller.listenToSyncEvents();
  await controller.load();
  return controller;
}

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

const NEWS_AND_SPORTS = [
  channel("a", "c1", "BBC One", "News"),
  channel("a", "c2", "Sky Sports", "Sports"),
  channel("a", "c3", "CNN", "News"),
  channel("a", "c4", "Unknown", null),
];

test("no sources: empty state and no channel read", async () => {
  const api = new FakeApi();
  const controller = await ready(api);

  const state = controller.getState();
  assert.strictEqual(state.status, "ready");
  assert.deepStrictEqual(state.sources, []);
  assert.strictEqual(state.selectedSourceId, null);
  assert.strictEqual(state.channelsStatus, "idle");
  assert.strictEqual(api.calls.some((call) => call.startsWith("listChannels")), false);
});

test("one source is selected automatically and its cached channels load", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  const state = controller.getState();
  assert.strictEqual(state.selectedSourceId, "a");
  assert.strictEqual(state.channelsStatus, "ready");
  assert.strictEqual(state.channels.length, 4);
  assert.strictEqual(state.visibleChannels.length, 4);
  assert.strictEqual(state.selectedCategory, ALL_CHANNELS_KEY);
  assert.deepStrictEqual(api.calls, ["listSources", "listChannels:a"]);
});

test("multiple sources: first is selected and switching loads the other cache", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home"), source("b", "Backup")];
  api.channels.set("a", NEWS_AND_SPORTS);
  api.channels.set("b", [channel("b", "z1", "Zeta", "Kids")]);
  const controller = await ready(api);
  controller.selectCategory("News");
  controller.selectChannel("c1");

  await controller.selectSource("b");

  const state = controller.getState();
  assert.strictEqual(state.selectedSourceId, "b");
  assert.deepStrictEqual(
    state.channels.map((entry) => entry.name),
    ["Zeta"],
  );
  assert.deepStrictEqual(
    state.categories.map((category) => category.label),
    ["All Channels", "Kids"],
  );
  assert.strictEqual(state.selectedCategory, ALL_CHANNELS_KEY);
  assert.strictEqual(state.selectedChannelId, null);
  assert.deepStrictEqual(api.calls, ["listSources", "listChannels:a", "listChannels:b"]);
});

test("selecting an unknown or current source is a no-op", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  const controller = await ready(api);

  await controller.selectSource("a");
  await controller.selectSource("missing");

  assert.strictEqual(controller.getState().selectedSourceId, "a");
  assert.deepStrictEqual(api.calls, ["listSources", "listChannels:a"]);
});

test("categories derive from group_name with counts and local filtering", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  assert.deepStrictEqual(controller.getState().categories, [
    { key: ALL_CHANNELS_KEY, label: "All Channels", count: 4 },
    { key: "News", label: "News", count: 2 },
    { key: "Sports", label: "Sports", count: 1 },
    { key: OTHER_KEY, label: "Other", count: 1 },
  ]);

  controller.selectCategory("News");
  assert.deepStrictEqual(
    controller.getState().visibleChannels.map((entry) => entry.name),
    ["BBC One", "CNN"],
  );
  controller.selectCategory(OTHER_KEY);
  assert.deepStrictEqual(
    controller.getState().visibleChannels.map((entry) => entry.name),
    ["Unknown"],
  );
  controller.selectCategory("Nope");
  assert.strictEqual(controller.getState().selectedCategory, OTHER_KEY);
  assert.deepStrictEqual(api.calls, ["listSources", "listChannels:a"]);
});

test("selecting a channel updates state and never touches a stream", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  controller.selectChannel("c2");

  assert.strictEqual(controller.getState().selectedChannelId, "c2");
  assert.strictEqual(controller.selectedChannel()?.name, "Sky Sports");
  controller.selectChannel("missing");
  assert.strictEqual(controller.getState().selectedChannelId, "c2");
  assert.deepStrictEqual(api.providerCalls(), []);
});

test("sync completion reloads cached channels and preserves category and selection", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);
  controller.selectCategory("News");
  controller.selectChannel("c3");

  api.channels.set("a", [...NEWS_AND_SPORTS, channel("a", "c5", "Al Jazeera", "News")]);
  api.emit?.({
    source_id: "a",
    state: { status: "success", channel_count: 5, last_sync_at: "2026-09-05T12:05:00Z" },
  });
  await settle();

  const state = controller.getState();
  assert.strictEqual(state.channels.length, 5);
  assert.strictEqual(state.categories.find((category) => category.key === "News")?.count, 3);
  assert.strictEqual(state.selectedCategory, "News");
  assert.strictEqual(state.selectedChannelId, "c3");
  assert.strictEqual(state.visibleChannels.length, 3);
  assert.strictEqual(state.sources[0].lastSyncAt?.toISOString(), "2026-09-05T12:05:00.000Z");
});

test("sync events for other sources only update their status", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home"), source("b", "Backup")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  api.emit?.({ source_id: "b", state: { status: "refreshing" } });
  api.emit?.({
    source_id: "b",
    state: { status: "success", channel_count: 1, last_sync_at: "2026-09-05T12:05:00Z" },
  });
  await settle();

  assert.deepStrictEqual(api.calls, ["listSources", "listChannels:a"]);
  assert.strictEqual(controller.getState().sources[1].syncState.status, "success");
});

test("removed channel after sync clears the selection safely", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);
  controller.selectChannel("c4");

  api.channels.set("a", NEWS_AND_SPORTS.slice(0, 3));
  api.emit?.({
    source_id: "a",
    state: { status: "success", channel_count: 3, last_sync_at: "2026-09-05T12:05:00Z" },
  });
  await settle();

  const state = controller.getState();
  assert.strictEqual(state.selectedChannelId, null);
  assert.strictEqual(controller.selectedChannel(), undefined);
  assert.strictEqual(state.channelsStatus, "ready");
  assert.strictEqual(state.channels.length, 3);
});

test("removed category after sync falls back to All Channels", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);
  controller.selectCategory("Sports");

  api.channels.set("a", NEWS_AND_SPORTS.filter((entry) => entry.group_name !== "Sports"));
  api.emit?.({
    source_id: "a",
    state: { status: "success", channel_count: 3, last_sync_at: "2026-09-05T12:05:00Z" },
  });
  await settle();

  const state = controller.getState();
  assert.strictEqual(state.selectedCategory, ALL_CHANNELS_KEY);
  assert.strictEqual(state.visibleChannels.length, 3);
  assert.strictEqual(state.categories.some((category) => category.key === "Sports"), false);
});

test("reloading sources keeps the active source and its selection", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home"), source("b", "Backup")];
  api.channels.set("a", NEWS_AND_SPORTS);
  api.channels.set("b", [channel("b", "z1", "Zeta", null)]);
  const controller = await ready(api);
  await controller.selectSource("b");
  controller.selectChannel("z1");

  api.sources = [source("b", "Backup renamed"), source("c", "New")];
  await controller.load();

  const state = controller.getState();
  assert.strictEqual(state.selectedSourceId, "b");
  assert.strictEqual(state.selectedChannelId, "z1");
  assert.strictEqual(state.sources[0].name, "Backup renamed");
});

test("deleted active source falls back to the first remaining source", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home"), source("b", "Backup")];
  api.channels.set("b", [channel("b", "z1", "Zeta", null)]);
  const controller = await ready(api);

  api.sources = [source("b", "Backup")];
  await controller.load();

  assert.strictEqual(controller.getState().selectedSourceId, "b");
  assert.strictEqual(controller.getState().channels.length, 1);
});

test("channel read failure is reported safely and the screen stays usable", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.failChannels = true;
  const controller = await ready(api);

  const state = controller.getState();
  assert.strictEqual(state.status, "ready");
  assert.strictEqual(state.channelsStatus, "error");
  assert.strictEqual(state.channelsError, "Vela could not save this source.");
  assert.strictEqual(state.channelsError?.includes("boom"), false);
});

test("manual refresh reloads the cache exactly once per completed sync", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  await controller.refreshActiveSource();
  await settle();

  assert.deepStrictEqual(
    api.calls.filter((call) => call.startsWith("refreshSource")),
    ["refreshSource:a"],
  );
  assert.strictEqual(controller.getState().sources[0].syncState.status, "success");
  // Initial load plus one reload, even though the backend event and the command
  // result both announce the same successful sync.
  assert.strictEqual(api.calls.filter((call) => call === "listChannels:a").length, 2);
});

test("switching source while a channel read is pending discards the stale result", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home"), source("b", "Backup")];
  api.channels.set("b", [channel("b", "z1", "Zeta", "Kids")]);
  const pendingA = deferred<ChannelSummaryDto[]>();
  api.pendingChannels.set("a", pendingA);
  const controller = new LiveTvController(api);
  await controller.listenToSyncEvents();

  const loading = controller.load();
  await settle();
  assert.strictEqual(controller.getState().channelsStatus, "loading");
  await controller.selectSource("b");
  pendingA.resolve(NEWS_AND_SPORTS);
  await loading;

  const state = controller.getState();
  assert.strictEqual(state.selectedSourceId, "b");
  assert.deepStrictEqual(
    state.channels.map((entry) => entry.name),
    ["Zeta"],
  );
  assert.strictEqual(state.channelsStatus, "ready");
});

test("a sync completing during a slow load does not leave stale channels", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  const first = deferred<ChannelSummaryDto[]>();
  api.pendingChannels.set("a", first);
  const controller = new LiveTvController(api);
  await controller.listenToSyncEvents();
  const loading = controller.load();
  await settle();

  api.pendingChannels.delete("a");
  api.channels.set("a", [...NEWS_AND_SPORTS, channel("a", "c5", "Al Jazeera", "News")]);
  api.emit?.({
    source_id: "a",
    state: { status: "success", channel_count: 5, last_sync_at: "2026-09-05T12:05:00Z" },
  });
  await settle();
  first.resolve(NEWS_AND_SPORTS);
  await loading;
  await settle();

  assert.strictEqual(controller.getState().channels.length, 5);
});

test("reloading sources keeps sync state that arrived while the snapshot was in flight", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  const controller = await ready(api);

  api.emit?.({ source_id: "a", state: { status: "refreshing" } });
  await controller.load();

  assert.deepStrictEqual(controller.getState().sources[0].syncState, { status: "refreshing" });
  assert.strictEqual(api.calls.filter((call) => call === "listChannels:a").length, 1);
});

test("showing the screen again does not re-read channels for the same source", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  await controller.load();
  await controller.load();

  assert.strictEqual(api.calls.filter((call) => call === "listSources").length, 3);
  assert.strictEqual(api.calls.filter((call) => call === "listChannels:a").length, 1);
});

test("large playlist: 24,000 channels load and filter", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Big")];
  const groups = ["News", "Sports", "Kids", "Movies", "Music", null];
  api.channels.set(
    "a",
    Array.from({ length: 24_000 }, (_, index) =>
      channel("a", `c${index}`, `Channel ${index}`, groups[index % groups.length]),
    ),
  );
  const controller = await ready(api);

  const state = controller.getState();
  assert.strictEqual(state.channels.length, 24_000);
  assert.strictEqual(state.categories.length, 7);
  assert.strictEqual(state.categories[0].count, 24_000);

  controller.selectCategory("Kids");
  assert.strictEqual(controller.getState().visibleChannels.length, 4_000);
  controller.selectChannel("c23999");
  assert.strictEqual(controller.selectedChannel()?.name, "Channel 23999");
});

function visibleNames(controller: LiveTvController): string[] {
  return controller.getState().visibleChannels.map((entry) => entry.name);
}

test("search narrows the selected category and clearing it restores the list", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  controller.search("n");
  assert.deepStrictEqual(visibleNames(controller), ["BBC One", "CNN", "Unknown"]);
  controller.selectCategory("News");
  assert.deepStrictEqual(visibleNames(controller), ["BBC One", "CNN"]);
  controller.search("cnn");
  assert.deepStrictEqual(visibleNames(controller), ["CNN"]);
  controller.search("");
  assert.deepStrictEqual(visibleNames(controller), ["BBC One", "CNN"]);
  assert.deepStrictEqual(api.calls, ["listSources", "listChannels:a"]);
});

test("search knows when the only matches are in other categories", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home")];
  api.channels.set("a", NEWS_AND_SPORTS);
  const controller = await ready(api);

  controller.selectCategory("News");
  controller.search("sky");
  assert.deepStrictEqual(visibleNames(controller), []);
  assert.strictEqual(controller.hasMatchesElsewhere(), true);

  controller.selectCategory(ALL_CHANNELS_KEY);
  assert.deepStrictEqual(visibleNames(controller), ["Sky Sports"]);
  assert.strictEqual(controller.hasMatchesElsewhere(), false);

  controller.search("nothing");
  assert.strictEqual(controller.hasMatchesElsewhere(), false);
});

test("the search survives a sync and a source change", async () => {
  const api = new FakeApi();
  api.sources = [source("a", "Home"), source("b", "Backup")];
  api.channels.set("a", NEWS_AND_SPORTS);
  api.channels.set("b", [channel("b", "z1", "Zeta", "Kids"), channel("b", "z2", "CNN Kids", "Kids")]);
  const controller = await ready(api);
  controller.search("cnn");

  api.channels.set("a", [...NEWS_AND_SPORTS, channel("a", "c5", "CNN International", "News")]);
  api.emit?.({
    source_id: "a",
    state: { status: "success", channel_count: 5, last_sync_at: "2026-09-05T12:05:00Z" },
  });
  await settle();
  assert.deepStrictEqual(visibleNames(controller), ["CNN", "CNN International"]);

  await controller.selectSource("b");
  assert.deepStrictEqual(visibleNames(controller), ["CNN Kids"]);
});
