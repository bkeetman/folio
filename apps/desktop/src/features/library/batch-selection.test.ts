import assert from "node:assert/strict";
import test from "node:test";
import { captureBatchSelection, countResultsOutsideBatch } from "./batch-selection";

test("the open batch keeps its original books as search results and live selection change", () => {
  const selection = new Set(["visible", "hidden"]);
  const batch = captureBatchSelection(selection);
  selection.delete("hidden");
  selection.add("new");
  assert.deepEqual([...batch], ["visible", "hidden"]);
  assert.equal(countResultsOutsideBatch(batch, [{ id: "new" }, { id: "hidden" }]), 1);
});
