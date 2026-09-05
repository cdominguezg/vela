import assert from "node:assert/strict";
import { test } from "node:test";

import { describeError, describeSyncStatus, formatRelativeTime } from "./format.ts";
import type { SourceSummary } from "./model.ts";

const NOW = new Date("2026-09-05T12:00:00Z");

function minutesAgo(minutes: number): Date {
  return new Date(NOW.getTime() - minutes * 60_000);
}

function source(overrides: Partial<SourceSummary>): SourceSummary {
  return {
    id: "s1",
    name: "Home",
    sourceType: "m3u",
    url: "http://host.example/list.m3u",
    lastSyncAt: null,
    syncState: { status: "idle" },
    ...overrides,
  };
}

test("formatRelativeTime covers the expected buckets", () => {
  assert.strictEqual(formatRelativeTime(null, NOW), "Never synced");
  assert.strictEqual(formatRelativeTime(minutesAgo(0.5), NOW), "Just now");
  assert.strictEqual(formatRelativeTime(minutesAgo(1), NOW), "1 minute ago");
  assert.strictEqual(formatRelativeTime(minutesAgo(5), NOW), "5 minutes ago");
  assert.strictEqual(formatRelativeTime(minutesAgo(120), NOW), "2 hours ago");
  assert.strictEqual(formatRelativeTime(minutesAgo(30 * 60), NOW), "Yesterday");
  assert.strictEqual(formatRelativeTime(minutesAgo(3 * 24 * 60), NOW), "3 days ago");
});

test("describeSyncStatus maps runtime state to labels", () => {
  assert.deepStrictEqual(describeSyncStatus(source({})), {
    tone: "never",
    label: "Never synced",
    detail: null,
  });
  assert.deepStrictEqual(describeSyncStatus(source({ lastSyncAt: NOW })), {
    tone: "ready",
    label: "Ready",
    detail: null,
  });
  assert.deepStrictEqual(describeSyncStatus(source({ syncState: { status: "refreshing" } })), {
    tone: "updating",
    label: "Updating…",
    detail: null,
  });
  const failed = describeSyncStatus(
    source({ syncState: { status: "error", kind: "network", message: "network error: timeout" } }),
  );
  assert.strictEqual(failed.tone, "error");
  assert.strictEqual(failed.label, "Error");
  assert.match(failed.detail ?? "", /Could not reach the server/);
});

test("describeError maps backend categories and never echoes raw messages", () => {
  const raw = "UNIQUE constraint failed: channels.id";

  assert.strictEqual(
    describeError({ kind: "authentication", message: raw }).message,
    "The username or password is not valid.",
  );
  assert.strictEqual(describeError({ kind: "database", message: raw }).message, "Vela could not save this source.");
  assert.strictEqual(describeError(new Error("boom")).kind, "unknown");
  assert.doesNotMatch(describeError({ kind: "database", message: raw }).message, /UNIQUE/);
});
