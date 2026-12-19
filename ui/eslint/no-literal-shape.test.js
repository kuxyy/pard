import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import css from "@eslint/css";
import { noLiteralShape } from "./no-literal-shape.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("no-literal-shape", noLiteralShape, {
  valid: [
    "a { border-radius: var(--radius-row); }",
    "a { border-radius: var(--radius-card) var(--radius-card) 0 0; }",
    "a { border-top-left-radius: var(--radius-key); }",
    "a { border-radius: 50%; }",
    "a { border-radius: inherit; box-shadow: none; }",
    "a { box-shadow: var(--shadow-menu), var(--shadow-raised); }",
    "a { filter: brightness(1.1) blur(2px); }",
    "a { filter: none; }",
  ],
  invalid: [
    { code: "a { border-radius: 6px; }", errors: [{ message: /`6px` in border-radius: Use var\(--radius-/ }] },
    { code: "a { border-radius: var(--radius-row) 6px; }", errors: 1 },
    { code: "a { border-bottom-right-radius: 3px; }", errors: 1 },
    { code: "a { border-radius: calc(var(--radius-row) - 2px); }", errors: 1 },
    { code: "a { box-shadow: 0 0 0 1px var(--bg-app); }", errors: 1 },
    { code: "a { box-shadow: var(--radius-row); }", errors: 1 },
    { code: "a { filter: drop-shadow(0 2px 4px var(--overlay)); }", errors: [{ message: /never filter: drop-shadow/ }] },
    { code: "a { filter: blur(1px) drop-shadow(0 0 2px var(--overlay)); }", errors: 1 },
    { code: "a { border-radius: 5px; }", errors: [{ message: /shadow-raised\|control\|primary\|tooltip\|menu\|dialog\|on-image\|vignette\|ring\)/ }] },
    { code: "a { border-radius: var(--radius-foo); }", errors: [{ message: /Unknown token --radius-foo/ }] },
    { code: "a { box-shadow: var(--shadow-huge); }", errors: [{ message: /Unknown token --shadow-huge/ }] },
  ],
});
