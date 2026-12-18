import assert from "node:assert/strict";
import { test } from "node:test";
import { firstUnbundled } from "./no-unbundled-glyph.js";
import { KEY_GLYPHS } from "../src/shortcuts/key-glyphs.ts";
import { chips, SHORTCUTS } from "../src/shortcuts/registry.ts";

// A chip is drawn in the UI font, whose bundled subsets lack arrows, return and the command sign:
// a key named by such a symbol must have an icon in KEY_GLYPHS, or the browser paints it in a
// fallback face (e2e/fonts.spec.ts shows it on a real page).
test("every symbol a key chip says is in the bundled fonts or drawn as an icon", () => {
  const symbols = new Set();
  for (const id of Object.keys(SHORTCUTS)) for (const chip of chips(id)) symbols.add(chip);
  symbols.add("⌘"); // `Mod` on macOS
  const bare = [...symbols].filter((chip) => firstUnbundled(chip) !== null && !(chip in KEY_GLYPHS));
  assert.deepEqual(bare, [], "give these a drawing in src/shortcuts/key-glyphs.ts");
});
