import { SleepScreens } from "./SleepScreens";
import { AlertTriangle, CheckCircle2, MonitorSmartphone, RefreshCw, X } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Button } from "../../components/ui/Button";
import type { LibraryItem } from "../../types/library";
import { EReaderView } from "./EReaderView";
import type { EreaderStatus } from "./ereader-model";
import { SyncConfirmDialog } from "./SyncConfirmDialog";
import type { EreaderFeature } from "./useEreaderFeature";

export type EreaderRouteProps = {
  feature: EreaderFeature;
  libraryItems: LibraryItem[];
  /** Shell navigation: open Changes filtered on this device. */
  onOpenChanges: (deviceId: string | null) => void;
};

type OutcomeBannerProps = {
  status: Extract<EreaderStatus, { kind: "success" | "failure" }>;
  onRetry: () => void;
  onDismiss: () => void;
};

function OutcomeBanner({ status, onRetry, onDismiss }: OutcomeBannerProps) {
  const { t } = useTranslation();
  const failed = status.kind === "failure";
  return (
    <div
      role={failed ? "alert" : "status"}
      className={`mx-4 mt-3 flex items-center gap-3 rounded-md border px-3 py-2 text-sm ${
        failed
          ? "border-red-200 bg-red-50 text-red-800"
          : "border-emerald-200 bg-emerald-50 text-emerald-800"
      }`}
    >
      {failed ? (
        <AlertTriangle className="h-4 w-4 shrink-0" />
      ) : (
        <CheckCircle2 className="h-4 w-4 shrink-0" />
      )}
      <span className="min-w-0 flex-1 truncate" title={failed ? status.message : status.summary}>
        {failed ? status.message : t("ereader.syncSucceeded", { summary: status.summary })}
      </span>
      {failed ? (
        <Button variant="outline" size="sm" onClick={onRetry} className="h-7 whitespace-nowrap">
          <RefreshCw className="mr-1.5 h-3.5 w-3.5" />
          {t("ereader.retry")}
        </Button>
      ) : null}
      <Button
        variant="ghost"
        size="sm"
        onClick={onDismiss}
        className="h-7 w-7 p-0"
        aria-label={t("ereader.dismiss")}
        title={t("ereader.dismiss")}
      >
        <X className="h-4 w-4" />
      </Button>
    </div>
  );
}

export function EreaderRoute({ feature, libraryItems, onOpenChanges }: EreaderRouteProps) {
  const { t } = useTranslation();
  const { state, status, selectedDevice, actions } = feature;

  if (status.kind === "unsupported") {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 p-8 text-center">
        <div className="flex h-16 w-16 items-center justify-center rounded-full bg-[var(--app-accent)]/10">
          <MonitorSmartphone className="h-8 w-8 text-[var(--app-accent)]" />
        </div>
        <h2 className="text-xl font-semibold">{t("ereader.unsupportedTitle")}</h2>
        <p className="max-w-md text-sm text-[var(--app-text-muted)]">
          {t("ereader.unsupportedHint")}
        </p>
      </div>
    );
  }

  const syncing = state.operation.kind === "syncing";
  const openChanges = () => {
    actions.closeSyncDialog();
    onOpenChanges(state.selectedDeviceId);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {status.kind === "success" || status.kind === "failure" ? (
        <OutcomeBanner
          status={status}
          onRetry={() => void actions.retry()}
          onDismiss={actions.dismissOutcome}
        />
      ) : null}
      <SleepScreens device={selectedDevice} />
      <div className="min-h-0 flex-1">
        <EReaderView
          devices={state.devices}
          selectedDeviceId={state.selectedDeviceId}
          setSelectedDeviceId={actions.selectDevice}
          ereaderBooks={state.books}
          syncQueue={state.queue}
          libraryItems={libraryItems}
          onAddDevice={actions.addDevice}
          onRemoveDevice={actions.removeDevice}
          onScanDevice={actions.scan}
          onQueueAdd={actions.queueAdd}
          onQueueRemove={actions.queueRemove}
          onQueueImport={actions.queueImport}
          onQueueUpdate={actions.queueUpdate}
          onExecuteSync={actions.openSyncDialog}
          onOpenChanges={openChanges}
          onRefreshDevices={actions.refreshDevices}
          scanning={status.kind === "scanning"}
          scanProgress={state.scanProgress}
          syncing={syncing}
          syncProgress={state.syncProgress}
        />
      </div>
      <SyncConfirmDialog
        open={state.syncDialogOpen}
        onClose={actions.closeSyncDialog}
        onConfirm={() => void actions.confirmSync()}
        onOpenChanges={openChanges}
        deviceName={selectedDevice?.name ?? "eReader"}
        queue={state.queue}
        libraryItems={libraryItems}
        syncing={syncing}
        syncProgress={state.syncProgress}
      />
    </div>
  );
}
