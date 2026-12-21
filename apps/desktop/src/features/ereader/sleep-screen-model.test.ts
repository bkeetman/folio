import { strict as assert } from "node:assert";
import { test } from "node:test";
import { imagePlacement } from "./sleep-screen-model";
test("fit contains and crop fills with centered placement", () => {
  assert.deepEqual(imagePlacement(200, 100, 100, 100, "fit"), { x: 0, y: 25, width: 100, height: 50 });
  assert.deepEqual(imagePlacement(200, 100, 100, 100, "crop"), { x: -50, y: 0, width: 200, height: 100 });
  assert.throws(() => imagePlacement(0, 100, 100, 100, "fit"));
});

test("only explicit replacement authorizes the frozen conflicting export", async () => {
  const { resolveSleepConflict } = await import("./sleep-screen-model");
  const request = { folder: "/mock/.kobo/screensaver", name: "moon", bytes: new Uint8Array([1, 2]), kobo: true };
  assert.deepEqual(resolveSleepConflict(request, "rename"), { kind: "rename" });
  assert.deepEqual(resolveSleepConflict(request, "cancel"), { kind: "cancel" });
  assert.deepEqual(resolveSleepConflict(null, "replace"), { kind: "cancel" });
  assert.deepEqual(resolveSleepConflict(request, "replace"), { kind: "export", request: { ...request, replace: true } });
  assert.equal("replace" in request, false);
});

test("export metadata travels in percent-encoded headers beside the raw body", async () => {
  const { sleepExportHeaders } = await import("./sleep-screen-model");
  const request = { folder: "/Volumes/KOBOeReader é/x", name: "moon", bytes: new Uint8Array([1]), kobo: true };
  const headers = sleepExportHeaders(request, false);
  assert.deepEqual(headers, { "x-folio-folder": "%2FVolumes%2FKOBOeReader%20%C3%A9%2Fx", "x-folio-name": "moon", "x-folio-kobo": "1", "x-folio-replace": "0" });
  assert.equal(decodeURIComponent(headers["x-folio-folder"]), request.folder);
  assert.equal(sleepExportHeaders({ ...request, kobo: false }, true)["x-folio-replace"], "1");
  assert.ok(Object.values(headers).every(value => /^[\x20-\x7e]*$/.test(value)));
});

test("destination preview uses the mount path's own separator", async () => {
  const { sleepDestinationPreview } = await import("./sleep-screen-model");
  assert.equal(sleepDestinationPreview("/Volumes/KOBOeReader", "moon"), "/Volumes/KOBOeReader/.kobo/screensaver/moon.png");
  assert.equal(sleepDestinationPreview("/Volumes/KOBOeReader/", "moon"), "/Volumes/KOBOeReader/.kobo/screensaver/moon.png");
  assert.equal(sleepDestinationPreview("E:\\", "moon"), "E:\\.kobo\\screensaver\\moon.png");
  assert.equal(sleepDestinationPreview("/", "moon"), "/.kobo/screensaver/moon.png");
});

function pngHeader(width: number, height: number) {
  const bytes = new Uint8Array(33);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, width); view.setUint32(20, height);
  return bytes;
}

function jpegHeader(width: number, height: number) {
  // SOI, an APP0 segment to skip, then a baseline SOF0 frame header.
  const bytes = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 0, 0, 0, 1, 1, 0x11, 0]);
  const view = new DataView(bytes.buffer);
  view.setUint16(13, height); view.setUint16(15, width);
  return bytes;
}

test("import checks read header dimensions and reject oversized images before decoding", async () => {
  const { checkSleepImport, readImageDimensions, MAX_IMPORT_SIDE } = await import("./sleep-screen-model");
  assert.deepEqual(readImageDimensions(pngHeader(1072, 1448)), { type: "image/png", width: 1072, height: 1448 });
  assert.deepEqual(readImageDimensions(jpegHeader(640, 480)), { type: "image/jpeg", width: 640, height: 480 });
  assert.deepEqual(checkSleepImport(pngHeader(MAX_IMPORT_SIDE, 4000)), { ok: true, type: "image/png" });
  assert.deepEqual(checkSleepImport(pngHeader(MAX_IMPORT_SIDE, 4001)), { ok: false, error: "too_large" });
  assert.deepEqual(checkSleepImport(pngHeader(MAX_IMPORT_SIDE + 1, 1)), { ok: false, error: "too_large" });
  assert.deepEqual(checkSleepImport(jpegHeader(12000, 100)), { ok: false, error: "too_large" });
  assert.deepEqual(checkSleepImport(pngHeader(0, 10)), { ok: false, error: "invalid_image" });
  assert.deepEqual(checkSleepImport(new TextEncoder().encode("not an image")), { ok: false, error: "invalid_image" });
  assert.deepEqual(checkSleepImport(new Uint8Array([0xff, 0xd8, 0xff, 0xda, 0, 2])), { ok: false, error: "invalid_image" });
});

test("failed or repeated imports restore export readiness for a still-valid preview", async () => {
  const { isSleepPreviewReady, sleepPreviewReducer } = await import("./sleep-screen-model");
  const rendered = sleepPreviewReducer({ source: "a", importing: 0, rendered: null }, { type: "rendered", source: "a", mode: "fit", size: "1x1" });
  assert.equal(isSleepPreviewReady(rendered, "fit", "1x1"), true);

  const importing = sleepPreviewReducer(rendered, { type: "importStarted" });
  assert.equal(isSleepPreviewReady(importing, "fit", "1x1"), false);
  assert.equal(isSleepPreviewReady(sleepPreviewReducer(importing, { type: "importFailed" }), "fit", "1x1"), true);
  assert.equal(isSleepPreviewReady(sleepPreviewReducer(importing, { type: "importSucceeded", source: "a" }), "fit", "1x1"), true);

  const replaced = sleepPreviewReducer(importing, { type: "importSucceeded", source: "b" });
  assert.equal(isSleepPreviewReady(replaced, "fit", "1x1"), false);
  assert.equal(isSleepPreviewReady(sleepPreviewReducer(replaced, { type: "rendered", source: "b", mode: "fit", size: "1x1" }), "fit", "1x1"), true);

  const overlapping = sleepPreviewReducer(importing, { type: "importStarted" });
  assert.equal(isSleepPreviewReady(sleepPreviewReducer(overlapping, { type: "importFailed" }), "fit", "1x1"), false);
  assert.equal(isSleepPreviewReady(sleepPreviewReducer(sleepPreviewReducer(overlapping, { type: "importFailed" }), { type: "importFailed" }), "fit", "1x1"), true);
  assert.equal(isSleepPreviewReady(rendered, "crop", "1x1"), false);
});
