/**
 * Library model benchmark (issue #23).
 *
 * Measures the in-memory filter/search/sort pipeline the books route runs on
 * every criteria change, against deterministic generated libraries.
 *
 *   pnpm bench:library                  # 1k, 5k, 20k items
 *   pnpm bench:library -- --sizes 50000 --iterations 50
 *   pnpm bench:library -- --json
 *
 * Cover delivery (issue #22) is measured too: the webview-side decode cost
 * and IPC payload size of the legacy JSON number array versus the raw
 * ArrayBuffer response, and the cost of driving the bounded cover cache and
 * loader through a full scroll of each library size.
 *
 * Scale measurements (issue #23, `scripts/bench/scale.ts`): the webview half
 * of a Library load (IPC JSON parse, facet merge, book rows, first Result set
 * and first rendered viewport), a headless grid scroll (real virtualizer,
 * cover loader/cache and `BookCard` render to a string; no layout or paint),
 * and heap/RSS of the loaded model. The backend half (SQLite fixture, the
 * command queries, cover file reads) is the Rust `library_bench` test; both
 * are compared with the budgets by `pnpm bench:check`.
 */
import { performance } from "node:perf_hooks";
import { CoverCache } from "../src/features/covers/cover-cache";
import { CoverLoader } from "../src/features/covers/cover-loader";
import { decodeCoverPayload } from "../src/features/covers/cover-payload";
import { describeActiveLibraryFilters } from "../src/features/library/active-filters";
import {
  filterLibraryBooks,
  pruneLibrarySelection,
  sortLibraryBooks,
  type LibraryFilterCriteria,
} from "../src/features/library/library-model";
import type { BookDisplay, LibrarySort } from "../src/types/library";
import { generateBooks, measure, syntheticCover, type Stats } from "./bench/fixtures";
import {
  machineInfo,
  measureMemory,
  measureScroll,
  measureStartup,
  VIEWPORT,
  type MemoryResult,
  type ScrollResult,
  type StartupResult,
} from "./bench/scale";

type Args = { sizes: number[]; iterations: number; json: boolean };

function parseArgs(argv: string[]): Args {
  const args: Args = { sizes: [1_000, 5_000, 20_000], iterations: 30, json: false };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    if (flag === "--json") args.json = true;
    else if (flag === "--sizes") {
      const sizes = (argv[++index] ?? "").split(",").map(Number);
      if (!sizes.length || sizes.some((size) => !Number.isInteger(size) || size <= 0)) {
        throw new Error("--sizes expects a comma-separated list of positive integers, e.g. 1000,5000");
      }
      args.sizes = sizes;
    } else if (flag === "--iterations") {
      const iterations = Number(argv[++index]);
      if (!Number.isInteger(iterations) || iterations < 1) {
        throw new Error("--iterations expects a positive integer");
      }
      args.iterations = iterations;
    } else if (flag !== "--") {
      throw new Error(`Unknown option ${flag}. Use --sizes, --iterations or --json.`);
    }
  }
  return args;
}

const baseCriteria: LibraryFilterCriteria = {
  format: "all",
  status: "all",
  query: "",
  selectedTagIds: [],
  selectedAuthorNames: [],
  selectedSeries: [],
  selectedGenres: [],
};

type Scenario = { name: string; run: (books: BookDisplay[]) => unknown };

function scenarios(books: BookDisplay[]): Scenario[] {
  const someIsbn = books.find((book) => book.isbn)?.isbn ?? "978-0000000000";
  const someAuthor = books[Math.floor(books.length / 2)].authors[0];
  const filterAndSort = (criteria: Partial<LibraryFilterCriteria>, sort: LibrarySort) => () =>
    sortLibraryBooks(filterLibraryBooks(books, { ...baseCriteria, ...criteria }), sort);
  const selection = new Set(books.slice(0, 200).map((book) => book.id));

  return [
    { name: "no criteria (pass-through)", run: filterAndSort({}, "default") },
    { name: "search 'shadow' (title/author/series/category)", run: filterAndSort({ query: "shadow" }, "default") },
    { name: "search 1 char 'e' (worst-case match)", run: filterAndSort({ query: "e" }, "default") },
    { name: "search exact ISBN", run: filterAndSort({ query: someIsbn.replace(/-/g, " ") }, "default") },
    { name: "format EPUB + needs metadata", run: filterAndSort({ format: "epub", status: "needs-metadata" }, "default") },
    { name: "2 tags (AND) + author", run: filterAndSort({ selectedTagIds: ["tag-1", "tag-2"], selectedAuthorNames: [someAuthor] }, "default") },
    { name: "sort title A–Z (all books)", run: filterAndSort({}, "title-asc") },
    { name: "sort author A–Z (all books)", run: filterAndSort({}, "author-asc") },
    { name: "sort year (newest)", run: filterAndSort({}, "year-desc") },
    { name: "search 'river' + EPUB + sort title", run: filterAndSort({ query: "river", format: "epub" }, "title-asc") },
    {
      name: "prune 200 selected vs. results",
      run: () => pruneLibrarySelection(selection, filterLibraryBooks(books, { ...baseCriteria, format: "epub" })),
    },
    {
      name: "active-filter row model",
      run: () => describeActiveLibraryFilters({ ...baseCriteria, query: "x", format: "epub", selectedTagIds: ["tag-1"] }),
    },
  ];
}

type CoverResult = { scenario: string; median: number; p95: number; max: number; note: string };

function coverDecodeResults(iterations: number): CoverResult[] {
  const results: CoverResult[] = [];
  for (const kilobytes of [50, 200, 500]) {
    const bytes = syntheticCover(kilobytes * 1024);
    // What serde sent for Vec<u8>: a JSON array of numbers.
    const legacyJson = JSON.stringify({ mime: "image/jpeg", bytes: Array.from(bytes) });
    const raw = bytes.buffer.slice(0);
    const legacy = measure(() => {
      const cover = decodeCoverPayload(JSON.parse(legacyJson));
      return new Blob([cover!.bytes], { type: cover!.mime });
    }, iterations);
    const direct = measure(() => {
      const cover = decodeCoverPayload(raw);
      return new Blob([cover!.bytes], { type: cover!.mime });
    }, iterations);
    const ratio = (legacyJson.length / bytes.byteLength).toFixed(2);
    results.push({
      scenario: `${kilobytes} KB cover · legacy JSON number array`,
      ...legacy,
      note: `${(legacyJson.length / 1024).toFixed(0)} KB over IPC (${ratio}×)`,
    });
    results.push({
      scenario: `${kilobytes} KB cover · raw ArrayBuffer`,
      ...direct,
      note: `${kilobytes} KB over IPC (1.00×)`,
    });
  }
  return results;
}

/**
 * Scrolls a covers grid from top to bottom (60 visible, 20 per step) through
 * the real CoverLoader + CoverCache with instant loads, and reports the
 * synchronous cost per viewport update plus the cache bound actually reached.
 */
async function coverScrollResult(size: number): Promise<CoverResult> {
  const coverBytes = 200 * 1024;
  let revoked = 0;
  let peakEntries = 0;
  let peakBytes = 0;
  const cache = new CoverCache({ revoke: () => { revoked += 1; } });
  const loader = new CoverLoader<number>({
    load: async () => coverBytes,
    isSatisfied: (itemId) => cache.has(itemId),
    onLoaded: (itemId, bytes) => {
      cache.set(itemId, `blob:${itemId}`, bytes);
      peakEntries = Math.max(peakEntries, cache.size);
      peakBytes = Math.max(peakBytes, cache.totalBytes);
    },
  });
  const ids = Array.from({ length: size }, (_, index) => `book-${index}`);
  const samples: number[] = [];
  for (let top = 0; top + 60 <= size; top += 20) {
    const visible = ids.slice(top, top + 60);
    const start = performance.now();
    cache.setProtected(visible);
    loader.setVisible(visible);
    samples.push(performance.now() - start);
    // Let roughly half of the queued loads finish before the next scroll step.
    await Promise.resolve();
  }
  await new Promise((resolve) => setTimeout(resolve, 0));
  loader.dispose();
  samples.sort((left, right) => left - right);
  const at = (quantile: number) => samples[Math.min(samples.length - 1, Math.floor(quantile * samples.length))];
  return {
    scenario: `scroll ${size} covers (60 visible, step 20)`,
    median: at(0.5),
    p95: at(0.95),
    max: samples[samples.length - 1],
    note: `started ${loader.stats.started}, cancelled ${loader.stats.cancelled}, peak ${peakEntries} entries / ${(peakBytes / 1048576).toFixed(0)} MiB, revoked ${revoked}`,
  };
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const machine = machineInfo();
  const results: Array<{ size: number; scenario: string } & Stats> = [];
  const startup: StartupResult[] = [];
  const scroll: ScrollResult[] = [];
  const memory: MemoryResult[] = [];

  for (const size of args.sizes) {
    const books = generateBooks(size);
    for (const scenario of scenarios(books)) {
      results.push({ size, scenario: scenario.name, ...measure(() => scenario.run(books), args.iterations) });
    }
    startup.push(measureStartup(size, books, args.iterations));
    scroll.push(await measureScroll(size, books));
    memory.push(measureMemory(size, books));
  }

  const covers = [...coverDecodeResults(args.iterations)];
  for (const size of args.sizes) covers.push(await coverScrollResult(size));

  if (args.json) {
    console.log(
      JSON.stringify(
        { node: process.version, machine, iterations: args.iterations, results, covers, startup, scroll, memory },
        null,
        2,
      ),
    );
    return;
  }

  const format = (value: number) => value.toFixed(2).padStart(7);
  const stat = (value: Stats) => `${format(value.median)} /${format(value.max)}`;
  const mib = (bytes: number) => `${(bytes / 1048576).toFixed(1)} MiB`;
  console.log(`Library model benchmark · node ${process.version} · ${args.iterations} iterations (+5 warm-up)`);
  console.log(
    `Machine: ${machine.cpu}, ${machine.cores} cores, ${machine.memoryGiB} GiB, ${machine.os} (${machine.arch}), load ${machine.loadAverage.join(" ")}`,
  );
  console.log("Times in ms (median / max). Budget reference: one 60 Hz frame = 16.7 ms.\n");
  const names = [...new Set(results.map((result) => result.scenario))];
  const width = Math.max(...names.map((name) => name.length));
  console.log(
    `${"scenario".padEnd(width)} | ${args.sizes.map((size) => `${String(size).padStart(6)} items     `).join(" | ")}`,
  );
  console.log(`${"-".repeat(width)}-|-${args.sizes.map(() => "-".repeat(18)).join("-|-")}`);
  for (const name of names) {
    const cells = args.sizes.map((size) => {
      const result = results.find((entry) => entry.size === size && entry.scenario === name);
      return result ? stat(result) : "".padEnd(18);
    });
    console.log(`${name.padEnd(width)} | ${cells.join(" | ")}`);
  }

  const stat3 = (value: Stats) => `${format(value.median)} /${format(value.p95)} /${format(value.max)}`;
  console.log(
    "\nStartup, webview side (ms; parse + model median / max, first viewport median / p95 / max). Backend half: pnpm bench:check.\n",
  );
  for (const entry of startup) {
    console.log(
      `${String(entry.size).padStart(6)} items | parse + model ${stat(entry.parseAndModel)} | first viewport ${stat3(entry.firstViewport)} (${entry.firstViewportSamples} samples) | payload ${mib(entry.payloadBytes)}`,
    );
  }

  console.log(
    `\nGrid scroll frame, headless (${VIEWPORT.width}×${VIEWPORT.height} grid; ms, median / p95 / max; one warm-up pass discarded).\n`,
  );
  for (const entry of scroll) {
    console.log(
      `${String(entry.size).padStart(6)} items | frame ${stat3(entry.frame)} | ${entry.steps} frames in ${entry.passes} passes, ${entry.laneCount} lanes, ${entry.renderedCards.median} cards | last pass: covers started ${entry.coverRequestsStarted}, cancelled ${entry.coverRequestsCancelled}, peak ${entry.peakCacheEntries}`,
    );
  }

  console.log("\nMemory of the loaded Library model (after GC).\n");
  for (const entry of memory) {
    console.log(
      `${String(entry.size).padStart(6)} items | heap retained ${mib(entry.heapDeltaBytes)} | heap used ${mib(entry.heapUsedBytes)} | RSS ${mib(entry.rssBytes)}${entry.gcExposed ? "" : " (no --expose-gc: noisy)"}`,
    );
  }

  console.log("\nCover delivery (issue #22). Times in ms (median / p95 / max).\n");
  const coverWidth = Math.max(...covers.map((cover) => cover.scenario.length));
  for (const cover of covers) {
    console.log(
      `${cover.scenario.padEnd(coverWidth)} | ${format(cover.median)} /${format(cover.p95)} /${format(cover.max)} | ${cover.note}`,
    );
  }
}

void main().catch((error: unknown) => {
  console.error(error);
  process.exitCode = 1;
});
