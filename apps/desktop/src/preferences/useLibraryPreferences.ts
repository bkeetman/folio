import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";

import { invoke } from "../platform/native";
import type { OrganizerSettings } from "../types/library";
import {
  DEFAULT_ORGANIZE_MODE,
  DEFAULT_ORGANIZE_TEMPLATE,
  libraryPreferencesFromSettings,
  libraryPreferencesToSettings,
} from "./library-preferences";

/** Edits are written after this quiet period, so typing a template does not write per keystroke. */
const PERSIST_DEBOUNCE_MS = 400;

type UseLibraryPreferencesArgs = {
  isDesktop: boolean;
  /** Shell status line; used only to surface load/save failures. */
  reportStatus: (message: string | null) => void;
};

export type LibraryPreferencesStore = {
  libraryRoot: string | null;
  setLibraryRoot: Dispatch<SetStateAction<string | null>>;
  organizeMode: string;
  setOrganizeMode: Dispatch<SetStateAction<string>>;
  organizeTemplate: string;
  setOrganizeTemplate: Dispatch<SetStateAction<string>>;
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Single reader/writer of the native `organizer_settings` record. The shell
 * creates it once and hands each route only the slice it owns or reads.
 */
export function useLibraryPreferences({
  isDesktop,
  reportStatus,
}: UseLibraryPreferencesArgs): LibraryPreferencesStore {
  const [libraryRoot, setLibraryRoot] = useState<string | null>(null);
  const [organizeMode, setOrganizeMode] = useState(DEFAULT_ORGANIZE_MODE);
  const [organizeTemplate, setOrganizeTemplate] = useState(DEFAULT_ORGANIZE_TEMPLATE);
  const loaded = useRef(false);

  useEffect(() => {
    if (!isDesktop) return;
    invoke<OrganizerSettings>("get_organizer_settings")
      .then((settings) => {
        const preferences = libraryPreferencesFromSettings(settings);
        setOrganizeMode(preferences.organizeMode);
        setOrganizeTemplate(preferences.organizeTemplate);
        setLibraryRoot(preferences.libraryRoot);
      })
      .catch((error: unknown) => {
        reportStatus(`Could not load organizer settings: ${errorText(error)}`);
      })
      .finally(() => {
        loaded.current = true;
      });
  }, [isDesktop, reportStatus]);

  useEffect(() => {
    if (!isDesktop || !loaded.current) return;
    const timeout = window.setTimeout(() => {
      invoke("set_organizer_settings", {
        settings: libraryPreferencesToSettings({ libraryRoot, organizeMode, organizeTemplate }),
      }).catch((error: unknown) => {
        reportStatus(`Could not save organizer settings: ${errorText(error)}`);
      });
    }, PERSIST_DEBOUNCE_MS);
    return () => window.clearTimeout(timeout);
  }, [isDesktop, libraryRoot, organizeMode, organizeTemplate, reportStatus]);

  return {
    libraryRoot,
    setLibraryRoot,
    organizeMode,
    setOrganizeMode,
    organizeTemplate,
    setOrganizeTemplate,
  };
}
