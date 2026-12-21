import { Grip, List, Search } from "lucide-react";
import type { Dispatch, ReactNode, RefObject, SetStateAction } from "react";
import { useTranslation } from "react-i18next";
import { getTagColorClass } from "../../lib/tagColors";
import { cn } from "../../lib/utils";
import type { LibraryFormatFilter, LibrarySort, LibraryStatusFilter, Tag } from "../../types/library";
import {
    readLibraryFormatFilter,
    readLibraryStatusFilter,
} from "../../features/library/library-model";
import { Input } from "../ui";

type LibraryToolbarProps = {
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
    batchPanelOpen: boolean;
    batchPanelLocked: boolean;
    batchTriggerRef: RefObject<HTMLButtonElement | null>;
    onToggleBatchPanel: () => void;
    selectedBatchCount: number;
    grid: boolean;
    setGrid: Dispatch<SetStateAction<boolean>>;
    savedViewsMenu?: ReactNode;
};

export function LibraryToolbar({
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
    batchPanelOpen,
    batchPanelLocked,
    batchTriggerRef,
    onToggleBatchPanel,
    selectedBatchCount,
    grid,
    setGrid,
    savedViewsMenu,
}: LibraryToolbarProps) {
    const { t } = useTranslation();

    return (
        <div className="sticky top-0 z-10 flex flex-col gap-2 bg-app-bg/95 py-2 backdrop-blur-sm transition-all border-b border-transparent">
            {/*
              Two deliberate rows so nothing is stranded on a wrapped line at
              the minimum window (1100px, inspector up to 560px):
              1. search (grows) with the actions (Views, Batch Edit) right-aligned;
              2. presentation, filters and sort, wrapping as whole groups.
              The row is the Views popover's positioning context.
            */}
            <div className="relative flex flex-wrap items-center gap-2 px-1">
                <div className="relative min-w-[10rem] max-w-md flex-1">
                    <Search size={14} className="absolute left-2.5 top-1/2 -translate-y-1/2 text-app-ink-muted" />
                    <Input
                        value={query}
                        onChange={(event) => setQuery(event.target.value)}
                        placeholder={t("library.searchPlaceholder")}
                        title={t("library.searchFieldsHint")}
                        aria-label={t("library.searchFieldsHint")}
                        className="h-8 pl-8"
                    />
                </div>

                <div className="ml-auto flex flex-none items-center gap-2">
                    {savedViewsMenu}

                    {/* Batch Edit Toggle */}
                    <button
                        type="button"
                        ref={batchTriggerRef}
                        onClick={onToggleBatchPanel}
                        disabled={batchPanelLocked}
                        aria-expanded={batchPanelOpen}
                        className={cn(
                            "inline-flex h-8 items-center gap-1.5 rounded-lg border px-3 text-[11px] font-medium transition-colors",
                            batchPanelOpen
                                ? "border-[var(--app-accent)] bg-app-accent/10 text-app-accent-strong"
                                : "border-[var(--app-border-soft)] bg-app-surface text-app-ink-muted hover:text-app-ink hover:border-[var(--app-border)]"
                        )}
                    >
                        {t("library.batchEdit")}
                        {selectedBatchCount > 0 && (
                            <span className="flex h-4 min-w-[16px] items-center justify-center rounded-full bg-app-accent text-[9px] font-bold text-white px-1">
                                {selectedBatchCount}
                            </span>
                        )}
                    </button>
                </div>
            </div>

            <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-1">
                {/* Layout Toggle */}
                <div className="flex h-8 items-center rounded-lg border border-[var(--app-border-muted)] bg-app-surface p-1">
                    <button
                        onClick={() => setGrid(true)}
                        className={cn(
                            "rounded p-1 transition-colors",
                            grid
                                ? "bg-app-ink/5 text-app-ink"
                                : "text-app-ink-muted hover:text-app-ink hover:bg-app-surface-hover"
                        )}
                        title={t("library.gridView")}
                    >
                        <Grip size={14} />
                    </button>
                    <button
                        onClick={() => setGrid(false)}
                        className={cn(
                            "rounded p-1 transition-colors",
                            !grid
                                ? "bg-app-ink/5 text-app-ink"
                                : "text-app-ink-muted hover:text-app-ink hover:bg-app-surface-hover"
                        )}
                        title={t("library.listView")}
                    >
                        <List size={14} />
                    </button>
                </div>


                <div className="flex flex-wrap items-center gap-2">
                    {/* Format Filter Group */}
                    <div className="flex h-8 items-center rounded-lg border border-[var(--app-border-muted)] bg-app-surface p-1">
                        <select
                            aria-label={t("library.formatFilterLabel")}
                            value={libraryFormat}
                            onChange={(e) => setLibraryFormat(readLibraryFormatFilter(e.target.value))}
                            className={cn(
                                "h-full bg-transparent text-[11px] font-medium focus:outline-none cursor-pointer px-1",
                                libraryFormat !== "all" ? "text-app-accent-strong" : "text-app-ink"
                            )}
                        >
                            <option value="all">{t("library.allFormats")}</option>
                            <option value="epub">{t("library.epub")}</option>
                            <option value="pdf">{t("library.pdf")}</option>
                            <option value="mobi">{t("library.mobi")}</option>
                        </select>
                    </div>

                    {/* Status Filter Group */}
                    <div className="flex h-8 items-center rounded-lg border border-[var(--app-border-muted)] bg-app-surface p-1">
                        <select
                            aria-label={t("library.statusFilterLabel")}
                            value={libraryStatus}
                            onChange={(e) => setLibraryStatus(readLibraryStatusFilter(e.target.value))}
                            className={cn(
                                "h-full bg-transparent text-[11px] font-medium focus:outline-none cursor-pointer px-1",
                                libraryStatus !== "all" ? "text-app-accent-strong" : "text-app-ink"
                            )}
                        >
                            <option value="all">{t("library.allStatus")}</option>
                            <option value="needs-metadata">{t("library.missingMetadata")}</option>
                            <option value="tagged">{t("library.tagged")}</option>
                            <option value="categorized">{t("library.categorized")}</option>
                        </select>
                    </div>
                </div>

                {/* Sort */}
                <div className="flex h-8 items-center gap-2 rounded-lg border border-[var(--app-border-muted)] bg-app-surface px-2">
                    <span className="text-[10px] font-semibold uppercase tracking-[0.2em] text-app-ink-muted hidden sm:inline-block">
                        {t("library.sort")}
                    </span>
                    <select
                        value={librarySort}
                        onChange={(event) => setLibrarySort(event.target.value as LibrarySort)}
                        className="h-7 bg-transparent text-[11px] text-app-ink focus:outline-none cursor-pointer min-w-[80px]"
                    >
                        <option value="default">{t("library.sortDefault")}</option>
                        <option value="title-asc">{t("library.sortTitleAsc")}</option>
                        <option value="title-desc">{t("library.sortTitleDesc")}</option>
                        <option value="author-asc">{t("library.sortAuthorAsc")}</option>
                        <option value="year-desc">{t("library.sortYearDesc")}</option>
                        <option value="year-asc">{t("library.sortYearAsc")}</option>
                        <option value="recent">{t("library.sortRecent")}</option>
                    </select>
                </div>

            </div>

            {tags.length > 0 && (
                <div className="flex items-center gap-1.5 ml-1 overflow-x-auto no-scrollbar py-1 px-1">
                    <span
                        className="text-[10px] uppercase font-bold tracking-wider text-app-ink-muted/50 select-none flex-none"
                        title={t("library.tagsMatchAllHint")}
                    >
                        {t("sidebar.tags")}
                    </span>
                    <span className="text-[10px] text-app-ink-muted/70 select-none flex-none">
                        {t("library.tagsMatchAll")}
                    </span>
                    <button
                        className={cn(
                            "flex h-6 items-center rounded-full border px-2.5 text-[10px] font-medium transition-colors flex-none",
                            selectedTagIds.length === 0
                                ? "border-app-ink/20 bg-app-ink/10 text-app-ink"
                                : "border-transparent text-app-ink-muted hover:bg-app-surface-hover"
                        )}
                        onClick={() => setSelectedTagIds([])}
                    >
                        {t("library.all")}
                    </button>
                    {tags.map((tag) => {
                        const active = selectedTagIds.includes(tag.id);
                        return (
                            <button
                                key={tag.id}
                                className={cn(
                                    "flex h-6 items-center rounded-full border text-[10px] font-medium px-2.5 transition-all flex-none",
                                    active
                                        ? getTagColorClass(tag.color)
                                        : "border-transparent bg-app-surface text-app-ink-muted hover:bg-app-surface-hover hover:text-app-ink"
                                )}
                                aria-pressed={active}
                                onClick={() => {
                                    setSelectedTagIds((prev) =>
                                        prev.includes(tag.id)
                                            ? prev.filter((id) => id !== tag.id)
                                            : [...prev, tag.id]
                                    );
                                }}
                            >
                                {tag.name}
                            </button>
                        );
                    })}
                </div>
            )}
        </div>
    );
}
