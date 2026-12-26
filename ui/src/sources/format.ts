import { ERROR_KINDS, SOURCE_TYPES, isCommandError, type ErrorKind } from "../api/iptv.ts";
import type { SourceSummary, SourceType } from "./model.ts";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** Human-readable distance between `date` and `now`, e.g. "5 minutes ago". */
export function formatRelativeTime(date: Date | null, now: Date): string {
  if (date === null) return "Never synced";
  const elapsed = now.getTime() - date.getTime();
  if (elapsed < MINUTE) return "Just now";
  if (elapsed < HOUR) return plural(Math.floor(elapsed / MINUTE), "minute");
  if (elapsed < DAY) return plural(Math.floor(elapsed / HOUR), "hour");
  if (elapsed < 2 * DAY) return "Yesterday";
  if (elapsed < 7 * DAY) return plural(Math.floor(elapsed / DAY), "day");
  return date.toLocaleDateString();
}

function plural(count: number, unit: string): string {
  return `${count} ${unit}${count === 1 ? "" : "s"} ago`;
}

export function formatExactTime(date: Date | null): string {
  return date === null ? "" : date.toLocaleString();
}

export function sourceTypeLabel(sourceType: SourceType): string {
  return sourceType === SOURCE_TYPES.xtream ? "Xtream Codes" : "M3U / M3U8";
}

export type StatusTone = "ready" | "updating" | "error" | "never";

export interface SyncStatus {
  tone: StatusTone;
  label: string;
  /** Present for errors: a safe, user-facing explanation. */
  detail: string | null;
}

export function describeSyncStatus(source: SourceSummary): SyncStatus {
  switch (source.syncState.status) {
    case "refreshing":
      return { tone: "updating", label: "Updating…", detail: null };
    case "error":
      return { tone: "error", label: "Error", detail: describeErrorKind(source.syncState.kind) };
    default:
      return source.lastSyncAt === null
        ? { tone: "never", label: "Never synced", detail: null }
        : { tone: "ready", label: "Ready", detail: null };
  }
}

export interface UserFacingError {
  kind: ErrorKind;
  message: string;
}

/** Maps any thrown value from the backend into a safe message. */
export function describeError(error: unknown): UserFacingError {
  const kind = isCommandError(error) ? error.kind : ERROR_KINDS.unknown;
  return { kind, message: describeErrorKind(kind) };
}

export function describeErrorKind(kind: ErrorKind): string {
  switch (kind) {
    case ERROR_KINDS.network:
      return "Could not reach the server. Check the URL and your internet connection.";
    case ERROR_KINDS.authentication:
      return "The username or password is not valid.";
    case ERROR_KINDS.invalidSource:
      return "This source configuration is not valid. Check the URL and credentials.";
    case ERROR_KINDS.parsing:
      return "The playlist could not be parsed.";
    case ERROR_KINDS.database:
      return "Vela could not save this source.";
    case ERROR_KINDS.credentialStore:
      return "Vela needs access to your system's credential storage to protect your sources. Allow it and try again.";
    case ERROR_KINDS.sourceNotFound:
      return "This source no longer exists.";
    case ERROR_KINDS.channelNotFound:
      return "This channel is no longer available. Refresh the source and try again.";
    case ERROR_KINDS.alreadyRefreshing:
      return "This source is already updating.";
    default:
      return "Something went wrong. Please try again.";
  }
}
