// Design rule: a screen with nothing to show yet uses <EmptyState> (docs/design.md › Empty state),
// centered in the area it fills, not a bare line of text in the top-left corner.
// Flags text that reads as an empty, loading or waiting state ("No issues", "Loading…",
// "Waiting for…", "Nothing…") written straight into a block element (p, div, h1–h6, section,
// main, li). Inline elements (span, button, kbd) are values and labels, not states, and are left
// alone, as are props such as <EmptyState title="No issues">.

const STATE = /^(?:no|nothing|loading|waiting|empty)\b/i;
const BLOCKS = new Set(["p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "section", "main", "li"]);

const MESSAGE =
  "An empty, loading or waiting state uses <EmptyState title text> from src/screens/EmptyState.tsx, centered in the area it fills (docs/design.md › Empty state). An inline note in a list, a field or a status line keeps its element: disable this rule on that line with the reason.";

/** The texts a JSX child can show: literal text, or the strings of a condition's branches. */
function texts(node) {
  switch (node.type) {
    case "JSXText":
      return [node];
    case "JSXExpressionContainer":
      return texts(node.expression);
    case "Literal":
      return typeof node.value === "string" ? [node] : [];
    case "TemplateLiteral":
      return node.quasis.length > 0 ? [node.quasis[0]] : [];
    case "ConditionalExpression":
      return [...texts(node.consequent), ...texts(node.alternate)];
    case "LogicalExpression":
      return texts(node.right);
    default:
      return [];
  }
}

function textOf(node) {
  if (node.type === "JSXText") return node.value;
  if (node.type === "TemplateElement") return node.value.cooked ?? "";
  return String(node.value);
}

/** @type {import("eslint").Rule.RuleModule} */
export const emptyState = {
  meta: { type: "suggestion", docs: { description: "Empty states go through <EmptyState>" }, schema: [] },
  create(context) {
    return {
      JSXElement(element) {
        const name = element.openingElement.name;
        if (name.type !== "JSXIdentifier" || !BLOCKS.has(name.name)) return;
        // How the element starts decides: "No issues match" is a state, "3 issues, no…" is not. A
        // condition first counts by each of its branches.
        const lead = element.children.find((c) =>
          c.type === "JSXText"
            ? c.value.trim() !== ""
            : !(c.type === "JSXExpressionContainer" && c.expression.type === "JSXEmptyExpression"),
        );
        if (lead === undefined) return;
        for (const t of texts(lead)) {
          if (STATE.test(textOf(t).trim())) context.report({ node: t, message: MESSAGE });
        }
      },
    };
  },
};
