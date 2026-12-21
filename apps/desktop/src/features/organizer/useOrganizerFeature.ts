import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from "react";

import { reportOperationOutcome, type OperationOutcome } from "../../operations/operation-feedback";
import type { OperationCoordinator } from "../../operations/useOperationCoordinator";
import { invoke, isTauri, listen, open } from "../../platform/native";
import type { LibraryPreferencesStore } from "../../preferences/useLibraryPreferences";
import type {
  OperationProgress,
  OperationStats,
  OrganizerLog,
  OrganizePlan,
} from "../../types/library";
import {
  ORGANIZER_DESKTOP_ONLY_MESSAGE,
  organizeCompleteMessage,
  organizePlanFailedMessage,
  organizePlanMessage,
  organizeQueuedMessage,
  organizeQueueFailedMessage,
} from "./organizer-model";

type UseOrganizerFeatureArgs = {
  isDesktop: boolean;
  operations: OperationCoordinator;
  /** Library preferences store; Organizer owns mode and template and reads the root. */
  preferences: LibraryPreferencesStore;
  /** Shell status line; receives the same outcome message as the operation panel. */
  reportStatus: (message: string | null) => void;
};

export type OrganizerFeatureState = {
  mode: string;
  libraryRoot: string | null;
  template: string;
  plan: OrganizePlan | null;
  /** Latest outcome message, also shown inline on the route. */
  status: string | null;
  progress: OperationProgress | null;
  organizing: boolean;
  log: OrganizerLog | null;
};

export type OrganizerFeatureActions = {
  setMode: Dispatch<SetStateAction<string>>;
  setTemplate: Dispatch<SetStateAction<string>>;
  planOrganize: () => Promise<OrganizePlan | null>;
  applyOrganize: () => Promise<void>;
};

export type OrganizerFeature = {
  state: OrganizerFeatureState;
  actions: OrganizerFeatureActions;
};

/**
 * Organizer route state: the current plan, outcome status and last-run log.
 * Lives above the route so a plan survives navigation and the completion
 * listener runs while another route is shown.
 */
export function useOrganizerFeature({
  isDesktop,
  operations,
  preferences,
  reportStatus,
}: UseOrganizerFeatureArgs): OrganizerFeature {
  const [plan, setPlan] = useState<OrganizePlan | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [log, setLog] = useState<OrganizerLog | null>(null);
  const {
    libraryRoot,
    setLibraryRoot,
    organizeMode,
    setOrganizeMode,
    organizeTemplate,
    setOrganizeTemplate,
  } = preferences;
  const { begin, complete, fail, getActiveToken, update } = operations;
  const organizing = operations.isRunning("organize");
  const progress = organizing &&
    (operations.state.status === "running" || operations.state.status === "cancelling")
    ? operations.state.progress
    : null;

  /** Settles the operation and shows the same message inline and in the shell status line. */
  const settle = useCallback(
    (token: number | null, outcome: OperationOutcome) => {
      reportOperationOutcome({ complete, fail }, token, outcome, [setStatus, reportStatus]);
    },
    [complete, fail, reportStatus]
  );

  useEffect(() => {
    if (!isDesktop) return;
    let unlistenProgress: (() => void) | undefined;
    let unlistenComplete: (() => void) | undefined;

    listen<OperationProgress>("organize-progress", (event) => {
      const token = getActiveToken("organize");
      if (token !== null) update(token, event.payload);
    }).then((stop) => {
      unlistenProgress = stop;
    });

    listen<OperationStats>("organize-complete", async (event) => {
      settle(getActiveToken("organize"), {
        ok: true,
        message: organizeCompleteMessage(event.payload),
      });
      try {
        const latest = await invoke<OrganizerLog | null>("get_latest_organizer_log");
        setLog(latest);
      } catch {
        // The last-run panel keeps the previous log; the outcome was reported above.
      }
      if (libraryRoot) {
        try {
          const refreshed = await invoke<OrganizePlan>("plan_organize", {
            mode: organizeMode,
            libraryRoot,
            template: organizeTemplate,
          });
          setPlan(refreshed);
          setStatus(organizePlanMessage(refreshed));
        } catch {
          // The previous plan stays visible; the user can generate a new preview.
        }
      }
    }).then((stop) => {
      unlistenComplete = stop;
    });

    return () => {
      if (unlistenProgress) unlistenProgress();
      if (unlistenComplete) unlistenComplete();
    };
  }, [getActiveToken, isDesktop, libraryRoot, organizeMode, organizeTemplate, settle, update]);

  useEffect(() => {
    if (!isDesktop) return;
    invoke<OrganizerLog | null>("get_latest_organizer_log")
      .then((latest) => setLog(latest))
      .catch(() => {
        // No last-run panel when the log cannot be read.
      });
  }, [isDesktop]);

  const planOrganize = useCallback(async () => {
    if (!isTauri()) {
      setStatus(ORGANIZER_DESKTOP_ONLY_MESSAGE);
      return null;
    }
    let operationToken: number | null = null;
    try {
      let selection = libraryRoot;
      if (!selection) {
        const picked = await open({ directory: true, multiple: false });
        if (typeof picked !== "string") return null;
        selection = picked;
        setLibraryRoot(picked);
      }
      operationToken = begin("organize", { label: "Preparing organize plan", canCancel: false });
      if (operationToken === null) return null;
      const prepared = await invoke<OrganizePlan>("plan_organize", {
        mode: organizeMode,
        libraryRoot: selection,
        template: organizeTemplate,
      });
      setPlan(prepared);
      settle(operationToken, { ok: true, message: organizePlanMessage(prepared) });
      return prepared;
    } catch (error) {
      settle(operationToken, { ok: false, message: organizePlanFailedMessage(error) });
      return null;
    }
  }, [begin, libraryRoot, organizeMode, organizeTemplate, setLibraryRoot, settle]);

  const applyOrganize = useCallback(async () => {
    if (!plan || !isTauri()) return;
    const token = begin("organize", { label: "Queueing organize changes", canCancel: false });
    if (token === null) return;
    try {
      const created = await invoke<number>("generate_pending_changes_from_organize", { plan });
      settle(token, { ok: true, message: organizeQueuedMessage(created) });
    } catch (error) {
      console.error("Organize error:", error);
      settle(token, { ok: false, message: organizeQueueFailedMessage(error) });
    }
  }, [begin, plan, settle]);

  return {
    state: {
      mode: organizeMode,
      libraryRoot,
      template: organizeTemplate,
      plan,
      status,
      progress,
      organizing,
      log,
    },
    actions: {
      setMode: setOrganizeMode,
      setTemplate: setOrganizeTemplate,
      planOrganize,
      applyOrganize,
    },
  };
}
