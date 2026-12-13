// Design rule: a button never prints its shortcut; its <Tooltip> does (docs/design.md › Tooltip).
//
// Flags a key chip (a <kbd>, or an element with the `key` class) anywhere inside a <button> or an
// element with role="button". Chips beside a field, in a legend line or in the shortcut column of a
// menu or command-palette row are outside a button and stay.

const MESSAGE = "Show shortcuts in the button's <Tooltip>, not inside the button (docs/design.md › Tooltip).";

/** An attribute's value when it is written out, else null. */
function staticValue(opening, name) {
  const attribute = opening.attributes.find(
    (a) => a.type === "JSXAttribute" && a.name.type === "JSXIdentifier" && a.name.name === name,
  );
  const value = attribute?.value;
  if (!value) return null;
  const expr = value.type === "JSXExpressionContainer" ? value.expression : value;
  if (expr.type === "Literal") return typeof expr.value === "string" ? expr.value : null;
  if (expr.type === "TemplateLiteral") {
    // Only words fully written between interpolations count.
    return expr.quasis.map((q) => q.value.cooked ?? q.value.raw).join("\u0000");
  }
  return null;
}

const isKeyChip = (opening) =>
  opening.name.name === "kbd" || (staticValue(opening, "className")?.split(/\s+/).includes("key") ?? false);

const isButton = (opening) =>
  (opening.name.type === "JSXIdentifier" && opening.name.name === "button") || staticValue(opening, "role") === "button";

/** @type {import("eslint").Rule.RuleModule} */
export const shortcutInTooltip = {
  meta: {
    type: "suggestion",
    docs: { description: "Buttons show their shortcut in a tooltip" },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type !== "JSXIdentifier" || !isKeyChip(opening)) return;
        // From the chip's own element up: a chip that is itself the button counts too.
        for (let node = opening.parent; node; node = node.parent) {
          if (node.type === "JSXElement" && isButton(node.openingElement)) {
            context.report({ node: opening, message: MESSAGE });
            return;
          }
        }
      },
    };
  },
};
