// Design rule: a fixed size that has a token is written as the token (docs/design.md › Shape).

import { SCALE_TOKENS, scaleRule } from "./scale-rule.js";

const PROPERTY = /^((min|max)-)?(height|width|block-size|inline-size)$/;
const PIXELS = /^\+?(\d*\.?\d+(e[+-]?\d+)?)px$/i;

const pixels = (value) => (PIXELS.test(value) ? Number(PIXELS.exec(value)[1]) : null);

/** The `--size-*` tokens of src/themes/scale.css, by their value in pixels. */
const SIZES = new Map();
for (const [name, value] of SCALE_TOKENS) {
  if (!name.startsWith("--size-")) continue;
  SIZES.set(pixels(value), [...(SIZES.get(pixels(value)) ?? []), `var(${name})`]);
}

// Only a whole part of the value: in `calc(100vw - 16px)` the 16px is a margin, not an icon.
const size = { token: () => false, literal: (part) => !SIZES.has(pixels(part)) };

export const noLiteralSize = scaleRule({
  description: "Sizes that have a token are written as the token",
  prefixes: ["--size-"],
  message: (part) => {
    const tokens = SIZES.get(pixels(part));
    return tokens
      ? `Use ${tokens.join(" or ")} from src/themes/scale.css, whichever names what this is; if neither does, add a --size-* token for it (docs/design.md › Shape).`
      : "Use a --size-* token declared in src/themes/scale.css (docs/design.md › Shape).";
  },
  governs: (property) => (PROPERTY.test(property) ? size : null),
});
