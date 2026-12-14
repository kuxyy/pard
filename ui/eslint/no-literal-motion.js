// Design rule: durations and easings come from the scale tokens (docs/design.md).

import { call, scaleRule } from "./scale-rule.js";

const time = (name) => /^--(speed|duration|delay)-/.test(name);
const easing = (name) => name.startsWith("--ease-");

const TIME = /^-?\d*\.?\d+m?s$/i;
const ZERO_TIME = /^0*\.?0+m?s$/i;
const EASING_KEYWORD = /^(ease(-in|-out|-in-out)?|step-(start|end))$/i;
const EASING_FUNCTION = new Set(["cubic-bezier", "linear", "steps"]);

// Everything else in these properties (names, `none`, `infinite`, counts) is not a design value.
// `0s` means "at once", and the `linear` keyword means "no easing": both are allowed.
function literal(part) {
  const fn = call(part);
  if (fn) return !EASING_FUNCTION.has(fn.name) && fn.name !== "var" && fn.name !== "calc";
  if (TIME.test(part)) return ZERO_TIME.test(part);
  return !EASING_KEYWORD.test(part);
}

const PROPERTIES = {
  transition: (name) => time(name) || easing(name),
  "transition-duration": time,
  "transition-delay": time,
  "transition-timing-function": easing,
  animation: (name) => time(name) || easing(name),
  "animation-duration": time,
  "animation-delay": time,
  "animation-timing-function": easing,
};

export const noLiteralMotion = scaleRule({
  description: "Durations and easings only through the scale tokens",
  prefixes: ["--speed-", "--duration-", "--delay-", "--ease-"],
  message:
    "Use var(--speed-*), var(--duration-*) or var(--delay-*) for times and var(--ease-*) for easings, from src/themes/scale.css (docs/design.md).",
  governs: (property) =>
    Object.hasOwn(PROPERTIES, property) ? { token: PROPERTIES[property], literal } : null,
});
