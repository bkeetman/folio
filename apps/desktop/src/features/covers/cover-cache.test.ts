import { deepEqual, equal, ok } from "node:assert/strict";
import { describe, test } from "node:test";
import {
  COVER_CACHE_MAX_BYTES,
  COVER_CACHE_MAX_ENTRIES,
  CoverCache,
} from "./cover-cache";

function createCache(options: { maxEntries: number; maxBytes: number }) {
  const revoked: string[] = [];
  const evicted: string[] = [];
  const cache = new CoverCache({
    ...options,
    revoke: (url) => revoked.push(url),
    onEvict: (itemId) => evicted.push(itemId),
  });
  return { cache, revoked, evicted };
}

describe("CoverCache", () => {
  test("documents a bounded default", () => {
    equal(COVER_CACHE_MAX_ENTRIES, 400);
    equal(COVER_CACHE_MAX_BYTES, 96 * 1024 * 1024);
  });

  test("evicts the least recently used entry first and revokes its URL", () => {
    const { cache, revoked, evicted } = createCache({ maxEntries: 2, maxBytes: 1_000 });
    cache.set("a", "blob:a", 10);
    cache.set("b", "blob:b", 10);
    equal(cache.get("a"), "blob:a"); // a is now most recent
    cache.set("c", "blob:c", 10);
    deepEqual(evicted, ["b"]);
    deepEqual(revoked, ["blob:b"]);
    deepEqual(cache.keys(), ["a", "c"]);
    equal(cache.get("b"), undefined);
  });

  test("never exceeds the entry maximum", () => {
    const { cache, revoked } = createCache({ maxEntries: 3, maxBytes: 1_000_000 });
    for (let index = 0; index < 50; index += 1) cache.set(`item-${index}`, `blob:${index}`, 1);
    equal(cache.size, 3);
    equal(revoked.length, 47);
    deepEqual(cache.keys(), ["item-47", "item-48", "item-49"]);
  });

  test("evicts by total bytes", () => {
    const { cache, evicted } = createCache({ maxEntries: 100, maxBytes: 100 });
    cache.set("a", "blob:a", 40);
    cache.set("b", "blob:b", 40);
    cache.set("c", "blob:c", 40);
    deepEqual(evicted, ["a"]);
    equal(cache.totalBytes, 80);
  });

  test("replacing an entry revokes the old URL and recounts bytes", () => {
    const { cache, revoked, evicted } = createCache({ maxEntries: 10, maxBytes: 100 });
    cache.set("a", "blob:a1", 60);
    cache.set("a", "blob:a2", 30);
    deepEqual(revoked, ["blob:a1"]);
    deepEqual(evicted, []);
    equal(cache.totalBytes, 30);
    equal(cache.get("a"), "blob:a2");
  });

  test("protected (visible) entries are evicted last", () => {
    const { cache, evicted } = createCache({ maxEntries: 2, maxBytes: 1_000 });
    cache.set("a", "blob:a", 1);
    cache.set("b", "blob:b", 1);
    cache.setProtected(["a"]);
    cache.set("c", "blob:c", 1);
    deepEqual(evicted, ["b"]);
    deepEqual(cache.keys().sort(), ["a", "c"]);
  });

  test("a viewport larger than the cache may overflow rather than evict what is on screen", () => {
    const { cache, evicted } = createCache({ maxEntries: 2, maxBytes: 1_000 });
    cache.setProtected(["a", "b", "c"]);
    cache.set("a", "blob:a", 1);
    cache.set("b", "blob:b", 1);
    cache.set("c", "blob:c", 1);
    deepEqual(evicted, []);
    equal(cache.size, 3);
    cache.setProtected(["c"]);
    deepEqual(evicted, ["a"], "only down to the limit, oldest first");
    deepEqual(cache.keys(), ["b", "c"]);
  });

  test("a single entry larger than the byte budget is not retained", () => {
    const { cache, revoked } = createCache({ maxEntries: 10, maxBytes: 10 });
    cache.set("huge", "blob:huge", 11);
    equal(cache.get("huge"), undefined);
    deepEqual(revoked, ["blob:huge"]);
  });

  test("delete and clear revoke every URL they drop", () => {
    const { cache, revoked } = createCache({ maxEntries: 10, maxBytes: 1_000 });
    cache.set("a", "blob:a", 1);
    cache.set("b", "blob:b", 1);
    ok(cache.delete("a"));
    equal(cache.delete("missing"), false);
    cache.clear();
    deepEqual(revoked, ["blob:a", "blob:b"]);
    equal(cache.size, 0);
    equal(cache.totalBytes, 0);
  });

  test("retain drops entries for items that left the library", () => {
    const { cache, revoked, evicted } = createCache({ maxEntries: 10, maxBytes: 1_000 });
    cache.set("a", "blob:a", 1);
    cache.set("b", "blob:b", 1);
    cache.retain(new Set(["b"]));
    deepEqual(revoked, ["blob:a"]);
    deepEqual(evicted, ["a"], "retain reports what it dropped");
    deepEqual(cache.keys(), ["b"]);
  });
});
