// Design rule: the app paints only with its own faces (docs/design.md › Typography). The bundled
// fonts are subsets (@fontsource-variable splits each family by unicode-range), and a character
// outside every subset (`→`, `←`, `↵`, `⌘`, an emoji) is drawn by whatever font the system picks.
// Text written in the source may only use characters the bundled UI font holds; anything else is
// an icon (src/icons/). The ranges are read from the packages base.css imports, so a subset
// added there is allowed here without a second list.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
// The UI face decides: the text in the source is UI text. Geist Mono has fewer subsets (no Greek),
// but code is the one place the source writes in it, and that is Latin.
const FAMILIES = ["inter"];

/** The code point ranges of one family: every subset it ships, as [low, high] pairs. */
function rangesOf(family) {
  const file = require.resolve(`@fontsource-variable/${family}/unicode.json`);
  const subsets = JSON.parse(readFileSync(file, "utf8"));
  return Object.values(subsets)
    .flatMap((ranges) => ranges.split(","))
    .map((range) => {
      const [low, high = low] = range.replace("U+", "").split("-");
      return [parseInt(low, 16), parseInt(high.replace("U+", ""), 16)];
    });
}

const BUNDLED = FAMILIES.map(rangesOf);
const held = (ranges, point) => ranges.some(([low, high]) => point >= low && point <= high);

/** Whether the bundled font has a glyph for the character. */
export const isBundled = (point) => BUNDLED.every((ranges) => held(ranges, point));

/** The first character of `text` that a bundled face does not hold, or null. */
export function firstUnbundled(text) {
  for (const char of text) {
    const point = char.codePointAt(0);
    if (point > 0x7f && !isBundled(point)) return char;
  }
  return null;
}

const message = (char) =>
  `"${char}" (U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}) is in no bundled font subset, so the system draws it in a fallback face. Draw it with an icon from src/icons/ (docs/design.md › Typography).`;

/** @type {import("eslint").Rule.RuleModule} */
export const noUnbundledGlyph = {
  meta: {
    type: "problem",
    docs: { description: "Text in the source uses only characters the bundled fonts hold" },
    schema: [],
  },
  create(context) {
    const check = (node, text) => {
      const char = firstUnbundled(text);
      if (char !== null) context.report({ node, message: message(char) });
    };
    return {
      Literal(node) {
        if (typeof node.value !== "string" || node.parent.type === "ImportDeclaration") return;
        check(node, node.value);
      },
      TemplateElement(node) {
        check(node, node.value.cooked ?? node.value.raw);
      },
      JSXText(node) {
        check(node, node.value);
      },
    };
  },
};
