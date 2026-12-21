import { deepEqual, equal } from "node:assert/strict";
import { describe, test } from "node:test";
import { decodeCoverPayload, sniffImageMime } from "./cover-payload";

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2];
const JPEG = [0xff, 0xd8, 0xff, 0xe0, 9];
const WEBP = [...Array.from("RIFF", (c) => c.charCodeAt(0)), 0, 0, 0, 0, ...Array.from("WEBP", (c) => c.charCodeAt(0))];
const GIF = Array.from("GIF89a", (c) => c.charCodeAt(0));

describe("sniffImageMime", () => {
  test("recognises the cover formats Folio stores", () => {
    equal(sniffImageMime(Uint8Array.from(PNG)), "image/png");
    equal(sniffImageMime(Uint8Array.from(JPEG)), "image/jpeg");
    equal(sniffImageMime(Uint8Array.from(WEBP)), "image/webp");
    equal(sniffImageMime(Uint8Array.from(GIF)), "image/gif");
  });

  test("leaves unknown bytes untyped so the webview sniffs them", () => {
    equal(sniffImageMime(Uint8Array.from([1, 2, 3])), "");
  });
});

describe("decodeCoverPayload", () => {
  test("uses a raw ArrayBuffer response without copying it into a number array", () => {
    const buffer = Uint8Array.from(PNG).buffer;
    const decoded = decodeCoverPayload(buffer);
    equal(decoded?.mime, "image/png");
    equal(decoded?.bytes.buffer, buffer, "the view wraps the IPC buffer, no copy");
    equal(decoded?.bytes.byteLength, PNG.length);
  });

  test("accepts typed-array views", () => {
    const decoded = decodeCoverPayload(Uint8Array.from(JPEG));
    equal(decoded?.mime, "image/jpeg");
  });

  test("an empty body means no cover", () => {
    equal(decodeCoverPayload(new ArrayBuffer(0)), null);
    equal(decodeCoverPayload(null), null);
    equal(decodeCoverPayload(undefined), null);
  });

  test("still understands the legacy {mime, bytes: number[]} shape", () => {
    const decoded = decodeCoverPayload({ mime: "image/jpeg", bytes: JPEG });
    equal(decoded?.mime, "image/jpeg");
    deepEqual(Array.from(decoded?.bytes ?? []), JPEG);
    equal(decodeCoverPayload({ mime: "image/jpeg", bytes: [] }), null);
  });

  test("rejects unexpected payloads instead of building a broken blob", () => {
    equal(decodeCoverPayload("nope"), null);
    equal(decodeCoverPayload({ bytes: "x" }), null);
  });
});
