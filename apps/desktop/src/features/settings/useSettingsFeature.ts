import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from "react";

import type { ThemeMode } from "../../hooks/useTheme";
import { reportOperationOutcome, type OperationOutcome } from "../../operations/operation-feedback";
import type { OperationCoordinator } from "../../operations/useOperationCoordinator";
import { invoke, isTauri, open } from "../../platform/native";
import type { LibraryPreferencesStore } from "../../preferences/useLibraryPreferences";
import type {
  MetadataLookupSettings,
  MetadataSourceSetting,
} from "../../types/library";
import {
  DEFAULT_METADATA_SOURCES,
  METADATA_SOURCES_SAVED_MESSAGE,
  METADATA_SOURCES_SAVE_FAILED_MESSAGE,
  descriptionCleanupFailedMessage,
  descriptionCleanupMessage,
  setMetadataSourceEnabled,
  titleCleanupFailedMessage,
  titleCleanupMessage,
  type DescriptionCleanupResult,
  type TitleCleanupResult,
} from "./settings-model";

type LibraryMutationOptions<T> = {
  refreshCoverItemId?: string | null;
  refreshLibrary?: boolean | ((result: T) => boolean);
  refreshPendingChanges?: boolean | ((result: T) => boolean);
};

type RunLibraryMutationPipeline = <T>(
  mutation: () => Promise<T>,
  options?: LibraryMutationOptions<T>
) => Promise<{ result: T; pendingChangesCount: number }>;

type UseSettingsFeatureArgs = {
  operations: OperationCoordinator;
  /** Library preferences store; Settings owns the Library root. */
  preferences: LibraryPreferencesStore;
  /** App-wide theme, applied by the shell; Settings only edits it. */
  themeMode: ThemeMode;
  setThemeMode: Dispatch<SetStateAction<ThemeMode>>;
  /** Shell status line; receives the same outcome message as the operation panel. */
  reportStatus: (message: string | null) => void;
  runLibraryMutationPipeline: RunLibraryMutationPipeline;
};

export type SettingsFeatureState = {
  libraryRoot: string | null;
  themeMode: ThemeMode;
  metadataSources: MetadataSourceSetting[];
  metadataSourcesSaving: boolean;
  normalizingDescriptions: boolean;
  batchFixingTitles: boolean;
};

export type SettingsFeatureActions = {
  chooseLibraryRoot: () => Promise<void>;
  setThemeMode: (mode: ThemeMode) => void;
  setMetadataSourceEnabled: (id: string, enabled: boolean) => Promise<void>;
  normalizeDescriptions: () => Promise<void>;
  batchFixTitles: () => Promise<void>;
};

export type SettingsFeature = {
  state: SettingsFeatureState;
  actions: SettingsFeatureActions;
};

/**
 * Settings route state: metadata sources and the metadata cleanup runs.
 * Lives above the route so sources load once at startup, as before.
 */
export function useSettingsFeature({
  operations,
  preferences,
  themeMode,
  setThemeMode,
  reportStatus,
  runLibraryMutationPipeline,
}: UseSettingsFeatureArgs): SettingsFeature {
  const [metadataSources, setMetadataSources] =
    useState<MetadataSourceSetting[]>(DEFAULT_METADATA_SOURCES);
  const { libraryRoot, setLibraryRoot } = preferences;
  const { begin, complete, fail } = operations;
  const normalizingDescriptions = operations.isRunning("metadata", "normalize-descriptions");
  const batchFixingTitles = operations.isRunning("metadata", "batch-fix-titles");
  const metadataSourcesSaving = operations.isRunning("metadata", "save-sources");

  /** Settles the operation and shows the same message in the shell status line. */
  const settle = useCallback(
    (token: number, outcome: OperationOutcome) => {
      reportOperationOutcome({ complete, fail }, token, outcome, [reportStatus]);
    },
    [complete, fail, reportStatus]
  );

  const chooseLibraryRoot = useCallback(async () => {
    if (!isTauri()) return;
    const selection: string | string[] | null = await open({
      directory: true,
      multiple: false,
    });
    if (typeof selection !== "string") return;
    setLibraryRoot(selection);
  }, [setLibraryRoot]);

  const normalizeDescriptions = useCallback(async () => {
    if (!isTauri() || normalizingDescriptions) return;
    const token = begin("metadata", {
      task: "normalize-descriptions",
      label: "Cleaning descriptions",
      canCancel: false,
    });
    if (token === null) return;
    try {
      const { result } = await runLibraryMutationPipeline(
        () => invoke<DescriptionCleanupResult>("normalize_item_descriptions"),
        {
          refreshLibrary: (cleanupResult) => cleanupResult.itemsUpdated > 0,
          refreshPendingChanges: (cleanupResult) => cleanupResult.filesQueued > 0,
        }
      );
      settle(token, { ok: true, message: descriptionCleanupMessage(result) });
    } catch (error) {
      settle(token, { ok: false, message: descriptionCleanupFailedMessage(error) });
    }
  }, [begin, normalizingDescriptions, runLibraryMutationPipeline, settle]);

  const batchFixTitles = useCallback(async () => {
    if (!isTauri() || batchFixingTitles) return;
    const token = begin("metadata", {
      task: "batch-fix-titles",
      label: "Fixing titles",
      canCancel: false,
    });
    if (token === null) return;
    try {
      const { result } = await runLibraryMutationPipeline(
        () => invoke<TitleCleanupResult>("batch_cleanup_titles"),
        {
          refreshLibrary: (cleanupResult) => cleanupResult.itemsUpdated > 0,
          refreshPendingChanges: (cleanupResult) => cleanupResult.filesQueued > 0,
        }
      );
      settle(token, { ok: true, message: titleCleanupMessage(result) });
    } catch (error) {
      settle(token, { ok: false, message: titleCleanupFailedMessage(error) });
    }
  }, [batchFixingTitles, begin, runLibraryMutationPipeline, settle]);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    void invoke<MetadataLookupSettings>("get_metadata_lookup_settings")
      .then((settings) => {
        if (cancelled) return;
        if (Array.isArray(settings.sources) && settings.sources.length > 0) {
          setMetadataSources(settings.sources);
        }
      })
      .catch(() => {
        if (cancelled) return;
        setMetadataSources(DEFAULT_METADATA_SOURCES);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const persistMetadataSources = useCallback(
    async (sources: MetadataSourceSetting[]) => {
      if (!isTauri()) return;
      const token = begin("metadata", {
        task: "save-sources",
        label: "Saving metadata sources",
        canCancel: false,
      });
      if (token === null) return;
      try {
        await invoke("set_metadata_lookup_settings", {
          settings: { sources },
        });
        settle(token, { ok: true, message: METADATA_SOURCES_SAVED_MESSAGE });
      } catch {
        settle(token, { ok: false, message: METADATA_SOURCES_SAVE_FAILED_MESSAGE });
      }
    },
    [begin, settle]
  );

  const toggleMetadataSource = useCallback(
    async (id: string, enabled: boolean) => {
      if (operations.isBusy) return;
      setMetadataSources((current) => {
        const next = setMetadataSourceEnabled(current, id, enabled);
        void persistMetadataSources(next);
        return next;
      });
    },
    [operations.isBusy, persistMetadataSources]
  );

  return {
    state: {
      libraryRoot,
      themeMode,
      metadataSources,
      metadataSourcesSaving,
      normalizingDescriptions,
      batchFixingTitles,
    },
    actions: {
      chooseLibraryRoot,
      setThemeMode,
      setMetadataSourceEnabled: toggleMetadataSource,
      normalizeDescriptions,
      batchFixTitles,
    },
  };
}
