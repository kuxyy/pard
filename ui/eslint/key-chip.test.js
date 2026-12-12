import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { keyChip } from "./key-chip.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tester.run("key-chip", keyChip, {
  valid: [
    'const a = <kbd className="key">G</kbd>;',
    'const b = <kbd className="key search-key">/</kbd>;',
    // Screen-specific chip variants.
    'const c = <kbd className="palette-key">Esc</kbd>;',
    'const d = <kbd className="appearance-key">{modKey}</kbd>;',
    // A className built at runtime, or spread props, is trusted.
    "const e = <kbd className={keyClass}>K</kbd>;",
    "const f = <kbd className={`key ${active ? \"on\" : \"\"}`}>K</kbd>;",
    "const g = <kbd {...props}>K</kbd>;",
    // Other *-key classes on spans are not keyboard keys (an issue key, a drawing).
    'const h = <span className="appearance-specimen-key">pard#142</span>;',
    'const i = <span className="appearance-mini-key" />;',
    'const j = <span className="comment-keys secondary"><kbd className="key">Esc</kbd></span>;',
    // A component may take a key prop or class of its own.
    'const k = <Key className="key">D</Key>;',
  ],
  invalid: [
    { code: "const a = <kbd>Enter</kbd>;", errors: [{ message: /Give this <kbd> a key chip class/ }] },
    { code: 'const b = <kbd className="mono">Enter</kbd>;', errors: [{ message: /Give this <kbd> a key chip class/ }] },
    { code: "const c = <kbd className={`mono ${x}`}>Enter</kbd>;", errors: 1 },
    // The M9 actions screen: a span drawn as a key.
    { code: '<button type="button">Run workflow <span className="key">D</span></button>;', errors: [{ message: /<kbd className="key">/ }] },
    { code: 'const d = <span className={"key"}>Esc</span>;', errors: 1 },
    { code: "const e = <div className={`key ${size}`}>Esc</div>;", errors: 1 },
  ],
});
