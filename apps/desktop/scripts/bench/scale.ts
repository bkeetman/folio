/**
 * Webview-side scale measurements for issue #23: the parse and model work of
 * a Library load, a headless proxy for grid scrolling and rendering, and
 * heap/RSS for the loaded Library model.
 *
 * "Headless proxy" means: the real virtualizer (@tanstack/virtual-core via
 * react-virtual), the real cover loader and cache, and React rendering the
 * real `BookCard` components to a string. It leaves out layout, paint, image
 * decode and the browser's own scroll handling, which need the Tauri webview.
 */
import os from "node:os";
import { performance } from "node:perf_hooks";
import { Virtualizer } from "@tanstack/react-virtual";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { BookCard } from "../../src/components/BookCard";
import {
  GRID_OVERSCAN,
  gridLaneCount,
  gridRowHeight,
} from "../../src/components/library-grid-layout";
import { CoverCache } from "../../src/features/covers/cover-cache";
import { CoverLoader } from "../../src/features/covers/cover-loader";
import {
  libraryItemToBookDisplay,
  mergeLibraryItemFacets,
  type LibraryItemFacet,
} from "../../src/features/library/library-load";
import {
  filterLibraryBooks,
  sortLibraryBooks,
  type LibraryFilterCriteria,
} from "../../src/features/library/library-model";
import type { BookDisplay, LibraryItem } from "../../src/types/library";
import { libraryLoadPayload, summarize, type Stats } from "./fixtures";

/** A 1440×900 window: the grid area left of the Inspector is about 1120×760. */
export const VIEWPORT = { width: 1120, height: 760 } as const;

const ALL_CRITERIA: LibraryFilterCriteria = {
  format: "all",
  status: "all",
  query: "",
  selectedTagIds: [],
  selectedAuthorNames: [],
  selectedSeries: [],
  selectedGenres: [],
};

const noop = () => {};

/** The webview half of a Library load, from IPC JSON to the first Result set. */
function loadLibraryModel(payload: { items: string; facets: string }): BookDisplay[] {
  const items = JSON.parse(payload.items) as LibraryItem[];
  const facets = JSON.parse(payload.facets) as LibraryItemFacet[];
  const books = mergeLibraryItemFacets(items, facets).map((item) => libraryItemToBookDisplay(item, null));
  return sortLibraryBooks(filterLibraryBooks(books, ALL_CRITERIA), "default");
}

type FakeScrollElement = { window: null };

/**
 * A grid virtualizer driven the way `LibraryGrid` drives it, minus the DOM:
 * the viewport rect and scroll offset arrive through the observer callbacks
 * a real scroll element would use.
 */
function headlessGrid(rowCount: number) {
  const laneCount = gridLaneCount(VIEWPORT.width);
  const rowHeight = gridRowHeight(VIEWPORT.width, laneCount);
  let emitOffset: (offset: number, isScrolling: boolean) => void = noop;
  const element: FakeScrollElement = { window: null };
  const virtualizer = new Virtualizer<Window, Element>({
    count: rowCount,
    getScrollElement: () => element as unknown as Window,
    estimateSize: () => rowHeight,
    overscan: GRID_OVERSCAN,
    scrollToFn: noop,
    observeElementRect: (_instance, callback) => {
      callback({ width: VIEWPORT.width, height: VIEWPORT.height });
      return noop;
    },
    observeElementOffset: (_instance, callback) => {
      emitOffset = callback;
      callback(0, false);
      return noop;
    },
  });
  virtualizer._willUpdate();
  return { virtualizer, laneCount, rowHeight, scrollTo: (offset: number) => emitOffset(offset, true) };
}

/** Visible book ids and markup for the current virtual rows, as `LibraryGrid` builds them. */
function renderVisibleRows(
  books: BookDisplay[],
  rows: ReturnType<Virtualizer<Window, Element>["getVirtualItems"]>,
  laneCount: number,
  coverFor: (id: string) => string | null,
) {
  const ids: string[] = [];
  const children = rows.map((row) => {
    const rowBooks = books.slice(row.index * laneCount, row.index * laneCount + laneCount);
    rowBooks.forEach((book) => ids.push(book.id));
    return createElement(
      "div",
      { key: row.index, style: { transform: `translateY(${row.start}px)` } },
      rowBooks.map((book) =>
        createElement(BookCard, {
          key: book.id,
          book: { ...book, cover: coverFor(book.id) },
          selected: false,
          selectedForBatch: false,
          onSelect: noop,
          fetchCoverOverride: noop,
          clearCoverOverride: noop,
          viewMode: "grid",
        }),
      ),
    );
  });
  return { ids, markup: renderToStaticMarkup(createElement("div", null, children)) };
}

export type StartupResult = {
  size: number;
  parseAndModel: Stats;
  firstViewport: Stats;
  firstViewportSamples: number;
  payloadBytes: number;
};

/**
 * Warm-up before timed samples of the short webview measurements (first
 * viewport, scroll frames): at least this many runs and this much time,
 * whichever takes longer. A full (mark-compact) GC is followed by a window
 * of several runs that are 3–6× slower than steady state (seen with
 * `--trace-gc`: no GC pause inside them, the cost is the heap settling after
 * the collection). The window lasts longer on slow or busy CPUs, which is
 * what made the CI medians bimodal; a time floor covers it on any machine.
 */
const WARMUP_MIN_RUNS = 10;
const WARMUP_MIN_MS = 250;
/** Timed first-viewport renders per size: enough that a slow window cannot move the median. */
const FIRST_VIEWPORT_MIN_SAMPLES = 60;

function warmUp(run: () => void) {
  const started = performance.now();
  for (let count = 0; count < WARMUP_MIN_RUNS || performance.now() - started < WARMUP_MIN_MS; count += 1) run();
}

/**
 * Startup proxy, webview side: parse both IPC payloads, merge facets, map to
 * book rows, build the first Result set (`parseAndModel`), then mount the
 * grid virtualizer and render the first viewport of cards (`firstViewport`).
 *
 * The two halves are timed in separate loops. In the app they are separate
 * tasks too, and timing the render right after the parse charged the
 * parse's garbage (and the GC it triggers) to the render.
 */
export function measureStartup(size: number, books: BookDisplay[], iterations: number): StartupResult {
  const payload = libraryLoadPayload(books);
  const parse: number[] = [];
  let model: BookDisplay[] = [];
  for (let iteration = -3; iteration < iterations; iteration += 1) {
    const started = performance.now();
    model = loadLibraryModel(payload);
    const parsed = performance.now();
    if (iteration >= 0) parse.push(parsed - started);
  }

  const rowCount = Math.ceil(model.length / gridLaneCount(VIEWPORT.width));
  const renderFirstViewport = () => {
    const grid = headlessGrid(rowCount);
    renderVisibleRows(model, grid.virtualizer.getVirtualItems(), grid.laneCount, () => null);
  };
  collectGarbage();
  warmUp(renderFirstViewport);
  const samples = Math.max(iterations, FIRST_VIEWPORT_MIN_SAMPLES);
  const first: number[] = [];
  for (let iteration = 0; iteration < samples; iteration += 1) {
    const started = performance.now();
    renderFirstViewport();
    first.push(performance.now() - started);
  }
  return {
    size,
    parseAndModel: summarize(parse),
    firstViewport: summarize(first),
    firstViewportSamples: samples,
    payloadBytes: payload.items.length + payload.facets.length,
  };
}

export type ScrollResult = {
  size: number;
  frame: Stats;
  steps: number;
  laneCount: number;
  renderedCards: Stats;
  coverRequestsStarted: number;
  coverRequestsCancelled: number;
  peakCacheEntries: number;
  /** Measured top-to-bottom passes (after one discarded warm-up pass). */
  passes: number;
};

/** Timed scroll frames per size; small libraries repeat the pass to reach it. */
const SCROLL_MIN_FRAMES = 400;

/**
 * Scroll proxy: scrolls the grid from top to bottom in steps of one row
 * (capped at `maxSteps`, spread evenly), and per step runs what a scroll
 * frame runs in the app: virtualizer range update, visible ids, cover cache
 * protection and loader update, and rendering the visible cards. Covers load
 * instantly (200 KB) so the cache fills as it would on a warm disk.
 *
 * One full pass runs first and is discarded, so every code path a scroll
 * reaches (cards with a cover, cache eviction) is warm and the heap has
 * settled after a forced GC. Then passes repeat, each with a fresh grid,
 * cache and loader, until at least `SCROLL_MIN_FRAMES` frames are timed, so
 * the 1k library (about 165 rows) gets as many samples as the larger ones
 * and a p95 is meaningful at every size.
 */
export async function measureScroll(size: number, books: BookDisplay[], maxSteps = 400): Promise<ScrollResult> {
  collectGarbage();
  const warmUpStarted = performance.now();
  do {
    await scrollPass(books, maxSteps);
  } while (performance.now() - warmUpStarted < WARMUP_MIN_MS);
  const frames: number[] = [];
  const cards: number[] = [];
  let passes = 0;
  let last: ScrollPass | null = null;
  while (frames.length < SCROLL_MIN_FRAMES) {
    last = await scrollPass(books, maxSteps);
    frames.push(...last.frames);
    cards.push(...last.cards);
    passes += 1;
  }
  if (!last) throw new Error("scroll measured no frames");
  return {
    size,
    frame: summarize(frames),
    steps: frames.length,
    laneCount: last.laneCount,
    renderedCards: summarize(cards),
    coverRequestsStarted: last.coverRequestsStarted,
    coverRequestsCancelled: last.coverRequestsCancelled,
    peakCacheEntries: last.peakCacheEntries,
    passes,
  };
}

type ScrollPass = {
  frames: number[];
  cards: number[];
  laneCount: number;
  coverRequestsStarted: number;
  coverRequestsCancelled: number;
  peakCacheEntries: number;
};

/** One top-to-bottom scroll with a fresh grid, cover cache and loader. */
async function scrollPass(books: BookDisplay[], maxSteps: number): Promise<ScrollPass> {
  const grid = headlessGrid(Math.ceil(books.length / gridLaneCount(VIEWPORT.width)));
  const cache = new CoverCache({ revoke: noop });
  let peakCacheEntries = 0;
  const loader = new CoverLoader<number>({
    load: async () => 200 * 1024,
    isSatisfied: (itemId) => cache.has(itemId),
    onLoaded: (itemId, bytes) => {
      cache.set(itemId, `blob:${itemId}`, bytes);
      peakCacheEntries = Math.max(peakCacheEntries, cache.size);
    },
  });
  const totalHeight = grid.virtualizer.getTotalSize();
  const lastOffset = Math.max(0, totalHeight - VIEWPORT.height);
  const stepCount = Math.min(maxSteps, Math.max(1, Math.ceil(lastOffset / grid.rowHeight)));
  const frames: number[] = [];
  const cards: number[] = [];
  for (let step = -5; step <= stepCount; step += 1) {
    const offset = Math.round((Math.max(0, step) / stepCount) * lastOffset);
    const started = performance.now();
    grid.scrollTo(offset);
    const rows = grid.virtualizer.getVirtualItems();
    const { ids } = renderVisibleRows(books, rows, grid.laneCount, (id) => cache.get(id) ?? null);
    cache.setProtected(ids);
    loader.setVisible(ids);
    const elapsed = performance.now() - started;
    if (step >= 0) {
      frames.push(elapsed);
      cards.push(ids.length);
    }
    // Let in-flight cover loads settle before the next frame, as a real
    // frame boundary would.
    await Promise.resolve();
  }
  await new Promise((resolve) => setTimeout(resolve, 0));
  loader.dispose();
  return {
    frames,
    cards,
    laneCount: grid.laneCount,
    coverRequestsStarted: loader.stats.started,
    coverRequestsCancelled: loader.stats.cancelled,
    peakCacheEntries,
  };
}

export type MemoryResult = {
  size: number;
  heapUsedBytes: number;
  heapDeltaBytes: number;
  rssBytes: number;
  gcExposed: boolean;
};

type GcFunction = () => void;

function collectGarbage(): boolean {
  const gc = (globalThis as { gc?: GcFunction }).gc;
  if (!gc) return false;
  gc();
  gc();
  return true;
}

/**
 * Memory: heap retained by the loaded Library model (book rows plus the
 * merged items they came from, as the app keeps both) after a forced GC,
 * and process RSS at that point. Needs `--expose-gc` for stable numbers.
 */
export function measureMemory(size: number, books: BookDisplay[]): MemoryResult {
  const payload = libraryLoadPayload(books);
  const gcExposed = collectGarbage();
  const before = process.memoryUsage().heapUsed;
  const items = mergeLibraryItemFacets(
    JSON.parse(payload.items) as LibraryItem[],
    JSON.parse(payload.facets) as LibraryItemFacet[],
  );
  const model = items.map((item) => libraryItemToBookDisplay(item, null));
  collectGarbage();
  const usage = process.memoryUsage();
  const retained = items.length + model.length;
  const result = {
    size,
    heapUsedBytes: usage.heapUsed,
    heapDeltaBytes: usage.heapUsed - before,
    rssBytes: usage.rss,
    gcExposed,
  };
  if (retained !== size * 2) throw new Error("memory fixture lost items");
  return result;
}

export type MachineInfo = {
  cpu: string;
  cores: number;
  memoryGiB: number;
  os: string;
  arch: string;
  node: string;
  loadAverage: number[];
};

export function machineInfo(): MachineInfo {
  return {
    cpu: os.cpus()[0]?.model ?? "unknown",
    cores: os.cpus().length,
    memoryGiB: Math.round(os.totalmem() / 1024 ** 3),
    os: `${os.type()} ${os.release()}`,
    arch: os.arch(),
    node: process.version,
    loadAverage: os.loadavg().map((value) => Number(value.toFixed(2))),
  };
}
