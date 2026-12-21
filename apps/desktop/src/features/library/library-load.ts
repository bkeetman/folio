import type { BookDisplay, LibraryItem } from "../../types/library";

/** One row of `get_library_item_facets`: tags and ISBN, loaded after the light items. */
export type LibraryItemFacet = {
  itemId: string;
  tags: LibraryItem["tags"];
  isbn: string | null;
};

/**
 * Second step of a Library load: folds the facet rows into the light items
 * from `get_library_items_light`. Items without a facet row stay as they are.
 */
export function mergeLibraryItemFacets(
  items: LibraryItem[],
  facets: LibraryItemFacet[],
): LibraryItem[] {
  const byItemId = new Map(facets.map((facet) => [facet.itemId, facet]));
  return items.map((item) => {
    const facet = byItemId.get(item.id);
    if (!facet) return item;
    return {
      ...item,
      tags: facet.tags ?? [],
      isbn: facet.isbn ?? null,
    };
  });
}

/** The row model the Library grid, list and filters work on. */
export function libraryItemToBookDisplay(item: LibraryItem, cover: string | null): BookDisplay {
  return {
    id: item.id,
    isbn: item.isbn,
    title: item.title ?? "Untitled",
    author: item.authors.length ? item.authors.join(", ") : "Unknown",
    authors: item.authors,
    format: item.formats[0] ?? "FILE",
    year: item.published_year ?? "—",
    status: item.title && item.authors.length ? "Complete" : "Needs Metadata",
    cover,
    tags: item.tags ?? [],
    language: item.language ?? null,
    series: item.series ?? null,
    seriesIndex: item.series_index ?? null,
    genres: item.genres ?? [],
    createdAt: item.created_at,
  };
}
