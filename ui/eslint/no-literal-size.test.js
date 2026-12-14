import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import css from "@eslint/css";
import { noLiteralSize } from "./no-literal-size.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("no-literal-size", noLiteralSize, {
  valid: [
    "a { height: var(--size-row); min-width: var(--size-control); }",
    // No token has these values.
    "a { height: 36px; width: 100%; min-height: 0; max-width: 760px; }",
    // Inside a function the number is a term of a sum, not the size of something.
    "a { max-width: calc(100vw - 16px); max-height: min(360px, calc(100vh - 16px)); }",
    // Only sizes: spacing that happens to share a value is none of this rule's business.
    "a { padding: 16px; gap: 14px; top: 44px; }",
  ],
  invalid: [
    { code: "a { height: 44px; }", errors: [{ message: /`44px` in height: Use var\(--size-row\)/ }] },
    { code: "a { min-height: 28px; }", errors: [{ message: /var\(--size-sidebar-item\) or var\(--size-control\)/ }] },
    { code: "a { max-height: 32px; }", errors: 1 },
    { code: "a { width: 14px !important; }", errors: 1 },
    { code: "a { min-width: 16.0px; }", errors: 1 },
    { code: "a { max-width: +18px; }", errors: 1 },
    { code: "a { block-size: 24px; inline-size: 44px; }", errors: 2 },
    { code: "a { min-inline-size: 28px; max-block-size: 28px; }", errors: 2 },
    { code: "a { height: var(--size-huge); }", errors: [{ message: /Unknown token --size-huge/ }] },
  ],
});
