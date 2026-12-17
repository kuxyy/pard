// Design rule: a pill's words sit in `.pill-text` (docs/design.md › Pill). `.pill` trims the text
// to its capitals so the words center with the icon or dot; only `.pill-text` carries that trim
// (src/base.css), and text written straight into the pill never gets it.

const MESSAGE =
  'Text inside a pill goes in its own element: wrap it in <span className="pill-text"> so it is centered like the pill\'s icon (docs/design.md › Pill).';

/** Whether `value` (a className's text) has the token `pill`. */
function hasPill(value) {
  return value.split(/\s+/).includes("pill");
}

/** Whether a className attribute's value can name the `pill` token. */
function classNameHasPill(node) {
  if (node === null || node === undefined) return false;
  switch (node.type) {
    case "Literal":
      return typeof node.value === "string" && hasPill(node.value);
    case "JSXExpressionContainer":
      return classNameHasPill(node.expression);
    case "TemplateLiteral":
      return node.quasis.some((q) => hasPill(q.value.cooked ?? ""));
    case "ConditionalExpression":
      return classNameHasPill(node.consequent) || classNameHasPill(node.alternate);
    case "LogicalExpression":
      return classNameHasPill(node.left) || classNameHasPill(node.right);
    default:
      return false;
  }
}

/** Whether an expression can only draw elements (or nothing): not words. */
function drawsElements(node) {
  switch (node.type) {
    case "JSXElement":
    case "JSXFragment":
      return true;
    case "Literal":
      return node.value === null || typeof node.value === "boolean";
    case "Identifier":
      return node.name === "undefined";
    case "ConditionalExpression":
      return drawsElements(node.consequent) && drawsElements(node.alternate);
    case "LogicalExpression":
      return drawsElements(node.right);
    case "CallExpression":
      // `list.map((x) => <b />)` draws elements.
      return node.callee.type === "MemberExpression" && node.callee.property.name === "map";
    default:
      return false;
  }
}

/** @type {import("eslint").Rule.RuleModule} */
export const pillText = {
  meta: {
    type: "suggestion",
    docs: { description: "Text inside a pill goes in a .pill-text element" },
    schema: [],
  },
  create(context) {
    return {
      JSXElement(element) {
        const className = element.openingElement.attributes.find(
          (a) => a.type === "JSXAttribute" && a.name.name === "className",
        );
        if (className === undefined || !classNameHasPill(className.value)) return;
        for (const child of element.children) {
          const words =
            (child.type === "JSXText" && child.value.trim() !== "") ||
            (child.type === "JSXExpressionContainer" &&
              child.expression.type !== "JSXEmptyExpression" &&
              !drawsElements(child.expression));
          if (words) {
            context.report({ node: child, message: MESSAGE });
            return;
          }
        }
      },
    };
  },
};
