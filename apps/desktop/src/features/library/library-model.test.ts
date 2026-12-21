import assert from "node:assert/strict";
import test from "node:test";
import type { BookDisplay } from "../../types/library";
import {
  filterLibraryBooks,
  LIBRARY_TAG_MATCH_MODE,
  matchesLibraryQuery,
  normalizeIsbn,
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

test("multiple selected tags must all match (AND)", () => {
  assert.equal(LIBRARY_TAG_MATCH_MODE, "all");
  const tagged: BookDisplay = {
    ...books[0],
    id: "3",
    tags: [
      { id: "owned", name: "Owned" },
      { id: "favorite", name: "Favorite" },
    ],
  };
  const fixture = [...books, tagged];

  assert.deepEqual(ids(filterLibraryBooks(fixture, criteria({ selectedTagIds: ["owned"] }))), [
    "1",
    "3",
  ]);
  assert.deepEqual(
    ids(filterLibraryBooks(fixture, criteria({ selectedTagIds: ["owned", "favorite"] }))),
    ["3"],
  );
  assert.deepEqual(
    ids(filterLibraryBooks(fixture, criteria({ selectedTagIds: ["owned", "missing"] }))),
    [],
  );
});

test("search covers title, author, category and series", () => {
  assert.deepEqual(ids(filterLibraryBooks(books, criteria({ query: "zul" }))), ["1"]);
  assert.deepEqual(ids(filterLibraryBooks(books, criteria({ query: "BOB" }))), ["2"]);
  assert.deepEqual(ids(filterLibraryBooks(books, criteria({ query: "histo" }))), ["2"]);
  assert.deepEqual(ids(filterLibraryBooks(books, criteria({ query: "  north " }))), ["1"]);
  assert.deepEqual(ids(filterLibraryBooks(books, criteria({ query: "nor" }))), ["1"]);
});

test("search matches a stored ISBN-13 or ISBN-10 ignoring hyphens and spaces", () => {
  const isbn13: BookDisplay = { ...books[0], id: "13", isbn: "978-1-4028-9462-6" };
  const isbn10: BookDisplay = { ...books[1], id: "10", isbn: "0 14 032872 X" };
  const fixture = [isbn13, isbn10];

  for (const query of ["9781402894626", "978-1-4028-9462-6", "978 1402 89462 6"]) {
    assert.deepEqual(ids(filterLibraryBooks(fixture, criteria({ query }))), ["13"], query);
  }
  for (const query of ["014032872X", "014032872x", "0-14-032872-X"]) {
    assert.deepEqual(ids(filterLibraryBooks(fixture, criteria({ query }))), ["10"], query);
  }
});

test("ISBN search is exact against the stored form, not a partial or converted match", () => {
  const book: BookDisplay = { ...books[0], id: "13", title: "Untitled", isbn: "9780140328721" };
  // A year-like or partial number must not match inside an ISBN.
  assert.equal(matchesLibraryQuery(book, "2020"), false);
  assert.equal(matchesLibraryQuery(book, "978014032"), false);
  // ISBN-10 to ISBN-13 conversion is not attempted: only the stored form matches.
  assert.equal(matchesLibraryQuery(book, "0140328726"), false);
  assert.equal(matchesLibraryQuery(book, "9780140328721"), true);
  assert.equal(matchesLibraryQuery({ ...book, isbn: null }, "9780140328721"), false);
});

test("normalizeIsbn strips separators and upper-cases the check digit", () => {
  assert.equal(normalizeIsbn(" 0-14-032872-x "), "014032872X");
  assert.equal(normalizeIsbn("978 1 4028 9462 6"), "9781402894626");
  assert.equal(normalizeIsbn("not an isbn"), null);
  assert.equal(normalizeIsbn("12345"), null);
  assert.equal(normalizeIsbn(null), null);
});

test("text sorts are case- and accent-insensitive and stable for equal keys", () => {
  const titled = ["éclair", "Apple", "banana", "Eclair", "apple"].map((title, index) => ({
    ...books[0],
    id: String(index),
    title,
    author: title.toUpperCase(),
  }));
  assert.deepEqual(
    sortLibraryBooks(titled, "title-asc").map((book) => book.title),
    ["Apple", "apple", "banana", "éclair", "Eclair"],
  );
  assert.deepEqual(
    sortLibraryBooks(titled, "title-desc").map((book) => book.title),
    ["éclair", "Eclair", "banana", "Apple", "apple"],
  );
  assert.deepEqual(
    sortLibraryBooks(titled, "author-asc").map((book) => book.id),
    ["1", "4", "2", "0", "3"],
  );
});
