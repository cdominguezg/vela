// DOM rendering of the Sources screen. The controller owns all state; this module
// renders it and forwards user intent back as controller actions.

import { SOURCE_TYPES } from "../api/iptv.ts";
import { append, el, replaceChildren } from "../dom.ts";
import type { DialogState, SourcesController, SourcesState } from "./controller.ts";
import {
  describeSyncStatus,
  formatExactTime,
  formatRelativeTime,
  sourceTypeLabel,
} from "./format.ts";
import type { SourceConnection, SourceSummary, SourceType } from "./model.ts";
import { fieldsFor, type FieldErrors, type FormField, type SourceFormValues } from "./validation.ts";

const RELATIVE_TIME_REFRESH_MS = 60_000;

export function mountSourcesScreen(root: HTMLElement, controller: SourcesController): void {
  const addButton = button("Add Source", "primary", () => controller.openAddDialog());
  const listContainer = el("section", { class: "source-list", "aria-label": "Configured sources" });
  const page = el("div", { class: "page" }, [
    el("header", { class: "page-header" }, [
      el("div", {}, [
        el("h1", { class: "page-header__title" }, ["Sources"]),
        el("p", { class: "page-header__description" }, [
          "Manage the IPTV providers connected to Vela.",
        ]),
      ]),
      addButton,
    ]),
    listContainer,
  ]);
  root.append(page);

  const dialogs = new DialogHost(root, controller);

  const render = (state: SourcesState) => {
    renderList(listContainer, state, controller);
    dialogs.render(state);
  };
  controller.subscribe(render);
  render(controller.getState());

  setInterval(() => renderList(listContainer, controller.getState(), controller), RELATIVE_TIME_REFRESH_MS);
}

/** Re-renders the list, keeping keyboard focus on the same source action when the
 * focused row survives the update. */
function renderList(container: HTMLElement, state: SourcesState, controller: SourcesController): void {
  const focused = focusedAction(container);
  renderListContent(container, state, controller);
  if (focused) restoreFocus(container, focused);
}

interface FocusedAction {
  sourceId: string;
  action: string;
}

function focusedAction(container: HTMLElement): FocusedAction | null {
  const active = document.activeElement;
  if (!(active instanceof HTMLElement) || !container.contains(active)) return null;
  const sourceId = active.closest<HTMLElement>("[data-source-id]")?.dataset.sourceId;
  const action = active.dataset.action;
  return sourceId && action ? { sourceId, action } : null;
}

function restoreFocus(container: HTMLElement, focused: FocusedAction): void {
  const row = container.querySelector<HTMLElement>(`[data-source-id="${focused.sourceId}"]`);
  if (!row) return;
  const same = row.querySelector<HTMLButtonElement>(`[data-action="${focused.action}"]`);
  const target = same && !same.disabled
    ? same
    : row.querySelector<HTMLButtonElement>("button[data-action]:not(:disabled)");
  target?.focus();
}

function renderListContent(container: HTMLElement, state: SourcesState, controller: SourcesController): void {
  if (state.status === "loading") {
    replaceChildren(container, [el("p", { class: "source-list__placeholder" }, ["Loading sources…"])]);
    return;
  }
  if (state.status === "error") {
    replaceChildren(container, [
      el("div", { class: "source-list__placeholder", role: "alert" }, [
        state.loadError ?? "Vela could not load your sources.",
        " ",
        button("Retry", "quiet", () => void controller.load()),
      ]),
    ]);
    return;
  }
  if (state.sources.length === 0) {
    replaceChildren(container, [
      el("div", { class: "empty-state" }, [
        el("h2", { class: "empty-state__title" }, ["No sources yet"]),
        el("p", { class: "empty-state__text" }, [
          "Add an M3U playlist or an Xtream Codes account to start watching live TV in Vela.",
        ]),
        button("Add Source", "primary", () => controller.openAddDialog()),
      ]),
    ]);
    return;
  }
  replaceChildren(
    container,
    state.sources.map((source) => renderSourceRow(source, controller)),
  );
}

function renderSourceRow(source: SourceSummary, controller: SourcesController): HTMLElement {
  const status = describeSyncStatus(source);
  const isRefreshing = source.syncState.status === "refreshing";
  const now = new Date();

  const meta = el("div", { class: "source-row__meta" }, [
    el("span", {}, [sourceTypeLabel(source.sourceType)]),
    el("span", { class: "source-row__separator", "aria-hidden": "true" }, ["·"]),
    el("span", { class: `status status--${status.tone}`, "aria-live": "polite" }, [
      el("span", { class: "status__dot", "aria-hidden": "true" }),
      status.label,
    ]),
  ]);
  if (source.lastSyncAt !== null) {
    append(meta, [
      el("span", { class: "source-row__separator", "aria-hidden": "true" }, ["·"]),
      el("span", { title: formatExactTime(source.lastSyncAt) }, [
        `Updated ${formatRelativeTime(source.lastSyncAt, now).toLowerCase()}`,
      ]),
    ]);
  }

  const refresh = button("Refresh", "quiet", () => void controller.refreshSource(source.id));
  refresh.disabled = isRefreshing;
  refresh.dataset.action = "refresh";
  refresh.setAttribute("aria-label", `Refresh ${source.name}`);
  const edit = button("Edit", "quiet", () => void controller.openEditDialog(source.id));
  edit.dataset.action = "edit";
  edit.setAttribute("aria-label", `Edit ${source.name}`);
  const remove = button("Delete", "quiet", () => controller.openDeleteDialog(source.id));
  remove.disabled = isRefreshing;
  remove.dataset.action = "delete";
  remove.setAttribute("aria-label", `Delete ${source.name}`);

  return el("article", { class: "source-row", "data-source-id": source.id }, [
    el("div", { class: "source-row__info" }, [
      el("h2", { class: "source-row__name" }, [source.name]),
      meta,
      status.detail && el("p", { class: "source-row__error" }, [`Error: ${status.detail}`]),
    ]),
    el("div", { class: "source-row__actions" }, [refresh, edit, remove]),
  ]);
}

type ButtonVariant = "primary" | "secondary" | "quiet" | "destructive";

function button(label: string, variant: ButtonVariant, onClick: () => void): HTMLButtonElement {
  const element = el("button", { type: "button", class: `button button--${variant}` }, [label]);
  element.addEventListener("click", onClick);
  return element;
}

interface MountedDialog {
  element: HTMLDialogElement;
  update(state: SourcesState): void;
}

/** Keeps at most one <dialog> mounted, rebuilding it only when the dialog kind or
 * target changes so typed form values survive state updates. */
class DialogHost {
  private current: { key: string; mounted: MountedDialog } | null = null;
  private readonly root: HTMLElement;
  private readonly controller: SourcesController;

  constructor(root: HTMLElement, controller: SourcesController) {
    this.root = root;
    this.controller = controller;
  }

  render(state: SourcesState): void {
    const key = dialogKey(state.dialog);
    if (this.current && this.current.key !== key) {
      this.current.mounted.element.remove();
      this.current = null;
    }
    if (state.dialog === null) return;
    if (this.current === null) {
      const mounted = this.build(state.dialog, state);
      this.root.append(mounted.element);
      mounted.element.showModal();
      this.current = { key, mounted };
    }
    this.current.mounted.update(state);
  }

  private build(dialog: DialogState, state: SourcesState): MountedDialog {
    switch (dialog.kind) {
      case "add":
        return dialog.sourceType === null
          ? this.buildTypeSelector()
          : this.buildForm({ mode: "add", sourceType: dialog.sourceType });
      case "edit": {
        const source = requireSource(state, dialog.sourceId);
        return dialog.connection === null
          ? this.buildLoadingEdit(source)
          : this.buildForm({
              mode: "edit",
              sourceType: source.sourceType,
              source,
              connection: dialog.connection,
            });
      }
      case "delete":
        return this.buildDeleteConfirmation(requireSource(state, dialog.sourceId));
    }
  }

  private shell(title: string, description: string | null, content: Node[], footer: Node[]): HTMLDialogElement {
    const dialog = el("dialog", { class: "dialog", "aria-labelledby": "dialog-title" }, [
      el("div", { class: "dialog__body" }, [
        el("h2", { class: "dialog__title", id: "dialog-title" }, [title]),
        description && el("p", { class: "dialog__description" }, [description]),
        el("div", { class: "dialog__content" }, content),
        el("footer", { class: "dialog__footer" }, footer),
      ]),
    ]);
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      this.controller.closeDialog();
    });
    // The browser may close the dialog without a cancel event (e.g. repeated Escape).
    // Keep the controller in sync, or reopen while a submission is still running.
    dialog.addEventListener("close", () => {
      this.controller.closeDialog();
      if (this.controller.getState().dialog !== null) dialog.showModal();
    });
    return dialog;
  }

  private buildTypeSelector(): MountedDialog {
    const options = el("div", { class: "type-options" }, [
      typeOption("M3U / M3U8", "Connect using a playlist URL.", () =>
        this.controller.selectSourceType(SOURCE_TYPES.m3u),
      ),
      typeOption("Xtream Codes", "Connect using server, username, and password.", () =>
        this.controller.selectSourceType(SOURCE_TYPES.xtream),
      ),
    ]);
    const element = this.shell("Add Source", "Choose how Vela should connect to your provider.", [options], [
      button("Cancel", "secondary", () => this.controller.closeDialog()),
    ]);
    return { element, update: () => undefined };
  }

  private buildLoadingEdit(source: SourceSummary): MountedDialog {
    const errorBox = el("div", { class: "form-error", role: "alert" });
    const element = this.shell(
      `Edit “${source.name}”`,
      null,
      [errorBox, el("p", { class: "source-list__placeholder" }, ["Loading connection details…"])],
      [button("Cancel", "secondary", () => this.controller.closeDialog())],
    );
    return {
      element,
      update: (state) => {
        errorBox.textContent = state.formError ?? "";
      },
    };
  }

  private buildForm(config: {
    mode: "add" | "edit";
    sourceType: SourceType;
    source?: SourceSummary;
    connection?: SourceConnection;
  }): MountedDialog {
    const isEdit = config.mode === "edit";
    const source = config.source;
    const fields = fieldsFor(config.sourceType);
    const initial: SourceFormValues = {
      name: source?.name ?? "",
      url: config.connection?.url ?? "",
      username: config.connection?.username ?? "",
      password: "",
    };
    const form = buildForm(fields, initial, {
      passwordHint: isEdit ? "Leave blank to keep the current password." : null,
    });
    const errorBox = el("div", { class: "form-error", role: "alert" });
    const cancel = button("Cancel", "secondary", () => this.controller.closeDialog());
      const back = isEdit
      ? null
      : button("Back", "quiet", () => this.controller.backToSourceTypes());
    if (back) back.classList.add("dialog__footer-start");

    form.element.addEventListener("submit", (event) => {
      event.preventDefault();
      void this.controller.submitSource(form.getValues());
    });
    // A hidden submit button keeps Enter-to-submit working with several fields.
    const implicitSubmit = el("button", { type: "submit", tabindex: "-1", "aria-hidden": "true" });
    implicitSubmit.hidden = true;
    form.element.append(implicitSubmit);
    const visibleSubmit = button(isEdit ? "Save" : "Connect", "primary", () => form.element.requestSubmit());
    const title = isEdit
      ? `Edit “${source?.name ?? ""}”`
      : `Add ${sourceTypeLabel(config.sourceType)} source`;
    const description = isEdit
      ? null
      : config.sourceType === SOURCE_TYPES.xtream
        ? "Vela will check the account before saving it."
        : "Vela will download the playlist before saving it.";
    const element = this.shell(title, description, [errorBox, form.element], [back, cancel, visibleSubmit].filter(
      (node): node is HTMLButtonElement => node !== null,
    ));

    return {
      element,
      update: (state) => {
        errorBox.textContent = state.formError ?? "";
        form.setErrors(state.fieldErrors);
        form.setDisabled(state.isSubmitting);
        cancel.disabled = state.isSubmitting;
        if (back) back.disabled = state.isSubmitting;
        visibleSubmit.disabled = state.isSubmitting;
        visibleSubmit.textContent = state.isSubmitting
          ? isEdit
            ? "Saving…"
            : "Connecting…"
          : isEdit
            ? "Save"
            : "Connect";
      },
    };
  }

  private buildDeleteConfirmation(source: SourceSummary): MountedDialog {
    const errorBox = el("div", { class: "form-error", role: "alert" });
    const cancel = button("Cancel", "secondary", () => this.controller.closeDialog());
    const confirm = button("Delete", "destructive", () => void this.controller.confirmDelete());
    const element = this.shell(
      `Delete “${source.name}”?`,
      "This will remove the source and its cached channels from Vela.",
      [errorBox],
      [cancel, confirm],
    );
    return {
      element,
      update: (state) => {
        errorBox.textContent = state.formError ?? "";
        cancel.disabled = state.isSubmitting;
        confirm.disabled = state.isSubmitting;
        confirm.textContent = state.isSubmitting ? "Deleting…" : "Delete";
      },
    };
  }
}

function dialogKey(dialog: DialogState | null): string {
  if (dialog === null) return "";
  switch (dialog.kind) {
    case "add":
      return `add:${dialog.sourceType ?? ""}`;
    case "edit":
      return `edit:${dialog.sourceId}:${dialog.connection === null ? "loading" : "ready"}`;
    default:
      return `${dialog.kind}:${dialog.sourceId}`;
  }
}

function requireSource(state: SourcesState, sourceId: string): SourceSummary {
  const source = state.sources.find((candidate) => candidate.id === sourceId);
  if (!source) throw new Error(`Unknown source ${sourceId}`);
  return source;
}

function typeOption(name: string, description: string, onSelect: () => void): HTMLButtonElement {
  const option = el("button", { type: "button", class: "type-option" }, [
    el("span", { class: "type-option__name" }, [name]),
    el("span", { class: "type-option__description" }, [description]),
  ]);
  option.addEventListener("click", onSelect);
  return option;
}

interface BuiltForm {
  element: HTMLFormElement;
  getValues(): SourceFormValues;
  setErrors(errors: FieldErrors): void;
  setDisabled(isDisabled: boolean): void;
}

function buildForm(
  fields: readonly FormField[],
  initial: SourceFormValues,
  options: { passwordHint: string | null },
): BuiltForm {
  const inputs = new Map<FormField["name"], HTMLInputElement>();
  const errors = new Map<FormField["name"], HTMLElement>();
  const element = el("form", { class: "form", novalidate: "" });

  fields.forEach((field, index) => {
    const id = `source-field-${field.name}`;
    const errorId = `${id}-error`;
    const input = el("input", {
      id,
      name: field.name,
      type: field.inputType,
      class: "field__input",
      placeholder: field.placeholder ?? "",
      autocomplete: field.autocomplete ?? "off",
      spellcheck: "false",
    });
    input.value = initial[field.name];
    if (index === 0) input.autofocus = true;
    const error = el("p", { class: "field__error", id: errorId });
    input.addEventListener("input", () => {
      error.textContent = "";
      input.removeAttribute("aria-invalid");
    });
    inputs.set(field.name, input);
    errors.set(field.name, error);

    const hint =
      field.name === "password" && options.passwordHint
        ? el("p", { class: "field__hint" }, [options.passwordHint])
        : null;
    element.append(
      el("div", { class: "field" }, [
        el("label", { class: "field__label", for: id }, [field.label]),
        input,
        hint,
        error,
      ]),
    );
  });

  return {
    element,
    getValues: () => ({
      name: inputs.get("name")?.value ?? "",
      url: inputs.get("url")?.value ?? "",
      username: inputs.get("username")?.value ?? "",
      password: inputs.get("password")?.value ?? "",
    }),
    setErrors: (fieldErrors) => {
      for (const [name, input] of inputs) {
        const message = fieldErrors[name];
        const error = errors.get(name);
        if (error) error.textContent = message ?? "";
        if (message) {
          input.setAttribute("aria-invalid", "true");
          input.setAttribute("aria-describedby", `${input.id}-error`);
        } else {
          input.removeAttribute("aria-invalid");
        }
      }
    },
    setDisabled: (isDisabled) => {
      for (const input of inputs.values()) input.disabled = isDisabled;
    },
  };
}
