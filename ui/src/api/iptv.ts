// Frontend boundary to the Rust IPTV commands and events. DTOs mirror the
// backend payloads (snake_case); mapping to frontend models lives in sources/model.ts.
// The Tauri-backed implementation lives in tauri-iptv.ts so this module stays
// importable outside the webview (tests).

export const SOURCE_TYPES = {
  m3u: "m3u",
  xtream: "xtream",
} as const;

export type SourceTypeDto = (typeof SOURCE_TYPES)[keyof typeof SOURCE_TYPES];

export const ERROR_KINDS = {
  network: "network",
  authentication: "authentication",
  invalidSource: "invalid_source",
  parsing: "parsing",
  database: "database",
  credentialStore: "credential_store",
  sourceNotFound: "source_not_found",
  channelNotFound: "channel_not_found",
  alreadyRefreshing: "already_refreshing",
  unknown: "unknown",
} as const;

export type ErrorKind = (typeof ERROR_KINDS)[keyof typeof ERROR_KINDS];

export type SyncStateDto =
  | { status: "idle" }
  | { status: "refreshing" }
  | { status: "success"; channel_count: number; last_sync_at: string }
  | { status: "error"; kind: ErrorKind; message: string };

export interface SourceSummaryDto {
  id: string;
  name: string;
  source_type: SourceTypeDto;
  url: string;
  last_sync_at: string | null;
  sync_state: SyncStateDto;
}

/** Editable connection details, fetched only when the edit form opens. Never a password. */
export interface SourceConnectionDto {
  url: string;
  username: string | null;
}

/** Cached channel as exposed by the backend. Never includes the stream URL. */
export interface ChannelSummaryDto {
  id: string;
  source_id: string;
  external_id: string | null;
  name: string;
  logo_url: string | null;
  group_name: string | null;
}

export interface SourceInputDto {
  name: string;
  source_type: SourceTypeDto;
  url: string;
  username?: string;
  password?: string;
}

export interface RefreshResultDto {
  channel_count: number;
  last_sync_at: string;
}

export interface SyncStateChangedDto {
  source_id: string;
  state: SyncStateDto;
}

export interface CommandErrorDto {
  kind: ErrorKind;
  message: string;
}

export const SYNC_STATE_CHANGED_EVENT = "iptv://sync-state-changed";

export interface IptvApi {
  listSources(): Promise<SourceSummaryDto[]>;
  getSourceConnection(sourceId: string): Promise<SourceConnectionDto>;
  /** Reads cached channels only; never contacts the provider. */
  listChannels(sourceId: string): Promise<ChannelSummaryDto[]>;
  createSource(input: SourceInputDto): Promise<SourceSummaryDto>;
  updateSource(sourceId: string, input: SourceInputDto): Promise<SourceSummaryDto>;
  deleteSource(sourceId: string): Promise<void>;
  refreshSource(sourceId: string): Promise<RefreshResultDto>;
  onSyncStateChanged(handler: (event: SyncStateChangedDto) => void): Promise<() => void>;
}

export function isCommandError(error: unknown): error is CommandErrorDto {
  if (typeof error !== "object" || error === null) return false;
  const candidate = error as Partial<CommandErrorDto>;
  return typeof candidate.kind === "string" && typeof candidate.message === "string";
}
