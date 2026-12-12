import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import css from "@eslint/css";
import tseslint from "typescript-eslint";
import { noLiteralColorsCss, noLiteralColorsTs } from "./no-literal-colors.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const cssTester = new RuleTester({
  plugins: { css },
  language: "css/css",
});

cssTester.run("no-literal-colors-css", noLiteralColorsCss, {
  valid: [
    "a { color: var(--text-primary); }",
    "a { background: var(--bg-surface); }",
    "a { color: currentColor; }",
    "a { font-family: var(--font-ui); }",
    "code { font: 12px var(--font-mono); }",
  ],
  invalid: [
    { code: "a { color: #fff; }", errors: 1 },
    { code: "a { color: #123456; }", errors: 1 },
    { code: "a { color: red; }", errors: 1 },
    { code: "a { color: rgb(1, 2, 3); }", errors: 1 },
    { code: "a { background: oklch(0.5 0.1 200); }", errors: 1 },
    { code: "a { font-family: Inter, sans-serif; }", errors: 1 },
    { code: "a { font: 12px monospace; }", errors: 1 },
  ],
});

const tsTester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tsTester.run("no-literal-colors-ts", noLiteralColorsTs, {
  valid: [
    'const a = "var(--text-primary)";',
    'const b = <svg stroke="currentColor" />;',
    'const c = "issue#12";',
  ],
  invalid: [
    { code: 'const a = "#ff00aa";', errors: 1 },
    { code: 'const b = "#abc";', errors: 1 },
    { code: 'const c = "rgba(0, 0, 0, 0.5)";', errors: 1 },
    { code: "const d = `color: ${x} hsl(120, 50%, 50%)`;", errors: 1 },
    { code: 'const e = <span style={{ color: "#123456" }} />;', errors: 1 },
  ],
});
