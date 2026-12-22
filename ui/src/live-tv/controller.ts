// State and actions of the Live TV browser. Reads cached channels only; provider
// synchronization stays in the backend and reaches this screen through events.

import { ERROR_KINDS, type IptvApi } from "../api/iptv.ts";
import { describeError } from "../sources/format.ts";
import {
  applySyncState,
  toSourceSummary,
  toSyncStateChange,
  type SourceSummary,
  type SyncStateChange,
} from "../sources/model.ts";
import {
  ALL_CHANNELS_KEY,
  buildCategories,
  filterChannels,
  hasCategory,
  searchChannels,
  toChannelViewModel,
  type Category,
  type ChannelViewModel,
} from "./model.ts";

export interface LiveTvState {
  status: "loading" | "ready" | "error";
  loadError: string | null;
  sources: SourceSummary[];
  selectedSourceId: string | null;
  channelsStatus: "idle" | "loading" | "ready" | "error";
  channelsError: string | null;
  channels: ChannelViewModel[];
  categories: Category[];
  selectedCategory: string;
  searchQuery: string;
  /** Channels of the selected category that match the search. */
  visibleChannels: ChannelViewModel[];
  selectedChannelId: string | null;
}

type Listener = (state: LiveTvState) => void;

const INITIAL_STATE: LiveTvState = {
  status: "loading",
  loadError: null,
  sources: [],
  selectedSourceId: null,
  channelsStatus: "idle",
  channelsError: null,
  channels: [],
  categories: [],
  selectedCategory: ALL_CHANNELS_KEY,
  searchQuery: "",
  visibleChannels: [],
  selectedChannelId: null,
};

export class LiveTvController {
  private state: LiveTvState = INITIAL_STATE;
  private readonly listeners = new Set<Listener>();
  private readonly api: IptvApi;
  private channelRequest = 0;

  constructor(api: IptvApi) {
    this.api = api;
  }

  getState(): LiveTvState {
    return this.state;
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  selectedSource(): SourceSummary | undefined {
    return this.state.sources.find((source) => source.id === this.state.selectedSourceId);
  }

  selectedChannel(): ChannelViewModel | undefined {
    return this.state.channels.find((channel) => channel.id === this.state.selectedChannelId);
  }

  /** Lists sources and loads cached channels for the active one. Safe to call again
   * when the screen is shown: existing selection is preserved. */
  async load(): Promise<void> {
    if (this.state.status !== "ready") this.update({ status: "loading", loadError: null });
    let sources: SourceSummary[];
    try {
      sources = (await this.api.listSources()).map(toSourceSummary);
    } catch (error) {
      this.update({ status: "error", loadError: describeError(error).message });
      return;
    }

    // Sync events may have arrived while the snapshot was in flight: keep the
    // newer runtime state for sources we already know.
    const known = new Map(this.state.sources.map((source) => [source.id, source]));
    sources = sources.map((source) => {
      const existing = known.get(source.id);
      return existing ? applySyncState(source, existing.syncState) : source;
    });

    const current = this.state.selectedSourceId;
    const selectedSourceId = sources.some((source) => source.id === current)
      ? current
      : (sources[0]?.id ?? null);
    const sourceChanged = selectedSourceId !== current;
    this.update({ status: "ready", loadError: null, sources, selectedSourceId });

    if (selectedSourceId === null) {
      this.channelRequest += 1;
      this.update({ ...emptyChannels(), channelsStatus: "idle" });
      return;
    }
    // Channel changes for an unchanged source arrive through sync events.
    if (sourceChanged || this.state.channelsStatus !== "ready") {
      await this.loadChannels(selectedSourceId);
    }
  }

  async listenToSyncEvents(): Promise<() => void> {
    return this.api.onSyncStateChanged((event) => this.handleSyncEvent(toSyncStateChange(event)));
  }

  async selectSource(sourceId: string): Promise<void> {
    if (sourceId === this.state.selectedSourceId) return;
    if (!this.state.sources.some((source) => source.id === sourceId)) return;
    this.update({
      selectedSourceId: sourceId,
      ...emptyChannels(),
      selectedCategory: ALL_CHANNELS_KEY,
      selectedChannelId: null,
    });
    await this.loadChannels(sourceId);
  }

  selectCategory(categoryKey: string): void {
    if (!hasCategory(this.state.categories, categoryKey)) return;
    if (categoryKey === this.state.selectedCategory) return;
    this.update({
      selectedCategory: categoryKey,
      visibleChannels: this.findVisible(this.state.channels, categoryKey, this.state.searchQuery),
    });
  }

  /** Filters the selected category by name. The query is kept when the category or
   * the source changes. */
  search(query: string): void {
    if (query === this.state.searchQuery) return;
    this.update({
      searchQuery: query,
      visibleChannels: this.findVisible(this.state.channels, this.state.selectedCategory, query),
    });
  }

  /** Whether the search only finds channels outside the selected category. */
  hasMatchesElsewhere(): boolean {
    const { channels, searchQuery, selectedCategory, visibleChannels } = this.state;
    return (
      visibleChannels.length === 0 &&
      selectedCategory !== ALL_CHANNELS_KEY &&
      searchChannels(channels, searchQuery).length > 0
    );
  }

  /** Selects a channel. Selection is UI state only: nothing is played or probed. */
  selectChannel(channelId: string): void {
    if (!this.state.channels.some((channel) => channel.id === channelId)) return;
    this.update({ selectedChannelId: channelId });
  }

  handleSyncEvent(change: SyncStateChange): void {
    const previous = this.state.sources.find((source) => source.id === change.sourceId);
    if (!previous) return;
    this.update({
      sources: this.state.sources.map((source) =>
        source.id === change.sourceId ? applySyncState(source, change.state) : source,
      ),
    });
    if (change.sourceId !== this.state.selectedSourceId || change.state.status !== "success") return;
    // The backend event and the manual-refresh result describe the same sync:
    // reload the cache once per completed sync.
    const isRepeat =
      previous.syncState.status === "success" &&
      previous.syncState.lastSyncAt.getTime() === change.state.lastSyncAt.getTime();
    if (!isRepeat) void this.loadChannels(change.sourceId);
  }

  /** Compact manual refresh of the active source through the backend. */
  async refreshActiveSource(): Promise<void> {
    const source = this.selectedSource();
    if (!source || source.syncState.status === "refreshing") return;

    this.handleSyncEvent({ sourceId: source.id, state: { status: "refreshing" } });
    try {
      const result = await this.api.refreshSource(source.id);
      this.handleSyncEvent({
        sourceId: source.id,
        state: {
          status: "success",
          channelCount: result.channel_count,
          lastSyncAt: new Date(result.last_sync_at),
        },
      });
    } catch (error) {
      const described = describeError(error);
      if (described.kind === ERROR_KINDS.alreadyRefreshing) return;
      this.handleSyncEvent({
        sourceId: source.id,
        state: { status: "error", kind: described.kind, message: described.message },
      });
    }
  }

  /** Reloads cached channels, keeping category and channel selection when they
   * still exist and falling back to All Channels / no selection otherwise. */
  private async loadChannels(sourceId: string): Promise<void> {
    const request = ++this.channelRequest;
    this.update({ channelsStatus: "loading", channelsError: null });

    let channels: ChannelViewModel[];
    try {
      channels = (await this.api.listChannels(sourceId)).map(toChannelViewModel);
    } catch (error) {
      if (request !== this.channelRequest || sourceId !== this.state.selectedSourceId) return;
      this.update({ channelsStatus: "error", channelsError: describeError(error).message });
      return;
    }
    if (request !== this.channelRequest || sourceId !== this.state.selectedSourceId) return;

    const categories = buildCategories(channels);
    const selectedCategory = hasCategory(categories, this.state.selectedCategory)
      ? this.state.selectedCategory
      : ALL_CHANNELS_KEY;
    const selectedChannelId = channels.some((channel) => channel.id === this.state.selectedChannelId)
      ? this.state.selectedChannelId
      : null;

    this.update({
      channelsStatus: "ready",
      channelsError: null,
      channels,
      categories,
      selectedCategory,
      visibleChannels: this.findVisible(channels, selectedCategory, this.state.searchQuery),
      selectedChannelId,
    });
  }

  private findVisible(channels: ChannelViewModel[], categoryKey: string, query: string): ChannelViewModel[] {
    return searchChannels(filterChannels(channels, categoryKey), query);
  }

  private update(patch: Partial<LiveTvState>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) listener(this.state);
  }
}

function emptyChannels(): Pick<
  LiveTvState,
  "channelsStatus" | "channelsError" | "channels" | "categories" | "visibleChannels"
> {
  return {
    channelsStatus: "loading",
    channelsError: null,
    channels: [],
    categories: [],
    visibleChannels: [],
  };
}
