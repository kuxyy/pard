// Design rule: type comes from the scale tokens (docs/design.md › Typography).

import { CSS_WIDE, scaleRule } from "./scale-rule.js";

const style = (suffix) => (name) => name.startsWith("--type-") && name.endsWith(`-${suffix}`);
const keyword = (part) => CSS_WIDE.has(part.toLowerCase());
// `normal` is the font's own line height, and no extra tracking.
const keywordOrNormal = (part) => keyword(part) || part.toLowerCase() === "normal";

const PROPERTIES = {
  "font-size": {
    token: style("size"),
    // `em` and `%` scale with the surrounding text; only the file that sets `relativeSizes`
    // (src/base.css, where the type utilities live) may use them.
    literal: (part, { relativeSizes }) => keyword(part) || (relativeSizes === true && /^\d*\.?\d+(em|%)$/.test(part)),
  },
  "font-weight": { token: (name) => name.startsWith("--weight-") || style("weight")(name), literal: keyword },
  "line-height": { token: style("line"), literal: keywordOrNormal },
  "letter-spacing": { token: style("tracking"), literal: keywordOrNormal },
  // The shorthand would carry literals past the four rules above.
  font: { token: () => false, literal: keyword },
};

export const noLiteralType = scaleRule({
  description: "Type only through the scale tokens",
  prefixes: ["--type-", "--weight-"],
  message:
    "Use var(--type-<style>-size|line|weight|tracking) or var(--weight-*) from src/themes/scale.css, in the longhand properties (docs/design.md › Typography).",
  governs: (property) => (Object.hasOwn(PROPERTIES, property) ? PROPERTIES[property] : null),
});
