// Design rule: a menu grows from the button that opened it. `placeBox` (src/screens/select-menu.ts)
// says from where, and positioning code sets `--surface-origin`; a CSS declaration would override
// it or go stale when the menu flips. `transform-origin: var(--surface-origin, center)` only reads it.

const MESSAGE =
  "A surface's origin comes from placeBox through positioning code (usePlacement in src/screens/use-popover.ts). Remove this declaration.";

/** @type {import("eslint").Rule.RuleModule} */
export const surfaceOrigin = {
  meta: {
    type: "problem",
    docs: { description: "--surface-origin is set by positioning code, never by CSS" },
    schema: [],
  },
  create(context) {
    return {
      Declaration(node) {
        if (node.property === "--surface-origin") context.report({ node, message: MESSAGE });
      },
    };
  },
};
