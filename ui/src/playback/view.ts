// Player: a box with floating controls. The backend shows the native video behind
// the page, so while it plays the box is a transparent hole (see styles.css).

import { el, svgIcon } from "../dom.ts";
import type { PlaybackController, PlaybackState } from "./controller.ts";

const STATUS_LABELS = {
  loading: "Loading…",
  playing: "Live",
  reconnecting: "Reconnecting…",
  failed: "Not available",
} as const;

const SPEAKER = "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z";
const ICONS = {
  volume: [SPEAKER, "M15.5 9a4.2 4.2 0 0 1 0 6", "M18 6.5a7.8 7.8 0 0 1 0 11"],
  muted: [SPEAKER, "M16 9.5l5 5", "M21 9.5l-5 5"],
  enterFullscreen: ["M4 9V4h5", "M20 9V4h-5", "M4 15v5h5", "M20 15v5h-5"],
  exitFullscreen: ["M9 4v5H4", "M15 4v5h5", "M9 20v-5H4", "M15 20v-5h5"],
};

const HIDE_CONTROLS_AFTER_MS = 2500;

export class PlayerPanel {
  readonly element: HTMLElement;

  private readonly controller: PlaybackController;
  private readonly title = el("span", { class: "player__title" });
  private readonly status = el("span", { class: "player__status", role: "status" });
  private readonly mute = iconButton();
  private readonly volume = el("input", {
    type: "range",
    class: "player__volume",
    min: "0",
    max: "100",
    step: "1",
    "aria-label": "Volume",
  });
  private readonly fullscreen = iconButton();
  private readonly retry = el("button", { type: "button", class: "button button--secondary" }, ["Retry"]);
  private readonly message = el("p", { class: "player__message" });
  private readonly bar: HTMLElement;
  private hideTimer: number | undefined;

  constructor(controller: PlaybackController) {
    this.controller = controller;
    const stop = el("button", { type: "button", class: "button button--quiet" }, ["Stop"]);
    stop.addEventListener("click", () => void controller.stop());
    this.mute.addEventListener("click", () => controller.toggleMute());
    this.volume.addEventListener("input", () => controller.setVolume(this.volume.valueAsNumber));
    this.fullscreen.addEventListener("click", () => this.toggleFullscreen());
    this.retry.addEventListener("click", () => {
      const state = controller.getState();
      if (state.status === "failed") void controller.play(state.channel);
    });

    this.bar = el("div", { class: "player__controls" }, [
      this.title,
      this.status,
      this.mute,
      this.volume,
      this.fullscreen,
      stop,
    ]);
    this.element = el("section", { class: "player", "aria-label": "Player" }, [this.message, this.retry, this.bar]);
    this.element.addEventListener("dblclick", (event) => {
      if (event.target === this.element) this.toggleFullscreen();
    });

    // Covers window resizes, layout changes and the screen being hidden.
    new ResizeObserver(() => this.placeVideo()).observe(this.element);
    window.addEventListener("resize", () => this.placeVideo());
    this.element.addEventListener("mousemove", () => this.showControls());
    document.addEventListener("keydown", (event) => this.onKeyDown(event));

    controller.subscribe((state) => this.render(state));
    controller.subscribeControls(() => this.render(controller.getState()));
    this.render(controller.getState());
  }

  private render(state: PlaybackState): void {
    const { volume, isMuted, isFullscreen } = this.controller.getControls();
    this.element.hidden = state.status === "idle";
    document.documentElement.classList.toggle("is-player-fullscreen", isFullscreen);
    if (state.status !== "idle") {
      this.title.textContent = state.channel.name;
      this.title.title = state.channel.name;
      this.status.textContent = STATUS_LABELS[state.status];
      this.message.textContent = messageFor(state);
      this.retry.hidden = state.status !== "failed";
    }
    this.volume.value = String(isMuted ? 0 : volume);
    setIcon(this.mute, isMuted ? ICONS.muted : ICONS.volume, isMuted ? "Unmute" : "Mute");
    setIcon(
      this.fullscreen,
      isFullscreen ? ICONS.exitFullscreen : ICONS.enterFullscreen,
      isFullscreen ? "Exit fullscreen" : "Enter fullscreen",
    );
    this.placeVideo();
    this.showControls();
  }

  private toggleFullscreen(): void {
    void this.controller.setFullscreen(!this.controller.getControls().isFullscreen);
  }

  private onKeyDown(event: KeyboardEvent): void {
    if (this.controller.getState().status === "idle" || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.target instanceof HTMLInputElement && event.target.type === "search") return;
    this.showControls();
    const { isFullscreen } = this.controller.getControls();
    if (event.key === "Escape" && isFullscreen) void this.controller.setFullscreen(false);
    else if (event.key === "f" && !event.repeat) this.toggleFullscreen();
    else if (event.key === "m" && !event.repeat) this.controller.toggleMute();
    else return;
    event.preventDefault();
  }

  /** Shows the controls and hides them again after a while without input. */
  private showControls(): void {
    window.clearTimeout(this.hideTimer);
    this.setControlsHidden(false);
    if (this.controller.getState().status !== "playing") return;
    this.hideTimer = window.setTimeout(() => {
      if (this.areControlsInUse()) this.showControls();
      else this.setControlsHidden(true);
    }, HIDE_CONTROLS_AFTER_MS);
  }

  /** Pointed at, or focused with the keyboard. */
  private areControlsInUse(): boolean {
    return this.bar.matches(":hover") || this.bar.querySelector(":focus-visible") !== null;
  }

  private setControlsHidden(areHidden: boolean): void {
    this.element.classList.toggle("player--controls-hidden", areHidden);
  }

  private placeVideo(): void {
    const { x, y, width, height } = this.element.getBoundingClientRect();
    const isVisible = this.controller.getState().status === "playing" && width > 0 && height > 0;
    document.documentElement.classList.toggle("has-video", isVisible);
    this.controller.setVideoBounds(isVisible ? { x, y, width, height } : null);
  }
}

function messageFor(state: PlaybackState): string {
  if (state.status === "failed") return state.message;
  return state.status === "reconnecting" ? "The connection was lost. Trying to recover the channel…" : "";
}

function iconButton(): HTMLButtonElement {
  return el("button", { type: "button", class: "button button--quiet player__icon-button" });
}

function setIcon(button: HTMLButtonElement, icon: string[], label: string): void {
  if (button.getAttribute("aria-label") === label) return;
  button.setAttribute("aria-label", label);
  button.title = label;
  button.replaceChildren(svgIcon(icon, "player__icon"));
}
