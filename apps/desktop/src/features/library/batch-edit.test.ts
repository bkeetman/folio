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

test("the visible Save handler leaves the review open when Save is busy", async () => {
  const events: string[] = [];
  const save = callback(panel, "const handleSaveBatch = ", ";\n\n    const handleRemoveSelected", {
    review: { itemIds: ["frozen"] }, batchApplying: false, results: null,
    setBatchApplying: (value: boolean) => events.push(`busy ${value}`),
    t: () => "Try again",
    onBusyChange: () => {},
    setSaveMessage: (value: string | null) => events.push(value ?? "clear message"),
    onApplyBatchMetadata: async (_review: unknown, books: Array<{ itemId: string }>) => {
      events.push(`save ${books.map(({ itemId }) => itemId).join(",")}`);
      return false;
    },
    setResults: () => assert.fail("Busy Save must preserve the draft and outcomes"),
  });
  await save();
  assert.deepEqual(events.slice(0, 3), ["busy true", "clear message", "save frozen"]);
  assert.match(events[3], /Try again/);
  assert.equal(events.at(-1), "busy false");
});
