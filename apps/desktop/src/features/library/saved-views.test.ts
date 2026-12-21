import assert from "node:assert/strict";
import test from "node:test";
import {
  createSavedView,
  deleteSavedView,
  loadSavedViews,
  matchesSavedView,
  persistSavedViews,
  readSavedViews,
  renameSavedView,
  SAVED_VIEWS_BACKUP_KEY,
  SAVED_VIEWS_STORAGE_KEY,
  SAVED_VIEWS_VERSION,
  serializeSavedViews,
  type SavedLibraryView,
  type SavedViewsStorage,
  type SavedViewSnapshot,
} from "./saved-views";

const snapshot: SavedViewSnapshot = {
  query: "dune",
  format: "epub",
  status: "needs-metadata",
  tagIds: ["owned"],
  authors: ["Frank Herbert"],
  series: ["Dune"],
  categories: ["Science Fiction"],
  grid: false,
  sort: "title-asc",
};

function view(overrides: Partial<SavedLibraryView> = {}): SavedLibraryView {
  return { id: "v1", name: "Dune cleanup", createdAt: 1, ...snapshot, ...overrides };
}

class MemoryStorage implements SavedViewsStorage {
  values = new Map<string, string>();
  failWrites = false;
  getItem(key: string) {
    return this.values.get(key) ?? null;
  }
  setItem(key: string, value: string) {
    if (this.failWrites) throw new Error("QuotaExceededError");
    this.values.set(key, value);
  }
}

test("round-trips the current version", () => {
  const views = [view(), view({ id: "v2", name: "PDFs", format: "pdf" })];
  const raw = serializeSavedViews(views);
  assert.equal(JSON.parse(raw).version, SAVED_VIEWS_VERSION);
  assert.deepEqual(readSavedViews(raw), { views, issue: null });
});

test("missing storage is an empty list, not an error", () => {
  assert.deepEqual(readSavedViews(null), { views: [], issue: null });
  assert.deepEqual(readSavedViews(""), { views: [], issue: null });
});

test("corrupt data never throws and is reported", () => {
  for (const raw of ["{", "null", "42", '"text"', '{"version":1}', '{"version":1,"views":{}}']) {
    assert.deepEqual(readSavedViews(raw), { views: [], issue: "corrupt" }, raw);
  }
});

test("invalid entries are dropped individually and fields are sanitised", () => {
  const raw = JSON.stringify({
    version: 1,
    views: [
      null,
      42,
      { id: "no-name" },
      { id: "blank", name: "   " },
      { name: "no id" },
      {
        id: "ok",
        name: "  Kept  ",
        createdAt: "yesterday",
        query: 7,
        format: "docx",
        status: "weird",
        tagIds: ["a", 1, null, "b"],
        authors: "Alice",
        grid: "yes",
        sort: "sideways",
      },
    ],
  });
  assert.deepEqual(readSavedViews(raw), {
    views: [
      {
        id: "ok",
        name: "Kept",
        createdAt: 0,
        query: "",
        format: "all",
        status: "all",
        tagIds: ["a", "b"],
        authors: [],
        series: [],
        categories: [],
        grid: true,
        sort: "default",
      },
    ],
    issue: null,
  });
});

test("migrates unversioned v0 views whose single filter mixed format and status", () => {
  const raw = JSON.stringify([
    { id: "a", name: "Old EPUBs", query: "north", filter: "epub", tags: ["owned"], grid: false },
    { id: "b", name: "Old missing", filter: "needs-metadata" },
    { id: "c", name: "Old all", filter: "all", sort: "recent" },
  ]);
  const { views, issue } = readSavedViews(raw);
  assert.equal(issue, null);
  assert.deepEqual(
    views.map(({ id, query, format, status, tagIds, grid, sort }) => ({
      id,
      query,
      format,
      status,
      tagIds,
      grid,
      sort,
    })),
    [
      { id: "a", query: "north", format: "epub", status: "all", tagIds: ["owned"], grid: false, sort: "default" },
      { id: "b", query: "", format: "all", status: "needs-metadata", tagIds: [], grid: true, sort: "default" },
      { id: "c", query: "", format: "all", status: "all", tagIds: [], grid: true, sort: "recent" },
    ],
  );
});

test("a newer, unknown version is not interpreted and is reported", () => {
  const raw = JSON.stringify({ version: SAVED_VIEWS_VERSION + 1, views: [{ id: "x", name: "Future" }] });
  assert.deepEqual(readSavedViews(raw), { views: [], issue: "unsupported-version" });
});

test("load and persist go through storage and back up unreadable data before overwriting", () => {
  const storage = new MemoryStorage();
  const future = JSON.stringify({ version: 99, views: [] });
  storage.setItem(SAVED_VIEWS_STORAGE_KEY, future);

  const loaded = loadSavedViews(storage);
  assert.deepEqual(loaded, { views: [], issue: "unsupported-version" });

  const result = persistSavedViews(storage, [view()], loaded.issue);
  assert.deepEqual(result, { ok: true });
  assert.equal(storage.getItem(SAVED_VIEWS_BACKUP_KEY), future);
  assert.deepEqual(loadSavedViews(storage), { views: [view()], issue: null });
});

test("persist does not create a backup for readable data", () => {
  const storage = new MemoryStorage();
  persistSavedViews(storage, [view()], null);
  assert.equal(storage.getItem(SAVED_VIEWS_BACKUP_KEY), null);
});

test("unavailable storage is reported instead of thrown", () => {
  const throwing: SavedViewsStorage = {
    getItem: () => {
      throw new Error("SecurityError");
    },
    setItem: () => {
      throw new Error("SecurityError");
    },
  };
  assert.deepEqual(loadSavedViews(throwing), { views: [], issue: "unavailable" });
  assert.deepEqual(loadSavedViews(null), { views: [], issue: "unavailable" });

  const full = new MemoryStorage();
  full.failWrites = true;
  assert.deepEqual(persistSavedViews(full, [view()], null), { ok: false });
});

test("create, rename and delete saved views", () => {
  const created = createSavedView([], "  Dune cleanup ", snapshot, { id: "v1", now: 5 });
  assert.deepEqual(created, [view({ createdAt: 5 })]);

  // Saving under an existing name (case-insensitive) updates that view.
  const updated = createSavedView(created, "dune CLEANUP", { ...snapshot, query: "messiah" }, {
    id: "v2",
    now: 9,
  });
  assert.equal(updated.length, 1);
  assert.equal(updated[0].id, "v1");
  assert.equal(updated[0].query, "messiah");

  // Blank names are rejected.
  assert.equal(createSavedView(created, "   ", snapshot, { id: "v3", now: 1 }), created);

  const second = createSavedView(updated, "PDFs", { ...snapshot, format: "pdf" }, { id: "v4", now: 10 });
  assert.deepEqual(
    renameSavedView(second, "v4", "  Papers ").map((entry) => entry.name),
    ["Dune cleanup", "Papers"],
  );
  assert.equal(renameSavedView(second, "v4", " "), second);
  assert.equal(renameSavedView(second, "v4", "dune cleanup"), second, "names stay unique");
  assert.deepEqual(
    deleteSavedView(second, "v1").map((entry) => entry.id),
    ["v4"],
  );
});

test("matchesSavedView compares criteria and presentation, ignoring order and whitespace", () => {
  assert.equal(matchesSavedView(view(), snapshot), true);
  assert.equal(matchesSavedView(view(), { ...snapshot, query: " dune  " }), true);
  assert.equal(
    matchesSavedView(view({ tagIds: ["a", "b"] }), { ...snapshot, tagIds: ["b", "a"] }),
    true,
  );
  assert.equal(matchesSavedView(view(), { ...snapshot, format: "pdf" }), false);
  assert.equal(matchesSavedView(view(), { ...snapshot, grid: true }), false);
  assert.equal(matchesSavedView(view(), { ...snapshot, authors: [] }), false);
});
