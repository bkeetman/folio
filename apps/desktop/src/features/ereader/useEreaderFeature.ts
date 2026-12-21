import {
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type Dispatch,
  type SetStateAction,
} from "react";

import { listen } from "../../platform/native";
import type {
  ActivityLogItem,
  EReaderDevice,
  ScanProgress,
  SyncProgress,
  SyncResult,
} from "../../types/library";
import { createEreaderController, ereaderNativeGateway } from "./ereader-controller";
import {
  createEreaderModel,
  deriveEreaderStatus,
  pendingEreaderQueue,
  selectedEreaderDevice,
  type EreaderState,
  type EreaderStatus,
} from "./ereader-model";

/** How often device connection status is polled while the app runs. */
const DEVICE_POLL_INTERVAL_MS = 3000;

function syncActivityEntry(message: string): ActivityLogItem {
  const timestamp = Date.now();
  return { id: `sync-${timestamp}`, type: "sync", message, timestamp };
}

type UseEreaderFeatureArgs = {
  isDesktop: boolean;
  refreshLibrary: () => Promise<void>;
  setScanStatus: (value: string | null) => void;
  setActivityLog: Dispatch<SetStateAction<ActivityLogItem[]>>;
};

export type EreaderFeatureActions = {
  selectDevice: (deviceId: string | null) => void;
  addDevice: (name: string, mountPath: string) => Promise<void>;
  removeDevice: (deviceId: string) => Promise<void>;
  refreshDevices: () => Promise<void>;
  scan: (deviceId: string) => Promise<void>;
  queueAdd: (itemId: string) => Promise<void>;
  queueRemove: (ereaderPath: string) => Promise<void>;
  queueImport: (ereaderPath: string) => Promise<void>;
  queueUpdate: (itemId: string, ereaderPath: string) => Promise<void>;
  removeFromQueue: (queueId: string) => Promise<void>;
  openSyncDialog: () => void;
  closeSyncDialog: () => void;
  confirmSync: () => Promise<void>;
  retry: () => Promise<void>;
  dismissOutcome: () => void;
};

/** Everything the shell and the eReader route need, owned by this feature. */
export type EreaderFeature = {
  state: EreaderState;
  status: EreaderStatus;
  selectedDevice: EReaderDevice | null;
  pendingCount: number;
  connected: boolean;
  actions: EreaderFeatureActions;
};

export function useEreaderFeature({
  isDesktop,
  refreshLibrary,
  setScanStatus,
  setActivityLog,
}: UseEreaderFeatureArgs): EreaderFeature {
  const [model] = useState(() => createEreaderModel(isDesktop));
  const state = useSyncExternalStore(model.subscribe, model.getSnapshot, model.getSnapshot);
  const supported = state.supported;
  const selectedDeviceId = state.selectedDeviceId;

  const controller = useMemo(
    () =>
      createEreaderController({
        model,
        gateway: ereaderNativeGateway,
        refreshLibrary,
        reportStatus: setScanStatus,
        recordActivity: (message) => {
          const entry = syncActivityEntry(message);
          setActivityLog((previous) => [entry, ...previous]);
        },
      }),
    [model, refreshLibrary, setActivityLog, setScanStatus],
  );

  // Load devices and poll their connection status.
  useEffect(() => {
    if (!supported) return;
    void controller.refreshDevices();
    const interval = window.setInterval(() => {
      void controller.refreshDevices();
    }, DEVICE_POLL_INTERVAL_MS);
    return () => window.clearInterval(interval);
  }, [controller, supported]);

  // Load the sync queue when the selected device changes.
  useEffect(() => {
    if (!supported || !selectedDeviceId) return;
    void controller.refreshQueue(selectedDeviceId);
  }, [controller, selectedDeviceId, supported]);

  // Native progress and completion events. Sync can also be applied from Changes.
  useEffect(() => {
    if (!supported) return;
    let cancelled = false;
    const stops: Array<() => void> = [];
    const keep = (registration: Promise<() => void>) => {
      registration.then(
        (stop) => {
          if (cancelled) stop();
          else stops.push(stop);
        },
        (error: unknown) => {
          if (cancelled) return;
          const detail = error instanceof Error ? error.message : String(error);
          setScanStatus(`Could not monitor eReader progress: ${detail}`);
        },
      );
    };
    keep(
      listen<ScanProgress>("ereader-scan-progress", (event) => {
        model.dispatch({ type: "scan-progressed", progress: event.payload });
      }),
    );
    keep(
      listen<SyncProgress>("sync-progress", (event) => {
        controller.handleSyncProgress(event.payload);
      }),
    );
    keep(
      listen<SyncResult>("sync-complete", (event) => {
        void controller.handleSyncComplete(event.payload);
      }),
    );
    return () => {
      cancelled = true;
      stops.forEach((stop) => stop());
    };
  }, [controller, model, setScanStatus, supported]);

  const actions = useMemo<EreaderFeatureActions>(
    () => ({
      selectDevice: controller.selectDevice,
      addDevice: controller.addDevice,
      removeDevice: controller.removeDevice,
      refreshDevices: async () => {
        await controller.refreshDevices();
      },
      scan: controller.scan,
      queueAdd: controller.queueAdd,
      queueRemove: controller.queueRemove,
      queueImport: controller.queueImport,
      queueUpdate: controller.queueUpdate,
      removeFromQueue: controller.removeFromQueue,
      openSyncDialog: controller.openSyncDialog,
      closeSyncDialog: controller.closeSyncDialog,
      confirmSync: controller.executeSync,
      retry: controller.retry,
      dismissOutcome: controller.dismissOutcome,
    }),
    [controller],
  );

  return useMemo(
    () => ({
      state,
      status: deriveEreaderStatus(state),
      selectedDevice: selectedEreaderDevice(state),
      pendingCount: pendingEreaderQueue(state).length,
      connected: state.devices.some((device) => device.isConnected),
      actions,
    }),
    [actions, state],
  );
}
