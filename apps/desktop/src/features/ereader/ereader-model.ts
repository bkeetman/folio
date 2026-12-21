import type {
  EReaderBook,
  EReaderDevice,
  ScanProgress,
  SyncProgress,
  SyncQueueItem,
  SyncResult,
} from "../../types/library";

/** The long-running device operation, if any. Only one runs at a time. */
export type EreaderOperation =
  | { kind: "none" }
  | { kind: "scanning"; deviceId: string }
  | { kind: "syncing"; deviceId: string | null };

/** The last finished operation, kept until dismissed or replaced. */
export type EreaderOutcome =
  | { kind: "success"; deviceId: string | null; summary: string; errorCount: number }
  | { kind: "failure"; operation: "scan" | "sync"; deviceId: string | null; message: string };

export type EreaderState = {
  /** False in the browser preview: there is no native eReader bridge. */
  supported: boolean;
  devices: EReaderDevice[];
  selectedDeviceId: string | null;
  books: EReaderBook[];
  queue: SyncQueueItem[];
  operation: EreaderOperation;
  scanProgress: ScanProgress | null;
  syncProgress: SyncProgress | null;
  outcome: EreaderOutcome | null;
  syncDialogOpen: boolean;
};

/** What the route shows, derived from the state. */
export type EreaderStatus =
  | { kind: "unsupported" }
  | { kind: "disconnected"; hasDevices: boolean }
  | { kind: "idle"; deviceId: string }
  | { kind: "scanning"; deviceId: string; progress: ScanProgress | null }
  | { kind: "syncing"; deviceId: string | null; progress: SyncProgress | null }
  | Extract<EreaderOutcome, { kind: "success" }>
  | Extract<EreaderOutcome, { kind: "failure" }>;

export type EreaderEvent =
  | { type: "devices-loaded"; devices: EReaderDevice[] }
  | { type: "devices-load-failed" }
  | { type: "device-selected"; deviceId: string | null }
  | { type: "device-added"; device: EReaderDevice }
  | { type: "device-removed"; deviceId: string }
  | { type: "books-loaded"; books: EReaderBook[] }
  | { type: "queue-loaded"; queue: SyncQueueItem[] }
  | { type: "queue-load-failed" }
  | { type: "queue-item-added"; item: SyncQueueItem }
  | { type: "queue-item-removed"; queueId: string }
  | { type: "scan-started"; deviceId: string }
  | { type: "scan-progressed"; progress: ScanProgress }
  | { type: "scan-succeeded"; books: EReaderBook[] }
  | { type: "scan-failed"; message: string }
  | { type: "scan-progress-cleared" }
  | { type: "sync-dialog-opened" }
  | { type: "sync-dialog-closed" }
  | { type: "sync-started"; deviceId: string }
  | { type: "sync-progressed"; progress: SyncProgress }
  | { type: "sync-succeeded"; result: SyncResult }
  | { type: "sync-failed"; message: string }
  | { type: "outcome-dismissed" };

export type EreaderModel = {
  getSnapshot: () => EreaderState;
  dispatch: (event: EreaderEvent) => void;
  subscribe: (listener: () => void) => () => void;
};

export function initialEreaderState(supported: boolean): EreaderState {
  return {
    supported,
    devices: [],
    selectedDeviceId: null,
    books: [],
    queue: [],
    operation: { kind: "none" },
    scanProgress: null,
    syncProgress: null,
    outcome: null,
    syncDialogOpen: false,
  };
}

/** Same wording the status bar and activity log have always used. */
export function formatSyncSummary(result: SyncResult): string {
  const parts: string[] = [];
  if (result.added > 0) parts.push(`${result.added} added`);
  if (result.removed > 0) parts.push(`${result.removed} removed`);
  if (result.imported > 0) parts.push(`${result.imported} imported`);
  if (result.updated > 0) parts.push(`${result.updated} updated`);
  if (result.errors.length > 0) parts.push(`${result.errors.length} errors`);
  return parts.join(", ");
}

export function selectedEreaderDevice(state: EreaderState): EReaderDevice | null {
  return state.devices.find((device) => device.id === state.selectedDeviceId) ?? null;
}

export function pendingEreaderQueue(state: EreaderState): SyncQueueItem[] {
  return state.queue.filter((item) => item.status === "pending");
}

export function reduceEreader(state: EreaderState, event: EreaderEvent): EreaderState {
  if (!state.supported) return state;
  switch (event.type) {
    case "devices-loaded":
      return {
        ...state,
        devices: event.devices,
        selectedDeviceId:
          state.selectedDeviceId ?? (event.devices.length > 0 ? event.devices[0].id : null),
      };
    case "devices-load-failed":
      return { ...state, devices: [] };
    case "device-selected":
      if (event.deviceId === state.selectedDeviceId) return state;
      return { ...state, selectedDeviceId: event.deviceId, outcome: null };
    case "device-added":
      return {
        ...state,
        devices: [...state.devices, event.device],
        selectedDeviceId: event.device.id,
        outcome: null,
      };
    case "device-removed":
      return {
        ...state,
        devices: state.devices.filter((device) => device.id !== event.deviceId),
        selectedDeviceId:
          state.selectedDeviceId === event.deviceId ? null : state.selectedDeviceId,
      };
    case "books-loaded":
      return { ...state, books: event.books };
    case "queue-loaded":
      return { ...state, queue: event.queue };
    case "queue-load-failed":
      return { ...state, queue: [] };
    case "queue-item-added":
      return { ...state, queue: [...state.queue, event.item] };
    case "queue-item-removed":
      return { ...state, queue: state.queue.filter((item) => item.id !== event.queueId) };
    case "scan-started":
      if (state.operation.kind !== "none") return state;
      return {
        ...state,
        operation: { kind: "scanning", deviceId: event.deviceId },
        scanProgress: null,
        outcome: null,
      };
    case "scan-progressed":
      return { ...state, scanProgress: event.progress };
    case "scan-succeeded":
      if (state.operation.kind !== "scanning") return state;
      return { ...state, books: event.books, operation: { kind: "none" } };
    case "scan-failed":
      if (state.operation.kind !== "scanning") return state;
      return {
        ...state,
        operation: { kind: "none" },
        outcome: {
          kind: "failure",
          operation: "scan",
          deviceId: state.operation.deviceId,
          message: event.message,
        },
      };
    case "scan-progress-cleared":
      if (state.scanProgress === null) return state;
      return { ...state, scanProgress: null };
    case "sync-dialog-opened":
      if (state.syncDialogOpen) return state;
      return { ...state, syncDialogOpen: true };
    case "sync-dialog-closed":
      if (!state.syncDialogOpen) return state;
      return { ...state, syncDialogOpen: false };
    case "sync-started":
      if (state.operation.kind !== "none") return state;
      return {
        ...state,
        operation: { kind: "syncing", deviceId: event.deviceId },
        outcome: null,
      };
    case "sync-progressed":
      return {
        ...state,
        syncProgress: event.progress,
        operation:
          state.operation.kind === "syncing"
            ? state.operation
            : { kind: "syncing", deviceId: state.selectedDeviceId },
      };
    case "sync-succeeded":
      return {
        ...state,
        operation: state.operation.kind === "syncing" ? { kind: "none" } : state.operation,
        syncProgress: null,
        syncDialogOpen: false,
        outcome: {
          kind: "success",
          deviceId:
            state.operation.kind === "syncing" ? state.operation.deviceId : state.selectedDeviceId,
          summary: formatSyncSummary(event.result),
          errorCount: event.result.errors.length,
        },
      };
    case "sync-failed":
      if (state.operation.kind !== "syncing") return state;
      return {
        ...state,
        operation: { kind: "none" },
        syncProgress: null,
        outcome: {
          kind: "failure",
          operation: "sync",
          deviceId: state.operation.deviceId,
          message: event.message,
        },
      };
    case "outcome-dismissed":
      if (state.outcome === null) return state;
      return { ...state, outcome: null };
  }
}

export function deriveEreaderStatus(state: EreaderState): EreaderStatus {
  if (!state.supported) return { kind: "unsupported" };
  if (state.operation.kind === "syncing") {
    return { kind: "syncing", deviceId: state.operation.deviceId, progress: state.syncProgress };
  }
  if (state.operation.kind === "scanning") {
    return { kind: "scanning", deviceId: state.operation.deviceId, progress: state.scanProgress };
  }
  const device = selectedEreaderDevice(state);
  if (!device || !device.isConnected) {
    return { kind: "disconnected", hasDevices: state.devices.length > 0 };
  }
  if (state.outcome) return state.outcome;
  return { kind: "idle", deviceId: device.id };
}

export function createEreaderModel(supported: boolean): EreaderModel {
  let state = initialEreaderState(supported);
  const listeners = new Set<() => void>();
  return {
    getSnapshot: () => state,
    dispatch: (event) => {
      const next = reduceEreader(state, event);
      if (next === state) return;
      state = next;
      listeners.forEach((listener) => listener());
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
