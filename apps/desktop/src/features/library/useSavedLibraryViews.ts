import { useState } from "react";
import {
  createSavedView,
  deleteSavedView,
  loadSavedViews,
  persistSavedViews,
  renameSavedView,
  type SavedLibraryView,
  type SavedViewsReadResult,
  type SavedViewsStorage,
  type SavedViewSnapshot,
} from "./saved-views";

function getStorage(): SavedViewsStorage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

function newViewId() {
  return typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : `view-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

/** Saved Library views backed by localStorage, with a visible error when saving fails. */
export function useSavedLibraryViews() {
  const [state, setState] = useState<SavedViewsReadResult>(() => loadSavedViews(getStorage()));
  const [saveFailed, setSaveFailed] = useState(false);

  const commit = (update: (views: SavedLibraryView[]) => SavedLibraryView[]) => {
    const next = update(state.views);
    if (next === state.views) return;
    const { ok } = persistSavedViews(getStorage(), next, state.issue);
    setSaveFailed(!ok);
    if (ok) setState({ views: next, issue: null });
  };

  const save = (name: string, snapshot: SavedViewSnapshot) =>
    commit((views) => createSavedView(views, name, snapshot, { id: newViewId(), now: Date.now() }));
  const rename = (id: string, name: string) =>
    commit((views) => renameSavedView(views, id, name));
  const remove = (id: string) => commit((views) => deleteSavedView(views, id));

  return {
    views: state.views,
    issue: state.issue,
    saveFailed,
    save,
    rename,
    remove,
  };
}
