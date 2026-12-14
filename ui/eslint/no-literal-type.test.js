import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import css from "@eslint/css";
import { noLiteralType } from "./no-literal-type.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("no-literal-type", noLiteralType, {
  valid: [
    "a { font-size: var(--type-ui-size); line-height: var(--type-ui-line); }",
    "a { font-weight: var(--weight-medium); letter-spacing: var(--type-id-tracking); }",
    "a { font-weight: var(--type-ui-strong-weight) !important; }",
    "a { font-size: inherit; line-height: normal; letter-spacing: normal; font: inherit; }",
    { code: "a { font-size: 0.875em; }", options: [{ relativeSizes: true }] },
    // Other properties are none of this rule's business.
    "a { width: 13px; }",
  ],
  invalid: [
    { code: "a { font-size: 13px; }", errors: [{ message: /`13px` in font-size: Use var\(--type-/ }] },
    { code: "a { font-size: 0.875em; }", errors: 1 },
    { code: "a { font-size: 13px; }", options: [{ relativeSizes: true }], errors: 1 },
    { code: "a { font-weight: 600; }", errors: 1 },
    { code: "a { font-weight: normal; }", errors: 1 },
    { code: "a { line-height: 1.4; }", errors: 1 },
    { code: "a { letter-spacing: 0.08em; }", errors: 1 },
    { code: "a { font: 13px var(--font-ui); }", errors: 1 },
    // The right family, the wrong part of the style.
    { code: "a { font-size: var(--type-ui-line); }", errors: 1 },
    { code: "a { font-size: var(--size-row); }", errors: 1 },
    { code: "a { font-size: var(--type-ui-size, 13px); }", errors: 1 },
    { code: "a { line-height: calc(var(--type-ui-line) + 2px); }", errors: 1 },
    // A local alias would hide a literal.
    { code: "a { --mine: 13px; font-size: var(--mine); }", errors: 1 },
    { code: "a { font-size: var(--type-foo-size); }", errors: [{ message: /Unknown token --type-foo-size/ }] },
    { code: "a { width: var(--weight-heavy); }", errors: [{ message: /Unknown token --weight-heavy/ }] },
  ],
});
