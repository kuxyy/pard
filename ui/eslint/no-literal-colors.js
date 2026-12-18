// Architecture rule: colors and fonts only through semantic tokens (docs/design.md, ADR-0009).
// Flags hex colors, color functions, named colors, literal font families, and unknown semantic
// token variables in CSS and TS/TSX outside src/themes/.

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const COLOR_FUNCTIONS = new Set([
  "rgb", "rgba", "hsl", "hsla", "hwb", "lab", "lch", "oklab", "oklch", "color", "color-mix",
]);

// Read the canonical color token list from a built-in theme JSON (every one is verified against
// COLOR_TOKENS by src/themes/themes.test.ts) so new tokens work without duplicating the list here.
const THEME_PATH = resolve(dirname(fileURLToPath(import.meta.url)), "../src/themes/ayu-dark.json");
const tokenTheme = JSON.parse(readFileSync(THEME_PATH, "utf8"));

export const COLOR_TOKEN_VARS = new Set(
  Object.keys(tokenTheme.colors).map((token) => `--${token.replaceAll("/", "-")}`),
);
export const FONT_TOKEN_VARS = new Set(["--font-ui", "--font-mono"]);
// Whole `box-shadow` values, not colors: they go in no other color property.
const SHADOWS_PATH = resolve(dirname(THEME_PATH), "shadows.json");
export const SHADOW_TOKEN_VARS = new Set(
  Object.keys(JSON.parse(readFileSync(SHADOWS_PATH, "utf8")).dark).map((token) => `--${token.replaceAll("/", "-")}`),
);
export const ALL_TOKEN_VARS = new Set([...COLOR_TOKEN_VARS, ...FONT_TOKEN_VARS, ...SHADOW_TOKEN_VARS]);

const TOKEN_PREFIXES = [
  "--bg-",
  "--text-",
  "--border-",
  "--accent",
  "--overlay",
  "--danger",
  "--status-",
  "--priority-",
  "--check-",
  "--font-",
  "--shadow-",
];

const COLOR_CSS_PROPS = new Set([
  "color",
  "background",
  "background-color",
  "background-image",
  "border",
  "border-color",
  "border-top",
  "border-top-color",
  "border-right",
  "border-right-color",
  "border-bottom",
  "border-bottom-color",
  "border-left",
  "border-left-color",
  "outline",
  "outline-color",
  "fill",
  "stroke",
  "box-shadow",
  "text-shadow",
  "caret-color",
  "accent-color",
  "text-decoration-color",
]);

const COLOR_JSX_STYLE_PROPS = new Set([
  "color",
  "background",
  "backgroundColor",
  "borderColor",
  "borderTopColor",
  "borderRightColor",
  "borderBottomColor",
  "borderLeftColor",
  "outlineColor",
  "fill",
  "stroke",
  "caretColor",
  "accentColor",
  "textDecorationColor",
]);

const COLOR_SVG_ATTRS = new Set(["fill", "stroke", "stopColor", "floodColor", "lightingColor"]);

// Standard CSS Level 4 named colors (excluding keywords like transparent, currentColor, none).
const NAMED_COLORS = new Set([
  "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black",
  "blanchedalmond", "blue", "blueviolet", "brown", "burlywood", "cadetblue", "chartreuse",
  "chocolate", "coral", "cornflowerblue", "cornsilk", "crimson", "cyan", "darkblue", "darkcyan",
  "darkgoldenrod", "darkgray", "darkgreen", "darkgrey", "darkkhaki", "darkmagenta",
  "darkolivegreen", "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen",
  "darkslateblue", "darkslategray", "darkslategrey", "darkturquoise", "darkviolet", "deeppink",
  "deepskyblue", "dimgray", "dimgrey", "dodgerblue", "firebrick", "floralwhite", "forestgreen",
  "fuchsia", "gainsboro", "ghostwhite", "gold", "goldenrod", "gray", "green", "greenyellow",
  "grey", "honeydew", "hotpink", "indianred", "indigo", "ivory", "khaki", "lavender",
  "lavenderblush", "lawngreen", "lemonchiffon", "lightblue", "lightcoral", "lightcyan",
  "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon",
  "lightseagreen", "lightskyblue", "lightslategray", "lightslategrey", "lightsteelblue",
  "lightyellow", "lime", "limegreen", "linen", "magenta", "maroon", "mediumaquamarine",
  "mediumblue", "mediumorchid", "mediumpurple", "mediumseagreen", "mediumslateblue",
  "mediumspringgreen", "mediumturquoise", "mediumvioletred", "midnightblue", "mintcream",
  "mistyrose", "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange",
  "orangered", "orchid", "palegoldenrod", "palegreen", "paleturquoise", "palevioletred",
  "papayawhip", "peachpuff", "peru", "pink", "plum", "powderblue", "purple", "rebeccapurple",
  "red", "rosybrown", "royalblue", "saddlebrown", "salmon", "sandybrown", "seagreen", "seashell",
  "sienna", "silver", "skyblue", "slateblue", "slategray", "slategrey", "snow", "springgreen",
  "steelblue", "tan", "teal", "thistle", "tomato", "turquoise", "violet", "wheat", "white",
  "whitesmoke", "yellow", "yellowgreen",
]);

const MESSAGE =
  "Use a semantic token, such as var(--text-primary), instead of a literal color. New colors go in src/themes/*.json (docs/design.md).";

/** A font is a font token, or `inherit`, which hands on the parent's token (the reset in base.css). */
const isFontToken = (text) => /\bvar\(--font-(?:ui|mono)\)/.test(text) || /^\s*inherit\s*$/i.test(text);

const FONT_MESSAGE =
  "Use var(--font-ui), or a monospace class from src/base.css for code and git, instead of a literal font family (docs/design.md › Typography).";

const unknownTokenMessage = (name) =>
  `Unknown semantic token ${name}. Use a token defined in src/themes/tokens.ts (docs/design.md › Semantic tokens).`;

const VAR_RE = /\bvar\(\s*(--[a-z0-9-]+)\b/gi;

function isTokenNamespace(name) {
  return TOKEN_PREFIXES.some((prefix) => name.startsWith(prefix));
}

function collectDeclaredCustomProps(sourceCode) {
  const declared = new Set();
  const re = /(?:^|[{;\s])(--[a-z0-9-]+)\s*:/gi;
  for (const match of sourceCode.text.matchAll(re)) {
    declared.add(match[1].toLowerCase());
  }
  return declared;
}

/** @type {import("eslint").Rule.RuleModule} */
export const noLiteralColorsCss = {
  meta: {
    type: "problem",
    docs: { description: "Colors, fonts and token variables only through semantic tokens" },
    schema: [],
  },
  create(context) {
    const { lexer } = context.sourceCode;
    const declaredVars = collectDeclaredCustomProps(context.sourceCode);
    return {
      Declaration(node) {
        const property = node.property.toLowerCase();
        const text = context.sourceCode.getText(node.value);

        const isColorProp = COLOR_CSS_PROPS.has(property);
        const isFontProp = property === "font-family" || property === "font";
        let reportedUnknownFontVar = false;

        for (const match of text.matchAll(VAR_RE)) {
          const varName = match[1].toLowerCase();
          if (declaredVars.has(varName)) continue;
          if (isFontProp) {
            if (!ALL_TOKEN_VARS.has(varName)) {
              context.report({ node, message: unknownTokenMessage(varName) });
              reportedUnknownFontVar = true;
            }
          } else if (isColorProp) {
            const shadow = property === "box-shadow" && SHADOW_TOKEN_VARS.has(varName);
            if (!COLOR_TOKEN_VARS.has(varName) && !shadow) {
              context.report({ node, message: unknownTokenMessage(varName) });
            }
          } else if (isTokenNamespace(varName) && !ALL_TOKEN_VARS.has(varName)) {
            context.report({ node, message: unknownTokenMessage(varName) });
          }
        }

        if (isFontProp && !reportedUnknownFontVar && !isFontToken(text)) {
          context.report({ node, message: FONT_MESSAGE });
        }
      },
      Hash(node) {
        context.report({ node, message: MESSAGE });
      },
      Function(node) {
        if (COLOR_FUNCTIONS.has(node.name.toLowerCase())) context.report({ node, message: MESSAGE });
      },
      Identifier(node) {
        if (lexer.matchType("named-color", node).matched) context.report({ node, message: MESSAGE });
      },
    };
  },
};

const HEX = /#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})\b/i;
const FUNC = new RegExp(`\\b(?:${[...COLOR_FUNCTIONS].join("|")})\\(`, "i");

function propertyKeyName(prop) {
  if (prop.computed) return null;
  if (prop.key.type === "Identifier") return prop.key.name;
  if (prop.key.type === "Literal" && typeof prop.key.value === "string") return prop.key.value;
  return null;
}

function isInsideJsxStyle(node) {
  let current = node.parent;
  while (current) {
    if (
      current.type === "JSXAttribute" &&
      current.name.type === "JSXIdentifier" &&
      current.name.name === "style"
    ) {
      return true;
    }
    if (current.type === "JSXElement" || current.type === "FunctionDeclaration" || current.type === "ArrowFunctionExpression") {
      return false;
    }
    current = current.parent;
  }
  return false;
}

function staticStringValue(node) {
  if (node.type === "Literal" && typeof node.value === "string") return node.value;
  if (node.type === "TemplateLiteral" && node.expressions.length === 0) {
    return node.quasis[0]?.value.cooked ?? null;
  }
  return null;
}

/** @type {import("eslint").Rule.RuleModule} */
export const noLiteralColorsTs = {
  meta: {
    type: "problem",
    docs: { description: "Colors, fonts and token variables only through semantic tokens" },
    schema: [],
  },
  create(context) {
    const checkText = (node, text) => {
      if (HEX.test(text) || FUNC.test(text)) {
        context.report({ node, message: MESSAGE });
        return;
      }
      for (const match of text.matchAll(VAR_RE)) {
        const varName = match[1].toLowerCase();
        if (isTokenNamespace(varName) && !ALL_TOKEN_VARS.has(varName)) {
          context.report({ node, message: unknownTokenMessage(varName) });
        }
      }
    };
    return {
      Literal(node) {
        if (typeof node.value === "string") checkText(node, node.value);
      },
      TemplateElement(node) {
        checkText(node, node.value.raw);
      },
      Property(node) {
        const key = propertyKeyName(node);
        if (key === null || !isInsideJsxStyle(node)) return;
        const val = staticStringValue(node.value);
        if (val === null) return;
        if (key === "fontFamily") {
          if (!isFontToken(val)) {
            context.report({ node: node.value, message: FONT_MESSAGE });
          }
          return;
        }
        if (COLOR_JSX_STYLE_PROPS.has(key)) {
          const trimmed = val.trim().toLowerCase();
          if (NAMED_COLORS.has(trimmed)) {
            context.report({ node: node.value, message: MESSAGE });
          }
        }
      },
      JSXAttribute(node) {
        if (node.name.type !== "JSXIdentifier" || !COLOR_SVG_ATTRS.has(node.name.name)) return;
        if (!node.value) return;
        const valueNode = node.value.type === "JSXExpressionContainer" ? node.value.expression : node.value;
        const val = staticStringValue(valueNode);
        if (val === null) return;
        if (NAMED_COLORS.has(val.trim().toLowerCase())) {
          context.report({ node: valueNode, message: MESSAGE });
        }
      },
    };
  },
};
