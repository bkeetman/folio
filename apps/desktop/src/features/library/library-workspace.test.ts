import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { BookDisplay } from "../../types/library";
import {
  createLibraryWorkspaceStore,
  libraryWorkspaceReducer,
  type LibraryWorkspaceAction,
  type LibraryWorkspaceState,
} from "./library-workspace";
import { useLibraryRouteState } from "./useLibraryRouteState";

function book(id: string, overrides: Partial<BookDisplay> = {}): BookDisplay {
  return {
    id,
    title: `Book ${id}`,
    author: "Alice",
    authors: ["Alice"],
    format: "EPUB",
    year: 2020,
    status: "Complete",
    cover: null,
    tags: [],
    language: null,
    series: null,
    seriesIndex: null,
    genres: [],
    createdAt: Number(id),
    ...overrides,
  };
}

const allBooks = [
  book("1", { title: "Dune" }),
  book("2", { title: "Dune Messiah", status: "Needs Metadata" }),
  book("3", { title: "Emma", format: "PDF" }),
];

type RouteSnapshot = {
  queryInput: string;
  libraryFormat: string;
  libraryStatus: string;
  grid: boolean;
  librarySort: string;
  selected: string[];
  visible: string[];
};

/**
 * Renders the books route's state hook the way LibraryBooksRoute does. Each call
 * is a fresh mount: anything kept in component-local state would be lost here.
 */
function mountBooksRoute(store: ReturnType<typeof createLibraryWorkspaceStore>): RouteSnapshot {
  function Probe() {
    const route = useLibraryRouteState({
      workspace: store,
      allBooks,
      selectedAuthorNames: [],
      selectedSeries: [],
      selectedGenres: [],
    });
    const snapshot: RouteSnapshot = {
      queryInput: route.queryInput,
      libraryFormat: route.libraryFormat,
      libraryStatus: route.libraryStatus,
      grid: route.grid,
      librarySort: route.librarySort,
      selected: [...route.selectedBatchItemIds],
      visible: route.sortedBooks.map((entry) => entry.id),
    };
    return createElement("pre", null, JSON.stringify(snapshot));
  }
  const markup = renderToStaticMarkup(createElement(Probe));
  const json = markup
    .replace(/^<pre>|<\/pre>$/g, "")
    .replaceAll("&quot;", '"')
    .replaceAll("&#x27;", "'")
    .replaceAll("&amp;", "&");
  return JSON.parse(json) as RouteSnapshot;
}

test("leaving the books route and returning keeps query, filters, presentation and selection", () => {
  const store = createLibraryWorkspaceStore({ sort: "default" });

  const first = mountBooksRoute(store);
  assert.deepEqual(first.visible, ["1", "2", "3"]);

  // User works in the books route.
  store.dispatch({ type: "setQuery", value: "dune" });
  store.dispatch({ type: "setFormat", value: "epub" });
  store.dispatch({ type: "setStatus", value: "needs-metadata" });
  store.dispatch({ type: "setGrid", value: false });
  store.dispatch({ type: "setSort", value: "title-desc" });
  store.dispatch({ type: "setSelection", ids: ["2"] });

  // Navigate to Authors (the books route unmounts), then back (fresh mount).
  const returned = mountBooksRoute(store);
  assert.deepEqual(returned, {
    queryInput: "dune",
    libraryFormat: "epub",
    libraryStatus: "needs-metadata",
    grid: false,
    librarySort: "title-desc",
    selected: ["2"],
    visible: ["2"],
  });
});

test("returning drops selected books that no longer exist in the result set", () => {
  const store = createLibraryWorkspaceStore({ sort: "default" });
  store.dispatch({ type: "setSelection", ids: ["1", "gone"] });
  assert.deepEqual(mountBooksRoute(store).selected, ["1"]);
});

test("store notifies subscribers and stops after unsubscribe", () => {
  const store = createLibraryWorkspaceStore({ sort: "default" });
  let calls = 0;
  const unsubscribe = store.subscribe(() => {
    calls += 1;
  });
  store.dispatch({ type: "setQuery", value: "a" });
  unsubscribe();
  store.dispatch({ type: "setQuery", value: "b" });
  assert.equal(calls, 1);
  assert.equal(store.getState().queryInput, "b");
});

test("no-op actions keep the same state object", () => {
  const store = createLibraryWorkspaceStore({ sort: "default" });
  const before = store.getState();
  store.dispatch({ type: "setGrid", value: true });
  store.dispatch({ type: "clearSelection" });
  assert.equal(store.getState(), before);
});

const busy: LibraryWorkspaceState = {
  queryInput: "dune",
  format: "epub",
  status: "needs-metadata",
  selectedTagIds: ["owned"],
  grid: false,
  sort: "title-asc",
  selectedBatchItemIds: new Set(["1"]),
};

test("criteria changes clear the batch selection; presentation changes keep it", () => {
  const criteriaActions: LibraryWorkspaceAction[] = [
    { type: "setQuery", value: "x" },
    { type: "setFormat", value: "pdf" },
    { type: "setStatus", value: "tagged" },
    { type: "setTags", value: [] },
  ];
  for (const action of criteriaActions) {
    assert.equal(libraryWorkspaceReducer(busy, action).selectedBatchItemIds.size, 0, action.type);
  }
  assert.deepEqual(
    [...libraryWorkspaceReducer(busy, { type: "setGrid", value: true }).selectedBatchItemIds],
    ["1"],
  );
  assert.deepEqual(
    [...libraryWorkspaceReducer(busy, { type: "setSort", value: "recent" }).selectedBatchItemIds],
    ["1"],
  );
});

test("drilling in from an overview route is an intentional reset of discovery criteria", () => {
  const next = libraryWorkspaceReducer(busy, { type: "startDrilldown" });
  assert.equal(next.queryInput, "");
  assert.equal(next.format, "all");
  assert.equal(next.status, "all");
  assert.deepEqual(next.selectedTagIds, []);
  assert.equal(next.selectedBatchItemIds.size, 0);
  // Presentation is a preference, not a criterion: it survives the reset.
  assert.equal(next.grid, false);
  assert.equal(next.sort, "title-asc");
});

test("toggleSelection adds and removes one book", () => {
  const added = libraryWorkspaceReducer(busy, { type: "toggleSelection", id: "2" });
  assert.deepEqual([...added.selectedBatchItemIds].sort(), ["1", "2"]);
  const removed = libraryWorkspaceReducer(added, { type: "toggleSelection", id: "1" });
  assert.deepEqual([...removed.selectedBatchItemIds], ["2"]);
});
