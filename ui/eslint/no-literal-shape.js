// Design rule: corners and elevation come from the scale tokens (docs/design.md).

import { CSS_WIDE, scaleRule } from "./scale-rule.js";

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

export const noLiteralShape = scaleRule({
  description: "Radius and shadow only through tokens",
  prefixes: ["--radius-", "--shadow-"],
  message:
    "Use var(--radius-key|code|row|card|surface|full) for corners and var(--shadow-raised|tooltip|menu|dialog) for elevation (docs/design.md).",
  governs: (property) => (RADIUS.test(property) ? radius : property === "box-shadow" ? shadow : null),
});
