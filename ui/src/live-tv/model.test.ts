import assert from "node:assert/strict";
import { test } from "node:test";

import type { ChannelSummaryDto } from "../api/iptv.ts";
import {
  ALL_CHANNELS_KEY,
  OTHER_KEY,
  buildCategories,
  filterChannels,
  searchChannels,
  toChannelViewModel,
} from "./model.ts";

function dto(id: string, name: string, group: string | null): ChannelSummaryDto {
  return { id, source_id: "s1", external_id: null, name, logo_url: null, group_name: group };
}

const CHANNELS = [
  dto("1", "BBC One", "News"),
  dto("2", "Sky Sports", "Sports"),
  dto("3", "CNN", "News"),
  dto("4", "Unknown", null),
  dto("5", "Blank group", "   "),
].map(toChannelViewModel);

test("categories are All Channels, provider groups A-Z, then Other", () => {
  const categories = buildCategories(CHANNELS);

  assert.deepStrictEqual(categories, [
    { key: ALL_CHANNELS_KEY, label: "All Channels", count: 5 },
    { key: "News", label: "News", count: 2 },
    { key: "Sports", label: "Sports", count: 1 },
    { key: OTHER_KEY, label: "Other", count: 2 },
  ]);
});

test("Other is omitted when every channel has a group", () => {
  const categories = buildCategories(CHANNELS.slice(0, 3));

  assert.deepStrictEqual(
    categories.map((category) => category.key),
    [ALL_CHANNELS_KEY, "News", "Sports"],
  );
});

test("group ordering ignores case", () => {
  const categories = buildCategories(
    [dto("a", "A", "zeta"), dto("b", "B", "Alpha"), dto("c", "C", "beta")].map(toChannelViewModel),
  );

  assert.deepStrictEqual(
    categories.slice(1).map((category) => category.label),
    ["Alpha", "beta", "zeta"],
  );
});

test("filterChannels handles all, group and fallback keys", () => {
  assert.strictEqual(filterChannels(CHANNELS, ALL_CHANNELS_KEY).length, 5);
  assert.deepStrictEqual(
    filterChannels(CHANNELS, "News").map((channel) => channel.name),
    ["BBC One", "CNN"],
  );
  assert.deepStrictEqual(
    filterChannels(CHANNELS, OTHER_KEY).map((channel) => channel.name),
    ["Unknown", "Blank group"],
  );
});

test("view model keeps only browsing fields", () => {
  const channel = toChannelViewModel({
    id: "1",
    source_id: "s1",
    external_id: "bbc1.uk",
    name: "BBC One",
    logo_url: "http://cdn.example/bbc.png",
    group_name: "News",
  });

  assert.deepStrictEqual(channel, {
    id: "1",
    externalId: "bbc1.uk",
    name: "BBC One",
    logoUrl: "http://cdn.example/bbc.png",
    groupName: "News",
    searchName: "bbc one",
  });
  assert.strictEqual("streamUrl" in channel, false);
});

test("only http and https logos are kept", () => {
  const logo = (url: string | null) =>
    toChannelViewModel({ id: "1", source_id: "s1", external_id: null, name: "A", logo_url: url, group_name: null }).logoUrl;

  assert.strictEqual(logo("https://cdn.example/a.png"), "https://cdn.example/a.png");
  assert.strictEqual(logo("http://cdn.example/a.png"), "http://cdn.example/a.png");
  assert.strictEqual(logo("data:image/png;base64,AAAA"), null);
  assert.strictEqual(logo("javascript:alert(1)"), null);
  assert.strictEqual(logo("not a url"), null);
  assert.strictEqual(logo(null), null);
});

function search(names: string[], query: string): string[] {
  const channels = names.map((name, index) => toChannelViewModel(dto(String(index), name, null)));
  return searchChannels(channels, query).map((channel) => channel.name);
}

test("search ignores case and accents on both sides", () => {
  const names = ["À Punt", "TELEMADRID", "Antena 3 Málaga"];

  assert.deepStrictEqual(search(names, "a punt"), ["À Punt"]);
  assert.deepStrictEqual(search(names, "télé"), ["TELEMADRID"]);
  assert.deepStrictEqual(search(names, "malaga"), ["Antena 3 Málaga"]);
});

test("search matches every word in any order and keeps the list order", () => {
  const names = ["Sky Sports HD", "Sky News HD", "BT Sports"];

  assert.deepStrictEqual(search(names, "hd sky"), ["Sky Sports HD", "Sky News HD"]);
  assert.deepStrictEqual(search(names, " sports  sky "), ["Sky Sports HD"]);
  assert.deepStrictEqual(search(names, "   "), names);
  assert.deepStrictEqual(search(names, "(.*"), []);
});
