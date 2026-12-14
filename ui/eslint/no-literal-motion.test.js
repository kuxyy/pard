import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import css from "@eslint/css";
import { noLiteralMotion } from "./no-literal-motion.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("no-literal-motion", noLiteralMotion, {
  valid: [
    "a { transition: opacity var(--speed-quick) var(--ease-out-quad), scale var(--duration-surface-enter) var(--ease-spring-enter); }",
    "a { transition: clip-path 0s linear var(--speed-slow); }",
    "a { transition: display var(--duration-surface-exit) allow-discrete; }",
    "a { transition: none; animation: none; }",
    "a { transition-delay: var(--delay-tooltip); transition-timing-function: var(--ease-out-cubic); }",
    "a { animation: spin var(--duration-toast) linear infinite; }",
    "a { transition: opacity max(var(--speed-quick), 0s); }",
  ],
  invalid: [
    { code: "a { transition: opacity 120ms var(--ease-out-quad); }", errors: [{ message: /`120ms` in transition: Use var\(--speed-/ }] },
    { code: "a { transition: opacity var(--speed-quick) ease-out; }", errors: 1 },
    { code: "a { transition: opacity var(--speed-quick) cubic-bezier(0, 0, 1, 1); }", errors: 1 },
    { code: "a { transition-duration: .2s; }", errors: 1 },
    { code: "a { transition: opacity 1e2ms; }", errors: 1 },
    { code: "a { transition-duration: +120ms; }", errors: 1 },
    { code: "a { transition: opacity max(120ms, 0s); }", errors: 1 },
    { code: "a { transition: opacity clamp(100ms, 1vw, 200ms); }", errors: 1 },
    { code: "a { transition-duration: min(var(--speed-quick), max(1s, 0s)); }", errors: 1 },
    { code: "a { transition-delay: 300ms; }", errors: 1 },
    { code: "a { transition-timing-function: ease; }", errors: 1 },
    { code: "a { animation: spin 1.1s linear infinite; }", errors: 1 },
    { code: "a { animation-timing-function: steps(4); }", errors: 1 },
    { code: "a { transition-duration: var(--ease-out-quad); }", errors: 1 },
    { code: "a { transition-duration: var(--speed-warp); }", errors: [{ message: /Unknown token --speed-warp/ }] },
  ],
});
