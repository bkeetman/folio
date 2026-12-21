import { Download } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge, Button } from "../components/ui";
import type { ActivityLogItem, OperationProgress, View } from "../types/library";

type TopToolbarProps = {
  view: View;
  checkForUpdates: (silent: boolean) => void;
  libraryReady: boolean;
  updateStatus: string | null;
  updateAvailable: boolean;
  updateVersion: string | null;
  scanStatus: string | null;
  operationProgress: OperationProgress | null;
  activityLog: ActivityLogItem[];
};

export function TopToolbar({
  view,
  checkForUpdates,
  libraryReady,
  updateStatus,
  updateAvailable,
  updateVersion,
  scanStatus,
  operationProgress,
  activityLog,
}: TopToolbarProps) {
  const { t } = useTranslation();
  const latestActivity = activityLog[0];
  const activityMessage = scanStatus ?? latestActivity?.message ?? t("topbar.noRecentActivity");
  const activityTime = latestActivity
    ? new Date(latestActivity.timestamp).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : null;
  const progressCurrent = operationProgress?.current ?? null;
  const progressTotal = operationProgress?.total ?? null;
  const progressPercent =
    progressCurrent !== null && progressTotal !== null && progressTotal > 0
      ? Math.min(100, Math.round((progressCurrent / progressTotal) * 100))
      : null;
  const viewCopy = (() => {
    if (
      view === "library" ||
      view === "library-books" ||
      view === "library-authors" ||
      view === "library-series" ||
      view === "library-categories"
    ) {
      return { title: t("topbar.views.library.title"), subtitle: t("topbar.views.library.subtitle") };
    }
    if (view === "tags") return { title: t("topbar.views.tags.title"), subtitle: t("topbar.views.tags.subtitle") };
    if (view === "inbox") return { title: t("topbar.views.inbox.title"), subtitle: t("topbar.views.inbox.subtitle") };
    if (view === "duplicates")
      return { title: t("topbar.views.duplicates.title"), subtitle: t("topbar.views.duplicates.subtitle") };
    if (view === "fix") return { title: t("topbar.views.fix.title"), subtitle: t("topbar.views.fix.subtitle") };
    if (view === "changes")
      return { title: t("topbar.views.changes.title"), subtitle: t("topbar.views.changes.subtitle") };
    if (view === "import")
      return { title: t("topbar.views.import.title"), subtitle: t("topbar.views.import.subtitle") };
    return { title: "", subtitle: "" };
  })();
  return (
    <>
      <header className="flex items-center justify-between gap-6 border-b border-[var(--app-border)] pb-3">
        <div className="space-y-1">
          <div className="text-lg font-semibold">{viewCopy.title}</div>
          <p className="text-[11px] text-[var(--app-ink-muted)]">{viewCopy.subtitle}</p>
        </div>

        <div className="flex flex-wrap items-center gap-3">
          <div className="flex items-center gap-3 rounded-full border border-[var(--app-border-soft)] bg-app-surface/50 px-4 py-1.5 shadow-sm flex-1 min-w-[320px]">
            <div className="text-[10px] font-semibold uppercase tracking-[0.16em] text-app-ink-muted">
              {t("topbar.activity")}
            </div>
            <div className="flex flex-1 items-center gap-3 min-w-0">
              <span className="truncate text-xs text-app-ink">{activityMessage}</span>
              {activityTime ? (
                <span className="text-[10px] tabular-nums text-app-ink-muted">{activityTime}</span>
              ) : null}
            </div>
            {operationProgress ? (
              <div className="flex items-center gap-2">
                <div className="h-1 w-32 overflow-hidden rounded-full bg-app-border/40">
                  <div
                    className="h-full rounded-full bg-app-accent transition-[width] duration-300 ease-out"
                    style={{ width: progressPercent ? `${progressPercent}%` : "10%" }}
                  />
                </div>
                <span className="text-[9px] tabular-nums text-app-ink-muted">
                  {progressCurrent}/{progressTotal || "?"}
                </span>
              </div>
            ) : null}
          </div>

          <div className="flex items-center gap-1 rounded-md border border-transparent bg-[var(--app-panel)] p-1">
            {updateAvailable ? (
              <Button variant="toolbar" size="sm" className="hover:bg-white" onClick={() => checkForUpdates(false)}>
                <Download size={14} />
                {t("topbar.updateApp")}{updateVersion ? ` v${updateVersion}` : ""}
              </Button>
            ) : null}
          </div>

        </div>

        {(view === "library" || view === "library-books") && !libraryReady ? <Badge variant="muted">{t("topbar.loading")}</Badge> : null}
      </header>
      {
        updateStatus ? (
          <div className="rounded-md bg-[rgba(207,217,210,0.35)] px-2 py-1 text-xs text-[var(--app-ink-muted)]" >
            {updateStatus}
          </div>
        ) : null
      }
    </>
  );
}
