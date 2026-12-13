// Design rule: every hover hint matches the theme (docs/design.md › Tooltip). The browser's `title`
// tooltip is drawn by the OS and ignores the tokens, so no intrinsic element takes the attribute.
// A component's prop named `title` (<EmptyState title=…>) is not an attribute and is not flagged.

const MESSAGE = "Use <Tooltip> so hover hints match the theme; the native title tooltip ignores it.";

// Elements whose `title` is their accessible name, which a tooltip cannot replace: a frame has no
// other way to be named to a screen reader moving between frames.
const EXEMPT = new Set(["iframe"]);

/** @type {import("eslint").Rule.RuleModule} */
export const noNativeTitle = {
  meta: {
    type: "suggestion",
    docs: { description: "Hover hints use <Tooltip>, never the title attribute" },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type !== "JSXIdentifier") return;
        const tag = opening.name.name;
        if (!/^[a-z]/.test(tag) || EXEMPT.has(tag)) return;
        for (const attribute of opening.attributes) {
          if (attribute.type === "JSXAttribute" && attribute.name.name === "title") {
            context.report({ node: attribute, message: MESSAGE });
          }
        }
      },
    };
  },
};
