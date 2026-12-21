import { deepEqual, doesNotMatch, equal, match } from "node:assert/strict";
import { before, test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { i18n } from "../../i18n";
import {
  DEFAULT_METADATA_SOURCES,
  descriptionCleanupFailedMessage,
  descriptionCleanupMessage,
  isICloudPath,
  setMetadataSourceEnabled,
  titleCleanupFailedMessage,
  titleCleanupMessage,
} from "./settings-model";
import { SettingsRoute } from "./SettingsRoute";
import type {
  SettingsFeature,
  SettingsFeatureActions,
  SettingsFeatureState,
} from "./useSettingsFeature";

const actions: SettingsFeatureActions = {
  chooseLibraryRoot: async () => undefined,
  setThemeMode: () => undefined,
  setMetadataSourceEnabled: async () => undefined,
  normalizeDescriptions: async () => undefined,
  batchFixTitles: async () => undefined,
};

const baseState: SettingsFeatureState = {
  libraryRoot: "/tmp/fixture-library",
  themeMode: "dark",
  metadataSources: DEFAULT_METADATA_SOURCES,
  metadataSourcesSaving: false,
  normalizingDescriptions: false,
  batchFixingTitles: false,
};

function render(state: Partial<SettingsFeatureState> = {}): string {
  const feature: SettingsFeature = { state: { ...baseState, ...state }, actions };
  return renderToStaticMarkup(createElement(SettingsRoute, { feature }));
}

const t = (key: string) => i18n.t(key);
const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

before(async () => {
  await i18n.changeLanguage("en");
});

test("renders from its own feature without the shell", () => {
  const html = render();
  // The title lives in the top toolbar (sections/route-header.ts), not in the route.
  doesNotMatch(html, /<h1/);
  match(html, /value="\/tmp\/fixture-library"/);
  match(html, /<option value="dark" selected="">/);
  for (const source of DEFAULT_METADATA_SOURCES) {
    match(html, new RegExp(escape(source.label)));
  }
  doesNotMatch(html, new RegExp(escape(t("settings.icloudDetected"))));
});

test("an iCloud Drive Library root shows the sync warning", () => {
  const html = render({
    libraryRoot: "/Users/reader/Library/Mobile Documents/com~apple~CloudDocs/Books",
  });
  match(html, new RegExp(escape(t("settings.icloudDetected"))));
});

test("saving metadata sources disables every source toggle", () => {
  const checkboxes = (html: string) => html.match(/<input type="checkbox"[^>]*>/g) ?? [];
  const idle = checkboxes(render());
  equal(idle.length, DEFAULT_METADATA_SOURCES.length);
  equal(idle.filter((input) => input.includes("disabled")).length, 0);
  const saving = checkboxes(render({ metadataSourcesSaving: true }));
  equal(saving.filter((input) => input.includes("disabled")).length, DEFAULT_METADATA_SOURCES.length);
});

test("running cleanups show their in-flight labels", () => {
  const html = render({ normalizingDescriptions: true, batchFixingTitles: true });
  match(html, new RegExp(escape(t("settings.cleaning"))));
  match(html, new RegExp(escape(t("settings.fixing"))));
  doesNotMatch(html, new RegExp(escape(t("settings.cleanDescriptions"))));
});

test("model helpers", () => {
  equal(isICloudPath(null), false);
  equal(isICloudPath("/tmp/books"), false);
  equal(isICloudPath("/x/com~apple~CloudDocs/books"), true);
  const toggled = setMetadataSourceEnabled(DEFAULT_METADATA_SOURCES, "isfdb", true);
  equal(toggled.find((source) => source.id === "isfdb")?.enabled, true);
  equal(DEFAULT_METADATA_SOURCES.find((source) => source.id === "isfdb")?.enabled, false);
});

test("cleanup outcome messages are the single text for panel and status line", () => {
  deepEqual(
    [
      descriptionCleanupMessage({ itemsUpdated: 0, filesQueued: 0 }),
      descriptionCleanupMessage({ itemsUpdated: 2, filesQueued: 0 }),
      descriptionCleanupMessage({ itemsUpdated: 2, filesQueued: 1 }),
    ],
    [
      "Descriptions were already clean.",
      "Updated descriptions for 2 books.",
      "Updated descriptions for 2 books. 1 EPUB update(s) queued in Changes.",
    ],
  );
  const counts = {
    itemsUpdated: 4,
    titlesCleaned: 1,
    yearsInferred: 2,
    authorsInferred: 3,
    isbnsNormalized: 4,
    isbnsRemoved: 5,
  };
  equal(titleCleanupMessage({ ...counts, itemsUpdated: 0, filesQueued: 0 }), "No titles needed batch cleanup.");
  equal(
    titleCleanupMessage({ ...counts, filesQueued: 2 }),
    "Updated 4 books (1 titles, 2 years, 3 authors, 4 ISBN normalized, 5 ISBN removed). 2 EPUB update(s) queued in Changes.",
  );
  equal(
    titleCleanupMessage({ ...counts, filesQueued: 0 }),
    "Updated 4 books (1 titles, 2 years, 3 authors, 4 ISBN normalized, 5 ISBN removed).",
  );
  equal(descriptionCleanupFailedMessage(new Error("locked")), "Could not clean descriptions: locked");
  equal(titleCleanupFailedMessage("locked"), "Could not batch-fix titles: locked");
});
