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
 * Render cost is not measured here: the grid and list are virtualised
 * (@tanstack/react-virtual), so DOM work is bounded by the viewport and needs
 * a real browser layout to measure meaningfully.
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

/** Small deterministic PRNG so runs are comparable. */
function mulberry32(seed: number) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let value = Math.imul(state ^ (state >>> 15), 1 | state);
    value = (value + Math.imul(value ^ (value >>> 7), 61 | value)) ^ value;
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
  };
}

const WORDS = [
  "north", "shadow", "river", "glass", "winter", "empire", "garden", "silent", "iron", "dune",
  "harbor", "ember", "atlas", "night", "crown", "orchard", "storm", "paper", "silver", "echo",
];
const FIRST = ["Alice", "Bob", "Clara", "Daan", "Eva", "Frank", "Greta", "Hugo", "Iris", "Jan"];
const LAST = ["Herbert", "Austen", "de Vries", "Le Guin", "Tolkien", "Mann", "Eco", "Woolf"];
const GENRES = ["Fantasy", "History", "Science Fiction", "Poetry", "Biography", "Mystery"];
const FORMATS = ["EPUB", "EPUB", "EPUB", "PDF", ".pdf", "MOBI"];
const TAGS = Array.from({ length: 12 }, (_, index) => ({ id: `tag-${index}`, name: `Tag ${index}` }));

function generateBooks(count: number, seed = 23): BookDisplay[] {
  const random = mulberry32(seed + count);
  const pick = <T,>(values: readonly T[]) => values[Math.floor(random() * values.length)];
  const authorCount = Math.max(50, Math.floor(count / 8));
  const authors = Array.from({ length: authorCount }, (_, index) => `${pick(FIRST)} ${pick(LAST)} ${index}`);
  const series = Array.from({ length: Math.max(20, Math.floor(count / 25)) }, (_, index) => `${pick(WORDS)} cycle ${index}`);

  return Array.from({ length: count }, (_, index) => {
    const bookAuthors = random() < 0.1 ? [pick(authors), pick(authors)] : [pick(authors)];
    const inSeries = random() < 0.35;
    const complete = random() < 0.8;
    const isbnDigits = String(9_780_000_000_000 + Math.floor(random() * 999_999_999));
    return {
      id: `book-${index}`,
      isbn: random() < 0.7 ? `${isbnDigits.slice(0, 3)}-${isbnDigits.slice(3)}` : null,
      title: `${pick(WORDS)} ${pick(WORDS)} ${index}`,
      author: bookAuthors.join(", "),
      authors: bookAuthors,
      format: pick(FORMATS),
      year: random() < 0.9 ? 1900 + Math.floor(random() * 125) : "—",
      status: complete ? "Complete" : "Needs Metadata",
      cover: null,
      tags: TAGS.filter(() => random() < 0.12),
      language: "en",
      series: inSeries ? pick(series) : null,
      seriesIndex: inSeries ? Math.ceil(random() * 12) : null,
      genres: random() < 0.6 ? [pick(GENRES)] : [],
      createdAt: 1_700_000_000_000 + index * 1000,
    };
  });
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

function measure(run: () => unknown, iterations: number) {
  for (let warmup = 0; warmup < 5; warmup += 1) run();
  const samples: number[] = [];
  for (let iteration = 0; iteration < iterations; iteration += 1) {
    const start = performance.now();
    run();
    samples.push(performance.now() - start);
  }
  samples.sort((left, right) => left - right);
  const at = (quantile: number) =>
    samples[Math.min(samples.length - 1, Math.floor(quantile * samples.length))];
  return { median: at(0.5), p95: at(0.95), max: samples[samples.length - 1] };
}

/** Deterministic JPEG-like bytes (valid SOI marker, pseudo-random body). */
function syntheticCover(size: number): Uint8Array<ArrayBuffer> {
  const random = mulberry32(size);
  const bytes = new Uint8Array(size);
  for (let index = 0; index < size; index += 1) bytes[index] = Math.floor(random() * 256);
  bytes.set([0xff, 0xd8, 0xff, 0xe0], 0);
  return bytes;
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
  const results: Array<{ size: number; scenario: string; median: number; p95: number; max: number }> = [];

  for (const size of args.sizes) {
    const books = generateBooks(size);
    for (const scenario of scenarios(books)) {
      results.push({ size, scenario: scenario.name, ...measure(() => scenario.run(books), args.iterations) });
    }
  }

  const covers = [...coverDecodeResults(args.iterations)];
  for (const size of args.sizes) covers.push(await coverScrollResult(size));

  if (args.json) {
    console.log(JSON.stringify({ node: process.version, iterations: args.iterations, results, covers }, null, 2));
    return;
  }

  const format = (value: number) => value.toFixed(2).padStart(7);
  console.log(`Library model benchmark · node ${process.version} · ${args.iterations} iterations (+5 warm-up)`);
  console.log("Times in ms (median / p95). Budget reference: one 60 Hz frame = 16.7 ms.\n");
  const names = [...new Set(results.map((result) => result.scenario))];
  const width = Math.max(...names.map((name) => name.length));
  console.log(
    `${"scenario".padEnd(width)} | ${args.sizes.map((size) => `${String(size).padStart(6)} items     `).join(" | ")}`,
  );
  console.log(`${"-".repeat(width)}-|-${args.sizes.map(() => "-".repeat(18)).join("-|-")}`);
  for (const name of names) {
    const cells = args.sizes.map((size) => {
      const result = results.find((entry) => entry.size === size && entry.scenario === name);
      return result ? `${format(result.median)} /${format(result.p95)}` : "".padEnd(18);
    });
    console.log(`${name.padEnd(width)} | ${cells.join(" | ")}`);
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
