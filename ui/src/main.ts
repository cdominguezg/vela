import "./styles.css";

import { createTauriIptvApi } from "./api/tauri-iptv.ts";
import { el, svgIcon } from "./dom.ts";
import { SourcesController } from "./sources/controller.ts";
import { mountSourcesScreen } from "./sources/view.ts";

const SOURCES_ICON = ["M4 7h16", "M4 12h10", "M4 17h7", "M18.5 13.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 1 0 0-5z"];

function mountApp(root: HTMLElement): void {
  const screen = el("main", { class: "main" });
  const navItem = el("button", { type: "button", class: "nav-item", "aria-current": "page" }, [
    svgIcon(SOURCES_ICON, "nav-item__icon"),
    "Sources",
  ]);
  const sidebar = el("aside", { class: "sidebar" }, [
    el("span", { class: "sidebar__brand" }, ["VELA"]),
    el("nav", { class: "sidebar__nav", "aria-label": "Main" }, [navItem]),
  ]);
  root.append(el("div", { class: "app" }, [sidebar, screen]));

  const controller = new SourcesController(createTauriIptvApi());
  mountSourcesScreen(screen, controller);
  // Subscribe before loading so no startup sync event is missed.
  void controller.listenToSyncEvents().then(() => controller.load());
}

const root = document.getElementById("app");
if (root) mountApp(root);
