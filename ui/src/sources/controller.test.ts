import assert from "node:assert/strict";
import { test } from "node:test";

import type {
  ChannelSummaryDto,
  CommandErrorDto,
  IptvApi,
  RefreshResultDto,
  SourceConnectionDto,
  SourceInputDto,
  SourceSummaryDto,
  SyncStateChangedDto,
} from "../api/iptv.ts";
import { SourcesController } from "./controller.ts";

interface Deferred<T> {
  promise: Promise<T>;
  resolve(value: T): void;
  reject(error: unknown): void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function dto(overrides: Partial<SourceSummaryDto> = {}): SourceSummaryDto {
  return {
    id: "s1",
    name: "Home",
    source_type: "m3u",
    url: "http://host.example/list.m3u",
    last_sync_at: "2026-09-05T11:50:00Z",
    sync_state: { status: "idle" },
    ...overrides,
  };
}

function commandError(kind: CommandErrorDto["kind"]): CommandErrorDto {
  return { kind, message: `${kind} happened` };
}

/** In-memory API that records calls and lets tests script results. */
class FakeApi implements IptvApi {
  sources: SourceSummaryDto[] = [];
  connection: SourceConnectionDto = { url: "http://host.example/list.m3u", username: null };
  connectionResult: Deferred<SourceConnectionDto> | null = null;
  calls: string[] = [];
  createResult: Deferred<SourceSummaryDto> | null = null;
  updateResult: Deferred<SourceSummaryDto> | null = null;
  deleteResult: Deferred<void> | null = null;
  refreshResult: Deferred<RefreshResultDto> | null = null;
  createdInputs: SourceInputDto[] = [];
  updatedInputs: Array<{ sourceId: string; input: SourceInputDto }> = [];
  emit: ((event: SyncStateChangedDto) => void) | null = null;

  listSources(): Promise<SourceSummaryDto[]> {
    this.calls.push("listSources");
    return Promise.resolve(this.sources);
  }

  listChannels(sourceId: string): Promise<ChannelSummaryDto[]> {
    this.calls.push(`listChannels:${sourceId}`);
    return Promise.resolve([]);
  }

  getSourceConnection(sourceId: string): Promise<SourceConnectionDto> {
    this.calls.push(`getSourceConnection:${sourceId}`);
    return (this.connectionResult ?? deferredResolved(this.connection)).promise;
  }

  createSource(input: SourceInputDto): Promise<SourceSummaryDto> {
    this.calls.push("createSource");
    this.createdInputs.push(input);
    return (this.createResult ?? deferredResolved(dto({ id: "new", name: input.name }))).promise;
  }

  updateSource(sourceId: string, input: SourceInputDto): Promise<SourceSummaryDto> {
    this.calls.push("updateSource");
    this.updatedInputs.push({ sourceId, input });
    return (this.updateResult ?? deferredResolved(dto({ id: sourceId, name: input.name }))).promise;
  }

  deleteSource(sourceId: string): Promise<void> {
    this.calls.push(`deleteSource:${sourceId}`);
    return (this.deleteResult ?? deferredResolved(undefined)).promise;
  }

  refreshSource(sourceId: string): Promise<RefreshResultDto> {
    this.calls.push(`refreshSource:${sourceId}`);
    return (
      this.refreshResult ??
      deferredResolved({ channel_count: 5, last_sync_at: "2026-09-05T12:00:00Z" })
    ).promise;
  }

  onSyncStateChanged(handler: (event: SyncStateChangedDto) => void): Promise<() => void> {
    this.emit = handler;
    return Promise.resolve(() => {
      this.emit = null;
    });
  }
}

function deferredResolved<T>(value: T): Deferred<T> {
  const result = deferred<T>();
  result.resolve(value);
  return result;
}

async function ready(api: FakeApi): Promise<SourcesController> {
  const controller = new SourcesController(api);
  await controller.load();
  await controller.listenToSyncEvents();
  return controller;
}

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

test("empty state: no sources and the Add Source flow is available", async () => {
  const api = new FakeApi();
  const controller = await ready(api);

  assert.strictEqual(controller.getState().status, "ready");
  assert.deepStrictEqual(controller.getState().sources, []);

  controller.openAddDialog();
  assert.deepStrictEqual(controller.getState().dialog, { kind: "add", sourceType: null });
});

test("source list exposes name, type, last sync and sync state without credentials", async () => {
  const api = new FakeApi();
  api.sources = [
    dto({ id: "a", name: "Home", source_type: "xtream", url: "http://host.example/" }),
    dto({ id: "b", name: "Backup", sync_state: { status: "refreshing" }, last_sync_at: null }),
  ];
  const controller = await ready(api);

  const [home, backup] = controller.getState().sources;
  assert.strictEqual(home.name, "Home");
  assert.strictEqual(home.sourceType, "xtream");
  assert.strictEqual(home.lastSyncAt?.toISOString(), "2026-09-05T11:50:00.000Z");
  assert.deepStrictEqual(home.syncState, { status: "idle" });
  assert.deepStrictEqual(backup.syncState, { status: "refreshing" });
  assert.strictEqual(backup.lastSyncAt, null);
  assert.strictEqual(JSON.stringify(controller.getState()).includes("password"), false);
  assert.strictEqual(JSON.stringify(controller.getState()).includes("username"), false);
});

test("loading failure is reported without pretending there are no sources", async () => {
  const api = new FakeApi();
  api.listSources = () => Promise.reject(commandError("database"));
  const controller = new SourcesController(api);

  await controller.load();

  assert.strictEqual(controller.getState().status, "error");
  assert.strictEqual(controller.getState().loadError, "Vela could not save this source.");
});

test("adding an M3U source validates locally before calling the backend", async () => {
  const api = new FakeApi();
  const controller = await ready(api);
  controller.openAddDialog();
  controller.selectSourceType("m3u");

  await controller.submitSource({ name: "", url: "nope", username: "", password: "" });

  assert.deepStrictEqual(controller.getState().fieldErrors, {
    name: "Name is required",
    url: "Enter a valid http or https URL",
  });
  assert.strictEqual(api.calls.includes("createSource"), false);
  assert.strictEqual(controller.getState().dialog?.kind, "add");
});

test("adding a valid M3U source calls the backend, closes the dialog and lists it", async () => {
  const api = new FakeApi();
  const controller = await ready(api);
  controller.openAddDialog();
  controller.selectSourceType("m3u");

  await controller.submitSource({
    name: " Home ",
    url: "https://host.example/list.m3u8",
    username: "",
    password: "",
  });

  assert.deepStrictEqual(api.createdInputs, [
    { name: "Home", source_type: "m3u", url: "https://host.example/list.m3u8" },
  ]);
  assert.strictEqual(controller.getState().dialog, null);
  assert.strictEqual(controller.getState().isSubmitting, false);
  assert.deepStrictEqual(
    controller.getState().sources.map((source) => source.name),
    ["Home"],
  );
});

test("adding an Xtream source sends credentials once and never keeps them in state", async () => {
  const api = new FakeApi();
  const controller = await ready(api);
  controller.openAddDialog();
  controller.selectSourceType("xtream");

  await controller.submitSource({
    name: "Provider",
    url: "http://host.example:8080",
    username: "alice",
    password: "s3cret",
  });

  assert.deepStrictEqual(api.createdInputs, [
    {
      name: "Provider",
      source_type: "xtream",
      url: "http://host.example:8080",
      username: "alice",
      password: "s3cret",
    },
  ]);
  assert.strictEqual(JSON.stringify(controller.getState()).includes("s3cret"), false);
});

test("submission is disabled while the backend validates the source", async () => {
  const api = new FakeApi();
  api.createResult = deferred();
  const controller = await ready(api);
  controller.openAddDialog();
  controller.selectSourceType("m3u");
  const values = { name: "Home", url: "https://host.example/a.m3u", username: "", password: "" };

  const first = controller.submitSource(values);
  await settle();
  assert.strictEqual(controller.getState().isSubmitting, true);
  await controller.submitSource(values);
  controller.closeDialog();
  assert.strictEqual(controller.getState().dialog?.kind, "add");

  api.createResult.resolve(dto({ id: "new", name: "Home" }));
  await first;
  assert.strictEqual(api.calls.filter((call) => call === "createSource").length, 1);
  assert.strictEqual(controller.getState().dialog, null);
});

test("backend rejection keeps the dialog open with a safe message and creates nothing", async () => {
  const api = new FakeApi();
  api.createResult = deferred();
  api.createResult.reject(commandError("authentication"));
  const controller = await ready(api);
  controller.openAddDialog();
  controller.selectSourceType("xtream");

  await controller.submitSource({
    name: "Provider",
    url: "http://host.example",
    username: "alice",
    password: "wrong",
  });

  const state = controller.getState();
  assert.strictEqual(state.dialog?.kind, "add");
  assert.strictEqual(state.isSubmitting, false);
  assert.strictEqual(state.formError, "The username or password is not valid.");
  assert.deepStrictEqual(state.sources, []);
  assert.doesNotMatch(state.formError ?? "", /wrong/);
});

test("manual refresh calls the backend, shows Updating and ignores duplicate clicks", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  api.refreshResult = deferred();
  const controller = await ready(api);

  const refresh = controller.refreshSource("s1");
  await settle();
  assert.deepStrictEqual(controller.getState().sources[0].syncState, { status: "refreshing" });

  await controller.refreshSource("s1");
  assert.strictEqual(api.calls.filter((call) => call === "refreshSource:s1").length, 1);

  api.refreshResult.resolve({ channel_count: 7, last_sync_at: "2026-09-05T12:00:00Z" });
  await refresh;
  assert.strictEqual(controller.getState().sources[0].syncState.status, "success");
  assert.strictEqual(
    controller.getState().sources[0].lastSyncAt?.toISOString(),
    "2026-09-05T12:00:00.000Z",
  );
});

test("AlreadyRefreshing from the backend is benign and leaves the source updating", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  api.refreshResult = deferred();
  api.refreshResult.reject(commandError("already_refreshing"));
  const controller = await ready(api);

  await controller.refreshSource("s1");

  assert.deepStrictEqual(controller.getState().sources[0].syncState, { status: "refreshing" });
});

test("successful sync event updates the affected source only", async () => {
  const api = new FakeApi();
  api.sources = [dto({ id: "a", sync_state: { status: "refreshing" } }), dto({ id: "b", name: "Other" })];
  const controller = await ready(api);

  api.emit?.({
    source_id: "a",
    state: { status: "success", channel_count: 42, last_sync_at: "2026-09-05T12:05:00Z" },
  });

  const [a, b] = controller.getState().sources;
  assert.strictEqual(a.syncState.status, "success");
  assert.strictEqual(a.lastSyncAt?.toISOString(), "2026-09-05T12:05:00.000Z");
  assert.deepStrictEqual(b.syncState, { status: "idle" });
  assert.strictEqual(api.calls.filter((call) => call === "listSources").length, 1);
});

test("failed sync event keeps the source and its last sync, and surfaces the error", async () => {
  const api = new FakeApi();
  api.sources = [dto({ sync_state: { status: "refreshing" } })];
  const controller = await ready(api);

  api.emit?.({
    source_id: "s1",
    state: { status: "error", kind: "network", message: "network error: timeout" },
  });

  const [source] = controller.getState().sources;
  assert.strictEqual(controller.getState().sources.length, 1);
  assert.strictEqual(source.lastSyncAt?.toISOString(), "2026-09-05T11:50:00.000Z");
  assert.deepStrictEqual(source.syncState, {
    status: "error",
    kind: "network",
    message: "network error: timeout",
  });
});

test("opening the edit dialog loads connection details on demand", async () => {
  const api = new FakeApi();
  api.sources = [dto({ id: "s1", source_type: "m3u" })];
  api.connection = { url: "http://user:pw@host.example/get.php?type=m3u_plus", username: null };
  api.connectionResult = deferred();
  const controller = await ready(api);

  const opening = controller.openEditDialog("s1");
  await settle();
  assert.deepStrictEqual(controller.getState().dialog, { kind: "edit", sourceId: "s1", connection: null });
  await controller.submitSource({ name: "x", url: "http://a.example", username: "", password: "" });
  assert.strictEqual(api.calls.includes("updateSource"), false);

  api.connectionResult.resolve(api.connection);
  await opening;
  assert.deepStrictEqual(controller.getState().dialog, {
    kind: "edit",
    sourceId: "s1",
    connection: { url: "http://user:pw@host.example/get.php?type=m3u_plus", username: "" },
  });
  assert.deepStrictEqual(api.calls.filter((call) => call.startsWith("getSourceConnection")), [
    "getSourceConnection:s1",
  ]);

  controller.closeDialog();
  assert.strictEqual(JSON.stringify(controller.getState()).includes("user:pw"), false);
});

test("failing to load connection details keeps the dialog open with a safe error", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  api.connectionResult = deferred();
  api.connectionResult.reject(commandError("database"));
  const controller = await ready(api);

  await controller.openEditDialog("s1");

  assert.strictEqual(controller.getState().dialog?.kind, "edit");
  assert.strictEqual(controller.getState().formError, "Vela could not save this source.");
});

test("editing a source sends the update and replaces it in the list", async () => {
  const api = new FakeApi();
  api.sources = [dto({ source_type: "xtream", url: "http://host.example/" })];
  api.connection = { url: "http://host.example/", username: "alice" };
  const controller = await ready(api);
  await controller.openEditDialog("s1");

  await controller.submitSource({
    name: "Renamed",
    url: "http://host.example/",
    username: "alice",
    password: "",
  });

  assert.deepStrictEqual(api.updatedInputs, [
    {
      sourceId: "s1",
      input: { name: "Renamed", source_type: "xtream", url: "http://host.example/", username: "alice" },
    },
  ]);
  assert.strictEqual(controller.getState().dialog, null);
  assert.deepStrictEqual(
    controller.getState().sources.map((source) => source.name),
    ["Renamed"],
  );
});

test("rejected edit keeps the dialog open and the previous source untouched", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  api.updateResult = deferred();
  api.updateResult.reject(commandError("network"));
  const controller = await ready(api);
  await controller.openEditDialog("s1");

  await controller.submitSource({ name: "Home", url: "https://other.example/x.m3u", username: "", password: "" });

  assert.strictEqual(controller.getState().dialog?.kind, "edit");
  assert.match(controller.getState().formError ?? "", /Could not reach the server/);
  assert.strictEqual(controller.getState().sources[0].url, "http://host.example/list.m3u");
});

test("delete requires confirmation: cancel never calls the backend", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  const controller = await ready(api);

  controller.openDeleteDialog("s1");
  assert.deepStrictEqual(controller.getState().dialog, { kind: "delete", sourceId: "s1" });
  controller.closeDialog();

  assert.strictEqual(controller.getState().dialog, null);
  assert.strictEqual(api.calls.some((call) => call.startsWith("deleteSource")), false);
  assert.strictEqual(controller.getState().sources.length, 1);
});

test("confirming delete removes the source only after the backend succeeds", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  api.deleteResult = deferred();
  const controller = await ready(api);
  controller.openDeleteDialog("s1");

  const deletion = controller.confirmDelete();
  await settle();
  assert.strictEqual(controller.getState().sources.length, 1);
  assert.strictEqual(controller.getState().isSubmitting, true);

  api.deleteResult.resolve();
  await deletion;
  assert.deepStrictEqual(api.calls.filter((call) => call.startsWith("deleteSource")), ["deleteSource:s1"]);
  assert.deepStrictEqual(controller.getState().sources, []);
  assert.strictEqual(controller.getState().dialog, null);
});

test("failed delete keeps the source visible and shows a safe error", async () => {
  const api = new FakeApi();
  api.sources = [dto()];
  api.deleteResult = deferred();
  api.deleteResult.reject(commandError("already_refreshing"));
  const controller = await ready(api);
  controller.openDeleteDialog("s1");

  await controller.confirmDelete();

  assert.strictEqual(controller.getState().sources.length, 1);
  assert.strictEqual(controller.getState().dialog?.kind, "delete");
  assert.strictEqual(controller.getState().formError, "This source is already updating.");
});
