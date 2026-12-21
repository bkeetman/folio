import { Bookmark, Check, ChevronDown, Pencil, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { SavedLibraryView, SavedViewsIssue } from "../../features/library/saved-views";
import { cn } from "../../lib/utils";

type SavedViewsMenuProps = {
  views: SavedLibraryView[];
  activeViewId: string | null;
  issue: SavedViewsIssue | null;
  saveFailed: boolean;
  onApply: (view: SavedLibraryView) => void;
  onSave: (name: string) => void;
  onRename: (id: string, name: string) => void;
  onDelete: (id: string) => void;
};

const iconButton =
  "flex h-6 w-6 flex-none items-center justify-center rounded text-app-ink-muted hover:bg-app-surface-hover hover:text-app-ink";

export function SavedViewsMenu({
  views,
  activeViewId,
  issue,
  saveFailed,
  onApply,
  onSave,
  onRename,
  onDelete,
}: SavedViewsMenuProps) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [newName, setNewName] = useState("");
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);

  const activeView = views.find((view) => view.id === activeViewId) ?? null;
  const nameTaken = views.some(
    (view) => view.name.toLocaleLowerCase() === newName.trim().toLocaleLowerCase(),
  );

  useEffect(() => {
    if (!open) return;
    const close = () => {
      setOpen(false);
      setRenamingId(null);
      setConfirmDeleteId(null);
    };
    const onPointerDown = (event: PointerEvent) => {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) close();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      close();
      triggerRef.current?.focus();
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const submitNew = (event: FormEvent) => {
    event.preventDefault();
    if (!newName.trim()) return;
    onSave(newName);
    setNewName("");
  };

  const submitRename = (event: FormEvent) => {
    event.preventDefault();
    if (renamingId && renameValue.trim()) onRename(renamingId, renameValue);
    setRenamingId(null);
  };

  return (
    // Not `relative`: the popover anchors to the toolbar row (LibraryToolbar), so
    // it aligns with the row's right edge and never exceeds the row's width.
    <div ref={rootRef} className="flex-none">
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="true"
        aria-expanded={open}
        onClick={() => setOpen((current) => !current)}
        className={cn(
          "inline-flex h-8 max-w-[180px] items-center gap-1.5 rounded-lg border px-2.5 text-[11px] font-medium transition-colors",
          activeView
            ? "border-[var(--app-accent)] bg-app-accent/10 text-app-accent-strong"
            : "border-[var(--app-border-muted)] bg-app-surface text-app-ink-muted hover:text-app-ink",
        )}
      >
        <Bookmark size={13} className="flex-none" />
        <span className="truncate">{activeView ? activeView.name : t("library.savedViews")}</span>
        <ChevronDown size={12} className="flex-none" />
      </button>

      {open && (
        <div
          role="dialog"
          aria-label={t("library.savedViews")}
          className="absolute right-1 top-full z-20 mt-1 w-72 max-w-[calc(100%-0.5rem)] rounded-lg border border-[var(--app-border-muted)] bg-app-surface p-2 shadow-lg"
        >
          {issue === "corrupt" || issue === "unsupported-version" ? (
            <p className="mb-2 rounded bg-app-accent/5 px-2 py-1.5 text-[11px] text-app-ink-muted">
              {t("library.savedViewsUnreadable")}
            </p>
          ) : null}
          {issue === "unavailable" || saveFailed ? (
            <p role="alert" className="mb-2 rounded bg-red-500/10 px-2 py-1.5 text-[11px] text-red-600">
              {t("library.savedViewsStorageError")}
            </p>
          ) : null}

          {views.length === 0 ? (
            <p className="px-2 py-1.5 text-[11px] text-app-ink-muted">{t("library.savedViewsEmpty")}</p>
          ) : (
            <ul className="max-h-64 overflow-y-auto">
              {views.map((view) => (
                <li key={view.id} className="flex items-center gap-1 rounded px-1 py-0.5 hover:bg-app-surface-hover/60">
                  {renamingId === view.id ? (
                    <form onSubmit={submitRename} className="flex flex-1 items-center gap-1">
                      <input
                        autoFocus
                        aria-label={t("library.savedViewRenameLabel", { name: view.name })}
                        value={renameValue}
                        onChange={(event) => setRenameValue(event.target.value)}
                        onKeyDown={(event) => {
                          if (event.key === "Escape") {
                            event.stopPropagation();
                            setRenamingId(null);
                          }
                        }}
                        className="h-6 min-w-0 flex-1 rounded border border-[var(--app-border-muted)] bg-app-bg px-1.5 text-[11px] text-app-ink focus:outline-none"
                      />
                      <button type="submit" className={iconButton} aria-label={t("library.savedViewRenameConfirm")}>
                        <Check size={12} />
                      </button>
                      <button type="button" className={iconButton} aria-label={t("library.cancel")} onClick={() => setRenamingId(null)}>
                        <X size={12} />
                      </button>
                    </form>
                  ) : confirmDeleteId === view.id ? (
                    <div className="flex flex-1 items-center gap-1 text-[11px]">
                      <span className="min-w-0 flex-1 truncate text-app-ink">
                        {t("library.savedViewDeleteConfirm", { name: view.name })}
                      </span>
                      <button
                        type="button"
                        className="rounded px-1.5 py-0.5 text-red-600 hover:bg-red-500/10"
                        onClick={() => {
                          onDelete(view.id);
                          setConfirmDeleteId(null);
                        }}
                      >
                        {t("library.savedViewDelete")}
                      </button>
                      <button type="button" className={iconButton} aria-label={t("library.cancel")} onClick={() => setConfirmDeleteId(null)}>
                        <X size={12} />
                      </button>
                    </div>
                  ) : (
                    <>
                      <button
                        type="button"
                        onClick={() => {
                          onApply(view);
                          setOpen(false);
                        }}
                        className={cn(
                          "min-w-0 flex-1 truncate rounded px-1.5 py-1 text-left text-[11px]",
                          view.id === activeViewId ? "font-semibold text-app-accent-strong" : "text-app-ink",
                        )}
                        aria-current={view.id === activeViewId ? "true" : undefined}
                      >
                        {view.name}
                      </button>
                      <button
                        type="button"
                        className={iconButton}
                        aria-label={t("library.savedViewRename", { name: view.name })}
                        onClick={() => {
                          setConfirmDeleteId(null);
                          setRenamingId(view.id);
                          setRenameValue(view.name);
                        }}
                      >
                        <Pencil size={12} />
                      </button>
                      <button
                        type="button"
                        className={iconButton}
                        aria-label={t("library.savedViewDeleteLabel", { name: view.name })}
                        onClick={() => {
                          setRenamingId(null);
                          setConfirmDeleteId(view.id);
                        }}
                      >
                        <Trash2 size={12} />
                      </button>
                    </>
                  )}
                </li>
              ))}
            </ul>
          )}

          <form onSubmit={submitNew} className="mt-2 flex items-center gap-1 border-t border-[var(--app-border-muted)] pt-2">
            <input
              value={newName}
              onChange={(event) => setNewName(event.target.value)}
              placeholder={t("library.savedViewNamePlaceholder")}
              aria-label={t("library.savedViewNamePlaceholder")}
              className="h-7 min-w-0 flex-1 rounded border border-[var(--app-border-muted)] bg-app-bg px-2 text-[11px] text-app-ink focus:outline-none"
            />
            <button
              type="submit"
              disabled={!newName.trim()}
              className="h-7 flex-none rounded border border-[var(--app-accent)] bg-app-accent/10 px-2 text-[11px] font-medium text-app-accent-strong disabled:cursor-not-allowed disabled:opacity-40"
            >
              {nameTaken ? t("library.savedViewUpdate") : t("library.savedViewSave")}
            </button>
          </form>
        </div>
      )}
    </div>
  );
}
