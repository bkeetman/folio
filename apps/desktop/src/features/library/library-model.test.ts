import assert from "node:assert/strict";
import test from "node:test";
import type { BookDisplay } from "../../types/library";
import {
  filterLibraryBooks,
  pruneLibrarySelection,
  readLibrarySort,
  sortLibraryBooks,
} from "./library-model";

const books: BookDisplay[] = [
  {
    id: "1",
    title: "Zulu",
    author: "Alice",
    authors: ["Alice"],
    format: "EPUB",
    year: 2020,
    status: "Complete",
    cover: null,
    tags: [{ id: "owned", name: "Owned" }],
    language: "en",
    series: "North",
    seriesIndex: 2,
    genres: ["Fantasy"],
    createdAt: 100,
  },
  {
    id: "2",
    title: "Alpha",
    author: "Bob",
    authors: ["Bob"],
    format: ".pdf",
    year: "—",
    status: "Needs Metadata",
    cover: null,
    tags: [],
    language: null,
    series: null,
    seriesIndex: null,
    genres: ["History"],
    createdAt: 200,
  },
];

test("filters the catalog across route-owned criteria", () => {
  assert.deepEqual(
    filterLibraryBooks(books, {
      filter: "epub",
      query: "fantasy",
      selectedTagIds: ["owned"],
      selectedAuthorNames: ["Alice"],
      selectedSeries: [" north "],
      selectedGenres: ["fantasy"],
    }).map((book) => book.id),
    ["1"],
  );
});

test("sorts without mutating the input and keeps missing years last", () => {
  const sorted = sortLibraryBooks(books, "year-asc");
  assert.deepEqual(sorted.map((book) => book.id), ["1", "2"]);
  assert.deepEqual(books.map((book) => book.id), ["1", "2"]);
});

test("prunes hidden batch selections", () => {
  assert.deepEqual(
    [...pruneLibrarySelection(new Set(["1", "2"]), books.slice(0, 1))],
    ["1"],
  );
});

test("accepts known persisted sorts and rejects unknown values", () => {
  assert.equal(readLibrarySort("title-desc"), "title-desc");
  assert.equal(readLibrarySort("unexpected"), "default");
  assert.equal(readLibrarySort(null), "default");
});
