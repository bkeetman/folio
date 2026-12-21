import assert from "node:assert/strict";
import test from "node:test";
import {
  clearLibraryFilters,
  describeActiveLibraryFilters,
  removeActiveLibraryFilter,
} from "./active-filters";
import type { LibraryFilterCriteria } from "./library-model";

const empty: LibraryFilterCriteria = {
  format: "all",
  status: "all",
  query: "",
  selectedTagIds: [],
  selectedAuthorNames: [],
  selectedSeries: [],
  selectedGenres: [],
};

const busy: LibraryFilterCriteria = {
  format: "epub",
  status: "needs-metadata",
  query: "  dune ",
  selectedTagIds: ["owned", "favorite"],
  selectedAuthorNames: ["Frank Herbert"],
  selectedSeries: ["Dune"],
  selectedGenres: ["Science Fiction"],
};

test("no active filters for an empty workspace or a blank query", () => {
  assert.deepEqual(describeActiveLibraryFilters(empty), []);
  assert.deepEqual(describeActiveLibraryFilters({ ...empty, query: "   " }), []);
});

test("describes every active criterion in one stable row", () => {
  assert.deepEqual(describeActiveLibraryFilters(busy), [
    { kind: "query", value: "dune" },
    { kind: "format", value: "epub" },
    { kind: "status", value: "needs-metadata" },
    { kind: "tag", value: "owned" },
    { kind: "tag", value: "favorite" },
    { kind: "author", value: "Frank Herbert" },
    { kind: "series", value: "Dune" },
    { kind: "category", value: "Science Fiction" },
  ]);
});

test("removing one filter keeps all other criteria", () => {
  assert.deepEqual(removeActiveLibraryFilter(busy, { kind: "format", value: "epub" }), {
    ...busy,
    format: "all",
  });
  assert.deepEqual(
    removeActiveLibraryFilter(busy, { kind: "status", value: "needs-metadata" }),
    { ...busy, status: "all" },
  );
  assert.deepEqual(removeActiveLibraryFilter(busy, { kind: "query", value: "dune" }), {
    ...busy,
    query: "",
  });
  assert.deepEqual(removeActiveLibraryFilter(busy, { kind: "tag", value: "owned" }), {
    ...busy,
    selectedTagIds: ["favorite"],
  });
  assert.deepEqual(
    removeActiveLibraryFilter(busy, { kind: "author", value: "Frank Herbert" }),
    { ...busy, selectedAuthorNames: [] },
  );
  assert.deepEqual(removeActiveLibraryFilter(busy, { kind: "series", value: "Dune" }), {
    ...busy,
    selectedSeries: [],
  });
  assert.deepEqual(
    removeActiveLibraryFilter(busy, { kind: "category", value: "Science Fiction" }),
    { ...busy, selectedGenres: [] },
  );
});

test("research acceptance: EPUB + missing metadata survive removing an author", () => {
  const criteria = {
    ...empty,
    format: "epub" as const,
    status: "needs-metadata" as const,
    selectedAuthorNames: ["Alice"],
  };
  const next = removeActiveLibraryFilter(criteria, { kind: "author", value: "Alice" });
  assert.deepEqual(describeActiveLibraryFilters(next), [
    { kind: "format", value: "epub" },
    { kind: "status", value: "needs-metadata" },
  ]);
});

test("clear all resets every criterion", () => {
  assert.deepEqual(clearLibraryFilters(), empty);
  assert.deepEqual(describeActiveLibraryFilters(clearLibraryFilters()), []);
});
