import { useMemo } from "react";
import { cleanupMetadataTitle, normalizeTitleSnapshot } from "../lib/metadataCleanup";
import type {
  FixFilter,
  InboxItem,
  ItemMetadata,
  LibraryItem,
  ScanProgress,
} from "../types/library";

type UseLibrarySelectorsArgs = {
  libraryItems: LibraryItem[];
  coverOverrides: Record<string, string | null>;
  fixFilter: FixFilter;
  inbox: InboxItem[];
  titleCleanupIgnoreMap: Record<string, string>;
  scanProgress: ScanProgress | null;
  scanStartedAt: number | null;
  currentTimeMs: number;
};

function formatEta(totalSeconds: number) {
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return minutes > 0 ? `${minutes}m ${seconds}s` : `${seconds}s`;
}

export function useLibrarySelectors({
  libraryItems,
  coverOverrides,
  fixFilter,
  inbox,
  titleCleanupIgnoreMap,
  scanProgress,
  scanStartedAt,
  currentTimeMs,
}: UseLibrarySelectorsArgs) {
  const booksNeedingFix = useMemo(
    () =>
      libraryItems.filter((item) => {
        const hasCover = Boolean(item.cover_path) || typeof coverOverrides[item.id] === "string";
        const hasIsbn = Boolean(item.isbn?.trim());
        if (fixFilter.missingAuthor && item.authors.length === 0) return true;
        if (fixFilter.missingTitle && !item.title) return true;
        if (fixFilter.missingCover && !hasCover) return true;
        if (fixFilter.missingIsbn && !hasIsbn) return true;
        if (fixFilter.missingYear && !item.published_year) return true;
        if (fixFilter.missingLanguage && !item.language) return true;
        if (fixFilter.missingSeries && !item.series) return true;
        return false;
      }),
    [coverOverrides, fixFilter, libraryItems],
  );

  const titleIssueItems = useMemo<InboxItem[]>(
    () =>
      libraryItems
        .map((item) => {
          const metadata: ItemMetadata = {
            title: item.title,
            authors: item.authors,
            publishedYear: item.published_year,
            language: item.language ?? null,
            isbn: item.isbn ?? null,
            series: item.series ?? null,
            seriesIndex: item.series_index ?? null,
            description: null,
            genres: item.genres ?? [],
          };
          const cleaned = cleanupMetadataTitle(metadata);
          if (!cleaned.changed || !item.title) return null;
          const ignoredSnapshot = titleCleanupIgnoreMap[item.id];
          if (ignoredSnapshot === normalizeTitleSnapshot(item.title)) return null;
          return {
            id: item.id,
            title: item.title,
            reason: "Possible incorrect title",
          } satisfies InboxItem;
        })
        .filter((item): item is InboxItem => Boolean(item)),
    [libraryItems, titleCleanupIgnoreMap],
  );

  const fixIssues = useMemo(() => {
    const byId = new Map(inbox.map((issue) => [issue.id, issue]));
    titleIssueItems.forEach((titleIssue) => {
      const existing = byId.get(titleIssue.id);
      if (!existing) {
        byId.set(titleIssue.id, titleIssue);
      } else if (!existing.reason.toLocaleLowerCase().includes("possible incorrect title")) {
        byId.set(titleIssue.id, {
          ...existing,
          reason: `${existing.reason} · Possible incorrect title`,
        });
      }
    });
    return [...byId.values()];
  }, [inbox, titleIssueItems]);

  const allFixItems = useMemo(() => {
    const includedIds = new Set(booksNeedingFix.map((item) => item.id));
    const result = [...booksNeedingFix];
    if (fixFilter.includeIssues) {
      fixIssues.forEach((issue) => {
        if (includedIds.has(issue.id)) return;
        const item = libraryItems.find((candidate) => candidate.id === issue.id);
        if (item) result.push(item);
      });
    }
    return result;
  }, [booksNeedingFix, fixFilter.includeIssues, fixIssues, libraryItems]);

  const scanEtaSeconds = useMemo(() => {
    if (!scanProgress || !scanStartedAt || scanProgress.total === 0) return null;
    const elapsedSeconds = (currentTimeMs - scanStartedAt) / 1000;
    if (elapsedSeconds < 1 || scanProgress.processed === 0) return null;
    const rate = scanProgress.processed / elapsedSeconds;
    if (!Number.isFinite(rate) || rate <= 0) return null;
    const remaining = (scanProgress.total - scanProgress.processed) / rate;
    return Number.isFinite(remaining) && remaining >= 0 ? Math.round(remaining) : null;
  }, [currentTimeMs, scanProgress, scanStartedAt]);

  return {
    fixIssues,
    allFixItems,
    scanEtaLabel: scanEtaSeconds === null ? null : formatEta(scanEtaSeconds),
  };
}
