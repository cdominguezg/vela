import assert from "node:assert/strict";
import { test } from "node:test";

import type { SourceSummaryDto } from "../api/iptv.ts";
import { applySyncState, toSourceSummary } from "./model.ts";

const DTO: SourceSummaryDto = {
  id: "s1",
  name: "Home",
  source_type: "xtream",
  url: "http://host.example/",
  last_sync_at: "2026-09-05T11:50:00Z",
  sync_state: { status: "success", channel_count: 12, last_sync_at: "2026-09-05T11:50:00Z" },
};

test("toSourceSummary maps the backend DTO and carries no password", () => {
  const summary = toSourceSummary(DTO);

  assert.strictEqual(summary.sourceType, "xtream");
  assert.strictEqual(summary.lastSyncAt?.toISOString(), "2026-09-05T11:50:00.000Z");
  assert.deepStrictEqual(summary.syncState, {
    status: "success",
    channelCount: 12,
    lastSyncAt: new Date("2026-09-05T11:50:00Z"),
  });
  assert.strictEqual("password" in summary, false);
  assert.strictEqual("username" in summary, false);
  assert.strictEqual("password" in DTO, false);
});

test("applySyncState moves lastSyncAt forward only on success", () => {
  const summary = toSourceSummary(DTO);
  const later = new Date("2026-09-05T12:10:00Z");

  const refreshing = applySyncState(summary, { status: "refreshing" });
  const failed = applySyncState(summary, { status: "error", kind: "network", message: "x" });
  const succeeded = applySyncState(summary, { status: "success", channelCount: 3, lastSyncAt: later });

  assert.strictEqual(refreshing.lastSyncAt?.getTime(), summary.lastSyncAt?.getTime());
  assert.strictEqual(failed.lastSyncAt?.getTime(), summary.lastSyncAt?.getTime());
  assert.strictEqual(succeeded.lastSyncAt?.getTime(), later.getTime());
});
