import assert from "node:assert/strict";
import { test } from "node:test";

import { SOURCE_TYPES } from "../api/iptv.ts";
import { M3U_FIELDS, XTREAM_FIELDS, isHttpUrl, validateSourceForm } from "./validation.ts";

const EMPTY = { name: "", url: "", username: "", password: "" };

test("M3U form requires name and playlist URL", () => {
  const result = validateSourceForm(SOURCE_TYPES.m3u, EMPTY);

  assert.strictEqual(result.isValid, false);
  if (result.isValid) return;
  assert.deepStrictEqual(result.errors, { name: "Name is required", url: "URL is required" });
});

test("M3U form rejects malformed URLs locally", () => {
  const result = validateSourceForm(SOURCE_TYPES.m3u, { ...EMPTY, name: "Home", url: "not a url" });

  assert.strictEqual(result.isValid, false);
  if (result.isValid) return;
  assert.deepStrictEqual(result.errors, { url: "Enter a valid http or https URL" });
});

test("M3U form trims values and builds the backend input", () => {
  const result = validateSourceForm(SOURCE_TYPES.m3u, {
    ...EMPTY,
    name: "  Home  ",
    url: " https://example.com/list.m3u8 ",
  });

  assert.strictEqual(result.isValid, true);
  if (!result.isValid) return;
  assert.deepStrictEqual(result.input, {
    name: "Home",
    source_type: "m3u",
    url: "https://example.com/list.m3u8",
  });
});

test("Xtream form requires name, server URL, username and password", () => {
  const result = validateSourceForm(SOURCE_TYPES.xtream, EMPTY);

  assert.strictEqual(result.isValid, false);
  if (result.isValid) return;
  assert.deepStrictEqual(result.errors, {
    name: "Name is required",
    url: "URL is required",
    username: "Username is required",
    password: "Password is required",
  });
});

test("Xtream form builds the backend input with credentials", () => {
  const result = validateSourceForm(SOURCE_TYPES.xtream, {
    name: "Provider",
    url: "http://host.example:8080",
    username: " alice ",
    password: "s3cret",
  });

  assert.strictEqual(result.isValid, true);
  if (!result.isValid) return;
  assert.deepStrictEqual(result.input, {
    name: "Provider",
    source_type: "xtream",
    url: "http://host.example:8080",
    username: "alice",
    password: "s3cret",
  });
});

test("Xtream edit form accepts a blank password and omits it from the input", () => {
  const result = validateSourceForm(
    SOURCE_TYPES.xtream,
    { name: "Provider", url: "http://host.example", username: "alice", password: "" },
    { isPasswordOptional: true },
  );

  assert.strictEqual(result.isValid, true);
  if (!result.isValid) return;
  assert.strictEqual("password" in result.input, false);
});

test("password field is rendered as a masked input", () => {
  const password = XTREAM_FIELDS.find((field) => field.name === "password");

  assert.strictEqual(password?.inputType, "password");
  assert.strictEqual(M3U_FIELDS.some((field) => field.name === "password"), false);
});

test("isHttpUrl only accepts http and https", () => {
  assert.strictEqual(isHttpUrl("https://a.example/x"), true);
  assert.strictEqual(isHttpUrl("http://a.example:8080"), true);
  assert.strictEqual(isHttpUrl("ftp://a.example"), false);
  assert.strictEqual(isHttpUrl("a.example"), false);
});
