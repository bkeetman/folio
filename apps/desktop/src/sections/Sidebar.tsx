import {
  AlertTriangle,
  BookOpen,
  Copy,
  FileClock,
  FolderInput,
  FolderOpen,
  HardDrive,
  ImageIcon,
  Library,
  Loader2,
  Shapes,
  Sparkles,
  Tag,
  User,
  Wrench
} from "lucide-react";
import type { Dispatch, ReactNode, SetStateAction } from "react";
import { useTranslation } from "react-i18next";
import { Panel, SidebarItem } from "../components/ui";
import {
  SIDEBAR_GROUPS,
  sidebarItemForView,
  type SidebarGroupId,
  type SidebarItemId,
} from "../features/sidebar/sidebar-nav";
import type {
  LibraryHealth,
  View
} from "../types/library";

type SidebarProps = {
  view: View;
  setView: Dispatch<SetStateAction<View>>;
  scanning: boolean;
  operationsBusy: boolean;
  handleScan: () => void;
  libraryHealth: LibraryHealth | null;
  pendingChangesCount: number;
  duplicateCount: number;
  missingFilesCount: number;
  fixActionCount: number;
  ereaderPendingCount: number;
  handleClearLibrary: () => void;
  appVersion: string | null;
  ereaderConnected: boolean;
  navigationPending: boolean;
  pendingView: View | null;
};

const GROUP_HEADING_CLASS =
  "px-2 pb-1.5 pt-2 text-[11px] font-semibold uppercase tracking-wide text-[var(--app-ink-muted)]";
const BADGE_CLASS =
  "min-w-[20px] px-1 text-center text-[11px] font-semibold tabular-nums text-[var(--app-accent-text)]";

function groupLabelKey(id: SidebarGroupId): string {
  const group = SIDEBAR_GROUPS.find((candidate) => candidate.id === id);
  if (!group) throw new Error(`Unknown sidebar group: ${id}`);
  return group.labelKey;
}

function CountBadge({ count }: { count: number }) {
  return count > 0 ? <span className={BADGE_CLASS}>{count}</span> : null;
}

export function Sidebar({
  view,
  setView,
  scanning,
  operationsBusy,
  handleScan,
  libraryHealth,
  pendingChangesCount,
  duplicateCount,
  missingFilesCount,
  fixActionCount,
  ereaderPendingCount,
  handleClearLibrary,
  appVersion,
  ereaderConnected,
  navigationPending,
  pendingView,
}: SidebarProps) {
  const { t } = useTranslation();
  // One current item: the pending target while a route transition runs, else the route's own item.
  const currentItem: SidebarItemId | null =
    navigationPending && pendingView ? sidebarItemForView(pendingView) : sidebarItemForView(view);
  const pendingItem: SidebarItemId | null =
    navigationPending && pendingView ? sidebarItemForView(pendingView) : null;
  const spinner = <Loader2 size={13} className="ml-auto shrink-0 animate-spin text-app-accent" />;
  const pendingIndicator = (id: SidebarItemId) => (pendingItem === id ? spinner : null);

  const navItem = (id: SidebarItemId, target: View, icon: ReactNode, label: string, extra?: ReactNode) => (
    <SidebarItem
      key={id}
      data-sidebar-item={id}
      active={currentItem === id}
      onClick={() => setView(target)}
    >
      {icon}
      {extra === undefined ? (
        <span className="min-w-0 truncate" title={label}>{label}</span>
      ) : (
        <span className="flex min-w-0 flex-1 items-center justify-between gap-2">
          <span className="min-w-0 truncate" title={label}>{label}</span>
          {extra}
        </span>
      )}
      {pendingIndicator(id)}
    </SidebarItem>
  );

  return (
    <aside className="flex h-screen min-h-0 flex-col overflow-hidden border-r border-app-border bg-app-surface shadow-xl">
      <div className="flex-none flex items-center gap-3 border-b border-app-border px-4 py-5 bg-app-surface/50 backdrop-blur-md">
        <img src="/folio-icon.png" alt="Folio" className="h-10 w-10 drop-shadow-sm" />
        <div className="flex flex-col justify-center">
          <span className="text-lg font-bold tracking-tight text-app-ink leading-none">Folio</span>
          <div className="flex items-center gap-1.5 mt-1">
            <span className="text-[10px] font-medium text-app-ink-muted uppercase tracking-wider">
              {t("sidebar.calmLibrary")}
            </span>
            {appVersion && (
              <span className="rounded-full bg-app-border-soft px-1.5 py-0.5 text-[9px] font-bold text-app-ink-muted/80 ring-1 ring-white/5">
                v{appVersion}
              </span>
            )}
          </div>
        </div>
      </div>

      <div
        data-sidebar-scroll
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 py-2 [scrollbar-width:thin]"
      >
        <nav aria-labelledby="sidebar-group-library" className="mb-4 flex flex-col gap-0.5">
          <h2 id="sidebar-group-library" className={GROUP_HEADING_CLASS}>
            {t(groupLabelKey("library"))}
          </h2>
          {navItem("books", "library-books", <BookOpen size={16} />, t("sidebar.books"))}
          {navItem("authors", "library-authors", <User size={16} />, t("sidebar.authors"))}
          {navItem("series", "library-series", <Library size={16} />, t("sidebar.series"))}
          {navItem("categories", "library-categories", <Shapes size={16} />, t("sidebar.categories"))}
          {navItem("tags", "tags", <Tag size={16} />, t("sidebar.tags"))}
          <SidebarItem
            data-sidebar-item="ereader"
            active={currentItem === "ereader"}
            onClick={() => setView("ereader")}
          >
            <HardDrive size={16} />
            <span className="flex min-w-0 flex-1 items-center justify-between gap-2">
              <span className="flex min-w-0 items-center gap-1.5">
                {t("sidebar.ereader")}
                <span
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${ereaderConnected ? "bg-emerald-600" : "bg-[var(--app-ink-muted)]"}`}
                  title={ereaderConnected ? t("sidebar.deviceConnected") : t("sidebar.noDeviceConnected")}
                />
              </span>
              <CountBadge count={ereaderPendingCount} />
            </span>
            {pendingIndicator("ereader")}
          </SidebarItem>
        </nav>

        <nav aria-labelledby="sidebar-group-tools" className="mb-4 flex flex-col gap-0.5">
          <h2 id="sidebar-group-tools" className={GROUP_HEADING_CLASS}>
            {t(groupLabelKey("tools"))}
          </h2>
          <SidebarItem
            data-sidebar-item="add-books"
            active={currentItem === "add-books"}
            onClick={handleScan}
            disabled={operationsBusy}
          >
            <FolderOpen size={16} />
            <span className="min-w-0 truncate" title={t("sidebar.addBooks")}>{t("sidebar.addBooks")}</span>
            {scanning ? spinner : pendingIndicator("add-books")}
          </SidebarItem>
          {navItem("duplicates", "duplicates", <Copy size={16} />, t("sidebar.duplicates"), <CountBadge count={duplicateCount} />)}
          {navItem("missing-files", "missing-files", <HardDrive size={16} />, t("sidebar.missingFiles"), <CountBadge count={missingFilesCount} />)}
          {navItem("fix", "fix", <Sparkles size={16} />, t("sidebar.fixMetadata"), <CountBadge count={fixActionCount} />)}
          {navItem("changes", "changes", <FileClock size={16} />, t("sidebar.changes"), <CountBadge count={pendingChangesCount} />)}
          {navItem("organizer", "organize", <FolderInput size={16} />, t("sidebar.organizer"))}
        </nav>

        <Panel title={t("sidebar.libraryHealth")}>
          <div className="pt-2">
            <div className="mb-2 flex items-baseline justify-between">
              <span className="text-[11px] font-medium text-app-ink-muted">
                {t("sidebar.healthScore")}
              </span>
              <span className="text-lg font-bold text-app-ink">
                {libraryHealth
                  ? `${Math.round(
                    (libraryHealth.complete / Math.max(1, libraryHealth.total)) * 100
                  )}%`
                  : "—"}
              </span>
            </div>

            {/* Progress Bar */}
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--app-border-muted)] mb-4 ring-1 ring-white/5">
              <div
                className="h-full bg-gradient-to-r from-app-accent to-app-accent-strong transition-all duration-700 ease-out shadow-[0_0_8px_rgba(234,88,12,0.3)]"
                style={{
                  width: libraryHealth
                    ? `${(libraryHealth.complete / Math.max(1, libraryHealth.total)) * 100}%`
                    : "0%",
                }}
              />
            </div>

            <div className="mb-3 flex items-center justify-between rounded-md border border-[var(--app-border-soft)] bg-app-bg/40 px-2.5 py-1.5">
              <span className="text-[10px] font-semibold uppercase tracking-[0.12em] text-app-ink-muted">
                {t("sidebar.totalBooks")}
              </span>
              <span className="text-sm font-bold text-app-ink">
                {libraryHealth ? libraryHealth.total : "—"}
              </span>
            </div>

            <div className="grid grid-cols-3 gap-1">
              <div className="flex flex-col items-center justify-center rounded-lg py-2 hover:bg-app-surface-hover transition-colors">
                <span className="text-app-ink-muted mb-1">
                  <Wrench size={12} strokeWidth={2.5} />
                </span>
                <span className="text-sm font-bold text-app-ink leading-none">
                  {libraryHealth ? libraryHealth.missing_isbn : "—"}
                </span>
                <span className="mt-1 text-[7px] font-bold text-app-ink-muted/80 uppercase tracking-tight text-center px-1">
                  {t("sidebar.noIsbn")}
                </span>
              </div>
              <div className="flex flex-col items-center justify-center rounded-lg py-2 hover:bg-app-surface-hover transition-colors border-x border-[var(--app-border-muted)]">
                <span className="text-app-ink-muted mb-1">
                  <ImageIcon size={12} strokeWidth={2.5} />
                </span>
                <span className="text-sm font-bold text-app-ink leading-none">
                  {libraryHealth ? libraryHealth.missing_cover : "—"}
                </span>
                <span className="mt-1 text-[7px] font-bold text-app-ink-muted/80 uppercase tracking-tight text-center px-1">
                  {t("sidebar.noCover")}
                </span>
              </div>
              <div className="flex flex-col items-center justify-center rounded-lg py-2 hover:bg-app-surface-hover transition-colors">
                <span className="text-app-ink-muted mb-1">
                  <Copy size={12} strokeWidth={2.5} />
                </span>
                <span className="text-sm font-bold text-app-ink leading-none">
                  {libraryHealth ? libraryHealth.duplicates : "—"}
                </span>
                <span className="mt-1 text-[7px] font-bold text-app-ink-muted/80 uppercase tracking-tight text-center px-1">
                  {t("sidebar.dupes")}
                </span>
              </div>
            </div>
          </div>
        </Panel>

      </div>

      <nav
        aria-label={t(groupLabelKey("settings"))}
        className="flex flex-none flex-col gap-0.5 border-t border-app-border px-3 py-2"
      >
        {navItem("settings", "settings", <Wrench size={16} />, t("sidebar.settings"))}
        <SidebarItem
          data-sidebar-item="clear-library"
          onClick={handleClearLibrary}
          disabled={operationsBusy}
          className="text-[var(--app-danger)]"
        >
          <AlertTriangle size={16} />
          <span className="flex min-w-0 flex-col">
            <span className="truncate" title={t("sidebar.clearLibraryData")}>{t("sidebar.clearLibraryData")}</span>
            <span className="truncate text-[10px] font-normal">
              {t("sidebar.deletesAllItems")}
            </span>
          </span>
        </SidebarItem>
      </nav>
    </aside>
  );
}
