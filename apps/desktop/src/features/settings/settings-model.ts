import type { MetadataSourceSetting } from "../../types/library";

/** Shown until native returns the saved source list, and if reading it fails. */
export const DEFAULT_METADATA_SOURCES: MetadataSourceSetting[] = [
  {
    id: "open-library",
    label: "Open Library",
    enabled: true,
    sourceType: "builtin",
    endpoint: "https://openlibrary.org",
  },
  {
    id: "google-books",
    label: "Google Books",
    enabled: true,
    sourceType: "builtin",
    endpoint: "https://www.googleapis.com/books/v1",
  },
  {
    id: "apple-books",
    label: "Apple Books",
    enabled: true,
    sourceType: "builtin",
    endpoint: "https://itunes.apple.com",
  },
  {
    id: "wikidata",
    label: "Wikidata",
    enabled: true,
    sourceType: "builtin",
    endpoint: "https://www.wikidata.org/w/api.php",
  },
  {
    id: "wikipedia",
    label: "Wikipedia",
    enabled: true,
    sourceType: "builtin",
    endpoint: "https://en.wikipedia.org/api/rest_v1",
  },
  {
    id: "isfdb",
    label: "ISFDB",
    enabled: false,
    sourceType: "isfdb",
    endpoint: "https://www.isfdb.org/cgi-bin/se.cgi",
  },
  {
    id: "internet-archive",
    label: "Internet Archive",
    enabled: false,
    sourceType: "builtin",
    endpoint: "https://archive.org/advancedsearch.php",
  },
  {
    id: "openbd",
    label: "OpenBD (Japan)",
    enabled: false,
    sourceType: "builtin",
    endpoint: "https://api.openbd.jp/v1/get",
  },
];

/** Returns a new list with one source switched on or off. */
export function setMetadataSourceEnabled(
  sources: MetadataSourceSetting[],
  id: string,
  enabled: boolean,
): MetadataSourceSetting[] {
  return sources.map((source) => (source.id === id ? { ...source, enabled } : source));
}

/** iCloud Drive folders sync lazily; Settings warns when the Library root is inside one. */
export function isICloudPath(libraryRoot: string | null): boolean {
  return (
    !!libraryRoot &&
    (libraryRoot.includes("com~apple~CloudDocs") || libraryRoot.includes("Mobile Documents"))
  );
}

export type DescriptionCleanupResult = { itemsUpdated: number; filesQueued: number };

export type TitleCleanupResult = {
  itemsUpdated: number;
  titlesCleaned: number;
  yearsInferred: number;
  authorsInferred: number;
  isbnsNormalized: number;
  isbnsRemoved: number;
  filesQueued: number;
};

export function descriptionCleanupMessage(result: DescriptionCleanupResult): string {
  if (result.itemsUpdated === 0) return "Descriptions were already clean.";
  return result.filesQueued > 0
    ? `Updated descriptions for ${result.itemsUpdated} books. ${result.filesQueued} EPUB update(s) queued in Changes.`
    : `Updated descriptions for ${result.itemsUpdated} books.`;
}

export function titleCleanupMessage(result: TitleCleanupResult): string {
  if (result.itemsUpdated === 0) return "No titles needed batch cleanup.";
  const summary = `Updated ${result.itemsUpdated} books (${result.titlesCleaned} titles, ${result.yearsInferred} years, ${result.authorsInferred} authors, ${result.isbnsNormalized} ISBN normalized, ${result.isbnsRemoved} ISBN removed).`;
  return result.filesQueued > 0
    ? `${summary} ${result.filesQueued} EPUB update(s) queued in Changes.`
    : summary;
}

function errorText(error: unknown, fallback: string): string {
  return error instanceof Error ? error.message : String(error ?? fallback);
}

export function descriptionCleanupFailedMessage(error: unknown): string {
  return `Could not clean descriptions: ${errorText(error, "Description cleanup failed.")}`;
}

export function titleCleanupFailedMessage(error: unknown): string {
  return `Could not batch-fix titles: ${errorText(error, "Batch title cleanup failed.")}`;
}

export const METADATA_SOURCES_SAVED_MESSAGE = "Metadata source settings saved.";
export const METADATA_SOURCES_SAVE_FAILED_MESSAGE = "Could not save metadata source settings.";
