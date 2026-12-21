import type { Dispatch, RefObject, SetStateAction } from "react";
import type {
  BatchMetadataUpdatePayload,
  LibraryItem,
  View,
} from "../../types/library";
import { AuthorsView } from "../../sections/AuthorsView";
import { CategoriesView } from "../../sections/CategoriesView";
import { LibraryView } from "../../sections/LibraryView";
import { SeriesView } from "../../sections/SeriesView";
import {
  clearLibraryFilters,
  describeActiveLibraryFilters,
  removeActiveLibraryFilter,
} from "./active-filters";
import type { LibraryFilterCriteria } from "./library-model";
import type { LibraryFeature } from "./useLibraryFeature";
import { useLibraryRouteState } from "./useLibraryRouteState";

export type LibraryRouteProps = {
  view: View;
  setView: Dispatch<SetStateAction<View>>;
  isDesktop: boolean;
  libraryReady: boolean;
  libraryItems: LibraryItem[];
  feature: LibraryFeature;
  onApplyBatchMetadata: (payload: BatchMetadataUpdatePayload) => Promise<boolean>;
  onRemoveSelectedBooks: (itemIds: string[]) => Promise<boolean>;
  fetchCoverOverride: (itemId: string, force?: boolean) => Promise<void>;
  clearCoverOverride: (itemId: string) => void;
  onVisibleItemIdsChange: (ids: string[]) => void;
  scrollContainerRef: RefObject<HTMLElement | null>;
  enrichingItems: Set<string>;
};

export function LibraryRoute({
  view,
  setView,
  isDesktop,
  libraryReady,
  libraryItems,
  feature,
  onApplyBatchMetadata,
  onRemoveSelectedBooks,
  fetchCoverOverride,
  clearCoverOverride,
  onVisibleItemIdsChange,
  scrollContainerRef,
  enrichingItems,
}: LibraryRouteProps) {
  // Drilling into one author, series or category from an overview route starts
  // a fresh discovery context; plain navigation away and back keeps it.
  const startDrilldown = () => feature.workspace.dispatch({ type: "startDrilldown" });

  if (view === "library" || view === "library-books") {
    if (!libraryReady) {
      return (
        <div className="flex flex-col items-center justify-center gap-4 py-16" role="status">
          <div className="h-8 w-8 animate-spin rounded-full border-2 border-[var(--app-accent)] border-t-transparent" />
          <div className="text-sm text-[var(--app-ink-muted)]">Loading library...</div>
        </div>
      );
    }

    return (
      <LibraryBooksRoute
        isDesktop={isDesktop}
        libraryItems={libraryItems}
        feature={feature}
        onApplyBatchMetadata={onApplyBatchMetadata}
        onRemoveSelectedBooks={onRemoveSelectedBooks}
        fetchCoverOverride={fetchCoverOverride}
        clearCoverOverride={clearCoverOverride}
        onVisibleItemIdsChange={onVisibleItemIdsChange}
        scrollContainerRef={scrollContainerRef}
        enrichingItems={enrichingItems}
      />
    );
  }

  if (view === "library-authors") {
    return (
      <AuthorsView
        authors={feature.uniqueAuthors}
        selectedAuthorNames={feature.selectedAuthorNames}
        setSelectedItemId={feature.setSelectedItemId}
        setSelectedAuthorNames={(value) => {
          startDrilldown();
          feature.setSelectedAuthorNames(value);
        }}
        setSelectedGenres={feature.setSelectedGenres}
        setView={setView}
      />
    );
  }

  if (view === "library-series") {
    return (
      <SeriesView
        series={feature.uniqueSeries}
        books={feature.allBooks}
        setSelectedSeries={(value) => {
          startDrilldown();
          feature.setSelectedSeries(value);
        }}
        setSelectedGenres={feature.setSelectedGenres}
        setView={setView}
        onSelectBook={(bookId) => {
          feature.setSelectedItemId(bookId);
          setView("library-books");
        }}
      />
    );
  }

  if (view === "library-categories") {
    return (
      <CategoriesView
        categories={feature.uniqueCategories}
        setSelectedGenres={(value) => {
          startDrilldown();
          feature.setSelectedGenres(value);
        }}
        setView={setView}
      />
    );
  }

  return null;
}

type LibraryBooksRouteProps = Omit<
  LibraryRouteProps,
  "view" | "setView" | "libraryReady"
>;

function LibraryBooksRoute({
  isDesktop,
  libraryItems,
  feature,
  onApplyBatchMetadata,
  onRemoveSelectedBooks,
  fetchCoverOverride,
  clearCoverOverride,
  onVisibleItemIdsChange,
  scrollContainerRef,
  enrichingItems,
}: LibraryBooksRouteProps) {
  const route = useLibraryRouteState({
    workspace: feature.workspace,
    allBooks: feature.allBooks,
    selectedAuthorNames: feature.selectedAuthorNames,
    selectedSeries: feature.selectedSeries,
    selectedGenres: feature.selectedGenres,
  });
  const clearRouteSelection = () => route.clearSelection();
  const criteria: LibraryFilterCriteria = {
    format: route.libraryFormat,
    status: route.libraryStatus,
    query: route.queryInput,
    selectedTagIds: route.selectedTagIds,
    selectedAuthorNames: feature.selectedAuthorNames,
    selectedSeries: feature.selectedSeries,
    selectedGenres: feature.selectedGenres,
  };
  const applyCriteria = (next: LibraryFilterCriteria) => {
    clearRouteSelection();
    if (next.query !== criteria.query) route.setQueryInput(next.query);
    if (next.format !== criteria.format) route.setLibraryFormat(next.format);
    if (next.status !== criteria.status) route.setLibraryStatus(next.status);
    if (next.selectedTagIds !== criteria.selectedTagIds) route.setSelectedTagIds(next.selectedTagIds);
    if (next.selectedAuthorNames !== criteria.selectedAuthorNames) {
      feature.setSelectedAuthorNames(next.selectedAuthorNames);
    }
    if (next.selectedSeries !== criteria.selectedSeries) feature.setSelectedSeries(next.selectedSeries);
    if (next.selectedGenres !== criteria.selectedGenres) feature.setSelectedGenres(next.selectedGenres);
  };

  return (
    <LibraryView
      isDesktop={isDesktop}
      libraryItemsLength={libraryItems.length}
      filteredBooks={route.sortedBooks}
      selectedItemId={feature.selectedItemId}
      selectedBatchItemIds={route.selectedBatchItemIds}
      setSelectedItemId={feature.setSelectedItemId}
      onToggleBatchSelect={route.toggleSelection}
      onSetBatchSelection={route.setSelection}
      onClearBatchSelection={route.clearSelection}
      onApplyBatchMetadata={onApplyBatchMetadata}
      onRemoveSelectedBooks={async (itemIds) => {
        const removed = await onRemoveSelectedBooks(itemIds);
        if (removed) route.clearSelection();
        return removed;
      }}
      query={route.queryInput}
      setQuery={route.setQueryInput}
      libraryFormat={route.libraryFormat}
      setLibraryFormat={route.setLibraryFormat}
      libraryStatus={route.libraryStatus}
      setLibraryStatus={route.setLibraryStatus}
      librarySort={route.librarySort}
      setLibrarySort={route.setLibrarySort}
      tags={feature.tags}
      selectedTagIds={route.selectedTagIds}
      setSelectedTagIds={route.setSelectedTagIds}
      grid={route.grid}
      setGrid={route.setGrid}
      fetchCoverOverride={(itemId) => void fetchCoverOverride(itemId)}
      clearCoverOverride={clearCoverOverride}
      onVisibleItemIdsChange={onVisibleItemIdsChange}
      scrollContainerRef={scrollContainerRef}
      activeFilters={describeActiveLibraryFilters(criteria)}
      totalBookCount={feature.allBooks.length}
      onRemoveFilter={(filter) => applyCriteria(removeActiveLibraryFilter(criteria, filter))}
      onClearFilters={() => applyCriteria(clearLibraryFilters())}
      enrichingItems={enrichingItems}
    />
  );
}
