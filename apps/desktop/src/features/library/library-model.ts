import type {
  BookDisplay,
  LibraryFormatFilter,
  LibrarySort,
  LibraryStatusFilter,
} from "../../types/library";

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

export const LIBRARY_FORMAT_FILTERS: LibraryFormatFilter[] = ["all", "epub", "pdf", "mobi"];
export const LIBRARY_STATUS_FILTERS: LibraryStatusFilter[] = [
  "all",
  "needs-metadata",
  "tagged",
  "categorized",
];

/**
 * Selected tags narrow the Result set conjunctively: a book must carry every
 * selected tag. Authors, series and categories stay disjunctive (any of).
 */
export const LIBRARY_TAG_MATCH_MODE = "all" as const;

export type LibraryFilterCriteria = {
  format: LibraryFormatFilter;
  status: LibraryStatusFilter;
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

export function readLibraryFormatFilter(raw: unknown): LibraryFormatFilter {
  return LIBRARY_FORMAT_FILTERS.includes(raw as LibraryFormatFilter)
    ? (raw as LibraryFormatFilter)
    : "all";
}

export function readLibraryStatusFilter(raw: unknown): LibraryStatusFilter {
  return LIBRARY_STATUS_FILTERS.includes(raw as LibraryStatusFilter)
    ? (raw as LibraryStatusFilter)
    : "all";
}

function matchesFormat(book: BookDisplay, format: LibraryFormatFilter) {
  if (format === "all") return true;
  return String(book.format).replace(".", "").toLocaleLowerCase().includes(format);
}

function matchesStatus(book: BookDisplay, status: LibraryStatusFilter) {
  switch (status) {
    case "needs-metadata":
      return book.status !== "Complete";
    case "tagged":
      return (book.tags ?? []).length > 0;
    case "categorized":
      return (book.genres ?? []).length > 0;
    default:
      return true;
  }
}

const ISBN_SEPARATORS = /[\s-]/g;
const ISBN_SHAPE = /^(?:\d{9}[\dX]|\d{13})$/;

/** Returns the compact ISBN-10/13 form of `value`, or null when it is not ISBN-shaped. */
export function normalizeIsbn(value: string | null | undefined): string | null {
  if (!value) return null;
  const compact = value.replace(ISBN_SEPARATORS, "").toUpperCase();
  return ISBN_SHAPE.test(compact) ? compact : null;
}

export function matchesAllTags(book: BookDisplay, tagIds: string[]): boolean {
  if (tagIds.length === 0) return true;
  const bookTagIds = new Set((book.tags ?? []).map((tag) => tag.id));
  return tagIds.every((tagId) => bookTagIds.has(tagId));
}

function createLibraryQueryMatcher(rawQuery: string): (book: BookDisplay) => boolean {
  const query = normalize(rawQuery);
  if (!query) return () => true;
  const isbnQuery = normalizeIsbn(query);

  return (book) =>
    normalize(book.title).includes(query) ||
    normalize(book.author).includes(query) ||
    (!!book.series && normalize(book.series).includes(query)) ||
    (book.genres ?? []).some((genre) => normalize(genre).includes(query)) ||
    (isbnQuery !== null &&
      !!book.isbn &&
      book.isbn.replace(ISBN_SEPARATORS, "").toUpperCase() === isbnQuery);
}

/**
 * Free-text search over title, author, category and series (case-insensitive
 * substring), plus an exact ISBN match against the stored ISBN with hyphens and
 * spaces ignored. ISBN-10 and ISBN-13 are not converted into each other.
 */
export function matchesLibraryQuery(book: BookDisplay, query: string): boolean {
  return createLibraryQueryMatcher(query)(book);
}

export function filterLibraryBooks(
  books: BookDisplay[],
  criteria: LibraryFilterCriteria,
): BookDisplay[] {
  const matchesQuery = createLibraryQueryMatcher(criteria.query);
  const selectedSeries = new Set(criteria.selectedSeries.map(normalize).filter(Boolean));

  return books.filter((book) => {
    if (!matchesFormat(book, criteria.format)) return false;
    if (!matchesStatus(book, criteria.status)) return false;
    if (!matchesAllTags(book, criteria.selectedTagIds)) return false;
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
    return matchesQuery(book);
  });
}

let textCollator: Intl.Collator | null = null;

function getTextCollator(): Intl.Collator {
  textCollator ??= new Intl.Collator(undefined, { sensitivity: "base" });
  return textCollator;
}

export function sortLibraryBooks(
  books: BookDisplay[],
  sort: LibrarySort,
): BookDisplay[] {
  if (sort === "default") return books;

  // One shared collator: localeCompare with options builds a collator per
  // comparison, which dominated sort time (~500 ms for 20k books).
  const compareText = getTextCollator().compare;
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
