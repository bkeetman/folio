import { deepEqual, equal } from "node:assert/strict";
import { describe, test } from "node:test";
import { CoverLoader, DEFAULT_COVER_RETRY_POLICY, retryDelayMs } from "./cover-loader";

type Deferred = { resolve: (value: string | null) => void; reject: (error: unknown) => void };

function createHarness(options: { maxConcurrent?: number; maxAttempts?: number } = {}) {
  const pending = new Map<string, Deferred[]>();
  const started: string[] = [];
  const loaded: Array<[string, string | null]> = [];
  const failed: string[] = [];
  const cached = new Set<string>();
  const timers: Array<{ fn: () => void; ms: number; cleared: boolean }> = [];

  const loader = new CoverLoader<string | null>({
    maxConcurrent: options.maxConcurrent ?? 2,
    retry: { ...DEFAULT_COVER_RETRY_POLICY, maxAttempts: options.maxAttempts ?? 3 },
    isSatisfied: (itemId) => cached.has(itemId),
    load: (itemId) => {
      started.push(itemId);
      return new Promise<string | null>((resolve, reject) => {
        const list = pending.get(itemId) ?? [];
        list.push({ resolve, reject });
        pending.set(itemId, list);
      });
    },
    onLoaded: (itemId, value) => {
      loaded.push([itemId, value]);
      cached.add(itemId);
    },
    onFailed: (itemId) => failed.push(itemId),
    timers: {
      set: (fn, ms) => {
        const timer = { fn, ms, cleared: false };
        timers.push(timer);
        return timer;
      },
      clear: (handle) => {
        (handle as { cleared: boolean }).cleared = true;
      },
    },
  });

  const settle = async (itemId: string, outcome: { value?: string | null; error?: unknown }) => {
    const deferred = pending.get(itemId)?.shift();
    if (!deferred) throw new Error(`no pending load for ${itemId}`);
    if ("error" in outcome) deferred.reject(outcome.error);
    else deferred.resolve(outcome.value ?? null);
    await flush();
  };
  const runTimers = async () => {
    const due = timers.splice(0).filter((timer) => !timer.cleared);
    due.forEach((timer) => timer.fn());
    await flush();
    return due.map((timer) => timer.ms);
  };
  return { loader, started, loaded, failed, cached, timers, settle, runTimers };
}

async function flush() {
  for (let index = 0; index < 5; index += 1) await Promise.resolve();
}

describe("retryDelayMs", () => {
  test("backs off exponentially and is capped", () => {
    const policy = { maxAttempts: 10, baseDelayMs: 250, maxDelayMs: 1_500 };
    deepEqual(
      [1, 2, 3, 4, 5].map((failures) => retryDelayMs(failures, policy)),
      [250, 500, 1_000, 1_500, 1_500],
    );
  });

  test("default policy is bounded", () => {
    deepEqual(DEFAULT_COVER_RETRY_POLICY, { maxAttempts: 3, baseDelayMs: 250, maxDelayMs: 4_000 });
  });
});

describe("CoverLoader", () => {
  test("loads visible covers in viewport order with bounded concurrency", async () => {
    const { loader, started, settle } = createHarness({ maxConcurrent: 2 });
    loader.setVisible(["a", "b", "c"]);
    deepEqual(started, ["a", "b"]);
    await settle("a", { value: "A" });
    deepEqual(started, ["a", "b", "c"]);
  });

  test("skips covers that are already cached", () => {
    const { loader, started, cached } = createHarness();
    cached.add("a");
    loader.setVisible(["a", "b"]);
    deepEqual(started, ["b"]);
  });

  test("cancels queued requests for covers that left the viewport", async () => {
    const { loader, started, settle } = createHarness({ maxConcurrent: 1 });
    loader.setVisible(["a", "b", "c"]);
    loader.setVisible(["a", "d"]);
    equal(loader.status("b"), "idle");
    equal(loader.status("c"), "idle");
    await settle("a", { value: "A" });
    deepEqual(started, ["a", "d"]);
    equal(loader.stats.cancelled, 2);
  });

  test("does not start the same cover twice while it is in flight", () => {
    const { loader, started } = createHarness();
    loader.setVisible(["a"]);
    loader.setVisible(["a"]);
    void loader.request("a");
    deepEqual(started, ["a"]);
  });

  test("retries failures with backoff up to the attempt limit, then stops", async () => {
    const { loader, started, failed, settle, runTimers } = createHarness({ maxAttempts: 3 });
    loader.setVisible(["a"]);
    await settle("a", { error: new Error("busy") });
    equal(loader.status("a"), "retrying");
    deepEqual(await runTimers(), [250]);
    await settle("a", { error: new Error("busy") });
    deepEqual(await runTimers(), [500]);
    await settle("a", { error: new Error("busy") });
    deepEqual(started, ["a", "a", "a"]);
    deepEqual(failed, ["a"]);
    equal(loader.status("a"), "failed");
    deepEqual(await runTimers(), []);
    loader.setVisible(["a"]);
    deepEqual(started, ["a", "a", "a"], "a failed cover is not retried just by scrolling");
  });

  test("a scheduled retry is cancelled when the cover leaves the viewport", async () => {
    const { loader, started, settle, timers, runTimers } = createHarness();
    loader.setVisible(["a"]);
    await settle("a", { error: new Error("busy") });
    loader.setVisible([]);
    equal(timers[0].cleared, true);
    await runTimers();
    deepEqual(started, ["a"]);
    equal(loader.status("a"), "idle");
  });

  test("a failed in-flight load is not retried after the cover left the viewport", async () => {
    const { loader, settle, timers } = createHarness();
    loader.setVisible(["a"]);
    loader.setVisible([]);
    await settle("a", { error: new Error("busy") });
    equal(timers.length, 0);
    equal(loader.status("a"), "idle");
  });

  test("a result that arrives after the cover left the viewport is still delivered once", async () => {
    const { loader, loaded, settle } = createHarness();
    loader.setVisible(["a"]);
    loader.setVisible([]);
    await settle("a", { value: "A" });
    deepEqual(loaded, [["a", "A"]]);
  });

  test("an empty result (no cover) is a success, not a retry", async () => {
    const { loader, loaded, timers, settle } = createHarness();
    loader.setVisible(["a"]);
    await settle("a", { value: null });
    deepEqual(loaded, [["a", null]]);
    equal(timers.length, 0);
  });

  test("explicit requests jump the queue, survive viewport changes and resolve when settled", async () => {
    const { loader, started, settle } = createHarness({ maxConcurrent: 1 });
    loader.setVisible(["a", "b"]);
    let resolved = false;
    void loader.request("x").then(() => {
      resolved = true;
    });
    loader.setVisible([]);
    await settle("a", { value: "A" });
    deepEqual(started, ["a", "x"]);
    await settle("x", { value: "X" });
    equal(resolved, true);
  });

  test("forcing a request clears a terminal failure and reloads a cached cover", async () => {
    const { loader, started, cached, settle } = createHarness({ maxAttempts: 1 });
    loader.setVisible(["a"]);
    await settle("a", { error: new Error("gone") });
    equal(loader.status("a"), "failed");
    const done = loader.request("a", { force: true });
    await settle("a", { value: "A" });
    await done;
    cached.add("a");
    void loader.request("a", { force: true });
    deepEqual(started, ["a", "a", "a"]);
  });

  test("dispose cancels timers and pending work", async () => {
    const { loader, timers, settle, started } = createHarness({ maxConcurrent: 1 });
    loader.setVisible(["a", "b"]);
    await settle("a", { error: new Error("busy") });
    deepEqual(started, ["a", "b"], "the free slot goes to b while a waits to retry");
    loader.dispose();
    equal(timers.every((timer) => timer.cleared), true);
    loader.setVisible(["c"]);
    void loader.request("d");
    deepEqual(started, ["a", "b"]);
  });
});
