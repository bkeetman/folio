import { deepEqual } from "node:assert/strict";
import { test } from "node:test";

import {
  DEFAULT_LIBRARY_PREFERENCES,
  libraryPreferencesFromSettings,
  libraryPreferencesToSettings,
} from "./library-preferences";

test("defaults match the native defaults for an empty organizer_settings record", () => {
  deepEqual(DEFAULT_LIBRARY_PREFERENCES, {
    libraryRoot: null,
    organizeMode: "copy",
    organizeTemplate: "{Author}/{Title} ({Year}) [{ISBN13}].{ext}",
  });
});

test("an empty stored root reads as not set", () => {
  deepEqual(
    libraryPreferencesFromSettings({ libraryRoot: "", mode: "move", template: "{Title}.{ext}" }),
    { libraryRoot: null, organizeMode: "move", organizeTemplate: "{Title}.{ext}" },
  );
});

test("preferences round-trip through the native record", () => {
  const settings = { libraryRoot: "/tmp/fixture-library", mode: "reference", template: "{Author}/{Title}.{ext}" };
  deepEqual(libraryPreferencesToSettings(libraryPreferencesFromSettings(settings)), settings);
});
