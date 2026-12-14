// Design rule: every drop-down matches the theme (docs/design.md › Select). The list a native
// <select> opens is drawn by the OS and ignores the tokens, so no screen writes one.

const MESSAGE = "Use <Select> from src/screens/Select.tsx so drop-down menus match the theme; the OS draws a native <select>'s list.";

/** @type {import("eslint").Rule.RuleModule} */
export const noNativeSelect = {
  meta: {
    type: "suggestion",
    docs: { description: "Drop-downs use <Select>, never a native <select>" },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type === "JSXIdentifier" && opening.name.name === "select") {
          context.report({ node: opening, message: MESSAGE });
        }
      },
    };
  },
};
