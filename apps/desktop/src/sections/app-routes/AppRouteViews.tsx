import { Suspense, lazy } from "react";
import { InboxView } from "../InboxView";
import { TagsView } from "../TagsView";
import type { AppRoutesProps } from "./types";

const LibraryRoute = lazy(() =>
  import("../../features/library/LibraryRoute").then((module) => ({
    default: module.LibraryRoute,
  })),
);
const ChangesView = lazy(() =>
  import("../../features/changes/ChangesView").then((module) => ({ default: module.ChangesView }))
);
const DuplicatesView = lazy(() =>
  import("../DuplicatesView").then((module) => ({ default: module.DuplicatesView }))
);
const FixView = lazy(() =>
  import("../FixView").then((module) => ({ default: module.FixView }))
);
const OrganizerRoute = lazy(() =>
  import("../../features/organizer/OrganizerRoute").then((module) => ({
    default: module.OrganizerRoute,
  })),
);
const ImportView = lazy(() =>
  import("../ImportView").then((module) => ({ default: module.ImportView }))
);
const SettingsRoute = lazy(() =>
  import("../../features/settings/SettingsRoute").then((module) => ({
    default: module.SettingsRoute,
  })),
);
const MissingFilesView = lazy(() =>
  import("../MissingFilesView").then((module) => ({ default: module.MissingFilesView }))
);
const BookEditView = lazy(() =>
  import("../BookEditView").then((module) => ({ default: module.BookEditView }))
);
const EreaderRoute = lazy(() =>
  import("../../features/ereader/EreaderRoute").then((module) => ({
    default: module.EreaderRoute,
  })),
);

export function AppRouteViews({
  view,
  setView,
  isDesktop,
  library,
  enrich,
  inbox,
  duplicates,
  fix,
  changes,
  organizer,
  importer,
  settings,
  missingFiles,
  edit,
  tags,
  ereader,
}: AppRoutesProps) {
  return (
    <Suspense
      fallback={
        <div className="flex min-h-0 flex-1 items-center justify-center py-12 text-sm text-[var(--app-ink-muted)]">
          Loading view...
        </div>
      }
    >
      <>
        <LibraryRoute
          view={view}
          setView={setView}
          isDesktop={isDesktop}
          {...library}
        />

      {view === "inbox" ? (
        <InboxView items={isDesktop ? inbox.inbox : inbox.sampleInboxItems} />
      ) : null}

      {view === "duplicates" ? (
        <DuplicatesView
          hashGroups={isDesktop ? duplicates.duplicates : duplicates.sampleDuplicateGroups}
          titleGroups={isDesktop ? duplicates.titleDuplicates : []}
          fuzzyGroups={isDesktop ? duplicates.fuzzyDuplicates : []}
          duplicateKeepSelection={duplicates.duplicateKeepSelection}
          setDuplicateKeepSelection={duplicates.setDuplicateKeepSelection}
          handleResolveDuplicate={(group, keepFileId) =>
            void duplicates.handleResolveDuplicate(group, keepFileId)
          }
          handleAutoSelectAll={duplicates.handleAutoSelectAll}
          handleResolveAll={(groups) => void duplicates.handleResolveAll(groups)}
        />
      ) : null}

      {view === "fix" ? (
        <FixView
          items={fix.allFixItems}
          inboxItems={isDesktop ? fix.fixIssues : []}
          selectedItemId={fix.selectedFixItemId}
          setSelectedItemId={fix.setSelectedFixItemId}
          fixFilter={fix.fixFilter}
          setFixFilter={fix.setFixFilter}
          searchQuery={fix.fixSearchQuery}
          setSearchQuery={fix.setFixSearchQuery}
          searchLoading={fix.fixLoading}
          searchCandidates={fix.fixCandidates}
          coverUrl={fix.fixCoverUrl}
          onFetchCover={fix.onFetchFixCover}
          onSearchWithQuery={fix.onSearchFixWithQuery}
          onApplyCandidate={(candidate) => void fix.onApplyFixCandidate(candidate)}
          onSaveMetadata={fix.onSaveFixMetadata}
          applyingCandidateId={fix.fixApplyingCandidateId}
          getCandidateCoverUrl={fix.getCandidateCoverUrl}
          onClearCover={library.clearCoverOverride}
          onItemUpdate={async () => {
            await fix.onItemUpdate();
          }}
          isDesktop={isDesktop}
          onQueueRemoveItem={async (itemId) => {
            await fix.onQueueRemoveItem(itemId);
          }}
          onEnrichAll={() => void enrich.onEnrichAll(fix.allFixItems.map((item) => item.id))}
          onCancelEnrich={() => void enrich.onCancelEnrich()}
          enriching={enrich.enriching}
          enrichProgress={enrich.enrichProgress}
        />
      ) : null}

      {view === "changes" ? (
        <ChangesView feature={changes} />
      ) : null}

      {view === "organize" ? (
        <OrganizerRoute feature={organizer} />
      ) : null}

      {view === "import" ? (
        <ImportView
          onCancel={importer.onImportCancel}
          onImportStart={importer.onImportStart}
          libraryRoot={importer.libraryRoot}
          template={importer.template}
        />
      ) : null}

      {view === "settings" ? (
        <SettingsRoute feature={settings} />
      ) : null}

      {view === "missing-files" ? (
        <MissingFilesView
          items={missingFiles.missingFiles}
          libraryRoot={missingFiles.libraryRoot}
          onRelink={async (fileId) => {
            await missingFiles.onRelinkMissing(fileId);
          }}
          onRemove={async (fileId) => {
            await missingFiles.onRemoveMissing(fileId);
          }}
          onRemoveAll={async () => {
            await missingFiles.onRemoveAllMissing();
          }}
          onRescan={async () => {
            await missingFiles.onRescanMissing();
          }}
        />
      ) : null}

      {view === "edit" ? (
        <BookEditView
          selectedItemId={library.feature.selectedItemId}
          libraryItems={library.libraryItems}
          setView={setView}
          previousView={edit.previousView}
          isDesktop={isDesktop}
          onItemUpdate={async () => {
            await edit.onItemUpdate();
          }}
          coverUrl={edit.editCoverUrl}
          onFetchCover={library.fetchCoverOverride}
          onClearCover={library.clearCoverOverride}
          detailsVersion={edit.detailsVersion}
          matchQuery={edit.matchQuery}
          onMatchQueryChange={edit.onMatchQueryChange}
          matchLoading={edit.matchLoading}
          matchCandidates={edit.matchCandidates}
          onMatchSearch={(query) => void edit.onMatchSearch(query)}
          onMatchApply={(candidate) => void edit.onMatchApply(candidate)}
          matchApplyingId={edit.matchApplyingId}
          onQueueRemoveItem={async (itemId) => {
            await edit.onQueueRemoveItem(itemId);
          }}
          getCandidateCoverUrl={edit.getCandidateCoverUrl}
        />
      ) : null}

      {view === "tags" ? (
        <TagsView
          tags={tags.tags}
          newTagName={tags.newTagName}
          setNewTagName={tags.setNewTagName}
          newTagColor={tags.newTagColor}
          setNewTagColor={tags.setNewTagColor}
          handleCreateTag={() => void tags.handleCreateTag()}
          handleUpdateTag={(tagId, name, color) => void tags.handleUpdateTag(tagId, name, color)}
        />
      ) : null}

        {view === "ereader" ? (
          <EreaderRoute
            feature={ereader.feature}
            libraryItems={library.libraryItems}
            onOpenChanges={ereader.onOpenChanges}
          />
        ) : null}
      </>
    </Suspense>
  );
}
