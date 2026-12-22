import { test } from "node:test";
import assert from "node:assert/strict";
// eslint-disable-next-line pard/no-ui-network -- a test that reads the app's own style sheets; nothing here ships
import { readdirSync, readFileSync } from "node:fs";

import { BUILT_IN_THEMES, COLOR_TOKENS, SHADOW_TOKENS, SHADOWS, applyTheme, cssVar, type ThemeFile } from "./tokens.ts";
import { CHECK_ICON_BACKGROUNDS, CHECK_ICON_TOKENS, HUE_BACKGROUNDS, HUE_TOKENS, MUTED_BACKGROUNDS, PROSE_BACKGROUNDS, contrast, validateTheme } from "./contrast.ts";
import { DERIVATION_SOURCES, DERIVED_TOKENS, deriveMissingTokens } from "./derive.ts";
import { applyAppearance, applyLiveThemePreview } from "./appearance.ts";

/** The CSS variables `apply` sets. */
function varsSetBy(apply: (root: HTMLElement) => void): Map<string, string> {
  const vars = new Map<string, string>();
  apply({ style: { setProperty: (name: string, value: string) => vars.set(name, value), colorScheme: "" } } as unknown as HTMLElement);
  return vars;
}

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} has every shadow token, however it is applied`, () => {
    for (const vars of [
      varsSetBy((root) => applyTheme(theme, root)),
      varsSetBy((root) => applyAppearance({ theme: theme.name, ui_font: null, mono_font: null, themes: [] }, root)),
      varsSetBy((root) => applyLiveThemePreview(theme, { ui_font: null, mono_font: null }, theme, root)),
    ]) {
      for (const token of SHADOW_TOKENS) {
        assert.ok(SHADOWS[theme.kind][token], token);
        assert.equal(vars.get(cssVar(token)), SHADOWS[theme.kind][token], token);
      }
    }
  });
}

// Depth (docs/design.md › Shadows): a black shadow cannot show on a near-black window, so in a dark
// theme every raised layer also catches a faint light on its top edge.
test("a raised layer in a dark theme catches light on its top edge, over a shadow", () => {
  for (const token of ["shadow/raised", "shadow/control", "shadow/primary", "shadow/tooltip", "shadow/menu", "shadow/dialog"] as const) {
    const value = SHADOWS.dark[token];
    assert.match(value, /^inset 0 1px 0 #FFFFFF[0-9A-F]{2}, /, `${token} starts with a light top edge`);
    assert.match(value, /, 0 [0-9]+px [0-9]+px/, `${token} casts a shadow below the edge`);
  }
});

test("a custom theme takes the shadows of its family, light or dark", () => {
  for (const base of BUILT_IN_THEMES) {
    const mine = { name: "Mine", kind: base.kind, colors: base.colors };
    const vars = varsSetBy((root) => applyLiveThemePreview(mine, { ui_font: null, mono_font: null }, undefined, root));
    assert.equal(vars.get("--shadow-menu"), SHADOWS[base.kind]["shadow/menu"]);
  }
  assert.notEqual(SHADOWS.dark["shadow/menu"], SHADOWS.light["shadow/menu"]);
});

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} has exact tokens and passes AA`, () => {
    const known = new Set<string>(COLOR_TOKENS);
    assert.deepEqual(Object.keys(theme.colors).filter((t) => !known.has(t)), []);
    assert.deepEqual(validateTheme(theme), []);
  });
}

test("contrast matches the WCAG reference values", () => {
  assert.equal(contrast("#000000", "#FFFFFF").toFixed(2), "21.00");
  assert.equal(contrast("#777777", "#FFFFFF").toFixed(2), "4.48");
});

test("an imported theme with a missing token is rejected, naming the token", () => {
  const colors = { ...(BUILT_IN_THEMES[0] as ThemeFile).colors };
  delete colors["accent"];
  const problems = validateTheme({ name: "Mine", kind: "dark", colors });
  assert.deepEqual(problems, ["accent: missing"]);
});

test("an imported theme below AA is rejected, naming the pair", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  const problems = validateTheme({
    name: "Low contrast",
    kind: "dark",
    colors: { ...base.colors, "text/secondary": "#30343C" },
  });
  assert.ok(problems.some((p) => p.startsWith("text/secondary on bg/app")), problems.join("\n"));
});

test("the focus-ring exemption only covers the two light themes it names", () => {
  const ayuLight = BUILT_IN_THEMES.find((t) => t.name === "Ayu Light") as ThemeFile;
  const problems = validateTheme({ ...ayuLight, name: "Ayu Light copy" });
  assert.ok(problems.some((p) => p.startsWith("accent on bg/app (focus ring)")), problems.join("\n"));
});

test("spoofing an exempt built-in name with different colors does not bypass the focus-ring AA check", () => {
  const ayuLight = BUILT_IN_THEMES.find((t) => t.name === "Ayu Light") as ThemeFile;
  const problems = validateTheme({
    ...ayuLight,
    name: "Ayu Light",
    colors: { ...ayuLight.colors, accent: "#F5F5F5" },
  });
  assert.ok(problems.some((p) => p.startsWith("accent on bg/app (focus ring)")), problems.join("\n"));
});

test("empty name and invalid kind are rejected", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  const problems = validateTheme({ name: "   ", kind: "midnight", colors: base.colors });
  assert.ok(problems.some((p) => p.startsWith("name:")), problems.join("\n"));
  assert.ok(problems.some((p) => p.startsWith("kind:")), problems.join("\n"));
});

test("missing token does not hide AA contrast failures on other valid pairs", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  const colors: Record<string, string> = { ...base.colors, "text/secondary": "#1A1E26" };
  delete colors["check/queued"];
  const problems = validateTheme({ name: "Partial", kind: "dark", colors });
  assert.ok(problems.includes("check/queued: missing"), problems.join("\n"));
  assert.ok(problems.some((p) => p.startsWith("text/secondary on bg/app")), problems.join("\n"));
});

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} check icons reach 3:1 on every background they sit on`, () => {
    const file = `ui/src/themes/${theme.name.toLowerCase().replaceAll(" ", "-")}.json`;
    const way = theme.kind === "light" ? "Darken" : "Lighten";
    const failures: string[] = [];
    for (const token of CHECK_ICON_TOKENS) {
      for (const { bg, where } of CHECK_ICON_BACKGROUNDS) {
        const fg = theme.colors[token] as string;
        const ratio = contrast(fg, theme.colors[bg] as string);
        if (ratio < 3) {
          failures.push(
            `${token} ${fg} on ${bg} (${where}): ${ratio.toFixed(2)}:1, needs 3:1. ` +
              `${way} ${token} in ${file}, keeping its hue (Pard files are generated: fix generate.ts).`,
          );
        }
      }
    }
    assert.deepEqual(failures, []);
  });
}

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} icon hues reach 3:1 on every background an icon sits on`, () => {
    const failures: string[] = [];
    for (const token of HUE_TOKENS) {
      for (const bg of HUE_BACKGROUNDS) {
        const ratio = contrast(theme.colors[token] ?? "", theme.colors[bg] ?? "");
        if (ratio < 3) failures.push(`${token} on ${bg}: ${ratio.toFixed(2)}:1, needs 3:1. Write the value derive.ts gives.`);
      }
    }
    assert.deepEqual(failures, []);
  });
}

// Rich text (docs/design.md › Code in rich text): the prose is a step quieter than code, which is
// text/primary, on every surface rich text sits on.
for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} draws prose quieter than code and headings`, () => {
    for (const bg of PROSE_BACKGROUNDS) {
      const on = (token: string) => contrast(theme.colors[token] ?? "", theme.colors[bg] ?? "");
      assert.ok(on("text/prose") < on("text/primary"), `${theme.name}: text/prose on ${bg} must be quieter than text/primary`);
      assert.ok(on("text/prose") <= on("text/secondary"), `${theme.name}: text/prose on ${bg} must not be louder than text/secondary`);
    }
  });
}

// A theme saved before text/prose existed gets it by derivation, and the derived value reads at
// AA on every surface rich text sits on, even where the plain mix would not.
for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} derives a readable text/prose when it has none`, () => {
    const older = Object.fromEntries(Object.entries(theme.colors).filter(([token]) => token !== "text/prose"));
    const { colors, derived } = deriveMissingTokens(older, theme.kind);
    assert.ok(derived.has("text/prose"));
    for (const bg of PROSE_BACKGROUNDS) {
      const ratio = contrast(colors["text/prose"] ?? "", colors[bg] ?? "");
      assert.ok(ratio >= 4.5, `${theme.name}: derived text/prose on ${bg} is ${ratio.toFixed(2)}:1`);
    }
  });
}

test("a derived text/prose moves to AA where the plain mix would fall short", () => {
  // Secondary and muted that both fail on this panel: the halfway mix fails too, the derived value must not.
  const colors = { ...(BUILT_IN_THEMES[0] as ThemeFile).colors, "text/secondary": "#3A3A3C", "text/muted": "#2A2A2C" };
  delete (colors as Record<string, string>)["text/prose"];
  const { colors: derived } = deriveMissingTokens(colors, "dark");
  for (const bg of PROSE_BACKGROUNDS) assert.ok(contrast(derived["text/prose"] ?? "", derived[bg] ?? "") >= 4.5, bg);
});

// derive.ts reads a rule's sources from what it has derived so far (syntax/* reads bg/active), so a
// rule that reads a derived token must come after that token's own rule.
test("a derivation reads only tokens derived before it", () => {
  const seen = new Set<string>();
  const derived = new Set<string>(DERIVED_TOKENS);
  for (const [token, sources] of DERIVATION_SOURCES) {
    for (const source of sources) {
      assert.ok(!derived.has(source) || seen.has(source), `${token} reads ${source}: move ${source}'s rule above ${token}'s in derive.ts`);
    }
    seen.add(token);
  }
});

/** The tokens derive.ts adds are written into the hand-made files by its rule, not by taste. */
for (const theme of BUILT_IN_THEMES.filter((t) => !t.name.startsWith("Pard "))) {
  test(`${theme.name} holds the derived values of the newer tokens`, () => {
    const older = Object.fromEntries(Object.entries(theme.colors).filter(([t]) => !(DERIVED_TOKENS as string[]).includes(t)));
    const { colors, derived } = deriveMissingTokens(older, theme.kind);
    assert.deepEqual([...derived], DERIVED_TOKENS);
    assert.deepEqual(theme.colors, colors, `Write the values derive.ts gives into ${theme.name}'s JSON file.`);
  });
}

// The sidebar's resting text (docs/design.md › Sidebar item): AA on bg/app, and quieter than muted.
for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} has sidebar text that reads on bg/app and is quieter than text/muted`, () => {
    const nav = contrast(theme.colors["text/nav"] ?? "", theme.colors["bg/app"] ?? "");
    const muted = contrast(theme.colors["text/muted"] ?? "", theme.colors["bg/app"] ?? "");
    assert.ok(nav >= 4.5, `${theme.name}: text/nav on bg/app is ${nav.toFixed(2)}:1, derive.ts keeps it at 4.5:1`);
    assert.ok(nav < muted, `${theme.name}: text/nav (${nav.toFixed(2)}:1) must be quieter than text/muted (${muted.toFixed(2)}:1)`);
  });
}

test("quiet text below AA on any surface it sits on is rejected, naming the pair", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  for (const bg of ["bg/app", "bg/panel", "bg/hover", "bg/selected", "bg/menu", "bg/hover-menu"]) {
    // That one surface takes the muted text's own color.
    const colors = { ...base.colors, [bg]: base.colors["text/muted"] as string };
    const problems = validateTheme({ name: "Mine", kind: "dark", colors });
    assert.ok(problems.some((p) => p.startsWith(`text/muted on ${bg} `)), `${bg}: ${problems.join("\n")}`);
  }
});

/** Every `{selector, color}` of the app's style sheets. */
function textColors(): { where: string; selector: string; color: string }[] {
  const src = new URL("../", import.meta.url);
  const sheets = readdirSync(src, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".css"));
  return sheets.flatMap((file) => {
    const css = readFileSync(new URL(file.replaceAll("\\", "/"), src), "utf8").replaceAll(/\/\*[\s\S]*?\*\//g, "");
    return [...css.matchAll(/([^{};]+)\{([^{}]*)\}/g)].flatMap(([, selector, body]) => {
      const color = /(?:^|;)\s*color:\s*([^;]+)/.exec(body as string)?.[1]?.trim();
      return color === undefined ? [] : [{ where: file, selector: (selector as string).trim(), color }];
    });
  });
}

test("placeholders, disabled items and separators are drawn in text/faint", () => {
  const decoration = textColors().filter(({ selector }) => /::placeholder|-separator|\[aria-disabled/.test(selector));
  assert.ok(decoration.length >= 6, "the scan no longer finds the app's placeholders");
  assert.deepEqual(
    decoration.filter(({ color }) => color !== "var(--text-faint)"),
    [],
    "Decoration is not text to read: use color: var(--text-faint) (docs/design.md › Semantic tokens).",
  );
});

// Key chips are text/muted, also in the Appearance dialog's footer, on bg/elevated. Built-in (here)
// and generated (generate.test.ts) themes only, so no stored or imported theme starts being rejected.
for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} keeps key chips readable on bg/elevated`, () => {
    const ratio = contrast(theme.colors["text/muted"] ?? "", theme.colors["bg/elevated"] ?? "");
    assert.ok(ratio >= 4.5, `${theme.name}: text/muted on bg/elevated is ${ratio.toFixed(2)}:1, move the lightness of text/muted`);
  });
}

// Hierarchy comes from the text levels: supporting text never reads quieter than quiet text.
// text/muted was raised for AA on every row surface (2026-12-14), so text/secondary (and, in Ayu
// Light, text/primary) rose with it. Built-in themes only: imported ones keep REQUIRED_PAIRS.
for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} keeps its text levels in order on every row surface`, () => {
    for (const bg of MUTED_BACKGROUNDS) {
      const level = (token: string) => contrast(theme.colors[token] ?? "", theme.colors[bg] ?? "");
      const [primary, secondary, muted, faint] = ["text/primary", "text/secondary", "text/muted", "text/faint"].map(level);
      const shown = [primary, secondary, muted, faint].map((n) => n?.toFixed(2)).join(" > ");
      assert.ok((secondary ?? 0) >= 4.5, `${theme.name}: text/secondary on ${bg} is below AA (${shown})`);
      assert.ok(
        (primary ?? 0) >= (secondary ?? 0) && (secondary ?? 0) > (muted ?? 0) && (muted ?? 0) > (faint ?? 0),
        `${theme.name} on ${bg}: primary > secondary > muted > faint must hold, got ${shown}; move the lightness of the level out of order`,
      );
    }
  });
}
