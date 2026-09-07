import assert from "node:assert/strict";
import { test } from "node:test";

import { scrollTopToReveal, visibleRange } from "./windowing.ts";

test("visibleRange renders only the rows around the viewport", () => {
  const range = visibleRange(56 * 1000, 560, 56, 20_000, 6);

  assert.strictEqual(range.start, 994);
  assert.strictEqual(range.end, 1016);
  assert.strictEqual(range.offsetTop, 994 * 56);
  assert.strictEqual(range.totalHeight, 20_000 * 56);
});

test("visibleRange clamps at both ends", () => {
  const top = visibleRange(0, 560, 56, 100, 6);
  const bottom = visibleRange(56 * 95, 560, 56, 100, 6);
  const empty = visibleRange(500, 560, 56, 0);

  assert.deepStrictEqual([top.start, top.end], [0, 16]);
  assert.deepStrictEqual([bottom.start, bottom.end], [89, 100]);
  assert.deepStrictEqual(empty, { start: 0, end: 0, offsetTop: 0, totalHeight: 0 });
});

test("scrollTopToReveal moves only when the row is outside the viewport", () => {
  assert.strictEqual(scrollTopToReveal(3, 0, 560, 56), 0);
  assert.strictEqual(scrollTopToReveal(12, 0, 560, 56), 13 * 56 - 560);
  assert.strictEqual(scrollTopToReveal(2, 56 * 10, 560, 56), 2 * 56);
});

test("visibleRange never inverts when the list shrank below the scroll position", () => {
  const range = visibleRange(56 * 5000, 560, 56, 10, 6);

  assert.strictEqual(range.start, range.end);
  assert.strictEqual(range.end, 10);
  assert.strictEqual(range.offsetTop, range.totalHeight);
});
