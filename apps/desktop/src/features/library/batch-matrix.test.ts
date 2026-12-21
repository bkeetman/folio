import assert from "node:assert/strict";
import test from "node:test";
import { batchMatrix } from "./batch-matrix";
import type { BookDisplay } from "../../types/library";

const book: BookDisplay = {
  id: "one", title: "One", author: "Author", authors: ["Author"], format: "EPUB",
  year: 2000, status: "active", cover: null, createdAt: 0,
  language: "en", tags: [{ id: "read", name: "Read" }], series: "Saga", seriesIndex: 2,
};

test("review shows mixed values and the actual effects of clearing a series and adding a tag", () => {
  const rows = batchMatrix(
    [book, { ...book, id: "two", language: "nl", tags: [] }],
    { itemIds: ["one", "two"], language: "en", tagIds: ["read"], clearSeries: true },
    book.tags ?? [],
  );
  assert.deepEqual(rows.find(({ label }) => label === "Language")?.values, [
    { before: "English", after: "English" }, { before: "Nederlands", after: "English" },
  ]);
  assert.deepEqual(rows.find(({ label }) => label === "Tags")?.values, [
    { before: "Read", after: "Read" }, { before: "Empty", after: "Read" },
  ]);
  assert.deepEqual(rows.find(({ label }) => label === "Series position")?.values[0], {
    before: "2", after: "Empty",
  });
});
