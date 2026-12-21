import { strict as assert } from "node:assert";
import { test } from "node:test";
import { imagePlacement } from "./sleep-screen-model";
test("fit contains and crop fills with centered placement", () => {
  assert.deepEqual(imagePlacement(200, 100, 100, 100, "fit"), { x: 0, y: 25, width: 100, height: 50 });
  assert.deepEqual(imagePlacement(200, 100, 100, 100, "crop"), { x: -50, y: 0, width: 200, height: 100 });
  assert.throws(() => imagePlacement(0, 100, 100, 100, "fit"));
});
