import type { LibraryFormatFilter, LibraryStatusFilter } from "../../types/library";
import type { LibraryFilterCriteria } from "./library-model";

/** One removable constraint shown in the Library workspace's active-filter row. */
export type ActiveLibraryFilter =
  | { kind: "query"; value: string }
  | { kind: "format"; value: Exclude<LibraryFormatFilter, "all"> }
  | { kind: "status"; value: Exclude<LibraryStatusFilter, "all"> }
  | { kind: "tag"; value: string }
  | { kind: "author"; value: string }
  | { kind: "series"; value: string }
  | { kind: "category"; value: string };

export function clearLibraryFilters(): LibraryFilterCriteria {
  return {
    format: "all",
    status: "all",
    query: "",
    selectedTagIds: [],
    selectedAuthorNames: [],
    selectedSeries: [],
    selectedGenres: [],
  };
}

/** Lists every active constraint in a stable order: query, format, status, tags, authors, series, categories. */
export function describeActiveLibraryFilters(
  criteria: LibraryFilterCriteria,
): ActiveLibraryFilter[] {
  const filters: ActiveLibraryFilter[] = [];
  const query = criteria.query.trim();
  if (query) filters.push({ kind: "query", value: query });
  if (criteria.format !== "all") filters.push({ kind: "format", value: criteria.format });
  if (criteria.status !== "all") filters.push({ kind: "status", value: criteria.status });
  criteria.selectedTagIds.forEach((value) => filters.push({ kind: "tag", value }));
  criteria.selectedAuthorNames.forEach((value) => filters.push({ kind: "author", value }));
  criteria.selectedSeries.forEach((value) => filters.push({ kind: "series", value }));
  criteria.selectedGenres.forEach((value) => filters.push({ kind: "category", value }));
  return filters;
}

/** Returns criteria without `filter`, leaving every other constraint untouched. */
export function removeActiveLibraryFilter(
  criteria: LibraryFilterCriteria,
  filter: ActiveLibraryFilter,
): LibraryFilterCriteria {
  const without = (values: string[]) => values.filter((value) => value !== filter.value);
  switch (filter.kind) {
    case "query":
      return { ...criteria, query: "" };
    case "format":
      return { ...criteria, format: "all" };
    case "status":
      return { ...criteria, status: "all" };
    case "tag":
      return { ...criteria, selectedTagIds: without(criteria.selectedTagIds) };
    case "author":
      return { ...criteria, selectedAuthorNames: without(criteria.selectedAuthorNames) };
    case "series":
      return { ...criteria, selectedSeries: without(criteria.selectedSeries) };
    case "category":
      return { ...criteria, selectedGenres: without(criteria.selectedGenres) };
  }
}
