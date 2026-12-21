import { useVirtualizer } from "@tanstack/react-virtual";
import type { RefObject } from "react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { BookDisplay } from "../types/library";
import { BookCard } from "./BookCard";
import {
  GRID_OVERSCAN,
  LIST_OVERSCAN,
  LIST_ROW_ESTIMATE,
  gridLaneCount,
  gridRowHeight,
} from "./library-grid-layout";

type LibraryGridProps = {
  books: BookDisplay[];
  selectedItemId: string | null;
  selectedBatchItemIds: Set<string>;
  onSelect: (id: string) => void;
  onToggleBatchSelect?: (id: string) => void;
  fetchCoverOverride: (id: string) => void;
  clearCoverOverride: (id: string) => void;
  onVisibleItemIdsChange: (ids: string[]) => void;
  viewMode: "grid" | "list";
  enrichingItems?: Set<string>;
  scrollContainerRef: RefObject<HTMLElement | null>;
};

export function LibraryGrid({
  books,
  selectedItemId,
  selectedBatchItemIds,
  onSelect,
  onToggleBatchSelect,
  fetchCoverOverride,
  clearCoverOverride,
  onVisibleItemIdsChange,
  viewMode,
  enrichingItems,
  scrollContainerRef,
}: LibraryGridProps) {
  const { t } = useTranslation();
  const gridRef = useRef<HTMLDivElement | null>(null);
  const [gridWidth, setGridWidth] = useState(0);

  useEffect(() => {
    if (viewMode !== "grid") return;
    const node = gridRef.current;
    if (!node) return;

    const updateWidth = () => {
      setGridWidth(node.clientWidth);
    };

    updateWidth();

    const observer = new ResizeObserver(() => {
      updateWidth();
    });
    observer.observe(node);

    return () => {
      observer.disconnect();
    };
  }, [viewMode]);

  const laneCount = useMemo(() => gridLaneCount(gridWidth), [gridWidth]);

  const rowCount = Math.ceil(books.length / laneCount);
  const estimatedGridRowHeight = useMemo(
    () => gridRowHeight(gridWidth, laneCount),
    [gridWidth, laneCount],
  );

  // eslint-disable-next-line react-hooks/incompatible-library
  const listVirtualizer = useVirtualizer({
    count: books.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => LIST_ROW_ESTIMATE,
    overscan: LIST_OVERSCAN,
    enabled: viewMode === "list",
  });

  const gridVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => estimatedGridRowHeight,
    overscan: GRID_OVERSCAN,
    enabled: viewMode === "grid",
  });

  useEffect(() => {
    if (viewMode !== "grid") return;
    gridVirtualizer.measure();
  }, [gridVirtualizer, estimatedGridRowHeight, viewMode]);

  const listVirtualRows = listVirtualizer.getVirtualItems();
  const gridVirtualRows = gridVirtualizer.getVirtualItems();

  const visibleBookIds = useMemo(() => {
    if (!books.length) return [];
    if (viewMode === "list") {
      return listVirtualRows
        .map((virtualRow) => books[virtualRow.index]?.id)
        .filter((id): id is string => Boolean(id));
    }

    const ids = new Set<string>();
    gridVirtualRows.forEach((virtualRow) => {
      const startIndex = virtualRow.index * laneCount;
      books
        .slice(startIndex, startIndex + laneCount)
        .forEach((book) => ids.add(book.id));
    });
    return Array.from(ids);
  }, [books, gridVirtualRows, laneCount, listVirtualRows, viewMode]);

  useEffect(() => {
    onVisibleItemIdsChange(visibleBookIds);
  }, [onVisibleItemIdsChange, visibleBookIds]);

  if (viewMode === "list") {
    return (
      <div className="overflow-hidden rounded-lg border border-app-border bg-app-panel surface-gradient shadow-sm">
        <div className="grid grid-cols-[56px_2fr_1.5fr_0.6fr_0.8fr] gap-3 bg-app-bg-secondary px-4 py-2 text-[10px] uppercase tracking-[0.12em] text-app-ink-muted">
          <div></div>
          <div>{t("library.columnTitle")}</div>
          <div>{t("library.columnAuthor")}</div>
          <div>{t("library.columnYear")}</div>
          <div>{t("library.columnFormat")}</div>
        </div>

        <div className="relative" style={{ height: listVirtualizer.getTotalSize() }}>
          {listVirtualRows.map((virtualRow) => {
            const book = books[virtualRow.index];
            if (!book) return null;
            return (
              <div
                key={book.id}
                className="absolute left-0 top-0 w-full"
                style={{ transform: `translateY(${virtualRow.start}px)` }}
              >
                <BookCard
                  book={book}
                  selected={selectedItemId === book.id}
                  selectedForBatch={selectedBatchItemIds.has(book.id)}
                  onSelect={onSelect}
                  onToggleBatchSelect={onToggleBatchSelect}
                  fetchCoverOverride={fetchCoverOverride}
                  clearCoverOverride={clearCoverOverride}
                  viewMode="list"
                  isEnriching={enrichingItems?.has(book.id) ?? false}
                />
              </div>
            );
          })}
        </div>
      </div>
    );
  }

  return (
    <div
      ref={gridRef}
      className="rounded-lg bg-app-bg/10 p-3 shadow-inner ring-1 ring-[var(--app-border-muted)]"
    >
      <div className="relative" style={{ height: gridVirtualizer.getTotalSize() }}>
        {gridVirtualRows.map((virtualRow) => {
          const startIndex = virtualRow.index * laneCount;
          const rowBooks = books.slice(startIndex, startIndex + laneCount);

          return (
            <div
              key={virtualRow.index}
              className="absolute left-0 top-0 grid w-full gap-3"
              style={{
                transform: `translateY(${virtualRow.start}px)`,
                gridTemplateColumns: `repeat(${laneCount}, minmax(0, 1fr))`,
              }}
            >
              {rowBooks.map((book) => (
                <BookCard
                  key={book.id}
                  book={book}
                  selected={selectedItemId === book.id}
                  selectedForBatch={selectedBatchItemIds.has(book.id)}
                  onSelect={onSelect}
                  onToggleBatchSelect={onToggleBatchSelect}
                  fetchCoverOverride={fetchCoverOverride}
                  clearCoverOverride={clearCoverOverride}
                  viewMode="grid"
                  isEnriching={enrichingItems?.has(book.id) ?? false}
                />
              ))}
            </div>
          );
        })}
      </div>
    </div>
  );
}
