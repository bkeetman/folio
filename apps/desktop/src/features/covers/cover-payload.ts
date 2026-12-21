/**
 * Decoding of `get_cover_blob` responses (issue #22).
 *
 * The command answers with a raw Tauri IPC response, which the webview
 * receives as an `ArrayBuffer` (empty when the book has no cover). The bytes
 * are wrapped, not copied, and the MIME type is sniffed from them. The legacy
 * `{ mime, bytes: number[] }` shape is still accepted so an older backend or a
 * test double keeps working.
 */

export type DecodedCover = {
  mime: string;
  bytes: Uint8Array<ArrayBuffer>;
};

function startsWith(bytes: Uint8Array, offset: number, signature: readonly number[]): boolean {
  if (bytes.byteLength < offset + signature.length) return false;
  return signature.every((value, index) => bytes[offset + index] === value);
}

const ascii = (text: string) => Array.from(text, (char) => char.charCodeAt(0));
const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG = [0xff, 0xd8, 0xff];
const RIFF = ascii("RIFF");
const WEBP = ascii("WEBP");
const GIF87 = ascii("GIF87a");
const GIF89 = ascii("GIF89a");

/** MIME type for the image formats Folio stores; "" lets the webview sniff. */
export function sniffImageMime(bytes: Uint8Array): string {
  if (startsWith(bytes, 0, PNG)) return "image/png";
  if (startsWith(bytes, 0, JPEG)) return "image/jpeg";
  if (startsWith(bytes, 0, RIFF) && startsWith(bytes, 8, WEBP)) return "image/webp";
  if (startsWith(bytes, 0, GIF87) || startsWith(bytes, 0, GIF89)) return "image/gif";
  return "";
}

function isLegacyCover(payload: unknown): payload is { mime?: unknown; bytes: number[] } {
  return (
    typeof payload === "object" &&
    payload !== null &&
    Array.isArray((payload as { bytes?: unknown }).bytes)
  );
}

export function decodeCoverPayload(payload: unknown): DecodedCover | null {
  let bytes: Uint8Array<ArrayBuffer> | null = null;
  let mime = "";
  if (payload instanceof ArrayBuffer) {
    bytes = new Uint8Array(payload);
  } else if (ArrayBuffer.isView(payload) && payload.buffer instanceof ArrayBuffer) {
    bytes = new Uint8Array(payload.buffer, payload.byteOffset, payload.byteLength);
  } else if (isLegacyCover(payload)) {
    bytes = Uint8Array.from(payload.bytes);
    mime = typeof payload.mime === "string" ? payload.mime : "";
  }
  if (!bytes || bytes.byteLength === 0) return null;
  return { mime: mime || sniffImageMime(bytes), bytes };
}

export function coverBlobFromPayload(payload: unknown): Blob | null {
  const cover = decodeCoverPayload(payload);
  if (!cover) return null;
  return new Blob([cover.bytes], cover.mime ? { type: cover.mime } : undefined);
}
