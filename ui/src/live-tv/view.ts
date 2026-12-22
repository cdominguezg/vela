// DOM rendering of the Live TV browser: toolbar with source selector and sync
// status, category listbox, windowed channel listbox, and selected-channel strip.
// The controller owns all state; this module renders it and forwards intent.

import { el, replaceChildren } from "../dom.ts";
import type { PlaybackController } from "../playback/controller.ts";
import { PlayerPanel } from "../playback/view.ts";
import { describeSyncStatus, formatRelativeTime } from "../sources/format.ts";
import type { SourceSummary } from "../sources/model.ts";
import type { LiveTvController, LiveTvState } from "./controller.ts";
import { ALL_CHANNELS_KEY, type Category, type ChannelViewModel } from "./model.ts";
import { scrollTopToReveal, visibleRange } from "./windowing.ts";

export const CHANNEL_ROW_HEIGHT = 56;

export interface LiveTvViewOptions {
  /** Invoked from the no-sources empty state to reach the existing Add Source flow. */
  onAddSource: () => void;
}

export function mountLiveTvScreen(
  root: HTMLElement,
  controller: LiveTvController,
  playback: PlaybackController,
  options: LiveTvViewOptions,
): void {
  const categories = new CategoryList(controller);
  const player = new PlayerPanel(playback);
  const channels = new ChannelList(controller, playback);
  const details = new ChannelDetails(playback);
  const toolbar = new Toolbar(
    controller,
    () => channels.playFocused(),
    () => channels.focus(),
  );
  const body = el("div", { class: "live-tv__body" });
  root.append(
    el("section", { class: "live-tv" }, [
      el("header", { class: "live-tv__toolbar" }, [
        el("h1", { class: "page-header__title" }, ["Live TV"]),
        toolbar.element,
      ]),
      body,
    ]),
  );

  document.addEventListener("keydown", (event) => {
    const isFind = event.key.toLowerCase() === "f" && (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey;
    // Not on other screens nor behind a fullscreen player.
    if (!isFind || root.hidden || playback.getControls().isFullscreen) return;
    event.preventDefault();
    toolbar.focusSearch();
  });

  const render = (state: LiveTvState) => {
    toolbar.render(state);
    renderBody(body, state, controller, options, categories, player, channels, details);
  };
  controller.subscribe(render);
  playback.subscribe(() => render(controller.getState()));
  render(controller.getState());
}

/** Source selector, sync status and Refresh. Nodes are created once and patched so
 * focus and an open dropdown survive sync events. */
class Toolbar {
  readonly element: HTMLElement;
  private readonly select: HTMLSelectElement;
  private readonly search: HTMLInputElement;
  private readonly status: HTMLElement;
  private readonly statusLabel: Text;
  private readonly refresh: HTMLButtonElement;
  private optionsSignature = "";

  /** `onSubmit` plays the first result; `onLeave` moves on to the results. */
  constructor(controller: LiveTvController, onSubmit: () => void, onLeave: () => void) {
    this.search = el("input", {
      type: "search",
      class: "field__input channel-search",
      placeholder: "Search channels",
      "aria-label": "Search channels",
      autocomplete: "off",
      spellcheck: "false",
    });
    this.search.addEventListener("input", () => controller.search(this.search.value));
    this.search.addEventListener("keydown", (event) => {
      // Enter and arrows belong to the input method while it composes a character.
      if (event.isComposing) return;
      if (event.key === "Enter") onSubmit();
      else if (event.key === "ArrowDown") onLeave();
      else if (event.key === "Escape") controller.search("");
      else return;
      event.preventDefault();
    });
    this.select = el("select", { class: "source-select", "aria-label": "Source" });
    this.select.addEventListener("change", () => void controller.selectSource(this.select.value));
    this.statusLabel = document.createTextNode("");
    this.status = el("span", { class: "status", "aria-live": "polite" }, [
      el("span", { class: "status__dot", "aria-hidden": "true" }),
      this.statusLabel,
    ]);
    this.refresh = el("button", { type: "button", class: "button button--quiet" }, ["Refresh"]);
    this.refresh.addEventListener("click", () => void controller.refreshActiveSource());
    this.element = el("div", { class: "live-tv__toolbar-actions" }, [
      this.search,
      this.select,
      this.status,
      this.refresh,
    ]);
  }

  focusSearch(): void {
    if (this.search.hidden) return;
    this.search.focus();
    this.search.select();
  }

  render(state: LiveTvState): void {
    const source = state.sources.find((candidate) => candidate.id === state.selectedSourceId);

    this.search.hidden = state.channels.length === 0;
    if (this.search.value !== state.searchQuery) this.search.value = state.searchQuery;
    this.select.hidden = state.sources.length < 2;
    const signature = state.sources.map((candidate) => `${candidate.id}\u0000${candidate.name}`).join("\u0001");
    if (signature !== this.optionsSignature) {
      this.optionsSignature = signature;
      replaceChildren(
        this.select,
        state.sources.map((candidate) => el("option", { value: candidate.id }, [candidate.name])),
      );
    }
    if (state.selectedSourceId !== null && this.select.value !== state.selectedSourceId) {
      this.select.value = state.selectedSourceId;
    }

    this.status.hidden = !source;
    this.refresh.hidden = !source;
    if (!source) return;

    const status = describeSyncStatus(source);
    this.status.className = `status status--${status.tone}`;
    this.status.title = status.detail ?? "";
    this.statusLabel.data =
      status.tone === "ready" && source.lastSyncAt
        ? `Updated ${formatRelativeTime(source.lastSyncAt, new Date()).toLowerCase()}`
        : status.tone === "error"
          ? "Refresh failed"
          : status.label;
    this.refresh.disabled = source.syncState.status === "refreshing";
    this.refresh.setAttribute("aria-label", `Refresh ${source.name}`);
  }
}

function renderBody(
  body: HTMLElement,
  state: LiveTvState,
  controller: LiveTvController,
  options: LiveTvViewOptions,
  categories: CategoryList,
  player: PlayerPanel,
  channels: ChannelList,
  details: ChannelDetails,
): void {
  if (state.status === "loading") {
    replaceChildren(body, [placeholder("Loading sources…")]);
    return;
  }
  if (state.status === "error") {
    const retry = el("button", { type: "button", class: "button button--secondary" }, ["Retry"]);
    retry.addEventListener("click", () => void controller.load());
    replaceChildren(body, [
      el("div", { class: "empty-state", role: "alert" }, [
        el("h2", { class: "empty-state__title" }, ["Vela could not load your sources"]),
        el("p", { class: "empty-state__text" }, [state.loadError ?? ""]),
        retry,
      ]),
    ]);
    return;
  }
  if (state.sources.length === 0) {
    const add = el("button", { type: "button", class: "button button--primary" }, ["Add Source"]);
    add.addEventListener("click", options.onAddSource);
    replaceChildren(body, [
      el("div", { class: "empty-state" }, [
        el("h2", { class: "empty-state__title" }, ["No IPTV sources connected"]),
        el("p", { class: "empty-state__text" }, [
          "Add an M3U or Xtream Codes source to start watching Live TV.",
        ]),
        add,
      ]),
    ]);
    return;
  }

  if (body.firstElementChild !== categories.element) {
    replaceChildren(body, [
      categories.element,
      el("div", { class: "live-tv__main" }, [
        player.element,
        el("div", { class: "channel-pane" }, [channels.element, details.element]),
      ]),
    ]);
  }
  categories.render(state);
  channels.render(state);
  details.render(controller.selectedChannel() ?? null, state);
}

function placeholder(text: string): HTMLElement {
  return el("p", { class: "source-list__placeholder" }, [text]);
}

/** Categories as a listbox with roving focus: arrows move, Enter/Space select. */
class CategoryList {
  readonly element: HTMLElement;
  private readonly list: HTMLElement;
  private readonly controller: LiveTvController;
  private rendered: Category[] = [];
  private selected: string | null = null;

  constructor(controller: LiveTvController) {
    this.controller = controller;
    this.list = el("ul", { class: "category-list", role: "listbox", "aria-label": "Categories" });
    this.element = el("div", { class: "live-tv__categories" }, [this.list]);
    this.list.addEventListener("keydown", (event) => this.onKeyDown(event));
  }

  render(state: LiveTvState): void {
    if (state.categories === this.rendered && state.selectedCategory === this.selected) return;
    this.rendered = state.categories;
    this.selected = state.selectedCategory;

    const focusedKey = this.focusedCategoryKey();
    replaceChildren(
      this.list,
      state.categories.map((category) => this.renderItem(category, category.key === state.selectedCategory)),
    );
    if (focusedKey !== null) {
      const target =
        this.list.querySelector<HTMLElement>(`[data-category="${cssEscape(focusedKey)}"]`) ??
        this.list.querySelector<HTMLElement>('[tabindex="0"]');
      target?.focus();
    }
  }

  private focusedCategoryKey(): string | null {
    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || !this.list.contains(active)) return null;
    return active.dataset.category ?? null;
  }

  private renderItem(category: Category, isSelected: boolean): HTMLElement {
    const item = el(
      "li",
      {
        class: `category-item${isSelected ? " category-item--selected" : ""}`,
        role: "option",
        tabindex: isSelected ? "0" : "-1",
        "aria-selected": String(isSelected),
        "data-category": category.key,
        title: category.label,
      },
      [
        el("span", { class: "category-item__label" }, [category.label]),
        el("span", { class: "category-item__count" }, [category.count.toLocaleString()]),
      ],
    );
    item.addEventListener("click", () => this.controller.selectCategory(category.key));
    return item;
  }

  private onKeyDown(event: KeyboardEvent): void {
    const items = [...this.list.querySelectorAll<HTMLElement>("[data-category]")];
    const current = items.findIndex((item) => item === document.activeElement);
    if (current === -1) return;
    const move = (index: number) => {
      const target = items[Math.max(0, Math.min(items.length - 1, index))];
      target?.focus();
      event.preventDefault();
    };
    switch (event.key) {
      case "ArrowDown":
        return move(current + 1);
      case "ArrowUp":
        return move(current - 1);
      case "Home":
        return move(0);
      case "End":
        return move(items.length - 1);
      case "Enter":
      case " ": {
        const key = items[current]?.dataset.category;
        if (key) this.controller.selectCategory(key);
        event.preventDefault();
        return;
      }
      default:
        return;
    }
  }
}

/** Windowed channel listbox. Only the rows near the viewport exist in the DOM; the
 * list itself holds focus and exposes the focused row via aria-activedescendant. */
class ChannelList {
  readonly element: HTMLElement;
  private readonly controller: LiveTvController;
  private readonly playback: PlaybackController;
  private readonly viewport: HTMLElement;
  private readonly spacer: HTMLElement;
  private readonly rows: HTMLElement;
  private readonly message: HTMLElement;
  private readonly messageText = document.createTextNode("");
  private readonly searchAll = el("button", { type: "button", class: "button button--secondary" }, [
    "Search all channels",
  ]);
  private readonly failedLogos = new Set<string>();
  private readonly rowNodes = new Map<string, HTMLElement>();
  private channels: ChannelViewModel[] = [];
  private selectedId: string | null = null;
  private focusIndex = 0;
  private showGroup = true;
  private frame: number | null = null;
  private context = "";
  private windowSignature = "";

  constructor(controller: LiveTvController, playback: PlaybackController) {
    this.controller = controller;
    this.playback = playback;
    this.rows = el("div", { class: "channel-list__rows" });
    this.spacer = el("div", { class: "channel-list__spacer" }, [this.rows]);
    this.searchAll.addEventListener("click", () => controller.selectCategory(ALL_CHANNELS_KEY));
    this.message = el("div", { class: "channel-list__message", role: "status" }, [this.messageText, this.searchAll]);
    this.viewport = el(
      "div",
      {
        class: "channel-list",
        role: "listbox",
        tabindex: "0",
        "aria-label": "Channels",
      },
      [this.spacer],
    );
    this.element = el("div", { class: "channel-list__container" }, [this.message, this.viewport]);
    this.viewport.style.setProperty("--channel-row-height", `${CHANNEL_ROW_HEIGHT}px`);

    this.viewport.addEventListener("scroll", () => this.scheduleWindow());
    this.viewport.addEventListener("keydown", (event) => this.onKeyDown(event));
    this.viewport.addEventListener("focus", () => this.renderWindow());
    this.viewport.addEventListener("blur", () => this.renderWindow());
    new ResizeObserver(() => this.scheduleWindow()).observe(this.viewport);
  }

  focus(): void {
    this.viewport.focus();
  }

  playFocused(): void {
    const channel = this.channels[this.focusIndex];
    if (!channel) return;
    this.controller.selectChannel(channel.id);
    void this.playback.play(channel);
  }

  render(state: LiveTvState): void {
    const source = state.sources.find((candidate) => candidate.id === state.selectedSourceId);
    const emptyMessage = channelsEmptyMessage(state, source);
    this.messageText.data = emptyMessage ?? "";
    this.searchAll.hidden = !this.controller.hasMatchesElsewhere();
    this.message.hidden = emptyMessage === null;
    this.viewport.hidden = emptyMessage !== null;

    const listChanged = state.visibleChannels !== this.channels;
    const context = [state.selectedSourceId ?? "", state.selectedCategory, state.searchQuery].join("\u0000");
    const contextChanged = context !== this.context;
    const previousFocusedId = this.channels[this.focusIndex]?.id ?? null;
    this.context = context;
    this.showGroup = state.selectedCategory === ALL_CHANNELS_KEY;
    this.channels = state.visibleChannels;
    this.selectedId = state.selectedChannelId;

    if (listChanged) {
      this.rowNodes.clear();
      // Another list may have as many rows as the previous one.
      this.windowSignature = "";
    }
    if (listChanged && contextChanged) {
      // New source or category: start at the selected channel or the top. Search
      // results always start at the first one, which Enter plays.
      const selectedIndex = state.searchQuery === "" ? this.channels.findIndex((channel) => channel.id === this.selectedId) : -1;
      this.focusIndex = selectedIndex === -1 ? 0 : selectedIndex;
      if (selectedIndex === -1) this.viewport.scrollTop = 0;
      else this.revealFocused();
    } else if (listChanged) {
      // Same view refreshed from the cache: keep the user's place.
      const keptIndex = this.channels.findIndex((channel) => channel.id === previousFocusedId);
      this.focusIndex = keptIndex === -1 ? Math.max(0, Math.min(this.focusIndex, this.channels.length - 1)) : keptIndex;
      const maxScroll = Math.max(0, this.channels.length * CHANNEL_ROW_HEIGHT - this.viewport.clientHeight);
      if (this.viewport.scrollTop > maxScroll) this.viewport.scrollTop = maxScroll;
    }
    this.renderWindow();
  }

  private scheduleWindow(): void {
    if (this.frame !== null) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = null;
      this.renderWindow();
    });
  }

  private renderWindow(): void {
    const range = visibleRange(
      this.viewport.scrollTop,
      this.viewport.clientHeight || CHANNEL_ROW_HEIGHT * 10,
      CHANNEL_ROW_HEIGHT,
      this.channels.length,
    );
    const isFocused = document.activeElement === this.viewport;
    const signature = [
      range.start,
      range.end,
      this.focusIndex,
      this.selectedId ?? "",
      isFocused,
      this.showGroup,
      this.channels.length,
    ].join("|");
    if (signature === this.windowSignature) return;
    this.windowSignature = signature;

    this.spacer.style.height = `${range.totalHeight}px`;
    this.rows.style.transform = `translateY(${range.offsetTop}px)`;

    const rendered: HTMLElement[] = [];
    const keep = new Set<string>();
    for (let index = range.start; index < range.end; index += 1) {
      const channel = this.channels[index];
      keep.add(channel.id);
      rendered.push(this.rowFor(channel, index, isFocused && index === this.focusIndex));
    }
    replaceChildren(this.rows, rendered);
    for (const id of this.rowNodes.keys()) {
      if (!keep.has(id)) this.rowNodes.delete(id);
    }

    // Only reference the active row while it is actually rendered.
    const focused = this.channels[this.focusIndex];
    if (focused && this.focusIndex >= range.start && this.focusIndex < range.end) {
      this.viewport.setAttribute("aria-activedescendant", rowId(focused));
    } else {
      this.viewport.removeAttribute("aria-activedescendant");
    }
  }

  /** Reuses the row node of a channel across frames so logos do not reload while
   * scrolling; only selection, focus and position are patched. */
  private rowFor(channel: ChannelViewModel, index: number, isFocused: boolean): HTMLElement {
    let row = this.rowNodes.get(channel.id);
    if (!row || row.dataset.group !== String(this.showGroup)) {
      row = this.buildRow(channel);
      this.rowNodes.set(channel.id, row);
    }
    const isSelected = channel.id === this.selectedId;
    row.classList.toggle("channel-row--selected", isSelected);
    row.classList.toggle("channel-row--focused", isFocused);
    row.setAttribute("aria-selected", String(isSelected));
    row.dataset.index = String(index);
    return row;
  }

  private buildRow(channel: ChannelViewModel): HTMLElement {
    const row = el(
      "div",
      { class: "channel-row", role: "option", id: rowId(channel), "data-group": String(this.showGroup) },
      [
        channelLogo(channel, this.failedLogos),
        el("div", { class: "channel-row__text" }, [
          el("span", { class: "channel-row__name", title: channel.name }, [channel.name]),
          this.showGroup && channel.groupName
            ? el("span", { class: "channel-row__group", title: channel.groupName }, [channel.groupName])
            : null,
        ]),
      ],
    );
    row.addEventListener("click", () => {
      this.focusIndex = Number(row.dataset.index ?? "0");
      this.controller.selectChannel(channel.id);
    });
    row.addEventListener("dblclick", () => void this.playback.play(channel));
    return row;
  }

  private onKeyDown(event: KeyboardEvent): void {
    if (this.channels.length === 0) return;
    const pageSize = Math.max(1, Math.floor(this.viewport.clientHeight / CHANNEL_ROW_HEIGHT) - 1);
    const moveTo = (index: number) => {
      this.focusIndex = Math.max(0, Math.min(this.channels.length - 1, index));
      this.revealFocused();
      this.renderWindow();
      event.preventDefault();
    };
    switch (event.key) {
      case "ArrowDown":
        return moveTo(this.focusIndex + 1);
      case "ArrowUp":
        return moveTo(this.focusIndex - 1);
      case "PageDown":
        return moveTo(this.focusIndex + pageSize);
      case "PageUp":
        return moveTo(this.focusIndex - pageSize);
      case "Home":
        return moveTo(0);
      case "End":
        return moveTo(this.channels.length - 1);
      case "Enter":
      case " ": {
        const channel = this.channels[this.focusIndex];
        if (channel) {
          this.controller.selectChannel(channel.id);
          if (event.key === "Enter") void this.playback.play(channel);
        }
        event.preventDefault();
        return;
      }
      default:
        return;
    }
  }

  private revealFocused(): void {
    this.viewport.scrollTop = scrollTopToReveal(
      this.focusIndex,
      this.viewport.scrollTop,
      this.viewport.clientHeight || CHANNEL_ROW_HEIGHT * 10,
      CHANNEL_ROW_HEIGHT,
    );
  }
}

function cssEscape(value: string): string {
  return typeof CSS !== "undefined" && "escape" in CSS ? CSS.escape(value) : value.replace(/["\\]/g, "\\$&");
}

function rowId(channel: ChannelViewModel): string {
  return `channel-${channel.id}`;
}

function channelsEmptyMessage(state: LiveTvState, source: SourceSummary | undefined): string | null {
  if (state.channelsStatus === "error") return state.channelsError ?? "Vela could not load cached channels.";
  if (state.channelsStatus === "loading" && state.channels.length === 0) return "Loading channels…";
  if (state.channels.length > 0) {
    if (state.visibleChannels.length > 0) return null;
    const query = state.searchQuery.trim();
    return query === "" ? "No channels in this category." : `No channels here match “${query}”.`;
  }
  if (!source) return null;
  switch (source.syncState.status) {
    case "refreshing":
      return "Updating channels…";
    case "error":
      return "Vela could not refresh this source. Your cached channels will remain available when possible.";
    default:
      return source.lastSyncAt === null
        ? "This source has not been synchronized yet."
        : "This source returned no channels.";
  }
}

/** Logo with a neutral initial as fallback. Broken URLs are remembered so rows
 * recreated while scrolling do not retry them. */
function channelLogo(channel: ChannelViewModel, failed: Set<string>): HTMLElement {
  const initial = (channel.name.trim().charAt(0) || "?").toUpperCase();
  const fallback = el("span", { class: "channel-logo channel-logo--fallback", "aria-hidden": "true" }, [initial]);
  if (channel.logoUrl === null || failed.has(channel.logoUrl)) return fallback;

  const image = el("img", {
    class: "channel-logo",
    src: channel.logoUrl,
    alt: "",
    loading: "lazy",
    decoding: "async",
  });
  const wrapper = el("span", { class: "channel-logo__frame" }, [image]);
  image.addEventListener("error", () => {
    if (channel.logoUrl) failed.add(channel.logoUrl);
    wrapper.replaceWith(fallback);
  });
  return wrapper;
}

/** Compact strip with the selected channel and its Play action. */
class ChannelDetails {
  readonly element: HTMLElement;

  private readonly summary: HTMLElement;
  private readonly playback: PlaybackController;

  constructor(playback: PlaybackController) {
    this.playback = playback;
    this.summary = el("div", { class: "channel-details__summary", "aria-live": "polite" });
    this.element = el("footer", { class: "channel-details" }, [this.summary]);
  }

  render(channel: ChannelViewModel | null, state: LiveTvState): void {
    if (state.channels.length === 0) {
      this.element.hidden = true;
      return;
    }
    this.element.hidden = false;
    if (channel === null) {
      replaceChildren(this.summary, [
        el("p", { class: "channel-details__hint" }, ["Select a channel to see its details."]),
      ]);
      replaceChildren(this.element, [this.summary]);
      return;
    }
    replaceChildren(this.summary, [
      channelLogo(channel, new Set<string>()),
      el("div", { class: "channel-details__text" }, [
        el("span", { class: "channel-details__name", title: channel.name }, [channel.name]),
        el("span", { class: "channel-details__meta" }, [channel.groupName ?? "Uncategorized"]),
      ]),
    ]);
    if (this.playback.isActive(channel.id)) {
      replaceChildren(this.element, [this.summary]);
      return;
    }
    const play = el("button", { type: "button", class: "button button--primary", "aria-label": `Play ${channel.name}` }, [
      "Play",
    ]);
    play.addEventListener("click", () => void this.playback.play(channel));
    replaceChildren(this.element, [this.summary, play]);
  }
}
