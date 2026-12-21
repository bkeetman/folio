import assert from "node:assert/strict";
import test from "node:test";
import type { BookDisplay } from "../../types/library";
import {
  filterLibraryBooks,
  type LibraryFilterCriteria,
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

function criteria(overrides: Partial<LibraryFilterCriteria> = {}): LibraryFilterCriteria {
  return {
    format: "all",
    status: "all",
    query: "",
    selectedTagIds: [],
    selectedAuthorNames: [],
    selectedSeries: [],
    selectedGenres: [],
    ...overrides,
  };
}

function ids(result: BookDisplay[]) {
  return result.map((book) => book.id);
}

test("filters the catalog across route-owned criteria", () => {
  assert.deepEqual(
    filterLibraryBooks(books, {
      format: "epub",
      status: "all",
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

test("format and status are independent criteria that must both match", () => {
  const epubNeedingMetadata: BookDisplay = {
    ...books[0],
    id: "3",
    status: "Needs Metadata",
  };
  const fixture = [...books, epubNeedingMetadata];

  assert.deepEqual(ids(filterLibraryBooks(fixture, criteria({ format: "epub" }))), ["1", "3"]);
  assert.deepEqual(
    ids(filterLibraryBooks(fixture, criteria({ status: "needs-metadata" }))),
    ["2", "3"],
  );
  assert.deepEqual(
    ids(filterLibraryBooks(fixture, criteria({ format: "epub", status: "needs-metadata" }))),
    ["3"],
  );
  assert.deepEqual(
    ids(filterLibraryBooks(fixture, criteria({ format: "pdf", status: "tagged" }))),
    [],
  );
  assert.deepEqual(
    ids(filterLibraryBooks(fixture, criteria({ format: "epub", status: "categorized" }))),
    ["1", "3"],
  );
});
