import type {
  LibraryFormatFilter,
  LibrarySort,
  LibraryStatusFilter,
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
    case "startDrilldown":
      return {
        ...state,
        queryInput: "",
        format: "all",
        status: "all",
        selectedTagIds: [],
        selectedBatchItemIds: withoutSelection(state),
      };
  }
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
