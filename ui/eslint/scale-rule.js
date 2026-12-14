// What the scale lints share: the token names, read from their source (src/themes/scale.css and
// shadows.json), and the walk over CSS values. A rule only says which properties it governs and
// which parts of their values it accepts.

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SHADOW_TOKEN_VARS } from "./no-literal-colors.js";

const SCALE_PATH = resolve(dirname(fileURLToPath(import.meta.url)), "../src/themes/scale.css");

/** Every custom property `css` declares, comments aside. */
export function declaredTokens(css) {
  return new Set([...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(--[a-z0-9-]+)\s*:/gi)].map((m) => m[1]));
}

const TOKEN_VARS = new Set([...declaredTokens(readFileSync(SCALE_PATH, "utf8")), ...SHADOW_TOKEN_VARS]);

/** Keywords that add no value of their own. */
export const CSS_WIDE = new Set(["inherit", "initial", "unset", "revert", "revert-layer"]);

/** The top-level parts of a CSS value, split on spaces, commas and slashes outside parentheses. */
export function parts(value) {
  const found = [];
  let depth = 0;
  let part = "";
  for (const char of value.replace(/\/\*[\s\S]*?\*\//g, " ")) {
    if (char === "(") depth += 1;
    if (char === ")") depth -= 1;
    if (depth === 0 && /[\s,/]/.test(char)) {
      if (part) found.push(part);
      part = "";
    } else {
      part += char;
    }
  }
  if (part) found.push(part);
  return found;
}

/** `name(args)` as `{ name, args }`, or null. */
export function call(part) {
  const match = /^([a-z-]+)\(([\s\S]*)\)$/i.exec(part);
  return match ? { name: match[1].toLowerCase(), args: match[2] } : null;
}

/** Whether `part` is `var(--token)` of a token `fits` accepts, its fallback included. */
function isToken(part, fits) {
  const fn = call(part);
  if (fn?.name !== "var") return false;
  const [name, ...fallback] = parts(fn.args);
  return TOKEN_VARS.has(name) && fits(name) && fallback.every((p) => isToken(p, fits));
}

const VAR_NAME = /\bvar\(\s*(--[a-z0-9-]+)/gi;

/**
 * A lint over one token family.
 *
 * - `prefixes`: the family's variable names; an unknown one is flagged in any property.
 * - `governs(property)`: null, or `{ token(name), literal(part, context) }` saying which tokens and
 *   which non-token parts that property accepts.
 */
export function scaleRule({ description, prefixes, message, governs }) {
  return {
    meta: {
      type: "problem",
      docs: { description },
      schema: [{ type: "object", properties: { relativeSizes: { type: "boolean" } }, additionalProperties: false }],
    },
    create(context) {
      const options = context.options[0] ?? {};
      return {
        Declaration(node) {
          const property = node.property.toLowerCase();
          const value = context.sourceCode.getText(node.value).trim();
          const unknown = [...value.matchAll(VAR_NAME)]
            .map((match) => match[1])
            .filter((name) => prefixes.some((prefix) => name.startsWith(prefix)) && !TOKEN_VARS.has(name));
          for (const name of unknown) {
            context.report({
              node,
              message: `Unknown token ${name}. Use one declared in src/themes/scale.css or shadows.json. ${message}`,
            });
          }
          const rules = governs(property);
          if (!rules || unknown.length > 0) return;
          const bad = parts(value).find((part) => !isToken(part, rules.token) && !rules.literal(part, options));
          if (bad !== undefined) context.report({ node, message: `\`${bad}\` in ${property}: ${message}` });
        },
      };
    },
  };
}
