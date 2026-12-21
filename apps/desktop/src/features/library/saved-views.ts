import type {
  LibraryFormatFilter,
  LibrarySort,
  LibraryStatusFilter,
} from "../../types/library";
import {
  LIBRARY_FORMAT_FILTERS,
  readLibraryFormatFilter,
  readLibrarySort,
  readLibraryStatusFilter,
} from "./library-model";

/**
 * Saved Library views are UI preferences, stored like the other `folio.*`
 * preferences in localStorage. The value is a versioned envelope:
 * `{ "version": 1, "views": SavedLibraryView[] }`.
 *
 * Version history:
 * - v0: unversioned bare array; one combined `filter` field held either a
 *   format or a metadata status, and tags were stored as `tags`.
 * - v1: separate `format` and `status`, `tagIds`, and explicit nav criteria.
 */
export const SAVED_VIEWS_STORAGE_KEY = "folio.library.savedViews";
export const SAVED_VIEWS_BACKUP_KEY = "folio.library.savedViews.backup";
export const SAVED_VIEWS_VERSION = 1;

/** Query, filters and presentation captured by a saved view. */
export type SavedViewSnapshot = {
  query: string;
  format: LibraryFormatFilter;
  status: LibraryStatusFilter;
  tagIds: string[];
  authors: string[];
  series: string[];
  categories: string[];
  grid: boolean;
  sort: LibrarySort;
};

export type SavedLibraryView = SavedViewSnapshot & {
  id: string;
  name: string;
  createdAt: number;
};

/**
 * - `corrupt`: stored data could not be read as saved views.
 * - `unsupported-version`: written by a newer Folio; left uninterpreted.
 * - `unavailable`: storage itself could not be accessed.
 */
export type SavedViewsIssue = "corrupt" | "unsupported-version" | "unavailable";

export type SavedViewsReadResult = {
  views: SavedLibraryView[];
  issue: SavedViewsIssue | null;
};

export type SavedViewsStorage = Pick<Storage, "getItem" | "setItem">;

type RawRecord = Record<string, unknown>;

function isRecord(value: unknown): value is RawRecord {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readStrings(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((entry): entry is string => typeof entry === "string")
    : [];
}

function readView(raw: RawRecord): SavedLibraryView | null {
  if (typeof raw.id !== "string" || !raw.id) return null;
  if (typeof raw.name !== "string" || !raw.name.trim()) return null;
  return {
    id: raw.id,
    name: raw.name.trim(),
    createdAt: typeof raw.createdAt === "number" && Number.isFinite(raw.createdAt) ? raw.createdAt : 0,
    query: typeof raw.query === "string" ? raw.query : "",
    format: readLibraryFormatFilter(raw.format),
    status: readLibraryStatusFilter(raw.status),
    tagIds: readStrings(raw.tagIds),
    authors: readStrings(raw.authors),
    series: readStrings(raw.series),
    categories: readStrings(raw.categories),
    grid: typeof raw.grid === "boolean" ? raw.grid : true,
    sort: readLibrarySort(typeof raw.sort === "string" ? raw.sort : null),
  };
}

/** v0 → v1: split the combined `filter` into format or status; rename `tags`. */
function migrateV0View(raw: unknown): unknown {
  if (!isRecord(raw)) return raw;
  const { filter, tags, ...rest } = raw;
  const isFormat = LIBRARY_FORMAT_FILTERS.includes(filter as LibraryFormatFilter);
  return {
    ...rest,
    format: isFormat ? filter : "all",
    status: isFormat ? "all" : filter,
    tagIds: tags,
  };
}

/** Parses stored saved views. Never throws; problems are reported via `issue`. */
export function readSavedViews(raw: string | null): SavedViewsReadResult {
  if (!raw) return { views: [], issue: null };
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return { views: [], issue: "corrupt" };
  }

  let entries: unknown[];
  if (Array.isArray(data)) {
    entries = data.map(migrateV0View);
  } else if (isRecord(data) && typeof data.version === "number") {
    if (data.version > SAVED_VIEWS_VERSION) return { views: [], issue: "unsupported-version" };
    if (data.version !== SAVED_VIEWS_VERSION || !Array.isArray(data.views)) {
      return { views: [], issue: "corrupt" };
    }
    entries = data.views;
  } else {
    return { views: [], issue: "corrupt" };
  }

  const views = entries.flatMap((entry) => {
    const parsed = isRecord(entry) ? readView(entry) : null;
    return parsed ? [parsed] : [];
  });
  return { views, issue: null };
}

export function serializeSavedViews(views: SavedLibraryView[]): string {
  return JSON.stringify({ version: SAVED_VIEWS_VERSION, views });
}

export function loadSavedViews(storage: SavedViewsStorage | null): SavedViewsReadResult {
  if (!storage) return { views: [], issue: "unavailable" };
  try {
    return readSavedViews(storage.getItem(SAVED_VIEWS_STORAGE_KEY));
  } catch {
    return { views: [], issue: "unavailable" };
  }
}

/**
 * Writes `views`. When the previous load could not interpret the stored value,
 * that value is copied to a backup key first so it is never silently lost.
 */
export function persistSavedViews(
  storage: SavedViewsStorage | null,
  views: SavedLibraryView[],
  previousIssue: SavedViewsIssue | null,
): { ok: boolean } {
  if (!storage) return { ok: false };
  try {
    if (previousIssue === "corrupt" || previousIssue === "unsupported-version") {
      const existing = storage.getItem(SAVED_VIEWS_STORAGE_KEY);
      if (existing) storage.setItem(SAVED_VIEWS_BACKUP_KEY, existing);
    }
    storage.setItem(SAVED_VIEWS_STORAGE_KEY, serializeSavedViews(views));
    return { ok: true };
  } catch {
    return { ok: false };
  }
}

function sameName(left: string, right: string) {
  return left.trim().toLocaleLowerCase() === right.trim().toLocaleLowerCase();
}

/**
 * Saves `snapshot` under `name`. An existing view with the same name
 * (case-insensitive) is updated in place; a blank name is a no-op.
 */
export function createSavedView(
  views: SavedLibraryView[],
  name: string,
  snapshot: SavedViewSnapshot,
  { id, now }: { id: string; now: number },
): SavedLibraryView[] {
  const trimmed = name.trim();
  if (!trimmed) return views;
  const existing = views.find((entry) => sameName(entry.name, trimmed));
  if (existing) {
    return views.map((entry) => (entry === existing ? { ...entry, ...snapshot } : entry));
  }
  return [...views, { id, name: trimmed, createdAt: now, ...snapshot }];
}

/** Renames a view; blank names and names already used by another view are rejected. */
export function renameSavedView(
  views: SavedLibraryView[],
  id: string,
  name: string,
): SavedLibraryView[] {
  const trimmed = name.trim();
  if (!trimmed) return views;
  if (views.some((entry) => entry.id !== id && sameName(entry.name, trimmed))) return views;
  return views.map((entry) => (entry.id === id ? { ...entry, name: trimmed } : entry));
}

export function deleteSavedView(views: SavedLibraryView[], id: string): SavedLibraryView[] {
  return views.filter((entry) => entry.id !== id);
}

function sameSet(left: string[], right: string[]) {
  if (left.length !== right.length) return false;
  const values = new Set(left);
  return right.every((value) => values.has(value));
}

/** True when `snapshot` shows exactly what `view` would restore. */
export function matchesSavedView(view: SavedLibraryView, snapshot: SavedViewSnapshot): boolean {
  return (
    view.query.trim() === snapshot.query.trim() &&
    view.format === snapshot.format &&
    view.status === snapshot.status &&
    view.grid === snapshot.grid &&
    view.sort === snapshot.sort &&
    sameSet(view.tagIds, snapshot.tagIds) &&
    sameSet(view.authors, snapshot.authors) &&
    sameSet(view.series, snapshot.series) &&
    sameSet(view.categories, snapshot.categories)
  );
}
