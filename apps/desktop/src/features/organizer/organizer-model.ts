import type { OperationProgress, OperationStats, OrganizePlan } from "../../types/library";

/** Plan entries that would change a file; `skip` entries are already in place. */
export function actionableOrganizeEntries(plan: OrganizePlan | null): OrganizePlan["entries"] {
  return plan ? plan.entries.filter((entry) => entry.action !== "skip") : [];
}

export function organizeProgressPercent(progress: OperationProgress | null): number {
  return progress && progress.total > 0
    ? Math.min(100, Math.round((progress.current / progress.total) * 100))
    : 0;
}

export function organizePlanMessage(plan: OrganizePlan): string {
  const actionable = actionableOrganizeEntries(plan).length;
  return actionable > 0
    ? `Prepared ${actionable} actions.`
    : "No changes needed based on current settings.";
}

export function organizeQueuedMessage(created: number): string {
  return created > 0
    ? `Queued ${created} organize changes for review.`
    : "No organize changes to queue.";
}

export function organizeCompleteMessage(stats: OperationStats): string {
  return `Organizer complete: ${stats.processed} applied, ${stats.errors} errors.`;
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function organizePlanFailedMessage(error: unknown): string {
  return `Could not prepare organize plan: ${errorText(error)}`;
}

export function organizeQueueFailedMessage(error: unknown): string {
  return `Could not queue organize changes: ${errorText(error)}`;
}

export const ORGANIZER_DESKTOP_ONLY_MESSAGE = "Organizer requires the Tauri desktop runtime.";
