import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint, RuleTester } from "eslint";
import css from "@eslint/css";
import { scrollbarStyles } from "./scrollbar-styles.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("scrollbar-styles", scrollbarStyles, {
  valid: [
    ".list { overflow-y: auto; }",
    ".list { scrollbar-gutter: stable; }",
    ".list::-webkit-input-placeholder { opacity: 1; }",
    ".scrollbar-width { width: 8px; }",
  ],
  invalid: [
    { code: ".list { scrollbar-color: var(--border-strong) transparent; }", errors: [{ message: /src\/base\.css/ }] },
    { code: ".list { scrollbar-width: none; }", errors: 1 },
    { code: ".list { SCROLLBAR-WIDTH: thin; }", errors: 1 },
    { code: "::-webkit-scrollbar { width: 8px; }", errors: 1 },
    { code: ".list::-webkit-scrollbar-thumb:hover { opacity: 1; }", errors: 1 },
    { code: ".a::-webkit-scrollbar-track, .b::-webkit-scrollbar-corner { opacity: 1; }", errors: 2 },
    { code: "::-webkit-scrollbar-button:single-button:vertical:decrement { display: none; }", errors: 1 },
    { code: "@media (max-width: 960px) { .list { scrollbar-width: none; } }", errors: 1 },
    { code: ".list { &::-webkit-scrollbar { display: none; } }", errors: 1 },
  ],
});

describe("eslint.config.js: pard/scrollbar-styles", () => {
  const UI_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const eslint = new ESLint({ cwd: UI_ROOT });
  const code = ".list { scrollbar-width: none; }\n";

  async function flagged(relativePath) {
    const [result] = await eslint.lintText(code, { filePath: resolve(UI_ROOT, relativePath) });
    return result.messages.some((m) => m.ruleId === "pard/scrollbar-styles");
  }

  it("flags every stylesheet but src/base.css", async () => {
    assert.equal(await flagged("src/screens/example.css"), true);
    assert.equal(await flagged("src/themes/example.css"), true);
    assert.equal(await flagged("src/base.css"), false);
  });
});
