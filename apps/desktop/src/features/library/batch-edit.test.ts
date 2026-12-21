import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

// Execute the actual callback bodies with controlled services and state setters.
// This keeps the legacy component covered without introducing a DOM test runner.
function callback(file: string, start: string, end: string, scope: Record<string, unknown>) {
  const source = readFileSync(new URL(file, import.meta.url), "utf8");
  const body = source.split(start)[1]?.split(end)[0];
  assert.ok(body, `Callback boundary missing: ${start}`);
  const js = ts.transpile(`const handler = ${body};`, { target: ts.ScriptTarget.ES2022 });
  return new Function(...Object.keys(scope), `${js}; return handler;`)(...Object.values(scope));
}

const panel = "../../components/library/BatchOperationsBar.tsx";
const metadata = "../../hooks/useMetadataActions.ts";

for (const outcome of ["busy", "error", "success"]) {
  test(`batch Save preserves panel and draft on ${outcome}`, async () => {
    let reset = 0;
    let closed = 0;
    let applying = false;
    const apply = callback(metadata, "const handleApplyBatchMetadata = useCallback(\n    ", ",\n    [begin, complete", {
      isTauri: () => true,
      begin: () => outcome === "busy" ? null : "token",
      setScanStatus: () => {}, complete: () => {}, fail: () => {},
      invoke: () => {},
      runLibraryMutationPipeline: async () => {
        if (outcome === "error") throw new Error("locked");
        return { result: { itemsUpdated: 1, filesQueued: 0, changesQueued: 0, categoriesUpdated: 1 } };
      },
    });
    const save = callback(panel, "const handleApplyBatch = ", ";\n\n    const handleRemoveSelected", {
      batchApplying: false, batchRemoving: false, selectedBatchCount: 1,
      batchClearPublishedYear: false, parsedBatchYear: { value: null, invalid: false },
      batchClearSeriesIndex: false, parsedBatchSeriesIndex: { value: null, invalid: false },
      selectedBatchItemIds: new Set(["book"]), batchCategories: ["History"],
      parsedBatchAuthors: [], batchAuthorMode: "append", batchClearLanguage: false,
      batchLanguage: "", batchClearSeries: false, batchSeries: "", batchClearTags: false,
      batchTagIds: [], batchTagMode: "append", onApplyBatchMetadata: apply,
      resetBatchDraft: () => { reset++; }, onClose: () => { closed++; },
      setBatchApplying: (value: boolean) => { applying = value; },
    });
    await save();
    assert.equal(reset, outcome === "success" ? 1 : 0);
    assert.equal(closed, outcome === "success" ? 1 : 0);
    assert.equal(applying, false);
  });
}

test("Reset clears every destructive flag before another field is edited", () => {
  const values: Record<string, unknown> = {};
  const setters = ["Categories", "TagIds", "AuthorInput", "AuthorsFocused", "Language", "Series", "SeriesIndexInput", "YearInput", "TagMode", "ShowAdvanced", "AuthorMode", "ClearLanguage", "ClearSeries", "ClearSeriesIndex", "ClearPublishedYear", "ClearTags"];
  const scope: Record<string, unknown> = { clearAuthorSuggestions: () => {} };
  for (const name of setters) {
    scope[`set${name === "AuthorsFocused" || name === "ShowAdvanced" ? "" : "Batch"}${name}`] = (value: unknown) => { values[name] = value; };
    if (name.startsWith("Clear")) values[name] = true;
  }
  callback(panel, "const resetBatchDraft = useCallback(", ", [clearAuthorSuggestions]", scope)();
  for (const name of setters.filter((name) => name.startsWith("Clear"))) assert.equal(values[name], false, name);
});
