import { test } from "node:test";
import assert from "node:assert/strict";

import { validateTheme } from "./contrast.ts";
import { generateTheme } from "./generate.ts";
import {
  colorAsHex,
  decodeColor,
  duplicateDraft,
  editDraft,
  newDraft,
  presetGenerator,
  reattach,
  savedTheme,
  setColor,
  setInputs,
  setKind,
  type CustomTheme,
} from "./generator-editor.ts";
import presets from "./presets.json" with { type: "json" };
import { BUILT_IN_THEMES, DEFAULT_THEME } from "./tokens.ts";

test("duplicating a preset brings its inputs, which give the preset's own colors", () => {
  for (const { name } of presets) {
    const source = BUILT_IN_THEMES.find((theme) => theme.name === name) as CustomTheme;
    const draft = duplicateDraft(source, `${name} Copy`);
    assert.deepEqual(draft.colors, source.colors);
    assert.notEqual(draft.colors, source.colors);
    assert.deepEqual(draft.generator, presetGenerator(name));
    // Regenerating from the stored form loses nothing: a near grey keeps its hue.
    assert.deepEqual(reattach(draft).colors, source.colors, name);
    assert.deepEqual(savedTheme(draft).generator, presetGenerator(name));
  }
});

test("a theme with no inputs is edited color by color only", () => {
  const source = BUILT_IN_THEMES.find((theme) => theme.name === "Ayu Dark") as CustomTheme;
  const draft = duplicateDraft(source, "Ayu Dark Copy");
  assert.equal(draft.generator, null);
  assert.equal(setInputs(draft, { contrast: 90 }), draft);
  const edited = setColor(draft, "accent", "#112233");
  assert.equal(edited.detached, false);
  assert.equal("generator" in savedTheme(edited), false);
});

test("each control regenerates the colors with generateTheme", () => {
  const draft = setInputs(newDraft("Mine", "dark"), { base: "#101820", accent: "#3366FF", contrast: 70 });
  const expected = generateTheme({ name: "Mine", kind: "dark", base: "#101820", accent: "#3366FF", contrast: 70 });
  assert.deepEqual(draft.colors, expected.colors);
  assert.deepEqual(validateTheme(expected), []);
  assert.deepEqual(savedTheme(draft), {
    name: "Mine",
    kind: "dark",
    colors: expected.colors,
    generator: { base: "#101820", accent: "#3366FF", contrast: 70 },
  });
});

test("switching kind mirrors the base lightness and regenerates", () => {
  const dark = newDraft("Mine", "dark");
  const light = setKind(dark, "light");
  assert.notEqual(light.generator?.base, dark.generator?.base);
  const red = Number.parseInt(colorAsHex(light.generator?.base ?? "").slice(1, 3), 16);
  assert.ok(red > 200, "a light theme starts from a light base");
  assert.deepEqual(
    light.colors,
    generateTheme({ name: "Mine", kind: "light", base: light.generator?.base ?? "", accent: decodeColor(light.generator?.accent ?? "") ?? "", contrast: 27 }).colors,
  );
});

test("a picked base is kept as picked, whatever the kind", () => {
  assert.equal(setInputs(newDraft("Mine", "dark"), { base: "#F0F0F0" }).generator?.base, "#F0F0F0");
});

test("switching kind on a detached theme keeps its colors and still mirrors the base for later", () => {
  const edited = setColor(newDraft("Mine", "dark"), "accent", "#112233");
  const light = setKind(edited, "light");
  assert.deepEqual(light.colors, edited.colors);
  assert.notEqual(light.generator?.base, edited.generator?.base);
  assert.deepEqual(reattach(light).generator, light.generator);
});

test("editing a color by hand detaches the theme: the controls stop and the inputs are dropped", () => {
  const edited = setColor(newDraft("Mine", "dark"), "accent", "#112233");
  assert.equal(edited.detached, true);
  assert.equal(edited.colors.accent, "#112233");
  assert.equal(setInputs(edited, { contrast: 90 }), edited);
  assert.equal(setKind(edited, "light").colors.accent, "#112233");
  assert.equal("generator" in savedTheme(edited), false);

  const back = reattach(edited);
  assert.equal(back.detached, false);
  assert.notEqual(back.colors.accent, "#112233");
  assert.ok(savedTheme(back).generator);
});

test("reopening a saved generated theme restores its inputs and keeps its colors", () => {
  const stored: CustomTheme = {
    name: "Mine",
    kind: "dark",
    colors: { ...DEFAULT_THEME.colors, accent: "#123456" },
    generator: { base: "#101820", accent: "#3366FF", contrast: 70 },
  };
  const draft = editDraft(stored);
  assert.deepEqual(draft.generator, stored.generator);
  assert.equal(draft.colors.accent, "#123456");
  assert.deepEqual(savedTheme(draft).generator, stored.generator);
});

test("an lch() out of range is not a stored color, and the generator's math survives one", () => {
  for (const text of ["lch(500 50 30)", "lch(1e300 0 0)", "lch(-1 0 0)", "lch(50 -1 0)"]) {
    assert.equal(decodeColor(text), null, text);
  }
  assert.deepEqual(decodeColor("lch(100 0 0)"), [100, 0, 0]);
  const theme = generateTheme({ name: "Wild", kind: "dark", base: [500, 0, 0], accent: [500, 50, 30], contrast: 30 });
  assert.deepEqual(validateTheme(theme), []);
});
