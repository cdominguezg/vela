import type {
  ErrorKind,
  SourceConnectionDto,
  SourceSummaryDto,
  SourceTypeDto,
  SyncStateChangedDto,
  SyncStateDto,
} from "../api/iptv.ts";

export type SourceType = SourceTypeDto;

export type SyncState =
  | { status: "idle" }
  | { status: "refreshing" }
  | { status: "success"; channelCount: number; lastSyncAt: Date }
  | { status: "error"; kind: ErrorKind; message: string };

/** Frontend view of a source for lists. Carries no credentials: the backend DTO has
 * none, and `url` is already reduced to scheme, host and path. */
export interface SourceSummary {
  id: string;
  name: string;
  sourceType: SourceType;
  url: string;
  lastSyncAt: Date | null;
  syncState: SyncState;
}

/** Editable connection details, loaded only while the edit dialog is open. An M3U
 * playlist URL may embed provider credentials in its query, so it is never listed. */
export interface SourceConnection {
  url: string;
  username: string;
}

export interface SyncStateChange {
  sourceId: string;
  state: SyncState;
}

export function toSyncState(dto: SyncStateDto): SyncState {
  switch (dto.status) {
    case "success":
      return {
        status: "success",
        channelCount: dto.channel_count,
        lastSyncAt: new Date(dto.last_sync_at),
      };
    case "error":
      return { status: "error", kind: dto.kind, message: dto.message };
    default:
      return { status: dto.status };
  }
}

export function toSourceSummary(dto: SourceSummaryDto): SourceSummary {
  return {
    id: dto.id,
    name: dto.name,
    sourceType: dto.source_type,
    url: dto.url,
    lastSyncAt: dto.last_sync_at === null ? null : new Date(dto.last_sync_at),
    syncState: toSyncState(dto.sync_state),
  };
}

export function toSourceConnection(dto: SourceConnectionDto): SourceConnection {
  return { url: dto.url, username: dto.username ?? "" };
}

export function toSyncStateChange(dto: SyncStateChangedDto): SyncStateChange {
  return { sourceId: dto.source_id, state: toSyncState(dto.state) };
}

/** Applies a sync state change to a source, keeping `lastSyncAt` in step with success. */
export function applySyncState(source: SourceSummary, state: SyncState): SourceSummary {
  const lastSyncAt = state.status === "success" ? state.lastSyncAt : source.lastSyncAt;
  return { ...source, syncState: state, lastSyncAt };
}
