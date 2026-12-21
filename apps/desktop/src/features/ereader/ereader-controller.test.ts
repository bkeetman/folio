import { deepEqual, equal } from "node:assert/strict";
import { test } from "node:test";

import type { EReaderBook, EReaderDevice, SyncQueueItem, SyncResult } from "../../types/library";
import {
  createEreaderController,
  createEreaderNativeGateway,
  type EreaderNativeGateway,
} from "./ereader-controller";
import { createEreaderModel, deriveEreaderStatus } from "./ereader-model";

function device(id: string, isConnected = true): EReaderDevice {
  return {
    id,
    name: `Device ${id}`,
    mountPath: `/Volumes/${id}`,
    deviceType: "generic",
    booksSubfolder: "",
    lastConnectedAt: null,
    isConnected,
  };
}

function book(path: string): EReaderBook {
  return {
    path,
    filename: path,
    title: path,
    authors: [],
    fileHash: `hash-${path}`,
    matchedItemId: null,
    matchConfidence: null,
  };
}

function queueItem(
  id: string,
  action: SyncQueueItem["action"] = "add",
  status: SyncQueueItem["status"] = "pending",
): SyncQueueItem {
  return {
    id,
    deviceId: "d1",
    action,
    itemId: `item-${id}`,
    ereaderPath: null,
    status,
    createdAt: 1,
  };
}

function syncResult(overrides: Partial<SyncResult> = {}): SyncResult {
  return { added: 1, removed: 0, imported: 0, updated: 0, errors: [], ...overrides };
}

function createFixtureGateway(overrides: Partial<EreaderNativeGateway> = {}): EreaderNativeGateway {
  return {
    listDevices: async () => [device("d1")],
    addDevice: async (name, mountPath) => ({ ...device("new"), name, mountPath }),
    removeDevice: async () => undefined,
    scanDevice: async () => [book("a.epub")],
    loadQueue: async () => [],
    queueAction: async (request) => ({
      ...queueItem(`q-${request.action}`, request.action),
      itemId: request.itemId,
      ereaderPath: request.ereaderPath,
    }),
    removeFromQueue: async () => undefined,
    applyQueue: async () => syncResult(),
    ...overrides,
  };
}

function setup(gatewayOverrides: Partial<EreaderNativeGateway> = {}) {
  const model = createEreaderModel(true);
  const statuses: string[] = [];
  const activity: string[] = [];
  const scheduled: Array<() => void> = [];
  let libraryRefreshes = 0;
  const controller = createEreaderController({
    model,
    gateway: createFixtureGateway(gatewayOverrides),
    refreshLibrary: async () => {
      libraryRefreshes += 1;
    },
    reportStatus: (message) => statuses.push(message),
    recordActivity: (message) => activity.push(message),
    schedule: (callback) => {
      scheduled.push(callback);
    },
  });
  return {
    model,
    controller,
    statuses,
    activity,
    scheduled,
    libraryRefreshes: () => libraryRefreshes,
  };
}

test("native gateway maps every call to the existing Tauri commands", async () => {
  const calls: Array<{ command: string; args: unknown }> = [];
  const invoke = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
    calls.push({ command, args });
    if (command === "list_ereader_devices") return [] as T;
    if (command === "scan_ereader" || command === "get_sync_queue") return [] as T;
    if (command === "apply_sync_queue_changes") return syncResult() as T;
    return null as T;
  };
  const gateway = createEreaderNativeGateway(invoke);
  await gateway.listDevices();
  await gateway.addDevice("Kobo", "/Volumes/KOBO");
  await gateway.removeDevice("d1");
  await gateway.scanDevice("d1");
  await gateway.loadQueue("d1");
  await gateway.queueAction({ deviceId: "d1", action: "update", itemId: "i1", ereaderPath: "/b.epub" });
  await gateway.removeFromQueue("q1");
  await gateway.applyQueue(["q1", "q2"]);
  deepEqual(calls, [
    { command: "list_ereader_devices", args: undefined },
    { command: "add_ereader_device", args: { name: "Kobo", mountPath: "/Volumes/KOBO" } },
    { command: "remove_ereader_device", args: { deviceId: "d1" } },
    { command: "scan_ereader", args: { deviceId: "d1" } },
    { command: "get_sync_queue", args: { deviceId: "d1" } },
    {
      command: "queue_sync_action",
      args: { deviceId: "d1", action: "update", itemId: "i1", ereaderPath: "/b.epub" },
    },
    { command: "remove_from_sync_queue", args: { queueId: "q1" } },
    { command: "apply_sync_queue_changes", args: { ids: ["q1", "q2"] } },
  ]);
});

test("refreshDevices loads and auto-selects, and clears devices on failure", async () => {
  const ok = setup();
  deepEqual((await ok.controller.refreshDevices()).map((d) => d.id), ["d1"]);
  equal(ok.model.getSnapshot().selectedDeviceId, "d1");

  const failing = setup({
    listDevices: async () => {
      throw new Error("bridge down");
    },
  });
  failing.model.dispatch({ type: "devices-loaded", devices: [device("d1")] });
  deepEqual(await failing.controller.refreshDevices(), []);
  deepEqual(failing.model.getSnapshot().devices, []);
});

test("scan success stores books and clears progress on the scheduled tick", async () => {
  const { model, controller, scheduled } = setup();
  await controller.refreshDevices();
  model.dispatch({ type: "scan-progressed", progress: { processed: 1, total: 1, current: "a" } });
  await controller.scan("d1");
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "idle");
  deepEqual(model.getSnapshot().books.map((b) => b.path), ["a.epub"]);
  equal(scheduled.length, 1);
  scheduled[0]();
  equal(model.getSnapshot().scanProgress, null);
});

test("scan failure reports the old status text and keeps the detail for the route", async () => {
  const { model, controller, statuses } = setup({
    scanDevice: async () => {
      throw new Error("mount vanished");
    },
  });
  await controller.refreshDevices();
  await controller.scan("d1");
  deepEqual(statuses, ["Could not scan eReader device."]);
  deepEqual(deriveEreaderStatus(model.getSnapshot()), {
    kind: "failure",
    operation: "scan",
    deviceId: "d1",
    message: "Could not scan eReader device: mount vanished",
  });
});

test("retry after a failed scan re-enters scanning and recovers", async () => {
  let attempts = 0;
  const { model, controller } = setup({
    scanDevice: async () => {
      attempts += 1;
      if (attempts === 1) throw new Error("busy");
      return [book("b.epub")];
    },
  });
  await controller.refreshDevices();
  await controller.scan("d1");
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "failure");
  await controller.retry();
  equal(attempts, 2);
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "idle");
  deepEqual(model.getSnapshot().books.map((b) => b.path), ["b.epub"]);
});

test("queue actions need a selected device and append to the queue", async () => {
  const { model, controller, statuses } = setup();
  await controller.queueAdd("i1");
  deepEqual(model.getSnapshot().queue, [], "no device selected: nothing queued");
  await controller.refreshDevices();
  await controller.queueAdd("i1");
  await controller.queueRemove("/r.epub");
  await controller.queueImport("/i.epub");
  await controller.queueUpdate("i2", "/u.epub");
  deepEqual(
    model.getSnapshot().queue.map((q) => [q.action, q.itemId, q.ereaderPath]),
    [
      ["add", "i1", null],
      ["remove", null, "/r.epub"],
      ["import", null, "/i.epub"],
      ["update", "i2", "/u.epub"],
    ],
  );
  await controller.removeFromQueue("q-add");
  deepEqual(model.getSnapshot().queue.map((q) => q.action), ["remove", "import", "update"]);
  deepEqual(statuses, []);
});

test("queue failures report the existing status messages", async () => {
  const fail = async () => {
    throw new Error("nope");
  };
  const { controller, statuses } = setup({ queueAction: fail, removeFromQueue: fail });
  await controller.refreshDevices();
  await controller.queueAdd("i1");
  await controller.queueRemove("/a");
  await controller.queueImport("/a");
  await controller.queueUpdate("i1", "/a");
  await controller.removeFromQueue("q1");
  deepEqual(statuses, [
    "Could not queue book for sync.",
    "Could not queue book for removal.",
    "Could not queue book for import.",
    "Could not queue book for update.",
    "Could not remove from sync queue.",
  ]);
});

test("add and remove device update the list and report failures", async () => {
  const { model, controller } = setup();
  await controller.addDevice("Kobo", "/Volumes/KOBO");
  equal(model.getSnapshot().selectedDeviceId, "new");
  await controller.removeDevice("new");
  equal(model.getSnapshot().selectedDeviceId, null);

  const failing = setup({
    addDevice: async () => {
      throw new Error("x");
    },
    removeDevice: async () => {
      throw new Error("x");
    },
  });
  await failing.controller.addDevice("Kobo", "/Volumes/KOBO");
  await failing.controller.removeDevice("d1");
  deepEqual(failing.statuses, ["Could not add eReader device.", "Could not remove eReader device."]);
});

test("executeSync with nothing pending just closes the dialog", async () => {
  let applied = false;
  const { model, controller } = setup({
    applyQueue: async () => {
      applied = true;
      return syncResult();
    },
  });
  await controller.refreshDevices();
  controller.openSyncDialog();
  model.dispatch({ type: "queue-loaded", queue: [queueItem("q1", "add", "completed")] });
  await controller.executeSync();
  equal(applied, false);
  equal(model.getSnapshot().syncDialogOpen, false);
});

test("executeSync applies pending ids, refreshes, and ends in success", async () => {
  const appliedIds: string[][] = [];
  const { model, controller, statuses, libraryRefreshes } = setup({
    applyQueue: async (ids) => {
      appliedIds.push(ids);
      return syncResult({ added: 2, errors: ["one"] });
    },
    loadQueue: async () => [],
    scanDevice: async () => [book("new.epub")],
  });
  await controller.refreshDevices();
  model.dispatch({
    type: "queue-loaded",
    queue: [queueItem("q1"), queueItem("q2", "remove", "completed"), queueItem("q3", "import")],
  });
  controller.openSyncDialog();
  await controller.executeSync();
  deepEqual(appliedIds, [["q1", "q3"]]);
  deepEqual(statuses, ["Sync complete: 2 added, 1 errors"]);
  equal(libraryRefreshes(), 1);
  const state = model.getSnapshot();
  equal(state.syncDialogOpen, false);
  deepEqual(state.queue, []);
  deepEqual(state.books.map((b) => b.path), ["new.epub"]);
  deepEqual(deriveEreaderStatus(state), {
    kind: "success",
    deviceId: "d1",
    summary: "2 added, 1 errors",
    errorCount: 1,
  });
});

test("executeSync failure keeps the dialog open, reports, and retry re-enters syncing", async () => {
  let attempts = 0;
  const { model, controller, statuses } = setup({
    applyQueue: async () => {
      attempts += 1;
      if (attempts === 1) throw new Error("device busy");
      return syncResult();
    },
    loadQueue: async () => [],
  });
  await controller.refreshDevices();
  model.dispatch({ type: "queue-loaded", queue: [queueItem("q1")] });
  controller.openSyncDialog();
  await controller.executeSync();
  deepEqual(statuses, ["Sync failed."]);
  equal(model.getSnapshot().syncDialogOpen, true);
  deepEqual(deriveEreaderStatus(model.getSnapshot()), {
    kind: "failure",
    operation: "sync",
    deviceId: "d1",
    message: "Sync failed: device busy",
  });
  await controller.retry();
  equal(attempts, 2);
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "success");
  equal(model.getSnapshot().syncDialogOpen, false);
});

test("a second executeSync while syncing is ignored", async () => {
  let release!: () => void;
  let applyCalls = 0;
  const { model, controller } = setup({
    applyQueue: async () => {
      applyCalls += 1;
      await new Promise<void>((resolve) => {
        release = resolve;
      });
      return syncResult();
    },
  });
  await controller.refreshDevices();
  model.dispatch({ type: "queue-loaded", queue: [queueItem("q1")] });
  const first = controller.executeSync();
  await controller.executeSync();
  release();
  await first;
  equal(applyCalls, 1);
});

test("sync-complete events from Changes close the dialog, log activity and refresh", async () => {
  const { model, controller, statuses, activity, libraryRefreshes } = setup({
    loadQueue: async () => [queueItem("left")],
    scanDevice: async () => [book("after.epub")],
  });
  await controller.refreshDevices();
  controller.openSyncDialog();
  controller.handleSyncProgress({ processed: 1, total: 2, current: "x", action: "add" });
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "syncing");
  await controller.handleSyncComplete(syncResult({ removed: 3, added: 0 }));
  deepEqual(statuses, ["Sync complete: 3 removed"]);
  deepEqual(activity, ["Synced: 3 removed"]);
  equal(libraryRefreshes(), 1);
  const state = model.getSnapshot();
  equal(state.syncDialogOpen, false);
  equal(state.syncProgress, null);
  deepEqual(state.queue.map((q) => q.id), ["left"]);
  deepEqual(state.books.map((b) => b.path), ["after.epub"]);
  equal(deriveEreaderStatus(state).kind, "success");
});

test("sync-complete ignores a transient rescan failure", async () => {
  const { model, controller, libraryRefreshes } = setup({
    scanDevice: async () => {
      throw new Error("still mounting");
    },
  });
  await controller.refreshDevices();
  await controller.handleSyncComplete(syncResult());
  equal(libraryRefreshes(), 1);
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "success");
});

test("dismissOutcome returns to idle", async () => {
  const { model, controller } = setup({
    scanDevice: async () => {
      throw new Error("x");
    },
  });
  await controller.refreshDevices();
  await controller.scan("d1");
  controller.dismissOutcome();
  equal(deriveEreaderStatus(model.getSnapshot()).kind, "idle");
});
