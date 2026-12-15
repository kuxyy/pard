// What the scale lints share: the token names, read from their source (src/themes/scale.css and
// shadows.json), and the check of one declaration. A rule only says which properties it governs
// and which parts of their values it accepts; the declarations come from CSS files and from the
// inline styles of TS and TSX (style-adapter.js).

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SHADOW_TOKEN_VARS } from "./no-literal-colors.js";
import { styleVisitors } from "./style-adapter.js";

const SCALE_PATH = resolve(dirname(fileURLToPath(import.meta.url)), "../src/themes/scale.css");

/** Every custom property `css` declares and its value, comments aside. */
export function declarations(css) {
  const found = css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(--[a-z0-9-]+)\s*:\s*([^;}]*)/gi);
  return new Map([...found].map((match) => [match[1], match[2].trim()]));
}

/** The custom properties of src/themes/scale.css and their values. */
export const SCALE_TOKENS = declarations(readFileSync(SCALE_PATH, "utf8"));

const TOKEN_VARS = new Set([...SCALE_TOKENS.keys(), ...SHADOW_TOKEN_VARS]);

/** The names after `prefix` in the tokens that start with it, joined for a message: `a|b|c`. */
export function tokenNames(prefix) {
  return [...TOKEN_VARS].filter((name) => name.startsWith(prefix)).map((name) => name.slice(prefix.length)).join("|");
}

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
 * A lint over one token family, in CSS and in inline styles.
 *
 * - `prefixes`: the family's variable names; an unknown one is flagged in any property.
 * - `message`: how to fix it; a string, or a function of the refused part.
 * - `governs(property)`: null, or `{ token(name), literal(part, accepts) }` saying which tokens and
 *   which non-token parts that property accepts. `accepts(part)` judges a part nested in a function.
 */
export function scaleRule({ description, prefixes, message, governs }) {
  const advice = typeof message === "function" ? message : () => message;
  return {
    meta: { type: "problem", docs: { description }, schema: [] },
    create(context) {
      const check = (node, property, value) => {
        const unknown = [...value.matchAll(VAR_NAME)]
          .map((match) => match[1])
          .filter((name) => prefixes.some((prefix) => name.startsWith(prefix)) && !TOKEN_VARS.has(name));
        for (const name of unknown) {
          context.report({
            node,
            message: `Unknown token ${name}. Use one declared in src/themes/scale.css or shadows.json. ${advice(name)}`,
          });
        }
        const rules = governs(property);
        if (!rules || unknown.length > 0) return;
        const accepts = (part) => isToken(part, rules.token) || rules.literal(part, accepts);
        const bad = parts(value.replace(/\s*!important$/i, "")).find((part) => !accepts(part));
        if (bad !== undefined) context.report({ node, message: `\`${bad}\` in ${property}: ${advice(bad)}` });
      };
      return {
        Declaration(node) {
          check(node, node.property.toLowerCase(), context.sourceCode.getText(node.value).trim());
        },
        ...styleVisitors(context, check),
      };
    },
  };
}
