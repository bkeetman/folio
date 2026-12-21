import { Filter, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { ActiveLibraryFilter } from "../../features/library/active-filters";
import type { Tag } from "../../types/library";

type ActiveFilterRowProps = {
  filters: ActiveLibraryFilter[];
  resultCount: number;
  totalCount: number;
  tags: Tag[];
  onRemove: (filter: ActiveLibraryFilter) => void;
  onClearAll: () => void;
};

const STATUS_LABEL_KEYS = {
  "needs-metadata": "library.missingMetadata",
  tagged: "library.tagged",
  categorized: "library.categorized",
} as const;

export function ActiveFilterRow({
  filters,
  resultCount,
  totalCount,
  tags,
  onRemove,
  onClearAll,
}: ActiveFilterRowProps) {
  const { t } = useTranslation();
  if (filters.length === 0) return null;

  const describe = (filter: ActiveLibraryFilter): { prefix: string; label: string } => {
    switch (filter.kind) {
      case "query":
        return { prefix: t("library.searchPrefix"), label: `“${filter.value}”` };
      case "format":
        return { prefix: t("library.formatPrefix"), label: t(`library.${filter.value}`) };
      case "status":
        return { prefix: t("library.statusPrefix"), label: t(STATUS_LABEL_KEYS[filter.value]) };
      case "tag":
        return {
          prefix: t("library.tagPrefix"),
          label: tags.find((tag) => tag.id === filter.value)?.name ?? filter.value,
        };
      case "author":
        return { prefix: t("library.authorPrefix"), label: filter.value };
      case "series":
        return { prefix: t("library.seriesPrefix"), label: filter.value };
      case "category":
        return { prefix: t("library.categoryPrefix"), label: filter.value };
    }
  };

  return (
    <div
      className="flex items-center gap-2 rounded-lg border-[var(--app-accent)] border-opacity-20 bg-app-accent/5 px-3 py-2 mb-2"
      role="region"
      aria-label={t("library.activeFilters")}
    >
      <Filter size={14} className="flex-none text-app-accent" />
      <span className="flex-none text-xs font-medium text-app-ink" aria-live="polite">
        {t("library.resultCount", { count: resultCount, total: totalCount })}
      </span>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        {filters.map((filter) => {
          const { prefix, label } = describe(filter);
          return (
            <span
              key={`${filter.kind}:${filter.value}`}
              className="inline-flex items-center gap-1 rounded bg-app-surface/80 px-1.5 py-0.5 shadow-sm border-[var(--app-accent)] border-opacity-20 text-app-ink"
            >
              <span className="text-app-ink-muted">{prefix}</span> {label}
              <button
                type="button"
                className="ml-0.5 text-app-accent hover:text-app-accent-strong"
                aria-label={t("library.removeFilter", { filter: `${prefix} ${label}` })}
                onClick={() => onRemove(filter)}
              >
                <X size={12} />
              </button>
            </span>
          );
        })}
        <button
          type="button"
          className="ml-2 text-app-ink-muted hover:text-app-accent underline decoration-dotted underline-offset-2"
          onClick={onClearAll}
        >
          {t("library.clearAll")}
        </button>
      </div>
    </div>
  );
}
