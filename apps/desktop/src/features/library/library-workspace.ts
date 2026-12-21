import type {
  LibraryFormatFilter,
  LibrarySort,
  LibraryStatusFilter,
  View,
} from "../../types/library";

/**
 * The route-independent part of the Library workspace: query, format/status/tag
 * criteria, presentation and explicit batch selection. Author, series and
 * category criteria live next to it in the Library feature because other
 * routes (overview pages, Inspector) drive them.
 *
 * The state lives in a store owned by the Library feature, not in the books
 * route, so leaving the route and returning keeps it.
 */
export type LibraryWorkspaceState = {
  queryInput: string;
  format: LibraryFormatFilter;
  status: LibraryStatusFilter;
  selectedTagIds: string[];
  grid: boolean;
  sort: LibrarySort;
  selectedBatchItemIds: Set<string>;
  /**
   * Where the books route was scrolled when the user last left it. Restored on
   * return from any route (Authors, Series, Categories, Tags, Edit, ...) and
   * reset to the top by an intentional drill-down.
   */
  returnScrollTop: number;
};

/** Criteria and presentation that a saved view can restore. */
export type LibraryWorkspaceView = Pick<
  LibraryWorkspaceState,
  "queryInput" | "format" | "status" | "selectedTagIds" | "grid" | "sort"
>;

export type LibraryWorkspaceAction =
  | { type: "setQuery"; value: string }
  | { type: "setFormat"; value: LibraryFormatFilter }
  | { type: "setStatus"; value: LibraryStatusFilter }
  | { type: "setTags"; value: string[] }
  | { type: "setGrid"; value: boolean }
  | { type: "setSort"; value: LibrarySort }
  | { type: "toggleSelection"; id: string }
  | { type: "setSelection"; ids: string[] }
  | { type: "clearSelection" }
  | { type: "applyView"; view: LibraryWorkspaceView }
  /** Record the books route scroll position when the user leaves it. */
  | { type: "setReturnPosition"; top: number }
  /**
   * Intentional reset when the user drills into one author, series or
   * category from an overview route: start a fresh discovery context but keep
   * presentation preferences.
   */
  | { type: "startDrilldown" };

export function createLibraryWorkspaceState(
  initial: Partial<LibraryWorkspaceState> = {},
): LibraryWorkspaceState {
  return {
    queryInput: "",
    format: "all",
    status: "all",
    selectedTagIds: [],
    grid: true,
    sort: "default",
    selectedBatchItemIds: new Set(),
    returnScrollTop: 0,
    ...initial,
  };
}

function withoutSelection(state: LibraryWorkspaceState): Set<string> {
  return state.selectedBatchItemIds.size === 0
    ? state.selectedBatchItemIds
    : new Set();
}

export function libraryWorkspaceReducer(
  state: LibraryWorkspaceState,
  action: LibraryWorkspaceAction,
): LibraryWorkspaceState {
  switch (action.type) {
    case "setQuery":
      return { ...state, queryInput: action.value, selectedBatchItemIds: withoutSelection(state) };
    case "setFormat":
      return { ...state, format: action.value, selectedBatchItemIds: withoutSelection(state) };
    case "setStatus":
      return { ...state, status: action.value, selectedBatchItemIds: withoutSelection(state) };
    case "setTags":
      return { ...state, selectedTagIds: action.value, selectedBatchItemIds: withoutSelection(state) };
    case "setGrid":
      return state.grid === action.value ? state : { ...state, grid: action.value };
    case "setSort":
      return state.sort === action.value ? state : { ...state, sort: action.value };
    case "toggleSelection": {
      const next = new Set(state.selectedBatchItemIds);
      if (next.has(action.id)) next.delete(action.id);
      else next.add(action.id);
      return { ...state, selectedBatchItemIds: next };
    }
    case "setSelection":
      return { ...state, selectedBatchItemIds: new Set(action.ids) };
    case "clearSelection":
      return state.selectedBatchItemIds.size === 0
        ? state
        : { ...state, selectedBatchItemIds: new Set() };
    case "applyView":
      return { ...state, ...action.view, selectedBatchItemIds: withoutSelection(state) };
    case "setReturnPosition": {
      const top = Number.isFinite(action.top) ? Math.max(0, action.top) : 0;
      return state.returnScrollTop === top ? state : { ...state, returnScrollTop: top };
    }
    case "startDrilldown":
      return {
        ...state,
        returnScrollTop: 0,
        queryInput: "",
        format: "all",
        status: "all",
        selectedTagIds: [],
        selectedBatchItemIds: withoutSelection(state),
      };
  }
}

/** One author, series or category the user drills into. */
export type LibraryEntityRef = {
  kind: "author" | "series" | "category";
  name: string;
};

export type LibraryEntityFilters = {
  selectedAuthorNames: string[];
  selectedSeries: string[];
  selectedGenres: string[];
};

/**
 * Entity filters for a drill-down into one author, series or category, from an
 * overview route or an Inspector link: exactly that entity, nothing else, so
 * the result set matches what the user clicked.
 */
export function entityDrilldownFilters(entity: LibraryEntityRef): LibraryEntityFilters {
  return {
    selectedAuthorNames: entity.kind === "author" ? [entity.name] : [],
    selectedSeries: entity.kind === "series" ? [entity.name] : [],
    selectedGenres: entity.kind === "category" ? [entity.name] : [],
  };
}

/** Both route ids render the books route; they share one return position. */
export function isLibraryBooksView(view: View): boolean {
  return view === "library" || view === "library-books";
}

/**
 * Scroll position to restore when entering `view`. The books route uses the
 * workspace return position (so Edit, Authors, Series, Categories, Tags → Books
 * all behave the same, and a drill-down's reset to 0 wins). Other routes use
 * their own last position, or start at the top.
 */
export function resolveViewScrollTarget(
  view: View,
  savedByView: Partial<Record<View, number>>,
  libraryReturnTop: number,
): number {
  if (isLibraryBooksView(view)) return libraryReturnTop;
  return savedByView[view] ?? 0;
}

export type LibraryWorkspaceStore = {
  getState: () => LibraryWorkspaceState;
  dispatch: (action: LibraryWorkspaceAction) => void;
  subscribe: (listener: () => void) => () => void;
};

export function createLibraryWorkspaceStore(
  initial: Partial<LibraryWorkspaceState> = {},
): LibraryWorkspaceStore {
  let state = createLibraryWorkspaceState(initial);
  const listeners = new Set<() => void>();
  return {
    getState: () => state,
    dispatch: (action) => {
      const next = libraryWorkspaceReducer(state, action);
      if (next === state) return;
      state = next;
      listeners.forEach((listener) => listener());
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
