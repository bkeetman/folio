import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useSyncExternalStore,
  type Dispatch,
  type SetStateAction,
} from "react";
import { useDebouncedValue } from "../../hooks/useDebouncedValue";
import type {
  BookDisplay,
  LibraryFormatFilter,
  LibrarySort,
  LibraryStatusFilter,
} from "../../types/library";
import {
  filterLibraryBooks,
  LIBRARY_SORT_LEGACY_SESSION_KEY,
  LIBRARY_SORT_STORAGE_KEY,
  pruneLibrarySelection,
  readLibrarySort,
  sortLibraryBooks,
} from "./library-model";
import type { LibraryWorkspaceStore } from "./library-workspace";

type UseLibraryRouteStateArgs = {
  workspace: LibraryWorkspaceStore;
  allBooks: BookDisplay[];
  selectedAuthorNames: string[];
  selectedSeries: string[];
  selectedGenres: string[];
};

export function readInitialLibrarySort(): LibrarySort {
  if (typeof window === "undefined") return "default";
  return readLibrarySort(
    window.localStorage.getItem(LIBRARY_SORT_STORAGE_KEY) ??
      window.sessionStorage.getItem(LIBRARY_SORT_LEGACY_SESSION_KEY),
  );
}

function resolve<T>(value: SetStateAction<T>, previous: T): T {
  return typeof value === "function" ? (value as (previous: T) => T)(previous) : value;
}

/**
 * Books-route view of the Library workspace. All state is read from the
 * feature-owned `workspace` store, so unmounting the route keeps it.
 */
export function useLibraryRouteState({
  workspace,
  allBooks,
  selectedAuthorNames,
  selectedSeries,
  selectedGenres,
}: UseLibraryRouteStateArgs) {
  const state = useSyncExternalStore(
    workspace.subscribe,
    workspace.getState,
    workspace.getState,
  );
  const { dispatch } = workspace;
  const query = useDeferredValue(useDebouncedValue(state.queryInput, 180));

  useEffect(() => {
    if (typeof window === "undefined") return;
    window.localStorage.setItem(LIBRARY_SORT_STORAGE_KEY, state.sort);
    window.sessionStorage.removeItem(LIBRARY_SORT_LEGACY_SESSION_KEY);
  }, [state.sort]);

  const filteredBooks = useMemo(
    () =>
      filterLibraryBooks(allBooks, {
        format: state.format,
        status: state.status,
        query,
        selectedTagIds: state.selectedTagIds,
        selectedAuthorNames,
        selectedSeries,
        selectedGenres,
      }),
    [
      allBooks,
      state.format,
      state.status,
      query,
      selectedAuthorNames,
      selectedGenres,
      selectedSeries,
      state.selectedTagIds,
    ],
  );
  const sortedBooks = useMemo(
    () => sortLibraryBooks(filteredBooks, state.sort),
    [filteredBooks, state.sort],
  );

  const clearSelection = useCallback(() => dispatch({ type: "clearSelection" }), [dispatch]);
  const setQueryInput = useCallback(
    (value: string) => dispatch({ type: "setQuery", value }),
    [dispatch],
  );
  const setLibraryFormat = useCallback<Dispatch<SetStateAction<LibraryFormatFilter>>>(
    (value) =>
      dispatch({ type: "setFormat", value: resolve(value, workspace.getState().format) }),
    [dispatch, workspace],
  );
  const setLibraryStatus = useCallback<Dispatch<SetStateAction<LibraryStatusFilter>>>(
    (value) =>
      dispatch({ type: "setStatus", value: resolve(value, workspace.getState().status) }),
    [dispatch, workspace],
  );
  const setSelectedTagIds = useCallback<Dispatch<SetStateAction<string[]>>>(
    (value) =>
      dispatch({ type: "setTags", value: resolve(value, workspace.getState().selectedTagIds) }),
    [dispatch, workspace],
  );
  const setGrid = useCallback<Dispatch<SetStateAction<boolean>>>(
    (value) => dispatch({ type: "setGrid", value: resolve(value, workspace.getState().grid) }),
    [dispatch, workspace],
  );
  const setLibrarySort = useCallback<Dispatch<SetStateAction<LibrarySort>>>(
    (value) => dispatch({ type: "setSort", value: resolve(value, workspace.getState().sort) }),
    [dispatch, workspace],
  );
  const toggleSelection = useCallback(
    (itemId: string) => dispatch({ type: "toggleSelection", id: itemId }),
    [dispatch],
  );
  const setSelection = useCallback(
    (itemIds: string[]) => dispatch({ type: "setSelection", ids: itemIds }),
    [dispatch],
  );

  return {
    queryInput: state.queryInput,
    setQueryInput,
    grid: state.grid,
    setGrid,
    libraryFormat: state.format,
    setLibraryFormat,
    libraryStatus: state.status,
    setLibraryStatus,
    librarySort: state.sort,
    setLibrarySort,
    selectedTagIds: state.selectedTagIds,
    setSelectedTagIds,
    selectedBatchItemIds: pruneLibrarySelection(state.selectedBatchItemIds, sortedBooks),
    clearSelection,
    toggleSelection,
    setSelection,
    sortedBooks,
  };
}
