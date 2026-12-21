export function imagePlacement(sw: number, sh: number, tw: number, th: number, mode: "fit" | "crop") {
  if (![sw, sh, tw, th].every(v => Number.isFinite(v) && v > 0)) throw new Error("invalid_image");
  const scale = mode === "fit" ? Math.min(tw / sw, th / sh) : Math.max(tw / sw, th / sh);
  return { x: (tw - sw * scale) / 2, y: (th - sh * scale) / 2, width: sw * scale, height: sh * scale };
}

export { designs } from "./sleep-screen-designs";

export type SleepExportRequest = { folder: string; name: string; bytes: Uint8Array; kobo: boolean };
export type ConflictChoice = "replace" | "rename" | "cancel";
export function resolveSleepConflict(request: SleepExportRequest | null, choice: ConflictChoice) {
  if (choice === "replace" && request) return { kind: "export", request: { ...request, replace: true } } as const;
  return { kind: choice === "rename" ? "rename" : "cancel" } as const;
}

/** Raw-IPC headers for `export_sleep_screen`; the PNG bytes are the request body. */
export function sleepExportHeaders(request: SleepExportRequest, replace: boolean): Record<string, string> {
  return {
    "x-folio-folder": encodeURIComponent(request.folder),
    "x-folio-name": encodeURIComponent(request.name),
    "x-folio-kobo": request.kobo ? "1" : "0",
    "x-folio-replace": replace ? "1" : "0",
  };
}

/** Shows where a Kobo export lands, using the mount path's own separator. */
export function sleepDestinationPreview(mountPath: string, name: string) {
  const separator = mountPath.includes("\\") && !mountPath.includes("/") ? "\\" : "/";
  const root = mountPath.replace(/[\\/]+$/, "");
  return [root, ".kobo", "screensaver", `${name}.png`].join(separator);
}

/**
 * Import limits, checked from the header before any decoding. Mirrors
 * `MAX_IMPORT_SIDE`/`MAX_IMPORT_PIXELS` in `src-tauri/src/sleep_screens.rs`:
 * at most 10,000 px per side and 40 megapixels (about 160 MB once decoded).
 */
export const MAX_IMPORT_SIDE = 10_000;
export const MAX_IMPORT_PIXELS = 40_000_000;
export const MAX_IMPORT_BYTES = 32 * 1024 * 1024;

const JPEG_SOF = new Set([0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf]);

/** Reads PNG/JPEG dimensions from the file header without decoding pixels. */
export function readImageDimensions(bytes: Uint8Array): { type: "image/png" | "image/jpeg"; width: number; height: number } | null {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  if (bytes.length >= 24 && png.every((b, i) => bytes[i] === b) && String.fromCharCode(...bytes.subarray(12, 16)) === "IHDR") {
    return { type: "image/png", width: view.getUint32(16), height: view.getUint32(20) };
  }
  if (bytes.length < 4 || bytes[0] !== 0xff || bytes[1] !== 0xd8) return null;
  let i = 2;
  while (i + 4 <= bytes.length) {
    if (bytes[i] !== 0xff) return null;
    const marker = bytes[i + 1];
    if (marker === 0xff) { i += 1; continue; }
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) { i += 2; continue; }
    if (marker === 0xd9 || marker === 0xda) return null;
    const length = view.getUint16(i + 2);
    if (length < 2) return null;
    if (JPEG_SOF.has(marker)) {
      if (i + 9 > bytes.length) return null;
      return { type: "image/jpeg", height: view.getUint16(i + 5), width: view.getUint16(i + 7) };
    }
    i += 2 + length;
  }
  return null;
}

export type SleepImportCheck = { ok: true; type: "image/png" | "image/jpeg" } | { ok: false; error: "invalid_image" | "too_large" };

/** Validates an import from its bytes before the webview decodes it. */
export function checkSleepImport(bytes: Uint8Array): SleepImportCheck {
  if (bytes.length > MAX_IMPORT_BYTES) return { ok: false, error: "invalid_image" };
  const header = readImageDimensions(bytes);
  if (!header || header.width === 0 || header.height === 0) return { ok: false, error: "invalid_image" };
  if (header.width > MAX_IMPORT_SIDE || header.height > MAX_IMPORT_SIDE || header.width * header.height > MAX_IMPORT_PIXELS) {
    return { ok: false, error: "too_large" };
  }
  return { ok: true, type: header.type };
}

/**
 * Preview state. Export is ready only when the canvas shows the current
 * source/mode/size and no import is in flight, so a failed or repeated import
 * restores readiness whenever the previous preview is still valid.
 */
export type SleepPreviewState = {
  source: string;
  importing: number;
  rendered: { source: string; mode: string; size: string } | null;
};
export type SleepPreviewEvent =
  | { type: "select"; source: string }
  | { type: "importStarted" }
  | { type: "importSucceeded"; source: string }
  | { type: "importFailed" }
  | { type: "rendered"; source: string; mode: string; size: string };

export function sleepPreviewReducer(state: SleepPreviewState, event: SleepPreviewEvent): SleepPreviewState {
  switch (event.type) {
    case "select": return { ...state, source: event.source };
    case "importStarted": return { ...state, importing: state.importing + 1 };
    case "importSucceeded": return { ...state, source: event.source, importing: Math.max(0, state.importing - 1) };
    case "importFailed": return { ...state, importing: Math.max(0, state.importing - 1) };
    case "rendered": return { ...state, rendered: { source: event.source, mode: event.mode, size: event.size } };
  }
}

export function isSleepPreviewReady(state: SleepPreviewState, mode: string, size: string) {
  const r = state.rendered;
  return state.importing === 0 && !!r && r.source === state.source && r.mode === mode && r.size === size;
}
