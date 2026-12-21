# Preference ownership

Which module owns each preference shown in the Organizer and Settings routes (issue #11).
The owner is the only module that changes the value through its own UI. Other modules may
read it, or fill it in as a fallback where noted.

| Preference | Stored in | Owner (edits it) | Applied / persisted by | Read by |
| --- | --- | --- | --- | --- |
| Library root | native `organizer_settings.library_root` | Settings route (`features/settings`, Choose) | `preferences/useLibraryPreferences` | Organizer (plan), Import, Missing files (rescan). Organizer plan and Missing files rescan fill it in when it is empty and the user picks a folder. |
| Organizer mode | native `organizer_settings.mode` | Organizer route (`features/organizer`) | `preferences/useLibraryPreferences` | Organizer |
| Organizer path template | native `organizer_settings.template` | Organizer route (`features/organizer`) | `preferences/useLibraryPreferences` | Organizer, Import |
| Metadata sources | native metadata lookup settings (`get/set_metadata_lookup_settings`) | Settings route (`features/settings/useSettingsFeature`) | `useSettingsFeature` | Enrichment in native |
| Theme | `localStorage["folio.theme"]` | Settings route | `hooks/useTheme`, called by the app shell because the theme applies to every route from startup | Shell |
| Language | `localStorage["folio.language"]` | Settings route | `i18n.ts` (global i18next instance) | Every route |

Rules:

- Native keeps library root, mode and template in one `organizer_settings` record, so
  `useLibraryPreferences` is the only reader and writer of that record. The shell creates it
  once and hands each route only its slice: Organizer gets mode, template and the root; Settings
  gets the root; Import and Missing files get read-only values.
- Organizer state (plan, outcome status, last-run log) is owned by `useOrganizerFeature`.
  Settings state (metadata sources, cleanup runs) is owned by `useSettingsFeature`. Neither
  route reads the other's feature.
- Save and run feedback: every Organizer and Settings save or run outcome goes through
  `operations/operation-feedback.reportOperationOutcome`. It settles the operation (shown by
  the shell's operation status panel), and the same message goes to the shell status line and,
  for Organizer, the inline route status. Failures to load or save the `organizer_settings`
  record, which is written automatically, are reported on the status line.
