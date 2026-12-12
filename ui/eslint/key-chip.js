// Design rule: a keyboard key on screen is a key chip (docs/design.md › Key): a <kbd> element with
// a chip class (`key`, or a screen's own `*-key`, such as `palette-key`), so it gets the token
// colors, the mono font token and the 3 px corners, and assistive technology reads it as a key.
//
// Flags two slips:
// - a <kbd> written in JSX without a class: the browser draws it as plain text in its own
//   monospace font, outside the font tokens (Markdown's <kbd> comes from the description's HTML,
//   not JSX, and is styled by `.markdown kbd`);
// - the `key` class on another element (`<span className="key">D</span>`): it looks like a key
//   but is not marked up as one.
// A className built at runtime is trusted, and so is a spread of props.

const KEY_CLASS = /^(?:key|[a-z0-9-]+-key)$/;

const UNSTYLED_MESSAGE =
  'Give this <kbd> a key chip class, such as className="key" (docs/design.md › Key): without one the browser draws it as plain text in its own monospace font.';
const NOT_KBD_MESSAGE =
  'Write a keyboard key as <kbd className="key">, not another element with the key class (docs/design.md › Key), so it is marked up as a key.';

/** The class names a className value surely holds, or null when it is built at runtime. */
function staticClasses(value) {
  if (value.type === "Literal" && typeof value.value === "string") return value.value.split(/\s+/);
  if (value.type !== "JSXExpressionContainer") return null;
  const expr = value.expression;
  if (expr.type === "Literal" && typeof expr.value === "string") return expr.value.split(/\s+/);
  if (expr.type === "TemplateLiteral") {
    // Only words fully written between interpolations count: `key ${x}` holds `key`.
    const marked = expr.quasis.map((q) => q.value.cooked ?? q.value.raw).join("\u0000");
    return marked.split(/\s+/).filter((word) => !word.includes("\u0000"));
  }
  return null;
}

/** @type {import("eslint").Rule.RuleModule} */
export const keyChip = {
  meta: {
    type: "suggestion",
    docs: { description: "Keyboard keys are <kbd> key chips" },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type !== "JSXIdentifier") return;
        const tag = opening.name.name;
        if (!/^[a-z]/.test(tag)) return;
        if (opening.attributes.some((a) => a.type === "JSXSpreadAttribute")) return;
        const className = opening.attributes.find(
          (a) => a.type === "JSXAttribute" && a.name.type === "JSXIdentifier" && a.name.name === "className",
        );
        if (tag === "kbd") {
          if (!className || !className.value) {
            context.report({ node: opening, message: UNSTYLED_MESSAGE });
            return;
          }
          const classes = staticClasses(className.value);
          if (classes !== null && !classes.some((c) => KEY_CLASS.test(c))) {
            context.report({ node: className, message: UNSTYLED_MESSAGE });
          }
          return;
        }
        if (!className || !className.value) return;
        const classes = staticClasses(className.value);
        if (classes !== null && classes.includes("key")) {
          context.report({ node: className, message: NOT_KBD_MESSAGE });
        }
      },
    };
  },
};
