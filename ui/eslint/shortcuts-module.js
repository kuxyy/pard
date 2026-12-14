// Design rule: keyboard shortcuts live in src/shortcuts/ (docs/design.md › Shortcuts). The rest of
// the UI names them by id: `pressed(e, "list.status")`, `chips("list.status")`.
//
// Flags, outside that folder:
// - reading the key or a modifier of a keyboard event (`e.key`, `e.ctrlKey`);
// - comparing a `.key` or `.code` with a key's name (`x.key === "Escape"`, `case "j":`);
// - a <kbd> written by hand (use KeyChips, KeyButton or the footer's hints);
// - `aria-keyshortcuts` written by hand (use ariaKeys);
// - a list of key chips written by hand (`shortcut: ["G", "I"]`, use chips);
// - a sentence that names a key (`Press M to unmute`, use keyText);
// - a type of its own for a key press (use KeyPress).

import { namesShortcut } from "./placeholder-keys.js";

const HOW = "Declare it in src/shortcuts/registry.ts and refer to it by id (docs/design.md › Shortcuts).";

const messages = {
  read: `Read keys with pressed(e, id), not from the event. ${HOW}`,
  kbd: `Draw keys with KeyChips, KeyButton or a footer hint from src/shortcuts/, not a <kbd>. ${HOW}`,
  aria: `Use aria-keyshortcuts={ariaKeys(id)}. ${HOW}`,
  chips: `Use chips(id) for key chips. ${HOW}`,
  text: `Build the key into the sentence with keyText(id). ${HOW}`,
  type: `Type a key press as KeyPress from src/shortcuts/registry.ts. ${HOW}`,
};

const EVENT_KEYS = new Set(["key", "code", "keyCode", "which", "ctrlKey", "metaKey", "altKey", "shiftKey", "getModifierState"]);
const KEY_NAME = /^(?:.|Enter|Escape|Tab|Delete|Backspace|Home|End|PageUp|PageDown|Shift|Control|Alt|Meta|Arrow(?:Up|Down|Left|Right)|F\d{1,2}|Key[A-Z]|Digit\d)$/;
const CHIP = /^(?:[A-Z0-9/,.?[\]↵↑↓←→⌘⇧⌥]|Ctrl|Cmd|Mod|Shift|Alt|Enter|Esc|Escape|Delete|Tab|Space)$/;

const isKeyboardType = (node) => {
  if (!node) return false;
  if (node.type === "TSUnionType") return node.types.some(isKeyboardType);
  if (node.type !== "TSTypeReference") return false;
  const name = node.typeName;
  return (name.type === "TSQualifiedName" ? name.right.name : name.name) === "KeyboardEvent";
};

/** Whether a function is written where a key event is passed: `onKeyDown={…}`, a key listener. */
function isKeyHandler(fn) {
  const parent = fn.parent;
  if (parent?.type === "JSXExpressionContainer") {
    return parent.parent.type === "JSXAttribute" && /^onKey/.test(parent.parent.name.name);
  }
  return (
    parent?.type === "CallExpression" &&
    parent.arguments[1] === fn &&
    parent.callee.type === "MemberExpression" &&
    parent.callee.property.name === "addEventListener" &&
    parent.arguments[0]?.type === "Literal" &&
    String(parent.arguments[0].value).startsWith("key")
  );
}

const readsKey = (node) =>
  // `e.key`, `e.key.toLowerCase()`
  (node.type === "MemberExpression" && (node.property.name === "key" || node.property.name === "code")) ||
  (node.type === "CallExpression" && node.callee.type === "MemberExpression" && readsKey(node.callee.object));

const isKeyName = (node) => node?.type === "Literal" && typeof node.value === "string" && KEY_NAME.test(node.value);

/** Whether a list holds a chip typed by hand, also as a branch: `[on ? "L" : "A"]`. */
function writtenChips(list) {
  const literal = (e) =>
    (e?.type === "Literal" && typeof e.value === "string" && CHIP.test(e.value)) ||
    (e?.type === "ConditionalExpression" && (literal(e.consequent) || literal(e.alternate)));
  return list.elements.some(literal);
}

/** @type {import("eslint").Rule.RuleModule} */
export const shortcutsModule = {
  meta: {
    type: "problem",
    docs: { description: "Keyboard shortcuts are declared, read and drawn only in src/shortcuts/" },
    schema: [],
  },
  create(context) {
    if (/[\\/]src[\\/]shortcuts[\\/]/.test(context.filename) || /^src[\\/]shortcuts[\\/]/.test(context.filename)) return {};
    const report = (node, id) => context.report({ node, message: messages[id] });

    const checkParams = (fn) => {
      for (const [i, param] of fn.params.entries()) {
        const typed = isKeyboardType(param.typeAnnotation?.typeAnnotation);
        if (!typed && !(i === 0 && isKeyHandler(fn))) continue;
        if (param.type === "ObjectPattern") {
          for (const p of param.properties) if (p.type === "Property" && EVENT_KEYS.has(p.key.name)) report(p, "read");
          continue;
        }
        if (param.type !== "Identifier") continue;
        const variable = context.sourceCode.getDeclaredVariables(fn).find((v) => v.name === param.name);
        for (const { identifier } of variable?.references ?? []) {
          const member = identifier.parent;
          if (member.type === "MemberExpression" && member.object === identifier && EVENT_KEYS.has(member.property.name)) {
            report(member, "read");
          }
        }
      }
    };

    const checkText = (node, text) => {
      if (namesShortcut(text)) report(node, "text");
    };

    return {
      ArrowFunctionExpression: checkParams,
      FunctionExpression: checkParams,
      FunctionDeclaration: checkParams,
      BinaryExpression(node) {
        if (!["===", "!==", "==", "!="].includes(node.operator)) return;
        if ((readsKey(node.left) && isKeyName(node.right)) || (readsKey(node.right) && isKeyName(node.left))) {
          report(node, "read");
        }
      },
      SwitchStatement(node) {
        if (readsKey(node.discriminant) && node.cases.some((c) => isKeyName(c.test))) report(node.discriminant, "read");
      },
      JSXOpeningElement(node) {
        if (node.name.name === "kbd") report(node, "kbd");
      },
      JSXAttribute(node) {
        const prop = node.name.name;
        const list = node.value?.expression;
        if ((prop === "keys" || prop === "shortcut") && list?.type === "ArrayExpression" && writtenChips(list)) {
          report(node, "chips");
        }
        if (prop !== "aria-keyshortcuts" || !node.value) return;
        const written = (v) =>
          v.type === "Literal" ||
          v.type === "TemplateLiteral" ||
          (v.type === "JSXExpressionContainer" && written(v.expression)) ||
          (v.type === "ConditionalExpression" && (written(v.consequent) || written(v.alternate)));
        if (written(node.value)) report(node, "aria");
      },
      Property(node) {
        const name = node.key.name ?? node.key.value;
        if ((name !== "shortcut" && name !== "keys") || node.value.type !== "ArrayExpression") return;
        if (writtenChips(node.value)) report(node.value, "chips");
      },
      Literal(node) {
        if (typeof node.value === "string") checkText(node, node.value);
      },
      TemplateElement(node) {
        checkText(node, node.value.cooked ?? node.value.raw);
      },
      JSXText(node) {
        checkText(node, node.value);
      },
      TSPropertySignature(node) {
        if (["ctrlKey", "metaKey", "altKey", "shiftKey"].includes(node.key.name)) report(node, "type");
      },
    };
  },
};
