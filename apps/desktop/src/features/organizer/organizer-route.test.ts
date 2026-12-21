import { doesNotMatch, equal, match } from "node:assert/strict";
import { test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import type { OrganizePlan, OrganizerLog } from "../../types/library";
import {
  actionableOrganizeEntries,
  organizeCompleteMessage,
  organizePlanFailedMessage,
  organizePlanMessage,
  organizeProgressPercent,
  organizeQueuedMessage,
  organizeQueueFailedMessage,
} from "./organizer-model";
import { OrganizerRoute } from "./OrganizerRoute";
import type {
  OrganizerFeature,
  OrganizerFeatureActions,
  OrganizerFeatureState,
} from "./useOrganizerFeature";

const actions: OrganizerFeatureActions = {
  setMode: () => undefined,
  setTemplate: () => undefined,
  planOrganize: async () => null,
  applyOrganize: async () => undefined,
};

const baseState: OrganizerFeatureState = {
  mode: "copy",
  libraryRoot: "/tmp/fixture-library",
  template: "{Author}/{Title}.{ext}",
  plan: null,
  status: null,
  progress: null,
  organizing: false,
  log: null,
};

function plan(actionsByFile: string[]): OrganizePlan {
  return {
    mode: "copy",
    library_root: "/tmp/fixture-library",
    template: "{Author}/{Title}.{ext}",
    entries: actionsByFile.map((action, index) => ({
      file_id: `f${index}`,
      source_path: `/tmp/inbox/book-${index}.epub`,
      target_path: `/tmp/fixture-library/Author/Book ${index}.epub`,
      action,
    })),
  };
}

function render(state: Partial<OrganizerFeatureState> = {}): string {
  const feature: OrganizerFeature = { state: { ...baseState, ...state }, actions };
  return renderToStaticMarkup(createElement(OrganizerRoute, { feature }));
}

test("renders from its own feature without the shell", () => {
  const html = render();
  // The title lives in the top toolbar (sections/route-header.ts), not in the route.
  doesNotMatch(html, /<h1/);
  match(html, /value="\/tmp\/fixture-library"/);
  match(html, /value="\{Author\}\/\{Title\}\.\{ext\}"/);
  match(html, /Generate Preview/);
  doesNotMatch(html, /Preview \(/);
});

test("queueing is disabled until a plan has actionable entries", () => {
  const disabledQueue = /<button[^>]*disabled=""[^>]*>Queue for Review<\/button>/;
  match(render(), disabledQueue);
  match(render({ plan: plan(["skip"]) }), disabledQueue);
  match(render({ plan: plan(["skip"]) }), /No changes needed based on current settings\./);
  const ready = render({ plan: plan(["move", "skip", "copy"]) });
  doesNotMatch(ready, disabledQueue);
  match(ready, /Preview \(2 items\)/);
});

test("a running organize shows progress and disables both actions", () => {
  const html = render({
    organizing: true,
    status: "Prepared 2 actions.",
    progress: { itemId: "", status: "processing", message: null, current: 1, total: 4 },
  });
  match(html, /Prepared 2 actions\./);
  match(html, /width:25%/);
  match(html, /1\/4/);
  equal((html.match(/<button[^>]*disabled=""/g) ?? []).length, 2);
});

test("the last run lists organizer errors", () => {
  const log: OrganizerLog = {
    id: "log-1",
    createdAt: 0,
    processed: 3,
    errors: 1,
    entries: [
      { action: "move", from: "/tmp/inbox/a.epub", to: "/tmp/lib/a.epub", timestamp: 0, error: "Permission denied" },
    ],
  };
  const html = render({ log });
  match(html, /3 applied, 1 errors/);
  match(html, /Permission denied/);
});

test("outcome messages are the single text for panel, status line and inline status", () => {
  equal(organizePlanMessage(plan(["move", "skip"])), "Prepared 1 actions.");
  equal(organizePlanMessage(plan(["skip"])), "No changes needed based on current settings.");
  equal(organizeQueuedMessage(3), "Queued 3 organize changes for review.");
  equal(organizeQueuedMessage(0), "No organize changes to queue.");
  equal(
    organizeCompleteMessage({ total: 4, processed: 3, skipped: 0, errors: 1 }),
    "Organizer complete: 3 applied, 1 errors.",
  );
  equal(organizePlanFailedMessage(new Error("denied")), "Could not prepare organize plan: denied");
  equal(organizeQueueFailedMessage("busy"), "Could not queue organize changes: busy");
});

test("progress and actionable helpers", () => {
  equal(actionableOrganizeEntries(null).length, 0);
  equal(organizeProgressPercent(null), 0);
  equal(organizeProgressPercent({ itemId: "", status: "processing", message: null, current: 5, total: 4 }), 100);
});
