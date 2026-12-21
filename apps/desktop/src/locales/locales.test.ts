import assert from "node:assert/strict";
import test from "node:test";
import { deTranslation } from "./de";
import { enTranslation } from "./en";
import { esTranslation } from "./es";
import { frTranslation } from "./fr";
import { itTranslation } from "./it";
import { nlTranslation } from "./nl";
import { plTranslation } from "./pl";
import { ptTranslation } from "./pt";

/**
 * Locale policy: en is the source of truth. de/es/fr/it/pl/pt deliberately
 * spread en and override a translated subset, so every en key still resolves
 * (src/i18n.ts also sets fallbackLng "en"). nl is a full translation.
 * Library workspace strings (PR #42: search, active filters, saved views) are
 * user-facing on the main screen and must be translated in every locale.
 */
const locales = {
  nl: nlTranslation,
  de: deTranslation,
  fr: frTranslation,
  es: esTranslation,
  it: itTranslation,
  pt: ptTranslation,
  pl: plTranslation,
} as const;

type Tree = { readonly [key: string]: unknown };

function leafPaths(tree: Tree, prefix = ""): string[] {
  return Object.entries(tree).flatMap(([key, value]) => {
    const path = prefix ? `${prefix}.${key}` : key;
    return value && typeof value === "object" ? leafPaths(value as Tree, path) : [path];
  });
}

function lookup(tree: Tree, path: string): unknown {
  return path
    .split(".")
    .reduce<unknown>(
      (node, key) => (node && typeof node === "object" ? (node as Tree)[key] : undefined),
      tree,
    );
}

const PLURAL_SUFFIX = /_(zero|one|two|few|many|other)$/;
const enLeaves = leafPaths(enTranslation);

const LIBRARY_WORKSPACE_KEYS = [
  "searchPlaceholder",
  "searchFieldsHint",
  "tagsMatchAll",
  "tagsMatchAllHint",
  "searchPrefix",
  "formatPrefix",
  "statusPrefix",
  "tagPrefix",
  "activeFilters",
  "resultCount_other",
  "removeFilter",
  "savedViews",
  "savedViewsEmpty",
  "savedViewNamePlaceholder",
  "savedViewSave",
  "savedViewUpdate",
  "savedViewRename",
  "savedViewRenameLabel",
  "savedViewRenameConfirm",
  "savedViewDelete",
  "savedViewDeleteLabel",
  "savedViewDeleteConfirm",
  "savedViewsUnreadable",
  "savedViewsStorageError",
  "formatFilterLabel",
  "statusFilterLabel",
].map((key) => `library.${key}`);

/** Words that are spelled the same as en in some languages. */
const SAME_AS_EN_ALLOWED = new Set([
  "library.formatPrefix",
  "library.formatFilterLabel",
  "library.statusPrefix",
  "library.tagPrefix",
]);

function placeholders(value: string): string[] {
  return [...value.matchAll(/\{\{\s*(\w+)\s*\}\}/g)].map((match) => match[1]).sort();
}

for (const [code, translation] of Object.entries(locales)) {
  test(`${code}: every en key resolves to a string`, () => {
    const missing = enLeaves.filter((path) => {
      // Plural variants that a language does not use need not exist.
      if (PLURAL_SUFFIX.test(path) && !path.endsWith("_other")) return false;
      return typeof lookup(translation, path) !== "string";
    });
    assert.deepEqual(missing, []);
  });

  test(`${code}: no keys that en does not have`, () => {
    const enSet = new Set(enLeaves.map((path) => path.replace(PLURAL_SUFFIX, "")));
    const extra = leafPaths(translation).filter(
      (path) => !enSet.has(path.replace(PLURAL_SUFFIX, "")),
    );
    assert.deepEqual(extra, []);
  });

  test(`${code}: placeholders match en`, () => {
    const mismatched = leafPaths(translation).filter((path) => {
      const value = lookup(translation, path);
      const en =
        lookup(enTranslation, path) ??
        lookup(enTranslation, path.replace(PLURAL_SUFFIX, "_other"));
      return (
        typeof value === "string" &&
        typeof en === "string" &&
        placeholders(value).join() !== placeholders(en).join()
      );
    });
    assert.deepEqual(mismatched, []);
  });

  test(`${code}: Library workspace strings are translated`, () => {
    const untranslated = LIBRARY_WORKSPACE_KEYS.filter(
      (path) =>
        !SAME_AS_EN_ALLOWED.has(path) && lookup(translation, path) === lookup(enTranslation, path),
    );
    assert.deepEqual(untranslated, []);
  });

  test(`${code}: result count has every plural form the language uses`, () => {
    const categories = new Intl.PluralRules(code).resolvedOptions().pluralCategories;
    const missing = categories.filter(
      (category) => typeof lookup(translation, `library.resultCount_${category}`) !== "string",
    );
    assert.deepEqual(missing, []);
  });
}

test("every Library workspace key exists in en", () => {
  const missing = LIBRARY_WORKSPACE_KEYS.filter(
    (path) => typeof lookup(enTranslation, path) !== "string",
  );
  assert.deepEqual(missing, []);
});
