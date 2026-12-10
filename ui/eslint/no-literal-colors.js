// Architecture rule: colors only through semantic tokens (docs/design.md, ADR-0009).
// Flags hex colors, color functions and named colors, and font families not taken from a
// token, in CSS outside src/themes/.

const COLOR_FUNCTIONS = new Set([
  "rgb", "rgba", "hsl", "hsla", "hwb", "lab", "lch", "oklab", "oklch", "color", "color-mix",
]);

const MESSAGE =
  "Use a semantic token, such as var(--text-primary), instead of a literal color. New colors go in src/themes/*.json (docs/design.md).";

const FONT_MESSAGE =
  "Use var(--font-ui) or var(--font-mono) instead of a literal font family (docs/design.md › Typography).";

/** @type {import("eslint").Rule.RuleModule} */
export const noLiteralColorsCss = {
  meta: { type: "problem", docs: { description: "Colors only through semantic tokens" }, schema: [] },
  create(context) {
    const { lexer } = context.sourceCode;
    return {
      Declaration(node) {
        const property = node.property.toLowerCase();
        if (property !== "font-family" && property !== "font") return;
        const text = context.sourceCode.getText(node.value);
        if (!/\bvar\(--font-(?:ui|mono)\)/.test(text)) context.report({ node, message: FONT_MESSAGE });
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

/** @type {import("eslint").Rule.RuleModule} */
export const noLiteralColorsTs = {
  meta: { type: "problem", docs: { description: "Colors only through semantic tokens" }, schema: [] },
  create(context) {
    const check = (node, text) => {
      if (HEX.test(text) || FUNC.test(text)) context.report({ node, message: MESSAGE });
    };
    return {
      Literal(node) {
        if (typeof node.value === "string") check(node, node.value);
      },
      TemplateElement(node) {
        check(node, node.value.raw);
      },
    };
  },
};
