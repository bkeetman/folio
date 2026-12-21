/**
 * Deterministic synthetic Library fixtures shared by the benchmarks
 * (issue #23). No personal data: names are built from fixed word lists and
 * an index, and covers are pseudo-random bytes behind a JPEG marker.
 */
import { performance } from "node:perf_hooks";
import type { LibraryItemFacet } from "../../src/features/library/library-load";
import type { BookDisplay, LibraryItem } from "../../src/types/library";

export type Stats = { median: number; p95: number; max: number };

/** Small deterministic PRNG so runs are comparable. */
export function mulberry32(seed: number) {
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

export function generateBooks(count: number, seed = 23): BookDisplay[] {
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

export function measure(run: () => unknown, iterations: number): Stats {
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
export function syntheticCover(size: number): Uint8Array<ArrayBuffer> {
  const random = mulberry32(size);
  const bytes = new Uint8Array(size);
  for (let index = 0; index < size; index += 1) bytes[index] = Math.floor(random() * 256);
  bytes.set([0xff, 0xd8, 0xff, 0xe0], 0);
  return bytes;
}


/** Sorts samples and reads median, p95 and max the same way `measure` does. */
export function summarize(samples: number[]): Stats {
  const sorted = [...samples].sort((left, right) => left - right);
  const at = (quantile: number) => sorted[Math.min(sorted.length - 1, Math.floor(quantile * sorted.length))];
  return { median: at(0.5), p95: at(0.95), max: sorted[sorted.length - 1] };
}

/**
 * The IPC payloads of a Library load for `books`, shaped like the Rust
 * `LibraryItem` (`get_library_items_light`, snake_case, no tags or ISBN) and
 * `LibraryItemFacet` (`get_library_item_facets`, camelCase) serializations.
 */
export function libraryLoadPayload(books: BookDisplay[]): { items: string; facets: string } {
  const items: LibraryItem[] = books.map((book) => ({
    id: book.id,
    title: book.title,
    published_year: typeof book.year === "number" ? book.year : null,
    created_at: book.createdAt,
    authors: book.authors,
    file_count: 1,
    formats: [book.format.replace(/^\./, "").toUpperCase()],
    cover_path: `/tmp/folio-library-bench/covers/${book.id}.jpg`,
    tags: [],
    language: book.language,
    series: book.series,
    series_index: book.seriesIndex,
    isbn: null,
    genres: book.genres,
  }));
  const facets: LibraryItemFacet[] = books.map((book) => ({
    itemId: book.id,
    tags: book.tags,
    isbn: book.isbn ?? null,
  }));
  return { items: JSON.stringify(items), facets: JSON.stringify(facets) };
}
