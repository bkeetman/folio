import type { View } from "../types/library";

/** Translation keys for the title and subtitle the top toolbar shows for a route. */
export type RouteHeader = {
  titleKey: string;
  subtitleKey: string;
};

/**
 * The title every route shows in the top toolbar. The switch is exhaustive, so
 * a new route cannot ship without a title. Book edit returns null: it renders
 * its own header with Back, Save and Cancel next to the form they affect.
 */
export function routeHeaderFor(view: View): RouteHeader | null {
  switch (view) {
    case "library":
    case "library-books":
      return { titleKey: "topbar.views.library.title", subtitleKey: "topbar.views.library.subtitle" };
    case "library-authors":
      return { titleKey: "topbar.views.authors.title", subtitleKey: "topbar.views.authors.subtitle" };
    case "library-series":
      return { titleKey: "topbar.views.series.title", subtitleKey: "topbar.views.series.subtitle" };
    case "library-categories":
      return { titleKey: "topbar.views.categories.title", subtitleKey: "topbar.views.categories.subtitle" };
    case "tags":
      return { titleKey: "topbar.views.tags.title", subtitleKey: "topbar.views.tags.subtitle" };
    case "inbox":
      return { titleKey: "topbar.views.inbox.title", subtitleKey: "topbar.views.inbox.subtitle" };
    case "duplicates":
      return { titleKey: "topbar.views.duplicates.title", subtitleKey: "topbar.views.duplicates.subtitle" };
    case "fix":
      return { titleKey: "topbar.views.fix.title", subtitleKey: "topbar.views.fix.subtitle" };
    case "changes":
      return { titleKey: "topbar.views.changes.title", subtitleKey: "topbar.views.changes.subtitle" };
    case "import":
      return { titleKey: "topbar.views.import.title", subtitleKey: "topbar.views.import.subtitle" };
    case "ereader":
      return { titleKey: "topbar.views.ereader.title", subtitleKey: "topbar.views.ereader.subtitle" };
    case "organize":
      return { titleKey: "topbar.views.organize.title", subtitleKey: "topbar.views.organize.subtitle" };
    case "missing-files":
      return { titleKey: "topbar.views.missingFiles.title", subtitleKey: "topbar.views.missingFiles.subtitle" };
    case "settings":
      return { titleKey: "settings.title", subtitleKey: "settings.subtitle" };
    case "edit":
      return null;
  }
}

/** Routes whose content is the Books workspace with its search and Covers/Details controls. */
export function isLibraryBooksView(view: View): boolean {
  return view === "library" || view === "library-books";
}
