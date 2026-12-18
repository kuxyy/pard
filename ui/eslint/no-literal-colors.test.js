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
    "a { background: var(--bg-panel); }",
    "a { background: var(--overlay); }",
    "a { border: 1px solid var(--border-strong); }",
    "a { color: currentColor; }",
    "a { background: transparent; }",
    "a { font-family: var(--font-ui); }",
    // `inherit` hands on the parent's token: the form-control reset in base.css.
    "button { font-family: inherit; }",
    "a { box-shadow: var(--shadow-menu); }",
    "code { font: 12px var(--font-mono); }",
    // Non-token layout custom properties remain allowed.
    ".issue-number { min-width: var(--number-width); }",
    // Custom properties declared in the stylesheet itself are allowed.
    ".box { --local-tint: var(--bg-hover); background: var(--local-tint); }",
  ],
  invalid: [
    { code: "a { height: var(--overlay-scrim); }", errors: [{ message: /Unknown semantic token --overlay-scrim/ }] },
    { code: "a { color: var(--shadow-menu); }", errors: [{ message: /Unknown semantic token --shadow-menu/ }] },
    { code: "a { box-shadow: var(--shadow-huge); }", errors: [{ message: /Unknown semantic token --shadow-huge/ }] },
    { code: "a { box-shadow: 0 4px 24px #00000033; }", errors: 1 },
    { code: "a { color: #fff; }", errors: 1 },
    { code: "a { color: #123456; }", errors: 1 },
    { code: "a { color: red; }", errors: 1 },
    { code: "a { color: rgb(1, 2, 3); }", errors: 1 },
    { code: "a { background: oklch(0.5 0.1 200); }", errors: 1 },
    { code: "a { font-family: Inter, sans-serif; }", errors: [{ message: /var\(--font-ui\), or a monospace class/ }] },
    { code: "a { font: 12px monospace; }", errors: 1 },
    { code: "a { font-family: inherit, Arial; }", errors: 1 },
    { code: "a { background: var(--bg-surface); }", errors: [{ message: /Unknown semantic token --bg-surface/ }] },
    { code: "a { color: var(--text-primry); }", errors: [{ message: /Unknown semantic token --text-primry/ }] },
    { code: "a { border-color: var(--custom-border); }", errors: [{ message: /Unknown semantic token --custom-border/ }] },
    { code: "a { font-family: var(--font-sans); }", errors: [{ message: /Unknown semantic token --font-sans/ }] },
  ],
});

const tsTester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tsTester.run("no-literal-colors-ts", noLiteralColorsTs, {
  valid: [
    'const a = "var(--text-primary)";',
    'const b = <svg stroke="currentColor" fill="none" />;',
    'const c = "issue#12";',
    'const d = <span style={{ color: "var(--text-secondary)", fontFamily: "var(--font-mono)" }} />;',
    'const e = <span style={{ backgroundColor: "transparent" }} />;',
    'const f = <span style={{ fontFamily: "inherit" }} />;',
    // Plain object properties outside JSX style are not mistaken for CSS colors.
    'const badge = { color: "red" };',
  ],
  invalid: [
    { code: 'const a = "#ff00aa";', errors: 1 },
    { code: 'const b = "#abc";', errors: 1 },
    { code: 'const c = "rgba(0, 0, 0, 0.5)";', errors: 1 },
    { code: "const d = `color: ${x} hsl(120, 50%, 50%)`;", errors: 1 },
    { code: 'const e = <span style={{ color: "#123456" }} />;', errors: 1 },
    { code: 'const f = <span style={{ color: "red" }} />;', errors: 1 },
    { code: 'const g = <span style={{ backgroundColor: "white" }} />;', errors: 1 },
    { code: 'const h = <svg fill="black" />;', errors: 1 },
    { code: 'const i = <svg stroke={"gray"} />;', errors: 1 },
    { code: 'const j = <span style={{ fontFamily: "Inter, sans-serif" }} />;', errors: 1 },
    { code: 'const k = "var(--bg-surface)";', errors: [{ message: /Unknown semantic token --bg-surface/ }] },
    { code: 'const l = <span style={{ color: "var(--text-primry)" }} />;', errors: [{ message: /Unknown semantic token --text-primry/ }] },
  ],
});
