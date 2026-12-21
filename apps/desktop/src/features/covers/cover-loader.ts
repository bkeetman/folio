/**
 * Viewport-driven cover request scheduler (issue #22).
 *
 * - `setVisible(ids)` replaces the set of wanted covers, in viewport order.
 *   Queued requests and scheduled retries for covers that left the viewport
 *   are cancelled; they never reach the backend.
 * - A request already in flight cannot be aborted over Tauri IPC. Its result
 *   is still delivered once (the bytes have already crossed IPC, and the LRU
 *   cache bounds what is kept), but a failure is not retried unless the cover
 *   is wanted again.
 * - Failures are retried with exponential backoff up to
 *   `retry.maxAttempts` attempts in total. After that the cover is `failed`
 *   and is not requested again by scrolling; only `request(id, { force })`
 *   or `reset(id)` clears it.
 * - `request(id)` is an explicit request (Inspector, Edit, refresh). It jumps
 *   the queue, ignores the viewport and resolves when the cover settles.
 */

export type CoverRetryPolicy = {
  /** Total attempts, including the first one. */
  maxAttempts: number;
  baseDelayMs: number;
  maxDelayMs: number;
};

export const DEFAULT_COVER_RETRY_POLICY: CoverRetryPolicy = {
  maxAttempts: 3,
  baseDelayMs: 250,
  maxDelayMs: 4_000,
};

/** Delay before the next attempt after `failures` failed attempts (1-based). */
export function retryDelayMs(failures: number, policy: CoverRetryPolicy): number {
  const exponent = Math.max(0, failures - 1);
  return Math.min(policy.maxDelayMs, policy.baseDelayMs * 2 ** exponent);
}

export type CoverLoadStatus = "idle" | "queued" | "loading" | "retrying" | "failed";

type Timers = {
  set: (callback: () => void, ms: number) => unknown;
  clear: (handle: unknown) => void;
};

export type CoverLoaderOptions<T> = {
  load: (itemId: string) => Promise<T>;
  onLoaded: (itemId: string, value: T) => void;
  onFailed?: (itemId: string, error: unknown) => void;
  /** True when the cover is already available (for example cached). */
  isSatisfied?: (itemId: string) => boolean;
  maxConcurrent?: number;
  retry?: CoverRetryPolicy;
  timers?: Timers;
};

const defaultTimers: Timers = {
  set: (callback, ms) => setTimeout(callback, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

export class CoverLoader<T> {
  readonly stats = { started: 0, cancelled: 0, retried: 0, failed: 0 };

  private readonly options: CoverLoaderOptions<T>;
  private readonly maxConcurrent: number;
  private readonly retry: CoverRetryPolicy;
  private readonly timers: Timers;

  private visible = new Set<string>();
  private readonly explicit = new Set<string>();
  private queue: string[] = [];
  private readonly inFlight = new Set<string>();
  private readonly failures = new Map<string, number>();
  private readonly retryTimers = new Map<string, unknown>();
  private readonly failed = new Set<string>();
  private readonly waiters = new Map<string, Array<() => void>>();
  private disposed = false;

  constructor(options: CoverLoaderOptions<T>) {
    this.options = options;
    this.maxConcurrent = Math.max(1, options.maxConcurrent ?? 4);
    this.retry = options.retry ?? DEFAULT_COVER_RETRY_POLICY;
    this.timers = options.timers ?? defaultTimers;
  }

  status(itemId: string): CoverLoadStatus {
    if (this.inFlight.has(itemId)) return "loading";
    if (this.retryTimers.has(itemId)) return "retrying";
    if (this.queue.includes(itemId)) return "queued";
    if (this.failed.has(itemId)) return "failed";
    return "idle";
  }

  setVisible(itemIds: readonly string[]): void {
    if (this.disposed) return;
    this.visible = new Set(itemIds);

    const kept = this.queue.filter((itemId) => this.isWanted(itemId));
    this.stats.cancelled += this.queue.length - kept.length;
    for (const [itemId, handle] of this.retryTimers) {
      if (this.isWanted(itemId)) continue;
      this.timers.clear(handle);
      this.retryTimers.delete(itemId);
      this.failures.delete(itemId);
      this.stats.cancelled += 1;
    }

    const queued = new Set(kept);
    const explicitFirst = kept.filter((itemId) => this.explicit.has(itemId));
    const rest = itemIds.filter((itemId) => queued.has(itemId) && !this.explicit.has(itemId));
    const additions = itemIds.filter((itemId) => !queued.has(itemId) && this.shouldEnqueue(itemId));
    this.queue = [...explicitFirst, ...new Set([...rest, ...additions])];
    this.drain();
  }

  request(itemId: string, options: { force?: boolean } = {}): Promise<void> {
    if (this.disposed) return Promise.resolve();
    if (options.force) this.reset(itemId);
    else if (this.failed.has(itemId)) return Promise.resolve();
    if (!options.force && !this.inFlight.has(itemId) && this.options.isSatisfied?.(itemId)) {
      return Promise.resolve();
    }

    const settled = new Promise<void>((resolve) => {
      const list = this.waiters.get(itemId) ?? [];
      list.push(resolve);
      this.waiters.set(itemId, list);
    });
    this.explicit.add(itemId);
    if (!this.inFlight.has(itemId) && !this.retryTimers.has(itemId)) {
      this.queue = [itemId, ...this.queue.filter((queued) => queued !== itemId)];
      this.drain({ force: options.force });
    }
    return settled;
  }

  /** Forgets failures so the cover can be requested again. */
  reset(itemId: string): void {
    this.failed.delete(itemId);
    this.failures.delete(itemId);
    const handle = this.retryTimers.get(itemId);
    if (handle !== undefined) {
      this.timers.clear(handle);
      this.retryTimers.delete(itemId);
    }
  }

  dispose(): void {
    this.disposed = true;
    for (const handle of this.retryTimers.values()) this.timers.clear(handle);
    this.retryTimers.clear();
    this.queue = [];
    for (const itemId of [...this.waiters.keys()]) this.settle(itemId);
  }

  private isWanted(itemId: string): boolean {
    return this.visible.has(itemId) || this.explicit.has(itemId);
  }

  private shouldEnqueue(itemId: string): boolean {
    return (
      !this.inFlight.has(itemId) &&
      !this.retryTimers.has(itemId) &&
      !this.failed.has(itemId) &&
      !this.options.isSatisfied?.(itemId)
    );
  }

  private drain(options: { force?: boolean } = {}): void {
    while (!this.disposed && this.inFlight.size < this.maxConcurrent && this.queue.length > 0) {
      const itemId = this.queue.shift() as string;
      const forced = options.force && this.explicit.has(itemId);
      if (this.inFlight.has(itemId)) continue;
      if (!forced && this.options.isSatisfied?.(itemId)) {
        this.settle(itemId);
        continue;
      }
      this.start(itemId);
    }
  }

  private start(itemId: string): void {
    this.inFlight.add(itemId);
    this.stats.started += 1;
    let promise: Promise<T>;
    try {
      promise = this.options.load(itemId);
    } catch (error) {
      promise = Promise.reject(error);
    }
    promise.then(
      (value) => {
        this.inFlight.delete(itemId);
        if (this.disposed) return;
        this.failures.delete(itemId);
        this.options.onLoaded(itemId, value);
        this.settle(itemId);
        this.drain();
      },
      (error: unknown) => {
        this.inFlight.delete(itemId);
        if (this.disposed) return;
        this.handleFailure(itemId, error);
        this.drain();
      },
    );
  }

  private handleFailure(itemId: string, error: unknown): void {
    const failures = (this.failures.get(itemId) ?? 0) + 1;
    if (failures >= this.retry.maxAttempts) {
      this.failures.delete(itemId);
      this.failed.add(itemId);
      this.stats.failed += 1;
      this.options.onFailed?.(itemId, error);
      this.settle(itemId);
      return;
    }
    if (!this.isWanted(itemId)) {
      // Left the viewport while loading: drop it, it can be requested again.
      this.failures.delete(itemId);
      this.settle(itemId);
      return;
    }
    this.failures.set(itemId, failures);
    this.stats.retried += 1;
    const handle = this.timers.set(() => {
      this.retryTimers.delete(itemId);
      if (this.disposed || !this.isWanted(itemId)) return;
      this.queue = this.explicit.has(itemId) ? [itemId, ...this.queue] : [...this.queue, itemId];
      this.drain();
    }, retryDelayMs(failures, this.retry));
    this.retryTimers.set(itemId, handle);
  }

  private settle(itemId: string): void {
    this.explicit.delete(itemId);
    const list = this.waiters.get(itemId);
    if (!list) return;
    this.waiters.delete(itemId);
    list.forEach((resolve) => resolve());
  }
}
