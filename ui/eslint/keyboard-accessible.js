// Keyboard-first UI rule (docs/prd.md › Keyboard, docs/design.md):
// 1. Non-interactive elements with onClick/onDoubleClick must use <button type="button">, a
//    keyboard-managed composite ARIA role (such as role="option"), or onKeyDown + tabIndex.
// 2. Positive tabIndex values are forbidden (they break natural Tab order).
// 3. <button> must declare an explicit type ("button", "submit" or "reset").
// 4. A button can still receive click focus with tabIndex={-1}. Keep it in the accessibility tree.

const NON_INTERACTIVE_TAGS = new Set([
  "div",
  "span",
  "li",
  "p",
  "section",
  "article",
  "header",
  "footer",
  "main",
  "nav",
  "aside",
  "tr",
  "td",
  "th",
  "img",
  "svg",
]);

// Composite ARIA widget roles whose keyboard navigation lives on the parent container
// (e.g., role="listbox" with aria-activedescendant or roving tabIndex).
const COMPOSITE_ITEM_ROLES = new Set([
  "option",
  "menuitem",
  "menuitemcheckbox",
  "menuitemradio",
  "tab",
  "treeitem",
  "gridcell",
  "row",
]);

const KEY_HANDLERS = new Set(["onKeyDown", "onKeyUp", "onKeyPress"]);

function getAttr(opening, name) {
  return opening.attributes.find(
    (attr) =>
      attr.type === "JSXAttribute" &&
      attr.name.type === "JSXIdentifier" &&
      attr.name.name === name,
  );
}

function hasSpread(opening) {
  return opening.attributes.some((attr) => attr.type === "JSXSpreadAttribute");
}

function staticString(attr) {
  if (!attr?.value) return null;
  if (attr.value.type === "Literal" && typeof attr.value.value === "string") {
    return attr.value.value;
  }
  if (
    attr.value.type === "JSXExpressionContainer" &&
    attr.value.expression.type === "Literal" &&
    typeof attr.value.expression.value === "string"
  ) {
    return attr.value.expression.value;
  }
  return null;
}

function staticNumber(attr) {
  if (!attr?.value) return null;
  if (attr.value.type === "Literal") {
    const n = Number(attr.value.value);
    return Number.isNaN(n) ? null : n;
  }
  if (attr.value.type === "JSXExpressionContainer") {
    const expr = attr.value.expression;
    if (expr.type === "Literal" && (typeof expr.value === "number" || typeof expr.value === "string")) {
      const n = Number(expr.value);
      return Number.isNaN(n) ? null : n;
    }
    if (
      expr.type === "UnaryExpression" &&
      (expr.operator === "+" || expr.operator === "-") &&
      expr.argument.type === "Literal" &&
      typeof expr.argument.value === "number"
    ) {
      return expr.operator === "-" ? -expr.argument.value : expr.argument.value;
    }
  }
  return null;
}

/** @type {import("eslint").Rule.RuleModule} */
export const keyboardAccessible = {
  meta: {
    type: "problem",
    docs: { description: "Enforce keyboard-first interactive elements, tabIndex, and button types" },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type !== "JSXIdentifier") return;
        const tag = opening.name.name;

        const hidden = getAttr(opening, "aria-hidden");
        if (tag === "button" && hidden && (
          hidden.value === null || staticString(hidden) === "true" ||
          (hidden.value.type === "JSXExpressionContainer" &&
            hidden.value.expression.type === "Literal" && hidden.value.expression.value === true)
        )) {
          context.report({
            node: hidden,
            message: "Remove aria-hidden from the button. For a decorative mark inside a keyboard-managed option, use a span and handle selection on the option.",
          });
        }

        // 1. Positive tabIndex breaks natural keyboard focus order.
        const tabIndexAttr = getAttr(opening, "tabIndex");
        if (tabIndexAttr) {
          const val = staticNumber(tabIndexAttr);
          if (val !== null && val > 0) {
            context.report({
              node: tabIndexAttr,
              message: `Avoid positive tabIndex (${val}): it breaks natural keyboard focus order. Use tabIndex={0} or tabIndex={-1}.`,
            });
          }
        }

        // 2. <button> must specify an explicit type attribute.
        if (tag === "button" && !getAttr(opening, "type") && !hasSpread(opening)) {
          context.report({
            node: opening,
            message:
              'Specify an explicit type ("button", "submit" or "reset") on <button> so Enter does not accidentally submit a surrounding form.',
          });
        }

        // 3. Clickable non-interactive elements must be keyboard-accessible.
        if (!NON_INTERACTIVE_TAGS.has(tag)) return;
        const clickAttr = getAttr(opening, "onClick") ?? getAttr(opening, "onDoubleClick");
        if (!clickAttr) return;

        const role = staticString(getAttr(opening, "role"));
        if (role !== null && COMPOSITE_ITEM_ROLES.has(role)) return;

        const hasKeyHandler = opening.attributes.some(
          (attr) =>
            attr.type === "JSXAttribute" &&
            attr.name.type === "JSXIdentifier" &&
            KEY_HANDLERS.has(attr.name.name),
        );
        if (hasKeyHandler && tabIndexAttr) return;

        context.report({
          node: clickAttr,
          message: `Use a <button type="button"> instead of a clickable <${tag}>, or wire keyboard access with onKeyDown + tabIndex (or a keyboard-managed ARIA role such as role="option").`,
        });
      },
    };
  },
};
