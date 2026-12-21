import { useCallback, useMemo, useState } from "react";
import type {
  Author,
  BookDisplay,
  Category,
  LibraryItem,
  Tag,
} from "../../types/library";
import {
  createLibraryWorkspaceStore,
  entityDrilldownFilters,
  type LibraryEntityRef,
  type LibraryWorkspaceStore,
} from "./library-workspace";
import { readInitialLibrarySort } from "./useLibraryRouteState";

type SampleBook = {
  id: string;
  title: string;
  author: string;
  format: string;
  year: number;
  status: string;
  cover: string | null;
  tags: Tag[];
};

type UseLibraryFeatureArgs = {
  libraryItems: LibraryItem[];
  coverOverrides: Record<string, string | null>;
  isDesktop: boolean;
  sampleBooks: SampleBook[];
  tags: Tag[];
  workspace: LibraryWorkspaceStore;
};

/**
 * Creates the Library workspace store once. App calls this at the top so view
 * navigation (which records the books return position) and the Library feature
 * share one store. Stable identity: App does not re-render when it changes.
 */
export function useLibraryWorkspaceStore(): LibraryWorkspaceStore {
  const [workspace] = useState(() =>
    createLibraryWorkspaceStore({ sort: readInitialLibrarySort() }),
  );
  return workspace;
}

function normalizeSeriesKey(value: string) {
  return value.trim().toLocaleLowerCase();
}

export function useLibraryFeature({
  libraryItems,
  coverOverrides,
  isDesktop,
  sampleBooks,
  tags,
  workspace,
}: UseLibraryFeatureArgs) {
  const [selectedAuthorNames, setSelectedAuthorNames] = useState<string[]>([]);
  const [selectedSeries, setSelectedSeries] = useState<string[]>([]);
  const [selectedGenres, setSelectedGenres] = useState<string[]>([]);
  const [selectedItemId, setSelectedItemId] = useState<string | null>(null);

  /**
   * Drill into one author, series or category (overview routes and Inspector
   * links): a fresh discovery context (query, format, status, tags, batch
   * selection and return position reset; ordering and presentation kept)
   * filtered on exactly that entity.
   */
  const drillDownToEntity = useCallback(
    (entity: LibraryEntityRef) => {
      workspace.dispatch({ type: "startDrilldown" });
      const filters = entityDrilldownFilters(entity);
      setSelectedAuthorNames(filters.selectedAuthorNames);
      setSelectedSeries(filters.selectedSeries);
      setSelectedGenres(filters.selectedGenres);
    },
    [workspace],
  );

  const uniqueAuthors = useMemo((): Author[] => {
    const counts = new Map<string, number>();
    libraryItems.forEach((item) => {
      item.authors.forEach((author) => counts.set(author, (counts.get(author) ?? 0) + 1));
    });
    return [...counts.entries()]
      .map(([name, bookCount]) => ({ name, bookCount }))
      .sort((left, right) => left.name.localeCompare(right.name));
  }, [libraryItems]);

  const uniqueSeries = useMemo((): Array<{ name: string; bookCount: number }> => {
    const series = new Map<string, { bookCount: number; variants: Map<string, number> }>();
    libraryItems.forEach((item) => {
      if (!item.series) return;
      const normalized = normalizeSeriesKey(item.series);
      if (!normalized) return;
      const existing = series.get(normalized);
      if (!existing) {
        series.set(normalized, { bookCount: 1, variants: new Map([[item.series, 1]]) });
        return;
      }
      existing.bookCount += 1;
      existing.variants.set(item.series, (existing.variants.get(item.series) ?? 0) + 1);
    });
    return [...series.values()]
      .map(({ bookCount, variants }) => ({
        bookCount,
        name:
          [...variants.entries()].sort((left, right) => {
            if (right[1] !== left[1]) return right[1] - left[1];
            return left[0].localeCompare(right[0], undefined, { sensitivity: "base" });
          })[0]?.[0] ?? "",
      }))
      .sort((left, right) => left.name.localeCompare(right.name));
  }, [libraryItems]);

  const uniqueCategories = useMemo((): Category[] => {
    const counts = new Map<string, number>();
    libraryItems.forEach((item) => {
      (item.genres ?? []).forEach((genre) => {
        const normalized = genre.trim();
        if (normalized) counts.set(normalized, (counts.get(normalized) ?? 0) + 1);
      });
    });
    return [...counts.entries()]
      .map(([name, bookCount]) => ({ name, bookCount }))
      .sort((left, right) =>
        right.bookCount !== left.bookCount
          ? right.bookCount - left.bookCount
          : left.name.localeCompare(right.name, undefined, { sensitivity: "base" }),
      );
  }, [libraryItems]);

  const allBooks = useMemo<BookDisplay[]>(
    () =>
      isDesktop
        ? libraryItems.map((item) => ({
            id: item.id,
            isbn: item.isbn,
            title: item.title ?? "Untitled",
            author: item.authors.length ? item.authors.join(", ") : "Unknown",
            authors: item.authors,
            format: item.formats[0] ?? "FILE",
            year: item.published_year ?? "—",
            status: item.title && item.authors.length ? "Complete" : "Needs Metadata",
            cover: typeof coverOverrides[item.id] === "string" ? coverOverrides[item.id] : null,
            tags: item.tags ?? [],
            language: item.language ?? null,
            series: item.series ?? null,
            seriesIndex: item.series_index ?? null,
            genres: item.genres ?? [],
            createdAt: item.created_at,
          }))
        : sampleBooks.map((book, index) => ({
            ...book,
            authors: [book.author],
            language: null,
            series: null,
            seriesIndex: null,
            genres: [],
            createdAt: 1_000_000 - index * 1000,
          })),
    [coverOverrides, isDesktop, libraryItems, sampleBooks],
  );

  const selectedItem = useMemo(
    () =>
      selectedItemId
        ? allBooks.find((book) => book.id === selectedItemId) ?? null
        : null,
    [allBooks, selectedItemId],
  );
  const selectedTags = useMemo(() => selectedItem?.tags ?? [], [selectedItem]);
  const availableTags = useMemo(
    () => tags.filter((tag) => !selectedTags.some((selected) => selected.id === tag.id)),
    [selectedTags, tags],
  );
  const availableLanguages = useMemo(() => {
    if (!selectedItem) return [];
    const normalizeTitle = (value: string) =>
      value.toLocaleLowerCase().replace(/[^\w\s]/g, "").trim();
    const selectedTitle = normalizeTitle(selectedItem.title);
    const selectedAuthor = selectedItem.author.toLocaleLowerCase();
    const languages = new Set<string>();
    libraryItems.forEach((item) => {
      if (!item.language) return;
      const title = normalizeTitle(item.title ?? "");
      const authors = item.authors.map((author) => author.toLocaleLowerCase());
      if (
        title === selectedTitle &&
        authors.some(
          (author) => selectedAuthor.includes(author) || author.includes(selectedAuthor),
        )
      ) {
        languages.add(item.language);
      }
    });
    return [...languages].sort();
  }, [libraryItems, selectedItem]);

  return {
    workspace,
    tags,
    selectedAuthorNames,
    setSelectedAuthorNames,
    selectedSeries,
    setSelectedSeries,
    selectedGenres,
    setSelectedGenres,
    selectedItemId,
    setSelectedItemId,
    drillDownToEntity,
    uniqueAuthors,
    uniqueSeries,
    uniqueCategories,
    allBooks,
    selectedItem,
    selectedTags,
    availableTags,
    availableLanguages,
  };
}

export type LibraryFeature = ReturnType<typeof useLibraryFeature>;
