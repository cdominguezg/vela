// State and actions of the Sources screen. Pure of DOM so it can be tested with
// a fake API; the view subscribes and renders whatever state it is given.

import { ERROR_KINDS, type IptvApi } from "../api/iptv.ts";
import { describeError } from "./format.ts";
import {
  applySyncState,
  toSourceConnection,
  toSourceSummary,
  toSyncStateChange,
  type SourceConnection,
  type SourceSummary,
  type SourceType,
  type SyncStateChange,
} from "./model.ts";
import {
  validateSourceForm,
  type FieldErrors,
  type SourceFormValues,
} from "./validation.ts";

export type DialogState =
  | { kind: "add"; sourceType: SourceType | null }
  /** `connection` is null while the editable details are still loading. */
  | { kind: "edit"; sourceId: string; connection: SourceConnection | null }
  | { kind: "delete"; sourceId: string };

export interface SourcesState {
  status: "loading" | "ready" | "error";
  loadError: string | null;
  sources: SourceSummary[];
  dialog: DialogState | null;
  isSubmitting: boolean;
  formError: string | null;
  fieldErrors: FieldErrors;
}

type Listener = (state: SourcesState) => void;

const INITIAL_STATE: SourcesState = {
  status: "loading",
  loadError: null,
  sources: [],
  dialog: null,
  isSubmitting: false,
  formError: null,
  fieldErrors: {},
};

export class SourcesController {
  private state: SourcesState = INITIAL_STATE;
  private readonly listeners = new Set<Listener>();
  private readonly api: IptvApi;

  constructor(api: IptvApi) {
    this.api = api;
  }

  getState(): SourcesState {
    return this.state;
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Reads cached sources. Never triggers provider synchronization. */
  async load(): Promise<void> {
    this.update({ status: "loading", loadError: null });
    try {
      const sources = (await this.api.listSources()).map(toSourceSummary);
      this.update({ status: "ready", sources });
    } catch (error) {
      this.update({ status: "error", loadError: describeError(error).message });
    }
  }

  async listenToSyncEvents(): Promise<() => void> {
    return this.api.onSyncStateChanged((event) => this.handleSyncEvent(toSyncStateChange(event)));
  }

  handleSyncEvent(change: SyncStateChange): void {
    this.update({
      sources: this.state.sources.map((source) =>
        source.id === change.sourceId ? applySyncState(source, change.state) : source,
      ),
    });
  }

  findSource(sourceId: string): SourceSummary | undefined {
    return this.state.sources.find((source) => source.id === sourceId);
  }

  openAddDialog(): void {
    this.openDialog({ kind: "add", sourceType: null });
  }

  selectSourceType(sourceType: SourceType): void {
    if (this.state.dialog?.kind !== "add") return;
    this.update({ dialog: { kind: "add", sourceType }, formError: null, fieldErrors: {} });
  }

  backToSourceTypes(): void {
    if (this.state.dialog?.kind !== "add") return;
    this.update({ dialog: { kind: "add", sourceType: null }, formError: null, fieldErrors: {} });
  }

  /** Opens the edit dialog and loads the connection details on demand, so URLs
   * that may carry credentials never live in the list state. */
  async openEditDialog(sourceId: string): Promise<void> {
    if (!this.findSource(sourceId) || this.state.isSubmitting) return;
    this.openDialog({ kind: "edit", sourceId, connection: null });
    try {
      const connection = toSourceConnection(await this.api.getSourceConnection(sourceId));
      if (this.isEditing(sourceId)) this.update({ dialog: { kind: "edit", sourceId, connection } });
    } catch (error) {
      if (this.isEditing(sourceId)) this.update({ formError: describeError(error).message });
    }
  }

  private isEditing(sourceId: string): boolean {
    return this.state.dialog?.kind === "edit" && this.state.dialog.sourceId === sourceId;
  }

  openDeleteDialog(sourceId: string): void {
    if (this.findSource(sourceId)) this.openDialog({ kind: "delete", sourceId });
  }

  closeDialog(): void {
    if (this.state.isSubmitting) return;
    this.update({ dialog: null, formError: null, fieldErrors: {} });
  }

  /** Validates locally, then creates or updates through the backend, which is
   * authoritative for whether the provider actually works. */
  async submitSource(values: SourceFormValues): Promise<void> {
    const dialog = this.state.dialog;
    if (this.state.isSubmitting || dialog === null || dialog.kind === "delete") return;

    if (dialog.kind === "edit" && dialog.connection === null) return;
    const target = dialog.kind === "edit" ? this.findSource(dialog.sourceId) : undefined;
    const sourceType = dialog.kind === "edit" ? target?.sourceType : dialog.sourceType;
    if (!sourceType) return;

    const validation = validateSourceForm(sourceType, values, {
      isPasswordOptional: dialog.kind === "edit",
    });
    if (!validation.isValid) {
      this.update({ fieldErrors: validation.errors, formError: null });
      return;
    }

    this.update({ isSubmitting: true, formError: null, fieldErrors: {} });
    try {
      const saved = toSourceSummary(
        dialog.kind === "edit" && target
          ? await this.api.updateSource(target.id, validation.input)
          : await this.api.createSource(validation.input),
      );
      const sources = target
        ? this.state.sources.map((source) => (source.id === saved.id ? saved : source))
        : [...this.state.sources, saved];
      this.update({ sources, dialog: null, isSubmitting: false });
    } catch (error) {
      this.update({ isSubmitting: false, formError: describeError(error).message });
    }
  }

  async refreshSource(sourceId: string): Promise<void> {
    const source = this.findSource(sourceId);
    if (!source || source.syncState.status === "refreshing") return;

    this.handleSyncEvent({ sourceId, state: { status: "refreshing" } });
    try {
      const result = await this.api.refreshSource(sourceId);
      this.handleSyncEvent({
        sourceId,
        state: {
          status: "success",
          channelCount: result.channel_count,
          lastSyncAt: new Date(result.last_sync_at),
        },
      });
    } catch (error) {
      const described = describeError(error);
      // A refresh already running in the backend is not a failure; its events will follow.
      if (described.kind === ERROR_KINDS.alreadyRefreshing) return;
      this.handleSyncEvent({
        sourceId,
        state: { status: "error", kind: described.kind, message: described.message },
      });
    }
  }

  async confirmDelete(): Promise<void> {
    const dialog = this.state.dialog;
    if (this.state.isSubmitting || dialog?.kind !== "delete") return;

    this.update({ isSubmitting: true, formError: null });
    try {
      await this.api.deleteSource(dialog.sourceId);
      this.update({
        sources: this.state.sources.filter((source) => source.id !== dialog.sourceId),
        dialog: null,
        isSubmitting: false,
      });
    } catch (error) {
      this.update({ isSubmitting: false, formError: describeError(error).message });
    }
  }

  private openDialog(dialog: DialogState): void {
    if (this.state.isSubmitting) return;
    this.update({ dialog, formError: null, fieldErrors: {} });
  }

  private update(patch: Partial<SourcesState>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) listener(this.state);
  }
}
