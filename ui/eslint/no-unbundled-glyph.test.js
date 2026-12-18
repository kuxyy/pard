import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { noUnbundledGlyph } from "./no-unbundled-glyph.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tester.run("no-unbundled-glyph", noUnbundledGlyph, {
  valid: [
    'const a = "Loading…";',
    "const b = <span>Dec 8 · 3 files — “quoted” − 1 × 2 ↑ ↓ ›</span>;",
    "const c = `${n} issues · ${m}`;",
    'const d = "Привет, Ελληνικά, Việt";',
    '// → in a comment is not drawn\nconst e = 1;',
  ],
  invalid: [
    { code: 'const a = "base → head";', errors: [{ message: /U\+2192.*icon/ }] },
    { code: "const b = <span>main ← head</span>;", errors: [{ message: /U\+2190/ }] },
    { code: 'const c = "↵";', errors: [{ message: /U\+21B5/ }] },
    { code: 'const d = `${a} ⌘ ${b}`;', errors: [{ message: /U\+2318/ }] },
    { code: 'const e = "Done 🎉";', errors: [{ message: /U\+1F389/ }] },
  ],
});
