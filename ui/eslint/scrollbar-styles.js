// Design rule: scrollbars are styled once, in src/base.css, so every theme matches
// (docs/design.md › Component measurements). eslint.config.js leaves that file out.
// `scrollbar-gutter` only reserves room and stays allowed.

const PROPERTIES = new Set(["scrollbar-color", "scrollbar-width"]);
const PSEUDO_PREFIX = "-webkit-scrollbar";

const MESSAGE =
  "Scrollbars are styled once, in src/base.css, so every theme matches. Remove this, or change the scrollbar section there.";

/** @type {import("eslint").Rule.RuleModule} */
export const scrollbarStyles = {
  meta: {
    type: "problem",
    docs: { description: "Scrollbar styling only in src/base.css" },
    schema: [],
  },
  create(context) {
    const report = (node) => context.report({ node, message: MESSAGE });
    const checkSelector = (node) => {
      if (node.name.toLowerCase().startsWith(PSEUDO_PREFIX)) report(node);
    };
    return {
      Declaration(node) {
        if (PROPERTIES.has(node.property.toLowerCase())) report(node);
      },
      PseudoElementSelector: checkSelector,
      // `:-webkit-scrollbar`, with one colon, is a typo that still belongs to this rule.
      PseudoClassSelector: checkSelector,
    };
  },
};
