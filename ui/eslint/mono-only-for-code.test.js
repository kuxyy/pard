import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import css from "@eslint/css";
import { monoOnlyForCode } from "./mono-only-for-code.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("mono-only-for-code", monoOnlyForCode, {
  valid: ["a { font-family: var(--font-ui); }"],
  invalid: [
    { code: "a { font-family: var(--font-mono); }", errors: [{ message: /\.sha/ }] },
    { code: "a { font-family: var( --font-mono, monospace); }", errors: 1 },
    { code: "a { --numbers: var(--font-mono); }", errors: 1 },
  ],
});
