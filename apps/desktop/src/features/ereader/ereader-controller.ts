import { invoke } from "../../platform/native";
import type {
  EReaderBook,
  EReaderDevice,
  SyncProgress,
  SyncQueueItem,
  SyncResult,
} from "../../types/library";
import {
  formatSyncSummary,
  pendingEreaderQueue,
  type EreaderModel,
} from "./ereader-model";

export type EreaderInvoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export type EreaderQueueRequest = {
  deviceId: string;
  action: SyncQueueItem["action"];
  itemId: string | null;
  ereaderPath: string | null;
};

/** The native boundary of the eReader route; swapped for fixtures in tests. */
export type EreaderNativeGateway = {
  listDevices: () => Promise<EReaderDevice[]>;
  addDevice: (name: string, mountPath: string) => Promise<EReaderDevice>;
  removeDevice: (deviceId: string) => Promise<void>;
  scanDevice: (deviceId: string) => Promise<EReaderBook[]>;
  loadQueue: (deviceId: string) => Promise<SyncQueueItem[]>;
  queueAction: (request: EreaderQueueRequest) => Promise<SyncQueueItem>;
  removeFromQueue: (queueId: string) => Promise<void>;
  applyQueue: (ids: string[]) => Promise<SyncResult>;
};

type EreaderControllerDependencies = {
  model: EreaderModel;
  gateway: EreaderNativeGateway;
  refreshLibrary: () => Promise<void>;
  reportStatus: (message: string) => void;
  recordActivity: (message: string) => void;
  schedule?: (callback: () => void, delayMs: number) => void;
};

export type EreaderController = {
  refreshDevices: () => Promise<EReaderDevice[]>;
  refreshQueue: (deviceId: string) => Promise<SyncQueueItem[]>;
  selectDevice: (deviceId: string | null) => void;
  addDevice: (name: string, mountPath: string) => Promise<void>;
  removeDevice: (deviceId: string) => Promise<void>;
  scan: (deviceId: string) => Promise<void>;
  queueAdd: (itemId: string) => Promise<void>;
  queueRemove: (ereaderPath: string) => Promise<void>;
  queueImport: (ereaderPath: string) => Promise<void>;
  queueUpdate: (itemId: string, ereaderPath: string) => Promise<void>;
  removeFromQueue: (queueId: string) => Promise<void>;
  openSyncDialog: () => void;
  closeSyncDialog: () => void;
  executeSync: () => Promise<void>;
  handleSyncProgress: (progress: SyncProgress) => void;
  handleSyncComplete: (result: SyncResult) => Promise<void>;
  retry: () => Promise<void>;
  dismissOutcome: () => void;
};

/** How long scan progress lingers after a scan, so the bar can finish. */
export const SCAN_PROGRESS_LINGER_MS = 800;

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error ?? "Unknown eReader error");
}

export function createEreaderNativeGateway(invokeCommand: EreaderInvoke): EreaderNativeGateway {
  return {
    listDevices: () => invokeCommand<EReaderDevice[]>("list_ereader_devices"),
    addDevice: (name, mountPath) =>
      invokeCommand<EReaderDevice>("add_ereader_device", { name, mountPath }),
    removeDevice: async (deviceId) => {
      await invokeCommand("remove_ereader_device", { deviceId });
    },
    scanDevice: (deviceId) => invokeCommand<EReaderBook[]>("scan_ereader", { deviceId }),
    loadQueue: (deviceId) => invokeCommand<SyncQueueItem[]>("get_sync_queue", { deviceId }),
    queueAction: ({ deviceId, action, itemId, ereaderPath }) =>
      invokeCommand<SyncQueueItem>("queue_sync_action", { deviceId, action, itemId, ereaderPath }),
    removeFromQueue: async (queueId) => {
      await invokeCommand("remove_from_sync_queue", { queueId });
    },
    applyQueue: (ids) => invokeCommand<SyncResult>("apply_sync_queue_changes", { ids }),
  };
}

export const ereaderNativeGateway = createEreaderNativeGateway(invoke);

export function createEreaderController({
  model,
  gateway,
  refreshLibrary,
  reportStatus,
  recordActivity,
  schedule = (callback, delayMs) => {
    setTimeout(callback, delayMs);
  },
}: EreaderControllerDependencies): EreaderController {
  const refreshDevices = async () => {
    try {
      const devices = await gateway.listDevices();
      model.dispatch({ type: "devices-loaded", devices });
      return devices;
    } catch {
      model.dispatch({ type: "devices-load-failed" });
      return [];
    }
  };

  const refreshQueue = async (deviceId: string) => {
    try {
      const queue = await gateway.loadQueue(deviceId);
      model.dispatch({ type: "queue-loaded", queue });
      return queue;
    } catch {
      model.dispatch({ type: "queue-load-failed" });
      return [];
    }
  };

  const queueAction = async (
    action: SyncQueueItem["action"],
    itemId: string | null,
    ereaderPath: string | null,
    failureStatus: string,
  ) => {
    const deviceId = model.getSnapshot().selectedDeviceId;
    if (!deviceId) return;
    try {
      const item = await gateway.queueAction({ deviceId, action, itemId, ereaderPath });
      model.dispatch({ type: "queue-item-added", item });
    } catch {
      reportStatus(failureStatus);
    }
  };

  const scan = async (deviceId: string) => {
    if (model.getSnapshot().operation.kind !== "none") return;
    model.dispatch({ type: "scan-started", deviceId });
    try {
      const books = await gateway.scanDevice(deviceId);
      model.dispatch({ type: "scan-succeeded", books });
    } catch (error) {
      reportStatus("Could not scan eReader device.");
      model.dispatch({
        type: "scan-failed",
        message: `Could not scan eReader device: ${errorMessage(error)}`,
      });
    } finally {
      schedule(() => model.dispatch({ type: "scan-progress-cleared" }), SCAN_PROGRESS_LINGER_MS);
    }
  };

  const executeSync = async () => {
    const snapshot = model.getSnapshot();
    const deviceId = snapshot.selectedDeviceId;
    if (!deviceId || snapshot.operation.kind !== "none") return;
    const pendingIds = pendingEreaderQueue(snapshot).map((item) => item.id);
    if (pendingIds.length === 0) {
      model.dispatch({ type: "sync-dialog-closed" });
      return;
    }
    model.dispatch({ type: "sync-started", deviceId });
    try {
      const result = await gateway.applyQueue(pendingIds);
      await refreshQueue(deviceId);
      const books = await gateway.scanDevice(deviceId);
      model.dispatch({ type: "books-loaded", books });
      await refreshLibrary();
      reportStatus(`Sync complete: ${formatSyncSummary(result)}`);
      model.dispatch({ type: "sync-succeeded", result });
    } catch (error) {
      reportStatus("Sync failed.");
      model.dispatch({ type: "sync-failed", message: `Sync failed: ${errorMessage(error)}` });
    }
  };

  const handleSyncComplete = async (result: SyncResult) => {
    const summary = formatSyncSummary(result);
    model.dispatch({ type: "sync-succeeded", result });
    reportStatus(`Sync complete: ${summary}`);
    recordActivity(`Synced: ${summary}`);
    const deviceId = model.getSnapshot().selectedDeviceId;
    if (!deviceId) return;
    await refreshQueue(deviceId);
    try {
      const books = await gateway.scanDevice(deviceId);
      model.dispatch({ type: "books-loaded", books });
    } catch {
      // A rescan right after a sync can race the device remount; the next scan catches up.
    }
    await refreshLibrary();
  };

  return {
    refreshDevices,
    refreshQueue,
    selectDevice: (deviceId) => model.dispatch({ type: "device-selected", deviceId }),
    addDevice: async (name, mountPath) => {
      try {
        const device = await gateway.addDevice(name, mountPath);
        model.dispatch({ type: "device-added", device });
      } catch {
        reportStatus("Could not add eReader device.");
      }
    },
    removeDevice: async (deviceId) => {
      try {
        await gateway.removeDevice(deviceId);
        model.dispatch({ type: "device-removed", deviceId });
      } catch {
        reportStatus("Could not remove eReader device.");
      }
    },
    scan,
    queueAdd: (itemId) => queueAction("add", itemId, null, "Could not queue book for sync."),
    queueRemove: (ereaderPath) =>
      queueAction("remove", null, ereaderPath, "Could not queue book for removal."),
    queueImport: (ereaderPath) =>
      queueAction("import", null, ereaderPath, "Could not queue book for import."),
    queueUpdate: (itemId, ereaderPath) =>
      queueAction("update", itemId, ereaderPath, "Could not queue book for update."),
    removeFromQueue: async (queueId) => {
      try {
        await gateway.removeFromQueue(queueId);
        model.dispatch({ type: "queue-item-removed", queueId });
      } catch {
        reportStatus("Could not remove from sync queue.");
      }
    },
    openSyncDialog: () => model.dispatch({ type: "sync-dialog-opened" }),
    closeSyncDialog: () => model.dispatch({ type: "sync-dialog-closed" }),
    executeSync,
    handleSyncProgress: (progress) => model.dispatch({ type: "sync-progressed", progress }),
    handleSyncComplete,
    retry: async () => {
      const { outcome, selectedDeviceId } = model.getSnapshot();
      if (outcome?.kind !== "failure") return;
      if (outcome.operation === "scan") {
        const deviceId = outcome.deviceId ?? selectedDeviceId;
        if (deviceId) await scan(deviceId);
        return;
      }
      await executeSync();
    },
    dismissOutcome: () => model.dispatch({ type: "outcome-dismissed" }),
  };
}
