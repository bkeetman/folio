import assert from "node:assert/strict";
import test from "node:test";
import { runBatchSave, type BatchBookState } from "./batch-save";

test("retry saves only failed catalog entries and writes only unfinished EPUBs", async () => {
  const calls: string[] = [];
  const previous: BatchBookState[] = [
    { itemId: "saved", catalog: "saved", files: [{ id: "done", status: "applied" }, { id: "failed", status: "error" }] },
    { itemId: "failed", catalog: "failed", files: [] },
    { itemId: "unchanged", catalog: "unchanged", files: [] },
  ];
  const result = await runBatchSave(previous, {
    save: async (id) => {
      calls.push(`save ${id}`);
      return { itemId: id, catalog: "saved", epubIds: ["new"], error: null };
    },
    write: async (ids) => {
      calls.push(`write ${ids.join(",")}`);
      return ids.map((id) => ({ id, status: "applied" }));
    },
  }, () => {});
  assert.deepEqual(calls, ["write failed", "save failed", "write new"]);
  assert.ok(result.every(({ files }) => files.every(({ status }) => status === "applied")));
});
