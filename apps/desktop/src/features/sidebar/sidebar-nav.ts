import type { View } from "../../types/library";

/**
 * Sidebar navigation model (issue #18).
 *
 * Three groups encode the hierarchy: Library (browse the catalog), Tools
 * (maintain it) and Settings. Library and Tools share one scroll region; the
 * Settings group is pinned below it so it stays reachable at every supported
 * window height.
 *
 * Narrow behaviour: the sidebar is a fixed-width rail at every supported window
 * size. Tauri enforces a minimum window of 1100x720
 * (`src-tauri/tauri.conf.json`), so there is no collapsed state; labels
 * truncate and carry a tooltip instead of wrapping.
 */

export const SIDEBAR_WIDTH_PX = 210;

export type SidebarGroupId = "library" | "tools" | "settings";

export type SidebarItemId =
  | "books"
  | "authors"
  | "series"
  | "categories"
  | "tags"
  | "ereader"
  | "add-books"
  | "duplicates"
  | "missing-files"
  | "fix"
  | "changes"
  | "organizer"
  | "settings"
  | "clear-library";

export type SidebarGroup = {
  id: SidebarGroupId;
  /** i18n key for the group's heading and its `nav` landmark name. */
  labelKey: string;
  /** Pinned groups sit outside the scroll region. */
  pinned: boolean;
  items: readonly SidebarItemId[];
};

export const SIDEBAR_GROUPS: readonly SidebarGroup[] = [
  {
    id: "library",
    labelKey: "sidebar.library",
    pinned: false,
    items: ["books", "authors", "series", "categories", "tags", "ereader"],
  },
  {
    id: "tools",
    labelKey: "sidebar.tools",
    pinned: false,
    items: ["add-books", "duplicates", "missing-files", "fix", "changes", "organizer"],
  },
  {
    id: "settings",
    labelKey: "sidebar.settings",
    pinned: true,
    items: ["settings", "clear-library"],
  },
];

// A Record over View fails to compile when a route is added without deciding
// which sidebar item (if any) represents it.
const ITEM_FOR_VIEW: Record<View, SidebarItemId | null> = {
  library: "books",
  "library-books": "books",
  "library-authors": "authors",
  "library-series": "series",
  "library-categories": "categories",
  tags: "tags",
  ereader: "ereader",
  import: "add-books",
  duplicates: "duplicates",
  "missing-files": "missing-files",
  fix: "fix",
  changes: "changes",
  organize: "organizer",
  settings: "settings",
  // Inbox and book edit have no sidebar entry; no item is marked current there.
  inbox: null,
  edit: null,
};

/** The sidebar item that represents `view`, or null when none does. */
export function sidebarItemForView(view: View): SidebarItemId | null {
  return ITEM_FOR_VIEW[view];
}
