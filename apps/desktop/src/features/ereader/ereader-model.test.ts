import { deepEqual, equal } from "node:assert/strict";
import { test } from "node:test";

import type {
  EReaderBook,
  EReaderDevice,
  ScanProgress,
  SyncProgress,
  SyncQueueItem,
} from "../../types/library";
import {
  createEreaderModel,
  deriveEreaderStatus,
  formatSyncSummary,
  initialEreaderState,
  reduceEreader,
  type EreaderEvent,
  type EreaderState,
} from "./ereader-model";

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
    filename: path.split("/").pop() ?? path,
    title: path,
    authors: [],
    fileHash: `hash-${path}`,
    matchedItemId: null,
    matchConfidence: null,
  };
}

function queueItem(id: string, status: SyncQueueItem["status"] = "pending"): SyncQueueItem {
  return {
    id,
    deviceId: "d1",
    action: "add",
    itemId: `item-${id}`,
    ereaderPath: null,
    status,
    createdAt: 1,
  };
}

const scanProgress: ScanProgress = { processed: 1, total: 2, current: "a.epub" };
const syncProgress: SyncProgress = { processed: 1, total: 3, current: "b.epub", action: "add" };

function run(events: EreaderEvent[], start: EreaderState = initialEreaderState(true)): EreaderState {
  return events.reduce(reduceEreader, start);
}

function connected(): EreaderState {
  return run([{ type: "devices-loaded", devices: [device("d1")] }]);
}

test("browser preview is unsupported and ignores device and operation events", () => {
  const state = run(
    [
      { type: "devices-loaded", devices: [device("d1")] },
      { type: "scan-started", deviceId: "d1" },
    ],
    initialEreaderState(false),
  );
  equal(deriveEreaderStatus(state).kind, "unsupported");
  deepEqual(state.devices, []);
  equal(state.operation.kind, "none");
});

test("no devices, or a disconnected selected device, is disconnected", () => {
  equal(deriveEreaderStatus(initialEreaderState(true)).kind, "disconnected");
  const offline = run([{ type: "devices-loaded", devices: [device("d1", false)] }]);
  equal(offline.selectedDeviceId, "d1");
  equal(deriveEreaderStatus(offline).kind, "disconnected");
});

test("loading devices auto-selects the first one only when nothing is selected", () => {
  const state = run([
    { type: "devices-loaded", devices: [device("d1"), device("d2")] },
    { type: "device-selected", deviceId: "d2" },
    { type: "devices-loaded", devices: [device("d1"), device("d2")] },
  ]);
  equal(state.selectedDeviceId, "d2");
  equal(deriveEreaderStatus(state).kind, "idle");
});

test("a failed device load clears the device list", () => {
  const state = run([{ type: "devices-load-failed" }], connected());
  deepEqual(state.devices, []);
  equal(deriveEreaderStatus(state).kind, "disconnected");
});

test("adding a device selects it, removing the selected device deselects it", () => {
  const added = run([{ type: "device-added", device: device("d2") }], connected());
  equal(added.selectedDeviceId, "d2");
  deepEqual(added.devices.map((d) => d.id), ["d1", "d2"]);
  const removed = run([{ type: "device-removed", deviceId: "d2" }], added);
  equal(removed.selectedDeviceId, null);
  deepEqual(removed.devices.map((d) => d.id), ["d1"]);
  const keepSelection = run([{ type: "device-removed", deviceId: "d1" }], added);
  equal(keepSelection.selectedDeviceId, "d2");
});

test("scan moves idle -> scanning -> idle and stores the books", () => {
  const scanning = run([{ type: "scan-started", deviceId: "d1" }], connected());
  equal(deriveEreaderStatus(scanning).kind, "scanning");
  const progressed = run([{ type: "scan-progressed", progress: scanProgress }], scanning);
  deepEqual(deriveEreaderStatus(progressed), { kind: "scanning", deviceId: "d1", progress: scanProgress });
  const done = run([{ type: "scan-succeeded", books: [book("a.epub")] }], progressed);
  equal(deriveEreaderStatus(done).kind, "idle");
  deepEqual(done.books.map((b) => b.path), ["a.epub"]);
  equal(done.scanProgress, scanProgress, "progress lingers until it is cleared");
  equal(run([{ type: "scan-progress-cleared" }], done).scanProgress, null);
});

test("a second scan or a scan during a sync is ignored", () => {
  const scanning = run([{ type: "scan-started", deviceId: "d1" }], connected());
  equal(run([{ type: "scan-started", deviceId: "d1" }], scanning), scanning);
  const syncing = run([{ type: "sync-started", deviceId: "d1" }], connected());
  equal(run([{ type: "scan-started", deviceId: "d1" }], syncing), syncing);
});

test("scan failure keeps the message and a retry target, then re-entry clears it", () => {
  const failed = run(
    [
      { type: "scan-started", deviceId: "d1" },
      { type: "scan-failed", message: "Could not scan eReader device: disk gone" },
    ],
    connected(),
  );
  deepEqual(deriveEreaderStatus(failed), {
    kind: "failure",
    operation: "scan",
    deviceId: "d1",
    message: "Could not scan eReader device: disk gone",
  });
  const retried = run([{ type: "scan-started", deviceId: "d1" }], failed);
  equal(deriveEreaderStatus(retried).kind, "scanning");
  equal(retried.outcome, null);
  const recovered = run([{ type: "scan-succeeded", books: [] }], retried);
  equal(deriveEreaderStatus(recovered).kind, "idle");
});

test("sync dialog opens and closes, and a successful sync closes it with a summary", () => {
  const opened = run([{ type: "sync-dialog-opened" }], connected());
  equal(opened.syncDialogOpen, true);
  equal(run([{ type: "sync-dialog-closed" }], opened).syncDialogOpen, false);

  const syncing = run([{ type: "sync-started", deviceId: "d1" }], opened);
  equal(deriveEreaderStatus(syncing).kind, "syncing");
  const progressed = run([{ type: "sync-progressed", progress: syncProgress }], syncing);
  equal(progressed.syncProgress, syncProgress);
  const done = run(
    [{ type: "sync-succeeded", result: { added: 2, removed: 0, imported: 1, updated: 0, errors: [] } }],
    progressed,
  );
  deepEqual(deriveEreaderStatus(done), {
    kind: "success",
    deviceId: "d1",
    summary: "2 added, 1 imported",
    errorCount: 0,
  });
  equal(done.syncDialogOpen, false);
  equal(done.syncProgress, null);
});

test("sync progress from another surface enters syncing for the selected device", () => {
  const state = run([{ type: "sync-progressed", progress: syncProgress }], connected());
  deepEqual(deriveEreaderStatus(state), { kind: "syncing", deviceId: "d1", progress: syncProgress });
});

test("sync failure keeps the dialog open and allows retry", () => {
  const failed = run(
    [
      { type: "sync-dialog-opened" },
      { type: "sync-started", deviceId: "d1" },
      { type: "sync-failed", message: "Sync failed: device busy" },
    ],
    connected(),
  );
  deepEqual(deriveEreaderStatus(failed), {
    kind: "failure",
    operation: "sync",
    deviceId: "d1",
    message: "Sync failed: device busy",
  });
  equal(failed.syncDialogOpen, true);
  equal(failed.operation.kind, "none");
  const retried = run([{ type: "sync-started", deviceId: "d1" }], failed);
  equal(deriveEreaderStatus(retried).kind, "syncing");
});

test("a disconnected device wins over a stale outcome, operations win over disconnect", () => {
  const failed = run(
    [
      { type: "scan-started", deviceId: "d1" },
      { type: "scan-failed", message: "boom" },
      { type: "devices-loaded", devices: [device("d1", false)] },
    ],
    connected(),
  );
  equal(deriveEreaderStatus(failed).kind, "disconnected");
  const syncingOffline = run([{ type: "sync-progressed", progress: syncProgress }], failed);
  equal(deriveEreaderStatus(syncingOffline).kind, "syncing");
});

test("dismissing or switching device clears the outcome", () => {
  const failed = run(
    [
      { type: "device-added", device: device("d2") },
      { type: "scan-started", deviceId: "d2" },
      { type: "scan-failed", message: "boom" },
    ],
    connected(),
  );
  equal(deriveEreaderStatus(run([{ type: "outcome-dismissed" }], failed)).kind, "idle");
  const switched = run([{ type: "device-selected", deviceId: "d1" }], failed);
  equal(switched.outcome, null);
  equal(deriveEreaderStatus(switched).kind, "idle");
});

test("queue events load, append and remove items", () => {
  const loaded = run([{ type: "queue-loaded", queue: [queueItem("q1"), queueItem("q2", "completed")] }], connected());
  equal(loaded.queue.length, 2);
  const appended = run([{ type: "queue-item-added", item: queueItem("q3") }], loaded);
  deepEqual(appended.queue.map((q) => q.id), ["q1", "q2", "q3"]);
  const removed = run([{ type: "queue-item-removed", queueId: "q1" }], appended);
  deepEqual(removed.queue.map((q) => q.id), ["q2", "q3"]);
  deepEqual(run([{ type: "queue-load-failed" }], removed).queue, []);
});

test("books-loaded replaces device books without touching the operation", () => {
  const syncing = run([{ type: "sync-started", deviceId: "d1" }], connected());
  const state = run([{ type: "books-loaded", books: [book("x.epub")] }], syncing);
  equal(state.operation.kind, "syncing");
  deepEqual(state.books.map((b) => b.path), ["x.epub"]);
});

test("formatSyncSummary matches the existing status wording", () => {
  equal(formatSyncSummary({ added: 1, removed: 2, imported: 3, updated: 4, errors: ["x"] }),
    "1 added, 2 removed, 3 imported, 4 updated, 1 errors");
  equal(formatSyncSummary({ added: 0, removed: 0, imported: 0, updated: 0, errors: [] }), "");
});

test("the store notifies subscribers and keeps snapshots stable between events", () => {
  const model = createEreaderModel(true);
  let notified = 0;
  const unsubscribe = model.subscribe(() => {
    notified += 1;
  });
  const before = model.getSnapshot();
  equal(model.getSnapshot(), before);
  model.dispatch({ type: "devices-loaded", devices: [device("d1")] });
  equal(notified, 1);
  equal(model.getSnapshot().selectedDeviceId, "d1");
  model.dispatch({ type: "scan-started", deviceId: "d1" });
  const scanning = model.getSnapshot();
  model.dispatch({ type: "scan-started", deviceId: "d1" });
  equal(model.getSnapshot(), scanning, "ignored events keep the same snapshot");
  equal(notified, 2, "ignored events do not notify");
  unsubscribe();
  model.dispatch({ type: "scan-succeeded", books: [] });
  equal(notified, 2);
});
