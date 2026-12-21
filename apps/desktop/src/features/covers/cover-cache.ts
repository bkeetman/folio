/**
 * Bounded LRU cache of cover object URLs (issue #22).
 *
 * Eviction policy:
 * - At most `maxEntries` covers and `maxBytes` of image data are kept
 *   (defaults: COVER_CACHE_MAX_ENTRIES / COVER_CACHE_MAX_BYTES).
 * - When over a limit, the least recently used entry goes first. `get` and
 *   `set` both count as use.
 * - Protected entries (the covers currently in the viewport) are evicted
 *   last. If the viewport alone exceeds a limit the cache overflows instead
 *   of revoking a URL that is on screen, and shrinks again as soon as the
 *   protected set changes.
 * - Every URL that leaves the cache (eviction, replacement, delete, clear,
 *   retain) is passed to `revoke`, so object URLs never leak. Eviction and
 *   retain also report the item id through `onEvict`.
 */

/** About 3–5 screens of a dense covers grid. */
export const COVER_CACHE_MAX_ENTRIES = 400;
/** 96 MiB of encoded image bytes (a typical cover is 50–400 KB). */
export const COVER_CACHE_MAX_BYTES = 96 * 1024 * 1024;

type CoverCacheOptions = {
  maxEntries?: number;
  maxBytes?: number;
  revoke: (url: string) => void;
  onEvict?: (itemId: string) => void;
};

type Entry = { url: string; bytes: number };

export class CoverCache {
  private readonly entries = new Map<string, Entry>();
  private protectedIds = new Set<string>();
  private bytes = 0;
  private readonly maxEntries: number;
  private readonly maxBytes: number;
  private readonly revoke: (url: string) => void;
  private readonly onEvict?: (itemId: string) => void;

  constructor(options: CoverCacheOptions) {
    this.maxEntries = options.maxEntries ?? COVER_CACHE_MAX_ENTRIES;
    this.maxBytes = options.maxBytes ?? COVER_CACHE_MAX_BYTES;
    this.revoke = options.revoke;
    this.onEvict = options.onEvict;
  }

  get size(): number {
    return this.entries.size;
  }

  get totalBytes(): number {
    return this.bytes;
  }

  /** Item ids from least to most recently used. */
  keys(): string[] {
    return [...this.entries.keys()];
  }

  has(itemId: string): boolean {
    return this.entries.has(itemId);
  }

  get(itemId: string): string | undefined {
    const entry = this.entries.get(itemId);
    if (!entry) return undefined;
    this.entries.delete(itemId);
    this.entries.set(itemId, entry);
    return entry.url;
  }

  set(itemId: string, url: string, bytes: number): void {
    this.remove(itemId);
    if (bytes > this.maxBytes) {
      this.revoke(url);
      return;
    }
    this.entries.set(itemId, { url, bytes });
    this.bytes += bytes;
    this.evict();
  }

  delete(itemId: string): boolean {
    return this.remove(itemId);
  }

  /** Marks the covers currently on screen; they are evicted last. */
  setProtected(itemIds: Iterable<string>): void {
    this.protectedIds = new Set(itemIds);
    this.evict();
  }

  /** Drops (and reports through `onEvict`) every entry whose item is not in `itemIds`. */
  retain(itemIds: ReadonlySet<string>): void {
    for (const itemId of this.keys()) {
      if (itemIds.has(itemId)) continue;
      this.remove(itemId);
      this.onEvict?.(itemId);
    }
  }

  clear(): void {
    for (const itemId of this.keys()) this.remove(itemId);
  }

  private remove(itemId: string): boolean {
    const entry = this.entries.get(itemId);
    if (!entry) return false;
    this.entries.delete(itemId);
    this.bytes -= entry.bytes;
    this.revoke(entry.url);
    return true;
  }

  private overLimit(): boolean {
    return this.entries.size > this.maxEntries || this.bytes > this.maxBytes;
  }

  private evict(): void {
    if (!this.overLimit()) return;
    for (const itemId of this.keys()) {
      if (!this.overLimit()) return;
      if (this.protectedIds.has(itemId)) continue;
      this.remove(itemId);
      this.onEvict?.(itemId);
    }
  }
}
