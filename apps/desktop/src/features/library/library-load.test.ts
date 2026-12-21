import assert from "node:assert/strict";
import test from "node:test";
import type { LibraryItem } from "../../types/library";
import { libraryItemToBookDisplay, mergeLibraryItemFacets } from "./library-load";

const item = (overrides: Partial<LibraryItem> = {}): LibraryItem => ({
  id: "book-1",
  title: "Dune",
  published_year: 1965,
  created_at: 10,
  authors: ["Frank Herbert"],
  file_count: 1,
  formats: ["EPUB"],
  tags: [],
  isbn: null,
  ...overrides,
});

test("facets fill tags and ISBN and leave items without a facet untouched", () => {
  const untouched = item({ id: "book-2" });
  const merged = mergeLibraryItemFacets(
    [item(), untouched],
    [{ itemId: "book-1", tags: [{ id: "t", name: "Classic", color: null }], isbn: "9780441172719" }],
  );
  assert.deepEqual(merged[0].tags, [{ id: "t", name: "Classic", color: null }]);
  assert.equal(merged[0].isbn, "9780441172719");
  assert.equal(merged[1], untouched);
});

test("a library item maps to the book row the grid and filters use", () => {
  const book = libraryItemToBookDisplay(item({ genres: ["Science Fiction"] }), "blob:cover");
  assert.equal(book.author, "Frank Herbert");
  assert.equal(book.format, "EPUB");
  assert.equal(book.status, "Complete");
  assert.equal(book.cover, "blob:cover");
  assert.deepEqual(book.genres, ["Science Fiction"]);
});

test("missing metadata falls back to the placeholders the grid shows", () => {
  const book = libraryItemToBookDisplay(
    item({ title: null, authors: [], formats: [], published_year: null }),
    null,
  );
  assert.equal(book.title, "Untitled");
  assert.equal(book.author, "Unknown");
  assert.equal(book.format, "FILE");
  assert.equal(book.year, "—");
  assert.equal(book.status, "Needs Metadata");
});
