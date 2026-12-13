// Design rule: a field's placeholder holds only words (docs/design.md › Search fields, Comment box).
// A shortcut written into a placeholder ("Comment, Ctrl+Enter to send") vanishes as soon as the
// user types, is shown in `text/muted` (below AA), and is not a key chip. The keys go next to the
// field as <kbd className="key"> chips instead.
//
// Flags a `placeholder` attribute whose text holds a key combination (`Ctrl+`, `+Enter`, `⌘K`) or
// a "Press X" instruction. Literal strings, template literals (with interpolated modifiers such as
// `${MODIFIER}+Enter`), the branches of a condition and a local `const` are all read. Other
// attributes (title, aria-label, aria-keyshortcuts) may name keys and are left alone.

const MODIFIER_PLUS = /(?:^|[^\w])(?:ctrl|control|cmd|command|alt|option|opt|shift|meta|mod|super|win)\s*\+/i;
const PLUS_KEY =
  /\+\s*(?:Enter|Return|Esc|Escape|Tab|Space|Backspace|Delete|Home|End|PageUp|PageDown|Up|Down|Left|Right|F\d{1,2}|[A-Z])(?![\w])/;
const KEY_SYMBOL = /[⌘⌥⇧⌃↵⏎]/;
const PRESS =
  /\b(?:[Pp]ress|[Hh]it)\s+(?:Enter|Return|Esc|Escape|Tab|Space|Ctrl|Cmd|Alt|Shift|[A-Z0-9/?])(?![\w])/;

const MESSAGE =
  "Keep the placeholder to words: a keyboard shortcut in it disappears once the user types and is not shown as a key. Put the keys next to the field as <kbd className=\"key\"> chips (docs/design.md › Search fields, Comment box).";

export function namesShortcut(text) {
  return MODIFIER_PLUS.test(text) || PLUS_KEY.test(text) || KEY_SYMBOL.test(text) || PRESS.test(text);
}

/** The texts a placeholder value can show, each with the node to report. */
function texts(node, context, seen = new Set()) {
  switch (node.type) {
    case "Literal":
      return typeof node.value === "string" ? [{ node, text: node.value }] : [];
    case "JSXExpressionContainer":
      return texts(node.expression, context, seen);
    case "TemplateLiteral":
      // An interpolation stands for a word or a key (`${MODIFIER}`); a space keeps `+Enter` readable.
      return [{ node, text: node.quasis.map((q) => q.value.cooked ?? q.value.raw).join(" ") }];
    case "ConditionalExpression":
      return [...texts(node.consequent, context, seen), ...texts(node.alternate, context, seen)];
    case "LogicalExpression":
      return [...texts(node.left, context, seen), ...texts(node.right, context, seen)];
    case "TSAsExpression":
    case "TSSatisfiesExpression":
      return texts(node.expression, context, seen);
    case "Identifier": {
      if (seen.has(node.name)) return [];
      seen.add(node.name);
      const init = constInit(node, context);
      return init === null ? [] : texts(init, context, seen).map((t) => ({ node, text: t.text }));
    }
    default:
      return [];
  }
}

/** The initializer of a `const` the identifier refers to, when there is one. */
function constInit(identifier, context) {
  let scope = context.sourceCode.getScope(identifier);
  while (scope) {
    const variable = scope.set.get(identifier.name);
    if (variable) {
      const def = variable.defs[0];
      if (
        variable.defs.length === 1 &&
        def.type === "Variable" &&
        def.parent.kind === "const" &&
        def.node.id.type === "Identifier" &&
        def.node.init
      ) {
        return def.node.init;
      }
      return null;
    }
    scope = scope.upper;
  }
  return null;
}

/** @type {import("eslint").Rule.RuleModule} */
export const placeholderKeys = {
  meta: {
    type: "suggestion",
    docs: { description: "Placeholders hold words, never keyboard shortcuts" },
    schema: [],
  },
  create(context) {
    return {
      JSXAttribute(attribute) {
        if (attribute.name.type !== "JSXIdentifier" || attribute.name.name !== "placeholder") return;
        if (!attribute.value) return;
        for (const { node, text } of texts(attribute.value, context)) {
          if (namesShortcut(text)) context.report({ node, message: MESSAGE });
        }
      },
    };
  },
};
