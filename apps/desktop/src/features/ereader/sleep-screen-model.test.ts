import { strict as assert } from "node:assert";
import { test } from "node:test";
import { imagePlacement } from "./sleep-screen-model";
test("fit contains and crop fills with centered placement", () => {
  assert.deepEqual(imagePlacement(200, 100, 100, 100, "fit"), { x: 0, y: 25, width: 100, height: 50 });
  assert.deepEqual(imagePlacement(200, 100, 100, 100, "crop"), { x: -50, y: 0, width: 200, height: 100 });
  assert.throws(() => imagePlacement(0, 100, 100, 100, "fit"));
});

test("only explicit replacement authorizes the frozen conflicting export", async () => {
  const { resolveSleepConflict } = await import("./sleep-screen-model");
  const request = { folder: "/mock/.kobo/screensaver", name: "moon", bytes: [1, 2], kobo: true };
  assert.deepEqual(resolveSleepConflict(request, "rename"), { kind: "rename" });
  assert.deepEqual(resolveSleepConflict(request, "cancel"), { kind: "cancel" });
  assert.deepEqual(resolveSleepConflict(null, "replace"), { kind: "cancel" });
  assert.deepEqual(resolveSleepConflict(request, "replace"), { kind: "export", request: { ...request, replace: true } });
  assert.equal("replace" in request, false);
});
