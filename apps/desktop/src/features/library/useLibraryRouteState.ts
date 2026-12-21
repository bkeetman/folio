import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useState,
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

type UseLibraryRouteStateArgs = {
  allBooks: BookDisplay[];
  selectedAuthorNames: string[];
  selectedSeries: string[];
  selectedGenres: string[];
};

function readInitialLibrarySort(): LibrarySort {
  if (typeof window === "undefined") return "default";
  return readLibrarySort(
    window.localStorage.getItem(LIBRARY_SORT_STORAGE_KEY) ??
      window.sessionStorage.getItem(LIBRARY_SORT_LEGACY_SESSION_KEY),
  );
}

export function useLibraryRouteState({
  allBooks,
  selectedAuthorNames,
  selectedSeries,
  selectedGenres,
}: UseLibraryRouteStateArgs) {
  const [queryInput, setQueryInputState] = useState("");
  const query = useDeferredValue(useDebouncedValue(queryInput, 180));
  const [grid, setGrid] = useState(true);
  const [libraryFormat, setLibraryFormatState] = useState<LibraryFormatFilter>("all");
  const [libraryStatus, setLibraryStatusState] = useState<LibraryStatusFilter>("all");
  const [librarySort, setLibrarySort] = useState<LibrarySort>(readInitialLibrarySort);
  const [selectedTagIds, setSelectedTagIdsState] = useState<string[]>([]);
  const [selectedBatchItemIds, setSelectedBatchItemIds] = useState<Set<string>>(new Set());

  useEffect(() => {
    if (typeof window === "undefined") return;
    window.localStorage.setItem(LIBRARY_SORT_STORAGE_KEY, librarySort);
    window.sessionStorage.removeItem(LIBRARY_SORT_LEGACY_SESSION_KEY);
  }, [librarySort]);

  const filteredBooks = useMemo(
    () =>
      filterLibraryBooks(allBooks, {
        format: libraryFormat,
        status: libraryStatus,
        query,
        selectedTagIds,
        selectedAuthorNames,
        selectedSeries,
        selectedGenres,
      }),
    [
      allBooks,
      libraryFormat,
      libraryStatus,
      query,
      selectedAuthorNames,
      selectedGenres,
      selectedSeries,
      selectedTagIds,
    ],
  );
  const sortedBooks = useMemo(
    () => sortLibraryBooks(filteredBooks, librarySort),
    [filteredBooks, librarySort],
  );

  const clearSelection = useCallback(() => setSelectedBatchItemIds(new Set()), []);
  const setQueryInput = useCallback((value: string) => {
    setQueryInputState(value);
    setSelectedBatchItemIds(new Set());
  }, []);
  const setLibraryFormat = useCallback<Dispatch<SetStateAction<LibraryFormatFilter>>>(
    (value) => {
      setLibraryFormatState(value);
      setSelectedBatchItemIds(new Set());
    },
    [],
  );
  const setLibraryStatus = useCallback<Dispatch<SetStateAction<LibraryStatusFilter>>>(
    (value) => {
      setLibraryStatusState(value);
      setSelectedBatchItemIds(new Set());
    },
    [],
  );
  const setSelectedTagIds = useCallback<Dispatch<SetStateAction<string[]>>>((value) => {
    setSelectedTagIdsState(value);
    setSelectedBatchItemIds(new Set());
  }, []);
  const toggleSelection = useCallback((itemId: string) => {
    setSelectedBatchItemIds((previous) => {
      const next = new Set(previous);
      if (next.has(itemId)) next.delete(itemId);
      else next.add(itemId);
      return next;
    });
  }, []);
  const setSelection = useCallback((itemIds: string[]) => {
    setSelectedBatchItemIds(new Set(itemIds));
  }, []);

  return {
    queryInput,
    setQueryInput,
    grid,
    setGrid,
    libraryFormat,
    setLibraryFormat,
    libraryStatus,
    setLibraryStatus,
    librarySort,
    setLibrarySort,
    selectedTagIds,
    setSelectedTagIds,
    selectedBatchItemIds: pruneLibrarySelection(selectedBatchItemIds, sortedBooks),
    clearSelection,
    toggleSelection,
    setSelection,
    sortedBooks,
  };
}
