// Design rule: corners and elevation come from the scale tokens (docs/design.md).

import { call, CSS_WIDE, scaleRule, tokenNames } from "./scale-rule.js";

const RADIUS = /^border(-(top|bottom|start|end)-(left|right|start|end))?-radius$/;

const radius = {
  token: (name) => name.startsWith("--radius-"),
  // `0` is a square corner and `50%` a circle.
  literal: (part) => part === "0" || part === "50%" || CSS_WIDE.has(part.toLowerCase()),
};

const shadow = {
  token: (name) => name.startsWith("--shadow-"),
  literal: (part) => part.toLowerCase() === "none" || CSS_WIDE.has(part.toLowerCase()),
};

// Any other filter is not elevation; `drop-shadow()` is, and no token fits inside it.
const filter = { token: () => false, literal: (part) => call(part)?.name !== "drop-shadow" };

export const noLiteralShape = scaleRule({
  description: "Radius and shadow only through tokens",
  prefixes: ["--radius-", "--shadow-"],
  message: `Use var(--radius-${tokenNames("--radius-")}) for corners and box-shadow: var(--shadow-${tokenNames("--shadow-")}) for elevation, never filter: drop-shadow() (docs/design.md).`,
  governs: (property) => {
    if (RADIUS.test(property)) return radius;
    if (property === "box-shadow") return shadow;
    return property === "filter" ? filter : null;
  },
});
