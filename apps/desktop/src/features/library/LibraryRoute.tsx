import { type ApplyBatchMetadata } from "./batch-save";
import type { Dispatch, RefObject, SetStateAction } from "react";
import type {
  LibraryItem,
  View,
} from "../../types/library";
import { SavedViewsMenu } from "../../components/library/SavedViewsMenu";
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
import type { LibraryEntityRef } from "./library-workspace";
import { matchesSavedView, type SavedLibraryView, type SavedViewSnapshot } from "./saved-views";
import { useSavedLibraryViews } from "./useSavedLibraryViews";
import type { LibraryFeature } from "./useLibraryFeature";
import { useLibraryRouteState } from "./useLibraryRouteState";

function resolveNames(value: SetStateAction<string[]>, previous: string[]): string[] {
  return typeof value === "function" ? value(previous) : value;
}

export type LibraryRouteProps = {
  view: View;
  setView: Dispatch<SetStateAction<View>>;
  isDesktop: boolean;
  libraryReady: boolean;
  libraryItems: LibraryItem[];
  feature: LibraryFeature;
  onApplyBatchMetadata: ApplyBatchMetadata;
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
  // a fresh discovery context filtered on exactly that entity; plain
  // navigation away and back keeps the workspace.
  const drillDown = (kind: LibraryEntityRef["kind"], names: string[]) => {
    if (names.length === 1) {
      feature.drillDownToEntity({ kind, name: names[0] });
      return;
    }
    feature.workspace.dispatch({ type: "startDrilldown" });
    if (kind === "author") feature.setSelectedAuthorNames(names);
    else if (kind === "series") feature.setSelectedSeries(names);
    else feature.setSelectedGenres(names);
  };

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
        setSelectedAuthorNames={(value) =>
          drillDown("author", resolveNames(value, feature.selectedAuthorNames))
        }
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
        setSelectedSeries={(value) =>
          drillDown("series", resolveNames(value, feature.selectedSeries))
        }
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
        setSelectedGenres={(value) =>
          drillDown("category", resolveNames(value, feature.selectedGenres))
        }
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
  const savedViews = useSavedLibraryViews();
  const snapshot: SavedViewSnapshot = {
    query: criteria.query,
    format: criteria.format,
    status: criteria.status,
    tagIds: criteria.selectedTagIds,
    authors: criteria.selectedAuthorNames,
    series: criteria.selectedSeries,
    categories: criteria.selectedGenres,
    grid: route.grid,
    sort: route.librarySort,
  };
  const activeViewId =
    savedViews.views.find((view) => matchesSavedView(view, snapshot))?.id ?? null;
  const applySavedView = (view: SavedLibraryView) => {
    const knownTagIds = new Set(feature.tags.map((tag) => tag.id));
    feature.workspace.dispatch({
      type: "applyView",
      view: {
        queryInput: view.query,
        format: view.format,
        status: view.status,
        // Tags deleted since the view was saved are dropped rather than
        // silently producing an empty result set.
        selectedTagIds: view.tagIds.filter((tagId) => knownTagIds.has(tagId)),
        grid: view.grid,
        sort: view.sort,
      },
    });
    feature.setSelectedAuthorNames(view.authors);
    feature.setSelectedSeries(view.series);
    feature.setSelectedGenres(view.categories);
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
      allBooks={feature.allBooks}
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
      savedViewsMenu={
        <SavedViewsMenu
          views={savedViews.views}
          activeViewId={activeViewId}
          issue={savedViews.issue}
          saveFailed={savedViews.saveFailed}
          onApply={applySavedView}
          onSave={(name) => savedViews.save(name, snapshot)}
          onRename={savedViews.rename}
          onDelete={savedViews.remove}
        />
      }
      enrichingItems={enrichingItems}
    />
  );
}
