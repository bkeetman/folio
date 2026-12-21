import { ok } from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  composite,
  contrastRatio,
  parseColor,
  readThemeTokens,
  type Rgba,
} from "./contrast";

/**
 * Issue #18: sidebar normal, hover and active states meet WCAG 2.x contrast in
 * both themes, computed from the real token values in src/index.css.
 * Text: 4.5:1 (all sidebar labels are under 18px). Non-text indicators
 * (active bar, focus ring, status dot, state fills that carry meaning): 3:1.
 */

const css = readFileSync(new URL("../../index.css", import.meta.url), "utf8");
const THEMES = {
  light: readThemeTokens(css, ":root"),
  dark: readThemeTokens(css, ':root[data-theme="dark"]'),
} as const;

// Tailwind palette values used literally by the sidebar.
const EMERALD_600 = parseColor("#059669");

const TEXT_MIN = 4.5;
const NON_TEXT_MIN = 3;

function surfaces(theme: keyof typeof THEMES) {
  const tokens = THEMES[theme];
  const token = (name: string): Rgba => {
    const value = tokens[name];
    ok(value, `${theme}: ${name} is defined`);
    return parseColor(value);
  };
  const sidebar = token("--app-surface");
  return {
    token,
    sidebar,
    hover: composite(token("--app-surface-hover"), sidebar),
    active: composite(token("--app-surface-active"), sidebar),
  };
}

function atLeast(ratio: number, min: number, label: string) {
  ok(ratio >= min, `${label}: ${ratio.toFixed(2)}:1 is below ${min}:1`);
}

for (const theme of Object.keys(THEMES) as Array<keyof typeof THEMES>) {
  test(`${theme}: item label text meets 4.5:1 in normal, hover and active states`, () => {
    const { token, sidebar, hover, active } = surfaces(theme);
    const ink = token("--app-ink");
    atLeast(contrastRatio(ink, sidebar), TEXT_MIN, "normal");
    atLeast(contrastRatio(ink, hover), TEXT_MIN, "hover");
    atLeast(contrastRatio(ink, active), TEXT_MIN, "active");
  });

  test(`${theme}: the active indicator bar meets 3:1 against its fill and the sidebar`, () => {
    const { token, sidebar, active } = surfaces(theme);
    const bar = token("--app-accent-strong");
    atLeast(contrastRatio(bar, active), NON_TEXT_MIN, "bar vs active fill");
    atLeast(contrastRatio(bar, sidebar), NON_TEXT_MIN, "bar vs sidebar");
  });

  test(`${theme}: the keyboard focus ring meets 3:1 in every state`, () => {
    const { token, sidebar, hover, active } = surfaces(theme);
    const ring = token("--app-accent");
    atLeast(contrastRatio(ring, sidebar), NON_TEXT_MIN, "ring vs normal");
    atLeast(contrastRatio(ring, hover), NON_TEXT_MIN, "ring vs hover");
    atLeast(contrastRatio(ring, active), NON_TEXT_MIN, "ring vs active");
  });

  test(`${theme}: group headings meet 4.5:1`, () => {
    const { token, sidebar } = surfaces(theme);
    atLeast(contrastRatio(token("--app-ink-muted"), sidebar), TEXT_MIN, "group heading");
  });

  test(`${theme}: count badges meet 4.5:1 on normal, hover and active rows`, () => {
    const { token, sidebar, hover, active } = surfaces(theme);
    const text = token("--app-accent-text");
    for (const [label, row] of [["normal", sidebar], ["hover", hover], ["active", active]] as const) {
      atLeast(contrastRatio(text, row), TEXT_MIN, `badge on ${label}`);
    }
  });

  test(`${theme}: the destructive Clear Library Data item meets 4.5:1`, () => {
    const { token, sidebar, hover } = surfaces(theme);
    const danger = token("--app-danger");
    atLeast(contrastRatio(danger, sidebar), TEXT_MIN, "danger normal");
    atLeast(contrastRatio(danger, hover), TEXT_MIN, "danger hover");
  });

  test(`${theme}: the eReader connection dot meets 3:1 in both states`, () => {
    const { token, sidebar, active } = surfaces(theme);
    for (const [label, dot] of [["connected", EMERALD_600], ["disconnected", token("--app-ink-muted")]] as const) {
      atLeast(contrastRatio(dot, sidebar), NON_TEXT_MIN, `${label} dot on sidebar`);
      atLeast(contrastRatio(dot, active), NON_TEXT_MIN, `${label} dot on active row`);
    }
  });
}
