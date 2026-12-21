import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { BookDisplay } from "../../types/library";
import {
  createLibraryWorkspaceStore,
  entityDrilldownFilters,
  libraryWorkspaceReducer,
  resolveViewScrollTarget,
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
  returnScrollTop: 1200,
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

test("the books return position is kept until an intentional reset", () => {
  const store = createLibraryWorkspaceStore({ sort: "default" });
  assert.equal(store.getState().returnScrollTop, 0);

  // Leaving the books route records where the user was.
  store.dispatch({ type: "setReturnPosition", top: 840 });
  assert.equal(store.getState().returnScrollTop, 840);

  // Presentation and saved-view changes do not discard it.
  store.dispatch({ type: "setGrid", value: false });
  assert.equal(store.getState().returnScrollTop, 840);

  // Same value: no new state object, no re-render.
  const before = store.getState();
  store.dispatch({ type: "setReturnPosition", top: 840 });
  assert.equal(store.getState(), before);

  // Negative or non-finite positions are normalised to the top.
  store.dispatch({ type: "setReturnPosition", top: Number.NaN });
  assert.equal(store.getState().returnScrollTop, 0);
  store.dispatch({ type: "setReturnPosition", top: -5 });
  assert.equal(store.getState().returnScrollTop, 0);
});

test("a drill-down starts the books route at the top", () => {
  assert.equal(libraryWorkspaceReducer(busy, { type: "startDrilldown" }).returnScrollTop, 0);
});

test("returning to books restores the workspace return position from any route", () => {
  const saved = { "library-authors": 300, settings: 50 };
  for (const target of ["library-books", "library"] as const) {
    // Authors/Series/Categories/Tags/Edit → Books all use the one return position.
    assert.equal(resolveViewScrollTarget(target, saved, 1200), 1200, target);
  }
  // After a drill-down reset the workspace position is 0: top.
  assert.equal(resolveViewScrollTarget("library-books", saved, 0), 0);
});

test("other routes restore their own last position, or start at the top", () => {
  const saved = { "library-authors": 300 };
  assert.equal(resolveViewScrollTarget("library-authors", saved, 1200), 300);
  assert.equal(resolveViewScrollTarget("settings", saved, 1200), 0);
});
test("an entity drill-down filters on exactly that author, series or category", () => {
  assert.deepEqual(entityDrilldownFilters({ kind: "author", name: "Le Guin" }), {
    selectedAuthorNames: ["Le Guin"],
    selectedSeries: [],
    selectedGenres: [],
  });
  assert.deepEqual(entityDrilldownFilters({ kind: "series", name: "Earthsea" }), {
    selectedAuthorNames: [],
    selectedSeries: ["Earthsea"],
    selectedGenres: [],
  });
  assert.deepEqual(entityDrilldownFilters({ kind: "category", name: "Fantasy" }), {
    selectedAuthorNames: [],
    selectedSeries: [],
    selectedGenres: ["Fantasy"],
  });
});
