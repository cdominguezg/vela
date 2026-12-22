import type { ChannelSummaryDto } from "../api/iptv.ts";
import { isHttpUrl } from "../sources/validation.ts";

/** What the browser needs from a channel. No stream URL, no provider data. */
export interface ChannelViewModel {
  id: string;
  externalId: string | null;
  name: string;
  logoUrl: string | null;
  groupName: string | null;
  /** Name as compared by searches. Computed once: lists reach tens of thousands. */
  searchName: string;
}

export interface Category {
  /** Stable key used for selection: a sentinel or the provider group name. */
  key: string;
  label: string;
  count: number;
}

export const ALL_CHANNELS_KEY = "__all__";
export const OTHER_KEY = "__other__";

export const ALL_CHANNELS_LABEL = "All Channels";
export const OTHER_LABEL = "Other";

export function toChannelViewModel(dto: ChannelSummaryDto): ChannelViewModel {
  return {
    id: dto.id,
    externalId: dto.external_id,
    name: dto.name,
    logoUrl: dto.logo_url !== null && isHttpUrl(dto.logo_url) ? dto.logo_url : null,
    groupName: normalizeGroup(dto.group_name),
    searchName: normalizeForSearch(dto.name),
  };
}

function normalizeGroup(groupName: string | null): string | null {
  const trimmed = groupName?.trim() ?? "";
  return trimmed === "" ? null : trimmed;
}

/** All Channels first, provider groups alphabetically, then Other for ungrouped channels. */
export function buildCategories(channels: readonly ChannelViewModel[]): Category[] {
  const counts = new Map<string, number>();
  let ungrouped = 0;
  for (const channel of channels) {
    if (channel.groupName === null) ungrouped += 1;
    else counts.set(channel.groupName, (counts.get(channel.groupName) ?? 0) + 1);
  }

  const groups = [...counts.entries()]
    .sort(([a], [b]) => a.localeCompare(b, undefined, { sensitivity: "base" }))
    .map(([label, count]) => ({ key: label, label, count }));

  const categories: Category[] = [
    { key: ALL_CHANNELS_KEY, label: ALL_CHANNELS_LABEL, count: channels.length },
    ...groups,
  ];
  if (ungrouped > 0) categories.push({ key: OTHER_KEY, label: OTHER_LABEL, count: ungrouped });
  return categories;
}

export function filterChannels(
  channels: readonly ChannelViewModel[],
  categoryKey: string,
): ChannelViewModel[] {
  if (categoryKey === ALL_CHANNELS_KEY) return [...channels];
  if (categoryKey === OTHER_KEY) return channels.filter((channel) => channel.groupName === null);
  return channels.filter((channel) => channel.groupName === categoryKey);
}

/** Channels whose name contains every word of the query, in any order. Case and
 * accents are ignored. A blank query matches everything. */
export function searchChannels(channels: readonly ChannelViewModel[], query: string): ChannelViewModel[] {
  const words = normalizeForSearch(query).split(/\s+/).filter((word) => word !== "");
  return channels.filter((channel) => words.every((word) => channel.searchName.includes(word)));
}

function normalizeForSearch(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

export function hasCategory(categories: readonly Category[], key: string): boolean {
  return categories.some((category) => category.key === key);
}
