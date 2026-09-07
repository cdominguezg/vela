import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import {
  SYNC_STATE_CHANGED_EVENT,
  type ChannelSummaryDto,
  type IptvApi,
  type RefreshResultDto,
  type SourceConnectionDto,
  type SourceSummaryDto,
  type SyncStateChangedDto,
} from "./iptv.ts";

export function createTauriIptvApi(): IptvApi {
  return {
    listSources: () => invoke<SourceSummaryDto[]>("list_sources"),
    getSourceConnection: (sourceId) =>
      invoke<SourceConnectionDto>("get_source_connection", { sourceId }),
    listChannels: (sourceId) => invoke<ChannelSummaryDto[]>("list_channels", { sourceId }),
    createSource: (input) => invoke<SourceSummaryDto>("create_source", { input }),
    updateSource: (sourceId, input) =>
      invoke<SourceSummaryDto>("update_source", { sourceId, input }),
    deleteSource: (sourceId) => invoke<void>("delete_source", { sourceId }),
    refreshSource: (sourceId) => invoke<RefreshResultDto>("refresh_source", { sourceId }),
    onSyncStateChanged: (handler) =>
      listen<SyncStateChangedDto>(SYNC_STATE_CHANGED_EVENT, (event) => handler(event.payload)),
  };
}
