import type { OrganizerSettings } from "../types/library";

/**
 * The persisted Library preferences: the Library root folder and the
 * Organizer's file mode and path template. Native stores all three in one
 * `organizer_settings` record, so exactly one module reads and writes that
 * record (`useLibraryPreferences`). Ownership of each value is documented in
 * `docs/preferences-ownership.md`.
 */
export type LibraryPreferences = {
  /** Owned by Settings (Library root). Read by Organizer, Import and Missing files. */
  libraryRoot: string | null;
  /** Owned by Organizer (operation mode). */
  organizeMode: string;
  /** Owned by Organizer (path template). Read by Import. */
  organizeTemplate: string;
};

export const DEFAULT_ORGANIZE_MODE = "copy";
export const DEFAULT_ORGANIZE_TEMPLATE = "{Author}/{Title} ({Year}) [{ISBN13}].{ext}";

export const DEFAULT_LIBRARY_PREFERENCES: LibraryPreferences = {
  libraryRoot: null,
  organizeMode: DEFAULT_ORGANIZE_MODE,
  organizeTemplate: DEFAULT_ORGANIZE_TEMPLATE,
};

/** Maps the native record onto preferences; an empty root means "not set". */
export function libraryPreferencesFromSettings(settings: OrganizerSettings): LibraryPreferences {
  return {
    libraryRoot: settings.libraryRoot || null,
    organizeMode: settings.mode,
    organizeTemplate: settings.template,
  };
}

/** Maps preferences back onto the native record written by `set_organizer_settings`. */
export function libraryPreferencesToSettings(preferences: LibraryPreferences): OrganizerSettings {
  return {
    libraryRoot: preferences.libraryRoot,
    mode: preferences.organizeMode,
    template: preferences.organizeTemplate,
  };
}
