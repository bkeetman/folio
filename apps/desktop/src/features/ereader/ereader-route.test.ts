import { equal, match, doesNotMatch } from "node:assert/strict";
import { test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import type { EReaderDevice } from "../../types/library";
import { EreaderRoute } from "./EreaderRoute";
import { deriveEreaderStatus, initialEreaderState, reduceEreader, type EreaderEvent } from "./ereader-model";
import type { EreaderFeature, EreaderFeatureActions } from "./useEreaderFeature";

const noop = async () => undefined;
const actions: EreaderFeatureActions = {
  selectDevice: () => undefined,
  addDevice: noop,
  removeDevice: noop,
  refreshDevices: noop,
  scan: noop,
  queueAdd: noop,
  queueRemove: noop,
  queueImport: noop,
  queueUpdate: noop,
  removeFromQueue: noop,
  openSyncDialog: () => undefined,
  closeSyncDialog: () => undefined,
  confirmSync: noop,
  retry: noop,
  dismissOutcome: () => undefined,
};

const device: EReaderDevice = {
  id: "d1",
  name: "Fixture Reader",
  mountPath: "/tmp/fixture-reader",
  deviceType: "generic",
  booksSubfolder: "",
  lastConnectedAt: null,
  isConnected: true,
};

function feature(supported: boolean, events: EreaderEvent[] = []): EreaderFeature {
  const state = events.reduce(reduceEreader, initialEreaderState(supported));
  return {
    state,
    status: deriveEreaderStatus(state),
    selectedDevice: state.devices.find((d) => d.id === state.selectedDeviceId) ?? null,
    pendingCount: 0,
    connected: state.devices.some((d) => d.isConnected),
    actions,
  };
}

function render(value: EreaderFeature) {
  return renderToStaticMarkup(
    createElement(EreaderRoute, {
      feature: value,
      libraryItems: [],
      onOpenChanges: () => undefined,
    }),
  );
}

test("browser preview renders the unsupported state and no device controls", () => {
  const html = render(feature(false));
  match(html, /ereader\.unsupportedTitle/);
  doesNotMatch(html, /ereader\.selectFolder/);
});

test("no configured device renders the setup prompt", () => {
  const html = render(feature(true));
  match(html, /ereader\.noConnected/);
  match(html, /ereader\.selectFolder/);
});

test("a failure renders the message with a retry action", () => {
  const html = render(
    feature(true, [
      { type: "devices-loaded", devices: [device] },
      { type: "scan-started", deviceId: "d1" },
      { type: "scan-failed", message: "Could not scan eReader device: mount vanished" },
    ]),
  );
  match(html, /role="alert"/);
  match(html, /Could not scan eReader device: mount vanished/);
  match(html, /ereader\.retry/);
});

test("a successful sync renders a status banner without retry", () => {
  const html = render(
    feature(true, [
      { type: "devices-loaded", devices: [device] },
      { type: "sync-started", deviceId: "d1" },
      { type: "sync-succeeded", result: { added: 1, removed: 0, imported: 0, updated: 0, errors: [] } },
    ]),
  );
  match(html, /role="status"/);
  match(html, /ereader\.syncSucceeded/);
  doesNotMatch(html, /ereader\.retry/);
});

test("the sync confirm dialog renders only while open", () => {
  const closed = render(feature(true, [{ type: "devices-loaded", devices: [device] }]));
  doesNotMatch(closed, /role="dialog"/);
  const open = render(
    feature(true, [{ type: "devices-loaded", devices: [device] }, { type: "sync-dialog-opened" }]),
  );
  equal((open.match(/role="dialog"/g) ?? []).length, 1);
});
