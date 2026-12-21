import { deepEqual, doesNotMatch, equal, match, ok } from "node:assert/strict";
import { readFileSync } from "node:fs";
import { before, test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { i18n } from "../../i18n";
import { deTranslation } from "../../locales/de";
import { enTranslation } from "../../locales/en";
import { esTranslation } from "../../locales/es";
import { frTranslation } from "../../locales/fr";
import { itTranslation } from "../../locales/it";
import { nlTranslation } from "../../locales/nl";
import { plTranslation } from "../../locales/pl";
import { ptTranslation } from "../../locales/pt";
import { Sidebar } from "../../sections/Sidebar";
import type { View } from "../../types/library";
import { SIDEBAR_GROUPS, SIDEBAR_WIDTH_PX, sidebarItemForView } from "./sidebar-nav";

/**
 * Issue #18: the sidebar marks the current route, groups its items as
 * Library / Tools / Settings, keeps Settings reachable at every supported
 * window height and has a defined narrow behaviour.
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

type RenderOptions = { navigationPending?: boolean; pendingView?: View | null; scanning?: boolean };

function renderSidebar(view: View, options: RenderOptions = {}) {
  return renderToStaticMarkup(
    createElement(Sidebar, {
      view,
      setView: () => undefined,
      scanning: options.scanning ?? false,
      operationsBusy: false,
      handleScan: () => undefined,
      libraryHealth: null,
      pendingChangesCount: 2,
      duplicateCount: 1,
      missingFilesCount: 0,
      fixActionCount: 3,
      ereaderPendingCount: 0,
      handleClearLibrary: () => undefined,
      appVersion: "0.0.0",
      ereaderConnected: false,
      navigationPending: options.navigationPending ?? false,
      pendingView: options.pendingView ?? null,
    }),
  );
}

/** `data-sidebar-item` ids of buttons carrying aria-current="page". */
function currentItems(html: string): string[] {
  return [...html.matchAll(/<button\b[^>]*>/g)]
    .map((tag) => tag[0])
    .filter((tag) => tag.includes('aria-current="page"'))
    .map((tag) => /data-sidebar-item="([^"]+)"/.exec(tag)?.[1] ?? "?");
}

function itemOrder(html: string): string[] {
  return [...html.matchAll(/data-sidebar-item="([^"]+)"/g)].map((m) => m[1]);
}

before(async () => {
  await i18n.changeLanguage("en");
});

test("every route marks exactly its own sidebar item as current, or none", () => {
  for (const view of ALL_VIEWS) {
    const expected = sidebarItemForView(view);
    deepEqual(currentItems(renderSidebar(view)), expected ? [expected] : [], `route ${view}`);
  }
});

test("route-to-item mapping covers the Library, Tools and Settings destinations", () => {
  equal(sidebarItemForView("library"), "books");
  equal(sidebarItemForView("library-books"), "books");
  equal(sidebarItemForView("organize"), "organizer");
  equal(sidebarItemForView("import"), "add-books");
  equal(sidebarItemForView("settings"), "settings");
  equal(sidebarItemForView("inbox"), null);
  equal(sidebarItemForView("edit"), null);
});

test("the active item carries the token-based active style, others do not", () => {
  const html = renderSidebar("changes");
  const tags = [...html.matchAll(/<button\b[^>]*>/g)].map((tag) => tag[0]);
  const changes = tags.find((tag) => tag.includes('data-sidebar-item="changes"'));
  const books = tags.find((tag) => tag.includes('data-sidebar-item="books"'));
  ok(changes && books);
  match(changes, /bg-\[var\(--app-surface-active\)\]/);
  match(changes, /before:bg-\[var\(--app-accent-strong\)\]/);
  doesNotMatch(books, /--app-surface-active/);
  match(books, /hover:bg-\[var\(--app-surface-hover\)\]/);
  match(books, /focus-visible:ring-\[var\(--app-accent\)\]/);
});

test("while a route transition runs only the pending target is current and shows a spinner", () => {
  const html = renderSidebar("library-books", { navigationPending: true, pendingView: "duplicates" });
  deepEqual(currentItems(html), ["duplicates"]);
  const duplicates = /<button\b[^>]*data-sidebar-item="duplicates"[^>]*>[\s\S]*?<\/button>/.exec(html)?.[0] ?? "";
  match(duplicates, /animate-spin/);
});

test("a running scan shows progress on Add Books without marking it current", () => {
  const html = renderSidebar("library-books", { scanning: true });
  deepEqual(currentItems(html), ["books"]);
  const addBooks = /<button\b[^>]*data-sidebar-item="add-books"[^>]*>[\s\S]*?<\/button>/.exec(html)?.[0] ?? "";
  match(addBooks, /animate-spin/);
});

test("items render in Library, Tools, Settings order inside three labelled nav landmarks", () => {
  const html = renderSidebar("library-books");
  deepEqual(itemOrder(html), SIDEBAR_GROUPS.flatMap((group) => [...group.items]));
  deepEqual(
    SIDEBAR_GROUPS.map((group) => group.id),
    ["library", "tools", "settings"],
  );
  const navs = [...html.matchAll(/<nav\b[^>]*>/g)].map((tag) => tag[0]);
  equal(navs.length, 3);
  match(navs[0], /aria-labelledby="sidebar-group-library"/);
  match(navs[1], /aria-labelledby="sidebar-group-tools"/);
  match(navs[2], /aria-label="Settings"/);
  match(html, /<h2 id="sidebar-group-library"[^>]*>Library<\/h2>/);
  match(html, /<h2 id="sidebar-group-tools"[^>]*>Tools<\/h2>/);
});

test("Library and Tools scroll in one region; the pinned Settings group sits outside it", () => {
  const html = renderSidebar("settings");
  const scrollOpen = /<div data-sidebar-scroll="true" class="([^"]+)"/.exec(html);
  ok(scrollOpen, "scroll region present");
  const classes = scrollOpen[1].split(/\s+/);
  for (const required of ["min-h-0", "flex-1", "overflow-y-auto"]) {
    ok(classes.includes(required), `scroll region needs ${required}`);
  }
  // The scrollbar must stay visible as an affordance: no hidden-scrollbar utility.
  ok(!classes.includes("scrollbar-hide"));

  const scrollStart = html.indexOf("data-sidebar-scroll");
  const settingsNav = html.indexOf('aria-label="Settings"');
  const libraryNav = html.indexOf('aria-labelledby="sidebar-group-library"');
  const toolsNav = html.indexOf('aria-labelledby="sidebar-group-tools"');
  ok(scrollStart < libraryNav && libraryNav < toolsNav && toolsNav < settingsNav);
  // The Settings nav is a flex-none sibling after the scroll region closes.
  match(html, /<\/div><nav aria-label="Settings" class="[^"]*\bflex-none\b/);
  const pinned = SIDEBAR_GROUPS.filter((group) => group.pinned).map((group) => group.id);
  deepEqual(pinned, ["settings"]);
});

test("narrow behaviour: a fixed-width rail at the enforced minimum window size", () => {
  const conf = JSON.parse(
    readFileSync(new URL("../../../src-tauri/tauri.conf.json", import.meta.url), "utf8"),
  ) as { app: { windows: Array<{ label?: string; minWidth?: number; minHeight?: number }> } };
  const main = conf.app.windows.find((window) => window.minWidth !== undefined);
  ok(main, "main window declares a minimum size");
  equal(main.minWidth, 1100);
  equal(main.minHeight, 720);
  equal(SIDEBAR_WIDTH_PX, 210);
  // Labels truncate with a tooltip instead of wrapping at the fixed width.
  const html = renderSidebar("library-books");
  for (const label of ["Books", "Missing Files", "Fix Metadata", "Settings", "Clear Library Data"]) {
    match(html, new RegExp(`<span class="[^"]*\\btruncate\\b[^"]*" title="${label}">${label}</span>`));
  }
});

test("every locale names the three groups", () => {
  for (const [name, translation] of Object.entries(locales)) {
    for (const group of SIDEBAR_GROUPS) {
      const value = lookup(translation, group.labelKey);
      ok(typeof value === "string" && value.length > 0, `${name}: ${group.labelKey}`);
    }
    if (name !== "en") {
      ok(lookup(translation, "sidebar.tools") !== "Tools", `${name}: sidebar.tools is translated`);
    }
  }
});
