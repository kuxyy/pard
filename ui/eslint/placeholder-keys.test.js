import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { placeholderKeys } from "./placeholder-keys.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tester.run("placeholder-keys", placeholderKeys, {
  valid: [
    'const a = <input placeholder="Filter by title" />;',
    'const b = <textarea placeholder="Leave a comment..." />;',
    // Words, versions, refs and JSON samples are not shortcuts.
    'const c = <input placeholder="v1.0.0" />;',
    'const d = <input placeholder="main or commit SHA" />;',
    `const e = <textarea placeholder='{"name": "My Theme", "colors": { "bg/app": "..." }}' />;`,
    'const f = <input placeholder="+1 555 0100" />;',
    'const g = <input placeholder={role === "Status" ? "Change status…" : "Change priority…"} />;',
    // An interpolated word is not a key.
    "const h = <input placeholder={`Search ${repo}`} />;",
    // Keys belong in chips, tooltips and aria attributes, not in placeholders.
    '<button title="Press D to run" aria-keyshortcuts="Control+Enter">Run <kbd className="key">D</kbd></button>;',
    // A placeholder from a prop or a call is not read.
    "const i = <input placeholder={placeholder} />;",
    'const P = "Issue title"; const j = <input placeholder={P} />;',
  ],
  invalid: [
    { code: 'const a = <textarea placeholder="Comment, Ctrl+Enter to send" />;', errors: 1 },
    // The M7 pull request detail: the modifier is interpolated.
    { code: "const b = <textarea placeholder={`Comment, ${MODIFIER}+Enter to send`} />;", errors: 1 },
    { code: "const c = <textarea placeholder={`Review of ${shortOid(oid)}, ${MODIFIER}+Enter to approve`} />;", errors: 1 },
    { code: 'const d = <input placeholder="Search (⌘K)" />;', errors: 1 },
    { code: 'const e = <input placeholder="Press / to search" />;', errors: 1 },
    { code: 'const f = <input placeholder="Filter, Esc to clear, cmd + f to focus" />;', errors: 1 },
    { code: 'const g = <input placeholder={busy ? "Saving…" : "Shift+Enter for a new line"} />;', errors: 1 },
    { code: 'const H = "Hit Enter to save"; const h = <input placeholder={H} />;', errors: 1 },
    { code: 'const i = <FieldMenu placeholder="Change status, Alt+S" />;', errors: 1 },
  ],
});
