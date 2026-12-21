import { deepEqual, doesNotMatch, equal, match, notEqual, ok } from "node:assert/strict";
import { before, test } from "node:test";
import { createElement, createRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { LibraryToolbar } from "../components/library/LibraryToolbar";
import { i18n } from "../i18n";
import { deTranslation } from "../locales/de";
import { enTranslation } from "../locales/en";
import { esTranslation } from "../locales/es";
import { frTranslation } from "../locales/fr";
import { itTranslation } from "../locales/it";
import { nlTranslation } from "../locales/nl";
import { plTranslation } from "../locales/pl";
import { ptTranslation } from "../locales/pt";
import type { View } from "../types/library";
import { MissingFilesView } from "./MissingFilesView";
import { isLibraryBooksView, routeHeaderFor } from "./route-header";
import { TopToolbar } from "./TopToolbar";

/**
 * Issue #17: the toolbar is route-aware. Every route has a title in the top
 * toolbar, the Books search and Covers/Details controls exist only on the
 * Books route, and DOM order equals visual order so keyboard focus follows it.
 */

// A Record over View fails to compile when a route is added without listing it here.
const ROUTES: Record<View, true> = {
  library: true,
  "library-books": true,
  "library-authors": true,
  "library-series": true,
  "library-categories": true,
  inbox: true,
  duplicates: true,
  fix: true,
  changes: true,
  tags: true,
  ereader: true,
  organize: true,
  "missing-files": true,
  settings: true,
  edit: true,
  import: true,
};
const ALL_VIEWS = Object.keys(ROUTES) as View[];
// Book edit has its own header (Back, Save, Cancel); the shell hides the top toolbar there.
const TOOLBAR_VIEWS = ALL_VIEWS.filter((view) => view !== "edit");

const locales = {
  en: enTranslation,
  nl: nlTranslation,
  de: deTranslation,
  fr: frTranslation,
  es: esTranslation,
  it: itTranslation,
  pt: ptTranslation,
  pl: plTranslation,
} as const;

function lookup(tree: unknown, path: string): unknown {
  return path
    .split(".")
    .reduce<unknown>(
      (node, key) => (node && typeof node === "object" ? (node as Record<string, unknown>)[key] : undefined),
      tree,
    );
}

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

function renderTopToolbar(view: View, overrides: { updateAvailable?: boolean; libraryReady?: boolean } = {}) {
  return renderToStaticMarkup(
    createElement(TopToolbar, {
      view,
      checkForUpdates: () => undefined,
      libraryReady: overrides.libraryReady ?? true,
      updateStatus: null,
      updateAvailable: overrides.updateAvailable ?? false,
      updateVersion: overrides.updateAvailable ? "9.9.9" : null,
      scanStatus: null,
      operationProgress: null,
      activityLog: [],
    }),
  );
}

function renderLibraryToolbar() {
  return renderToStaticMarkup(
    createElement(LibraryToolbar, {
      query: "",
      setQuery: () => undefined,
      libraryFormat: "all",
      setLibraryFormat: () => undefined,
      libraryStatus: "all",
      setLibraryStatus: () => undefined,
      librarySort: "default",
      setLibrarySort: () => undefined,
      tags: [],
      selectedTagIds: [],
      setSelectedTagIds: () => undefined,
      batchPanelOpen: false,
      batchPanelLocked: false,
      batchTriggerRef: createRef<HTMLButtonElement>(),
      onToggleBatchPanel: () => undefined,
      selectedBatchCount: 0,
      grid: true,
      setGrid: () => undefined,
      savedViewsMenu: createElement("button", { type: "button", "data-testid": "views" }, "Views"),
    }),
  );
}

/** Focusable elements in document (= tab) order, as short labels. */
function focusOrder(html: string): string[] {
  const focusable = /<(button|input|select|a)\b([^>]*)>/g;
  return [...html.matchAll(focusable)].map(([, tag, attrs]) => {
    const label = /(?:aria-label|title|data-testid)="([^"]*)"/.exec(attrs);
    return `${tag}:${label ? label[1] : ""}`;
  });
}

/** Utility classes that make visual order differ from DOM order. */
const REORDERING = /\b(order-[\w-]+|flex-row-reverse|flex-col-reverse|-?tabindex="[1-9])/;

before(async () => {
  await i18n.changeLanguage("en");
});

test("every route except book edit has a title and subtitle key", () => {
  for (const view of ALL_VIEWS) {
    const header = routeHeaderFor(view);
    if (view === "edit") {
      equal(header, null);
      continue;
    }
    ok(header, `${view} has no header`);
  }
});

test("every route title and subtitle resolves to text in all 8 locales", () => {
  for (const view of TOOLBAR_VIEWS) {
    const header = routeHeaderFor(view);
    ok(header);
    for (const [locale, tree] of Object.entries(locales)) {
      for (const key of [header.titleKey, header.subtitleKey]) {
        const value = lookup(tree, key);
        equal(typeof value, "string", `${locale}: ${key} for ${view}`);
        notEqual(value, "", `${locale}: ${key} for ${view} is empty`);
      }
    }
  }
});

test("Authors, Series and Categories are titled as themselves, not as the Books library", () => {
  const titles = ["library-books", "library-authors", "library-series", "library-categories"].map(
    (view) => routeHeaderFor(view as View)?.titleKey,
  );
  equal(new Set(titles).size, titles.length);
});

test("the top toolbar renders the route title as the page heading for every route", () => {
  for (const view of TOOLBAR_VIEWS) {
    const header = routeHeaderFor(view);
    ok(header);
    const html = renderTopToolbar(view);
    const title = i18n.t(header.titleKey);
    match(html, new RegExp(`<h1[^>]*>${escape(title)}</h1>`), `${view} title`);
    match(html, new RegExp(escape(i18n.t(header.subtitleKey))), `${view} subtitle`);
  }
});

test("the top toolbar never carries Books search or Covers/Details controls", () => {
  for (const view of TOOLBAR_VIEWS) {
    const html = renderTopToolbar(view);
    doesNotMatch(html, /<input/, `${view} has a search field in the top toolbar`);
    doesNotMatch(html, new RegExp(escape(i18n.t("library.gridView"))), `${view} grid toggle`);
    doesNotMatch(html, new RegExp(escape(i18n.t("library.listView"))), `${view} list toggle`);
  }
});

test("only the Books route shows the Books workspace controls", () => {
  deepEqual(
    ALL_VIEWS.filter(isLibraryBooksView),
    ["library", "library-books"],
  );
  const html = renderLibraryToolbar();
  match(html, new RegExp(`aria-label="${escape(i18n.t("library.searchFieldsHint"))}"`));
  match(html, new RegExp(`title="${escape(i18n.t("library.gridView"))}"`));
  match(html, new RegExp(`title="${escape(i18n.t("library.listView"))}"`));
});

test("the top toolbar has no empty action group and shows Update only when there is one", () => {
  const idle = renderTopToolbar("library-books");
  equal(focusOrder(idle).length, 0);
  doesNotMatch(idle, new RegExp(escape(i18n.t("topbar.updateApp"))));
  const withUpdate = renderTopToolbar("settings", { updateAvailable: true });
  deepEqual(focusOrder(withUpdate), ["button:"]);
  match(withUpdate, /Update App v9\.9\.9/);
});

test("top toolbar DOM order is title, activity, update", () => {
  const html = renderTopToolbar("changes", { updateAvailable: true });
  const title = html.indexOf("<h1");
  const activity = html.indexOf(i18n.t("topbar.activity"));
  const update = html.indexOf(i18n.t("topbar.updateApp"));
  ok(title >= 0 && title < activity && activity < update, `order ${title} ${activity} ${update}`);
  doesNotMatch(html, REORDERING);
});

test("the Books loading badge sits next to the title, inside the header", () => {
  const html = renderTopToolbar("library-books", { libraryReady: false });
  const title = html.indexOf("</h1>");
  const badge = html.indexOf(i18n.t("topbar.loading"));
  const activity = html.indexOf(i18n.t("topbar.activity"));
  ok(title < badge && badge < activity && html.indexOf("</header>") > badge);
});

test("Books toolbar focus order follows its two visual rows", () => {
  const html = renderLibraryToolbar();
  deepEqual(focusOrder(html), [
    `input:${i18n.t("library.searchFieldsHint")}`,
    "button:views",
    "button:",
    `button:${i18n.t("library.gridView")}`,
    `button:${i18n.t("library.listView")}`,
    `select:${i18n.t("library.formatFilterLabel")}`,
    `select:${i18n.t("library.statusFilterLabel")}`,
    "select:",
  ]);
  ok(html.indexOf(i18n.t("library.batchEdit")) > html.indexOf('data-testid="views"'));
  doesNotMatch(html, REORDERING);
});

test("Missing Files keeps its actions next to its content and leaves the title to the toolbar", () => {
  const html = renderToStaticMarkup(
    createElement(MissingFilesView, {
      items: [],
      libraryRoot: "/tmp/fixture-library",
      onRelink: async () => undefined,
      onRemove: async () => undefined,
      onRemoveAll: async () => undefined,
      onRescan: async () => undefined,
    }),
  );
  doesNotMatch(html, /<h1/);
  match(html, /Rescan folder/);
  match(html, /<button[^>]*disabled=""[^>]*>.*Remove all<\/button>/);
  ok(html.indexOf("Rescan folder") < html.indexOf("Remove all"));
  doesNotMatch(html, REORDERING);
});
