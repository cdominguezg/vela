import "./styles.css";

import { createTauriIptvApi } from "./api/tauri-iptv.ts";
import { createTauriPlaybackApi } from "./api/tauri-playback.ts";
import { el, svgIcon } from "./dom.ts";
import { LiveTvController } from "./live-tv/controller.ts";
import { mountLiveTvScreen } from "./live-tv/view.ts";
import { PlaybackController } from "./playback/controller.ts";
import { SourcesController } from "./sources/controller.ts";
import { mountSourcesScreen } from "./sources/view.ts";

const LIVE_TV_ICON = ["M4 6.5h16v10H4z", "M9 20h6", "M12 16.5V20"];
const SOURCES_ICON = ["M4 7h16", "M4 12h10", "M4 17h7", "M18.5 13.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 1 0 0-5z"];

const SCREENS = {
  liveTv: "liveTv",
  sources: "sources",
} as const;

type ScreenId = (typeof SCREENS)[keyof typeof SCREENS];

interface Screen {
  id: ScreenId;
  label: string;
  icon: string[];
  element: HTMLElement;
  navItem: HTMLButtonElement;
  onShow?: () => void;
  onHide?: () => void;
}

function mountApp(root: HTMLElement): void {
  const api = createTauriIptvApi();
  const sources = new SourcesController(api);
  const liveTv = new LiveTvController(api);
  const playback = new PlaybackController(createTauriPlaybackApi());

  const screens: Screen[] = [
    {
      id: SCREENS.liveTv,
      label: "Live TV",
      icon: LIVE_TV_ICON,
      ...screenShell(),
      onShow: () => void liveTv.load(),
      // The player has no controls on other screens.
      onHide: () => void playback.stop(),
    },
    { id: SCREENS.sources, label: "Sources", icon: SOURCES_ICON, ...screenShell() },
  ];

  let activeScreen: ScreenId | null = null;
  const show = (id: ScreenId) => {
    if (id === activeScreen) return;
    screens.find((screen) => screen.id === activeScreen)?.onHide?.();
    activeScreen = id;
    for (const screen of screens) {
      const isActive = screen.id === id;
      screen.element.hidden = !isActive;
      if (isActive) screen.navItem.setAttribute("aria-current", "page");
      else screen.navItem.removeAttribute("aria-current");
      if (isActive) screen.onShow?.();
    }
  };

  for (const screen of screens) {
    screen.navItem.append(svgIcon(screen.icon, "nav-item__icon"), screen.label);
    screen.navItem.addEventListener("click", () => show(screen.id));
  }

  const sidebar = el("aside", { class: "sidebar" }, [
    el("span", { class: "sidebar__brand" }, ["VELA"]),
    el("nav", { class: "sidebar__nav", "aria-label": "Main" }, screens.map((screen) => screen.navItem)),
  ]);
  const main = el("main", { class: "main" }, screens.map((screen) => screen.element));
  root.append(el("div", { class: "app" }, [sidebar, main]));

  const screenElement = (id: ScreenId): HTMLElement => {
    const screen = screens.find((candidate) => candidate.id === id);
    if (!screen) throw new Error(`Unknown screen ${id}`);
    return screen.element;
  };
  mountLiveTvScreen(screenElement(SCREENS.liveTv), liveTv, playback, {
    onAddSource: () => {
      show(SCREENS.sources);
      sources.openAddDialog();
    },
  });
  mountSourcesScreen(screenElement(SCREENS.sources), sources);

  // Subscribe before loading so no startup sync event is missed.
  void Promise.all([sources.listenToSyncEvents(), liveTv.listenToSyncEvents(), playback.listen()]).then(() => {
    void sources.load();
    show(SCREENS.liveTv);
  });
}

function screenShell(): { element: HTMLElement; navItem: HTMLButtonElement } {
  const element = el("div", { class: "screen" });
  element.hidden = true;
  return {
    element,
    navItem: el("button", { type: "button", class: "nav-item" }),
  };
}

const root = document.getElementById("app");
if (root) mountApp(root);
