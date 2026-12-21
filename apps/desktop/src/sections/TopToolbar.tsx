import { Download } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge, Button } from "../components/ui";
import type { ActivityLogItem, OperationProgress, View } from "../types/library";
import { isLibraryBooksView, routeHeaderFor } from "./route-header";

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
  const header = routeHeaderFor(view);
  // One row at every window width: the title block takes the remaining space
  // and truncates; activity takes a fixed share of the row so routes never shift it; the
  // update button exists only when there is an update. DOM order equals
  // visual order (title, activity, update) so keyboard focus follows it.
  return (
    <>
      <header className="flex min-h-12 items-center gap-4 border-b border-[var(--app-border)] pb-3">
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex min-w-0 items-center gap-2">
            <h1 className="truncate text-lg font-semibold">{header ? t(header.titleKey) : null}</h1>
            {isLibraryBooksView(view) && !libraryReady ? <Badge variant="muted">{t("topbar.loading")}</Badge> : null}
          </div>
          {header ? (
            <p className="truncate text-[11px] text-[var(--app-ink-muted)]" title={t(header.subtitleKey)}>
              {t(header.subtitleKey)}
            </p>
          ) : null}
        </div>

        <div className="flex w-[min(26rem,45%)] flex-none items-center gap-2">
          <div
            className="flex min-w-0 flex-1 items-center gap-3 rounded-full border border-[var(--app-border-soft)] bg-app-surface/50 px-4 py-1.5 shadow-sm"
          >
            <div className="flex-none text-[10px] font-semibold uppercase tracking-[0.16em] text-app-ink-muted">
              {t("topbar.activity")}
            </div>
            <div className="flex min-w-0 flex-1 items-center gap-3">
              <span className="truncate text-xs text-app-ink">{activityMessage}</span>
              {activityTime ? (
                <span className="flex-none text-[10px] tabular-nums text-app-ink-muted">{activityTime}</span>
              ) : null}
            </div>
            {operationProgress ? (
              <div className="flex flex-none items-center gap-2">
                <div className="h-1 w-16 overflow-hidden rounded-full bg-app-border/40">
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

          {updateAvailable ? (
            <Button variant="toolbar" size="sm" className="hover:bg-white" onClick={() => checkForUpdates(false)}>
              <Download size={14} />
              {t("topbar.updateApp")}{updateVersion ? ` v${updateVersion}` : ""}
            </Button>
          ) : null}
        </div>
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
