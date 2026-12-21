import type { Dispatch, ReactNode, RefObject, SetStateAction } from "react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LibraryGrid } from "../components/LibraryGrid";
import { BatchOperationsBar } from "../components/library/BatchOperationsBar";
import { ActiveFilterRow } from "../components/library/ActiveFilterRow";
import { LibraryToolbar } from "../components/library/LibraryToolbar";
import type { ActiveLibraryFilter } from "../features/library/active-filters";
import type {
  BatchMetadataUpdatePayload,
  BookDisplay,
  LibraryFormatFilter,
  LibraryStatusFilter,
  LibrarySort,
  Tag,
} from "../types/library";

type LibraryViewProps = {
  isDesktop: boolean;
  libraryItemsLength: number;
  filteredBooks: BookDisplay[];
  selectedItemId: string | null;
  selectedBatchItemIds: Set<string>;
  setSelectedItemId: Dispatch<SetStateAction<string | null>>;
  onToggleBatchSelect: (id: string) => void;
  onSetBatchSelection: (ids: string[]) => void;
  onClearBatchSelection: () => void;
  onApplyBatchMetadata: (payload: BatchMetadataUpdatePayload) => Promise<boolean>;
  onRemoveSelectedBooks: (itemIds: string[]) => Promise<boolean>;
  query: string;
  setQuery: (value: string) => void;
  libraryFormat: LibraryFormatFilter;
  setLibraryFormat: Dispatch<SetStateAction<LibraryFormatFilter>>;
  libraryStatus: LibraryStatusFilter;
  setLibraryStatus: Dispatch<SetStateAction<LibraryStatusFilter>>;
  librarySort: LibrarySort;
  setLibrarySort: Dispatch<SetStateAction<LibrarySort>>;
  tags: Tag[];
  selectedTagIds: string[];
  setSelectedTagIds: Dispatch<SetStateAction<string[]>>;
  grid: boolean;
  setGrid: Dispatch<SetStateAction<boolean>>;
  fetchCoverOverride: (itemId: string) => void;
  clearCoverOverride: (itemId: string) => void;
  onVisibleItemIdsChange: (ids: string[]) => void;
  scrollContainerRef: RefObject<HTMLElement | null>;
  // Active navigation filters
  activeFilters: ActiveLibraryFilter[];
  totalBookCount: number;
  onRemoveFilter: (filter: ActiveLibraryFilter) => void;
  onClearFilters: () => void;
  savedViewsMenu?: ReactNode;
  enrichingItems: Set<string>;
};

export function LibraryView({
  isDesktop,
  libraryItemsLength,
  filteredBooks,
  selectedItemId,
  selectedBatchItemIds,
  setSelectedItemId,
  onToggleBatchSelect,
  onSetBatchSelection,
  onClearBatchSelection,
  onApplyBatchMetadata,
  onRemoveSelectedBooks,
  query,
  setQuery,
  libraryFormat,
  setLibraryFormat,
  libraryStatus,
  setLibraryStatus,
  librarySort,
  setLibrarySort,
  tags,
  selectedTagIds,
  setSelectedTagIds,
  grid,
  setGrid,
  fetchCoverOverride,
  clearCoverOverride,
  onVisibleItemIdsChange,
  scrollContainerRef,
  activeFilters,
  totalBookCount,
  onRemoveFilter,
  onClearFilters,
  savedViewsMenu,
  enrichingItems,
}: LibraryViewProps) {
  const { t } = useTranslation();
  const [batchPanelOpen, setBatchPanelOpen] = useState(false);

  const selectedBatchCount = selectedBatchItemIds.size;

  return (
    <>
      <ActiveFilterRow
        filters={activeFilters}
        resultCount={filteredBooks.length}
        totalCount={totalBookCount}
        tags={tags}
        onRemove={onRemoveFilter}
        onClearAll={onClearFilters}
      />

      {/* Main Toolbar */}
      <LibraryToolbar
        query={query}
        setQuery={setQuery}
        libraryFormat={libraryFormat}
        setLibraryFormat={setLibraryFormat}
        libraryStatus={libraryStatus}
        setLibraryStatus={setLibraryStatus}
        librarySort={librarySort}
        setLibrarySort={setLibrarySort}
        tags={tags}
        selectedTagIds={selectedTagIds}
        setSelectedTagIds={setSelectedTagIds}
        batchPanelOpen={batchPanelOpen}
        setBatchPanelOpen={setBatchPanelOpen}
        selectedBatchCount={selectedBatchCount}
        grid={grid}
        setGrid={setGrid}
        savedViewsMenu={savedViewsMenu}
      />

      {/* Batch Operations Bar */}
      {(batchPanelOpen || selectedBatchCount > 0) && (
        <div className="mb-4 mt-2">
          <BatchOperationsBar
            filteredBooks={filteredBooks}
            selectedBatchItemIds={selectedBatchItemIds}
            onSetBatchSelection={onSetBatchSelection}
            onClearBatchSelection={onClearBatchSelection}
            onApplyBatchMetadata={onApplyBatchMetadata}
            onRemoveSelectedBooks={onRemoveSelectedBooks}
            tags={tags}
            isDesktop={isDesktop}
            onClose={() => setBatchPanelOpen(false)}
          />
        </div>
      )}

      {isDesktop && !libraryItemsLength ? (
        <div className="flex flex-col items-center justify-center rounded-xl border border-dashed border-app-border p-12 text-center mt-8">
          <div className="mb-2 text-sm font-semibold text-app-ink">{t("library.empty")}</div>
          <p className="text-xs text-app-ink-muted">{t("library.emptyHint")}</p>
        </div>
      ) : null}

      <LibraryGrid
        books={filteredBooks}
        selectedItemId={selectedItemId}
        selectedBatchItemIds={selectedBatchItemIds}
        onSelect={setSelectedItemId}
        onToggleBatchSelect={onToggleBatchSelect}
        fetchCoverOverride={fetchCoverOverride}
        clearCoverOverride={clearCoverOverride}
        onVisibleItemIdsChange={onVisibleItemIdsChange}
        viewMode={grid ? "grid" : "list"}
        enrichingItems={enrichingItems}
        scrollContainerRef={scrollContainerRef}
      />
    </>
  );
}
