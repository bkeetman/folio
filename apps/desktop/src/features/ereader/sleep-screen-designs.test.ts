import { strict as assert } from "node:assert";
import { test } from "node:test";
import { Resvg } from "@resvg/resvg-js";
import { designCount, generateSleepDesign, screenSizes } from "./sleep-screen-designs";

test("original gallery generation is deterministic, compact and self-contained", () => {
  const results = new Set<string>();
  for (let i = 0; i < designCount; i++) {
    const svg = generateSleepDesign(i);
    assert.equal(generateSleepDesign(i), svg);
    assert.ok(svg.length < 50000);
    assert.doesNotMatch(svg, /<image|<text|gradient|filter|href=/i);
    results.add(svg);
  }
  assert.equal(results.size, designCount);
  assert.throws(() => generateSleepDesign(-1));
});

for (let i = 0; i < designCount; i++) {
  test(`gallery design ${i + 1} rasterizes at every Kobo preset`, () => {
    for (const size of screenSizes) {
      const [width, height] = size.split("x").map(Number);
      const image = new Resvg(generateSleepDesign(i, width, height), { font: { loadSystemFonts: false } }).render();
      assert.equal(image.width, width);
      assert.equal(image.height, height);
      const png = image.asPng();
      assert.equal(png.subarray(1, 4).toString(), "PNG");
      // Actual raster output must include substantial ink and paper, not an empty SVG.
      const pixels = image.pixels;
      let black = 0; let white = 0;
      for (let p = 0; p < pixels.length; p += 4) {
        if (pixels[p] < 32) black++;
        if (pixels[p] > 223) white++;
      }
      assert.ok(black > width * height * .005 && white > width * height * .005);
    }
  });
}
