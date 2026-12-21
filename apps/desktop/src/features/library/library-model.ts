import type { BookDisplay, LibraryFilter, LibrarySort } from "../../types/library";

export const LIBRARY_SORT_STORAGE_KEY = "folio.librarySort";
export const LIBRARY_SORT_LEGACY_SESSION_KEY = "folio.session.librarySort";

const LIBRARY_SORT_VALUES: LibrarySort[] = [
  "default",
  "title-asc",
  "title-desc",
  "author-asc",
  "year-desc",
  "year-asc",
  "recent",
];

export type LibraryFilterCriteria = {
  filter: LibraryFilter;
  query: string;
  selectedTagIds: string[];
  selectedAuthorNames: string[];
  selectedSeries: string[];
  selectedGenres: string[];
};

function normalize(value: string) {
  return value.trim().toLocaleLowerCase();
}

export function readLibrarySort(raw: string | null): LibrarySort {
  return raw && LIBRARY_SORT_VALUES.includes(raw as LibrarySort)
    ? (raw as LibrarySort)
    : "default";
}

export function filterLibraryBooks(
  books: BookDisplay[],
  criteria: LibraryFilterCriteria,
): BookDisplay[] {
  const query = normalize(criteria.query);
  const selectedSeries = new Set(criteria.selectedSeries.map(normalize).filter(Boolean));

  return books.filter((book) => {
    const normalizedFormat = String(book.format).replace(".", "").toLocaleLowerCase();
    const matchesPrimaryFilter = (() => {
      switch (criteria.filter) {
        case "epub":
          return normalizedFormat.includes("epub");
        case "pdf":
          return normalizedFormat.includes("pdf");
        case "mobi":
          return normalizedFormat.includes("mobi");
        case "needs-metadata":
          return book.status !== "Complete";
        case "tagged":
          return (book.tags ?? []).length > 0;
        case "categorized":
          return (book.genres ?? []).length > 0;
        default:
          return true;
      }
    })();

    if (!matchesPrimaryFilter) return false;
    if (
      criteria.selectedTagIds.length > 0 &&
      !criteria.selectedTagIds.every((tagId) =>
        (book.tags ?? []).some((tag) => tag.id === tagId),
      )
    ) {
      return false;
    }
    if (
      criteria.selectedAuthorNames.length > 0 &&
      !criteria.selectedAuthorNames.some((name) => book.authors.includes(name))
    ) {
      return false;
    }
    if (
      selectedSeries.size > 0 &&
      (!book.series || !selectedSeries.has(normalize(book.series)))
    ) {
      return false;
    }
    if (
      criteria.selectedGenres.length > 0 &&
      !criteria.selectedGenres.some((genre) =>
        (book.genres ?? []).some((bookGenre) => normalize(bookGenre) === normalize(genre)),
      )
    ) {
      return false;
    }
    if (!query) return true;

    return (
      normalize(book.title).includes(query) ||
      normalize(book.author).includes(query) ||
      (book.genres ?? []).some((genre) => normalize(genre).includes(query))
    );
  });
}

export function sortLibraryBooks(
  books: BookDisplay[],
  sort: LibrarySort,
): BookDisplay[] {
  if (sort === "default") return books;

  const compareText = (left: string, right: string) =>
    left.localeCompare(right, undefined, { sensitivity: "base" });
  const getYear = (value: number | string) => {
    if (typeof value === "number") return value;
    const parsed = Number.parseInt(String(value), 10);
    return Number.isFinite(parsed) ? parsed : null;
  };
  const indexed = books.map((book, index) => ({ book, index }));

  indexed.sort((leftEntry, rightEntry) => {
    const left = leftEntry.book;
    const right = rightEntry.book;
    let result = 0;

    switch (sort) {
      case "title-asc":
        result = compareText(left.title, right.title);
        break;
      case "title-desc":
        result = compareText(right.title, left.title);
        break;
      case "author-asc":
        result = compareText(left.author, right.author);
        break;
      case "year-desc": {
        const leftYear = getYear(left.year);
        const rightYear = getYear(right.year);
        if (leftYear === null && rightYear === null) result = 0;
        else if (leftYear === null) result = 1;
        else if (rightYear === null) result = -1;
        else result = rightYear - leftYear;
        break;
      }
      case "year-asc": {
        const leftYear = getYear(left.year);
        const rightYear = getYear(right.year);
        if (leftYear === null && rightYear === null) result = 0;
        else if (leftYear === null) result = 1;
        else if (rightYear === null) result = -1;
        else result = leftYear - rightYear;
        break;
      }
      case "recent":
        result = right.createdAt - left.createdAt;
        break;
      default:
        result = 0;
    }

    return result || leftEntry.index - rightEntry.index;
  });

  return indexed.map(({ book }) => book);
}

export function pruneLibrarySelection(
  selectedIds: Set<string>,
  visibleBooks: BookDisplay[],
): Set<string> {
  if (selectedIds.size === 0) return selectedIds;
  const visibleIds = new Set(visibleBooks.map((book) => book.id));
  const next = new Set([...selectedIds].filter((itemId) => visibleIds.has(itemId)));
  return next.size === selectedIds.size ? selectedIds : next;
}
