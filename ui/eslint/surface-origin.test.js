import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint, RuleTester } from "eslint";
import css from "@eslint/css";
import { surfaceOrigin } from "./surface-origin.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ plugins: { css }, language: "css/css" });

tester.run("surface-origin", surfaceOrigin, {
  valid: [
    ".surface { transform-origin: var(--surface-origin, center); }",
    ".dialog { transform-origin: center; }",
    ".menu { --menu-width: 220px; }",
  ],
  invalid: [
    { code: ".menu { --surface-origin: top left; }", errors: [{ message: /placeBox/ }] },
    { code: ".menu.surface { --surface-origin: 24px top; top: 4px; }", errors: 1 },
    { code: "@media (max-width: 960px) { .menu { --surface-origin: top right; } }", errors: 1 },
    { code: ".a { & .menu { --surface-origin: top right; } }", errors: 1 },
  ],
});

describe("eslint.config.js: pard/surface-origin", () => {
  const UI_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const eslint = new ESLint({ cwd: UI_ROOT });

  async function flagged(relativePath) {
    const [result] = await eslint.lintText(".menu { --surface-origin: top left; }\n", { filePath: resolve(UI_ROOT, relativePath) });
    return result.messages.some((m) => m.ruleId === "pard/surface-origin");
  }

  it("flags every stylesheet, the base one too", async () => {
    assert.equal(await flagged("src/screens/example.css"), true);
    assert.equal(await flagged("src/base.css"), true);
  });
});
