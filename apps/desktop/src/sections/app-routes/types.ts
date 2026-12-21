import type { Dispatch, SetStateAction } from "react";
import type { ChangesFeatureView } from "../../features/changes/useChangesFeature";
import type { EreaderRouteProps } from "../../features/ereader/EreaderRoute";
import type { LibraryRouteProps } from "../../features/library/LibraryRoute";
import type { OrganizerFeature } from "../../features/organizer/useOrganizerFeature";
import type { SettingsFeature } from "../../features/settings/useSettingsFeature";
import type {
  DuplicateGroup,
  EnrichmentCandidate,
  FixFilter,
  ImportRequest,
  InboxItem,
  ItemMetadata,
  LibraryItem,
  MissingFileItem,
  OperationProgress,
  Tag,
  View,
} from "../../types/library";

export type AppRoutesLibraryProps = Omit<
  LibraryRouteProps,
  "view" | "setView" | "isDesktop"
>;

export type AppRoutesEnrichProps = {
  onEnrichAll: (itemIds?: string[]) => void | Promise<void>;
  onCancelEnrich: () => void | Promise<void>;
  enriching: boolean;
  enrichProgress: OperationProgress | null;
};

export type AppRoutesInboxProps = {
  inbox: InboxItem[];
  sampleInboxItems: InboxItem[];
};

export type AppRoutesDuplicatesProps = {
  duplicates: DuplicateGroup[];
  sampleDuplicateGroups: DuplicateGroup[];
  titleDuplicates: DuplicateGroup[];
  fuzzyDuplicates: DuplicateGroup[];
  duplicateKeepSelection: Record<string, string>;
  setDuplicateKeepSelection: Dispatch<SetStateAction<Record<string, string>>>;
  handleResolveDuplicate: (group: DuplicateGroup, keepFileId: string) => void | Promise<void>;
  handleAutoSelectAll: (groups: DuplicateGroup[]) => void;
  handleResolveAll: (groups: DuplicateGroup[]) => void | Promise<void>;
};

export type AppRoutesFixProps = {
  allFixItems: LibraryItem[];
  fixIssues: InboxItem[];
  selectedFixItemId: string | null;
  setSelectedFixItemId: Dispatch<SetStateAction<string | null>>;
  fixFilter: FixFilter;
  setFixFilter: Dispatch<SetStateAction<FixFilter>>;
  fixSearchQuery: string;
  setFixSearchQuery: Dispatch<SetStateAction<string>>;
  fixLoading: boolean;
  fixCandidates: EnrichmentCandidate[];
  fixCoverUrl: string | null;
  onFetchFixCover: (itemId: string, force?: boolean) => Promise<void>;
  onSearchFixWithQuery: (query: string) => Promise<void>;
  onApplyFixCandidate: (candidate: EnrichmentCandidate) => void | Promise<void>;
  onSaveFixMetadata: (id: string, data: ItemMetadata) => Promise<void>;
  fixApplyingCandidateId: string | null;
  getCandidateCoverUrl: (candidate: EnrichmentCandidate) => string | null;
  onItemUpdate: () => void | Promise<void>;
  onQueueRemoveItem: (itemId: string) => void | Promise<void>;
};

export type AppRoutesChangesProps = ChangesFeatureView;

export type AppRoutesOrganizerProps = OrganizerFeature;

export type AppRoutesImportProps = {
  onImportCancel: () => void;
  onImportStart: (request: ImportRequest) => Promise<void>;
  /** Library preference read by Import; owned by Settings. */
  libraryRoot: string | null;
  /** Library preference read by Import; owned by Organizer. */
  template: string;
};

export type AppRoutesSettingsProps = SettingsFeature;

export type AppRoutesMissingFilesProps = {
  /** Library preference read by Missing files; owned by Settings. */
  libraryRoot: string | null;
  missingFiles: MissingFileItem[];
  onRelinkMissing: (fileId: string) => void | Promise<void>;
  onRemoveMissing: (fileId: string) => void | Promise<void>;
  onRemoveAllMissing: () => void | Promise<void>;
  onRescanMissing: () => void | Promise<void>;
};

export type AppRoutesEditProps = {
  previousView: View;
  onItemUpdate: () => void | Promise<void>;
  editCoverUrl: string | null;
  detailsVersion: number;
  matchQuery: string;
  onMatchQueryChange: (value: string) => void;
  matchLoading: boolean;
  matchCandidates: EnrichmentCandidate[];
  onMatchSearch: (query: string) => void | Promise<void>;
  onMatchApply: (candidate: EnrichmentCandidate) => void | Promise<void>;
  matchApplyingId: string | null;
  onQueueRemoveItem: (itemId: string) => void | Promise<void>;
  getCandidateCoverUrl: (candidate: EnrichmentCandidate) => string | null;
};

export type AppRoutesTagsProps = {
  tags: Tag[];
  newTagName: string;
  setNewTagName: Dispatch<SetStateAction<string>>;
  newTagColor: string;
  setNewTagColor: Dispatch<SetStateAction<string>>;
  handleCreateTag: () => void | Promise<void>;
  handleUpdateTag: (tagId: string, name: string, color: string) => void | Promise<void>;
};

export type AppRoutesEreaderProps = Omit<EreaderRouteProps, "libraryItems">;

export type AppRoutesProps = {
  view: View;
  setView: Dispatch<SetStateAction<View>>;
  isDesktop: boolean;
  library: AppRoutesLibraryProps;
  enrich: AppRoutesEnrichProps;
  inbox: AppRoutesInboxProps;
  duplicates: AppRoutesDuplicatesProps;
  fix: AppRoutesFixProps;
  changes: AppRoutesChangesProps;
  organizer: AppRoutesOrganizerProps;
  importer: AppRoutesImportProps;
  settings: AppRoutesSettingsProps;
  missingFiles: AppRoutesMissingFilesProps;
  edit: AppRoutesEditProps;
  tags: AppRoutesTagsProps;
  ereader: AppRoutesEreaderProps;
};
