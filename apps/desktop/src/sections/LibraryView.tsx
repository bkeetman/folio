import { type ApplyBatchMetadata } from "../features/library/batch-save";
import type { Dispatch, ReactNode, RefObject, SetStateAction } from "react";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LibraryGrid } from "../components/LibraryGrid";
import { BatchOperationsBar } from "../components/library/BatchOperationsBar";
import { ActiveFilterRow } from "../components/library/ActiveFilterRow";
import { LibraryToolbar } from "../components/library/LibraryToolbar";
import { captureBatchSelection } from "../features/library/batch-selection";
import type { ActiveLibraryFilter } from "../features/library/active-filters";
import type {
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
  allBooks: BookDisplay[];
  selectedItemId: string | null;
  selectedBatchItemIds: Set<string>;
  setSelectedItemId: Dispatch<SetStateAction<string | null>>;
  onToggleBatchSelect: (id: string) => void;
  onSetBatchSelection: (ids: string[]) => void;
  onClearBatchSelection: () => void;
  onApplyBatchMetadata: ApplyBatchMetadata;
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
  allBooks,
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
  const [batchSelection, setBatchSelection] = useState<Set<string> | null>(null);
  const batchTrigger = useRef<HTMLButtonElement>(null);
  const [batchPanelBusy, setBatchPanelBusy] = useState(false);
  const [choosingBooks, setChoosingBooks] = useState(false);
  const batchPanelOpen = batchSelection !== null;

  const selectedBatchCount = selectedBatchItemIds.size;
  const closeBatch = () => {
    setBatchSelection(null);
    setChoosingBooks(false);
    requestAnimationFrame(() => batchTrigger.current?.focus());
  };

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
        batchPanelOpen={batchPanelOpen || choosingBooks}
        batchPanelLocked={batchPanelBusy}
        batchTriggerRef={batchTrigger}
        onToggleBatchPanel={() => {
          if (batchPanelOpen) closeBatch();
          else if (selectedBatchCount) setBatchSelection(captureBatchSelection(selectedBatchItemIds));
          else setChoosingBooks((current) => !current);
        }}
        selectedBatchCount={selectedBatchCount}
        grid={grid}
        setGrid={setGrid}
        savedViewsMenu={savedViewsMenu}
      />

      {/* Batch Operations Bar */}
      {!batchPanelOpen && (choosingBooks || selectedBatchCount > 0) && (
        <div className="mb-2 flex flex-wrap gap-3 text-xs text-app-ink-muted">
          <button type="button" disabled={!filteredBooks.length}
            onClick={() => onSetBatchSelection(filteredBooks.map(({ id }) => id))}>
            {t("library.batchSelectFiltered", { count: filteredBooks.length })}
          </button>
          {selectedBatchCount > 0 && (
            <button type="button" onClick={onClearBatchSelection}>
              {t("library.batchClearSelection")}
            </button>
          )}
        </div>
      )}
      {batchSelection && (
        <div className="mb-4 mt-2">
          <BatchOperationsBar
            filteredBooks={filteredBooks}
            selectedBatchItemIds={batchSelection}
            allBooks={allBooks}
            onApplyBatchMetadata={onApplyBatchMetadata}
            onRemoveSelectedBooks={onRemoveSelectedBooks}
            tags={tags}
            isDesktop={isDesktop}
            onClose={closeBatch}
            onBusyChange={setBatchPanelBusy}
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
        selectedBatchItemIds={batchSelection ?? selectedBatchItemIds}
        onSelect={setSelectedItemId}
        onToggleBatchSelect={batchPanelOpen ? undefined : onToggleBatchSelect}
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
