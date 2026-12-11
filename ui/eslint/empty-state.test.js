import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { emptyState } from "./empty-state.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tester.run("empty-state", emptyState, {
  valid: [
    'const a = <EmptyState title="No issues" text="Nothing here yet." />;',
    "const b = <span className=\"secondary\">No priority</span>;",
    "const c = <p>3 issues loaded, no failures.</p>;",
    "const d = <button>Loading more</button>;",
    "const e = <p>{count} chosen</p>;",
  ],
  invalid: [
    { code: "const a = <p>No issues yet.</p>;", errors: 1 },
    { code: 'const b = <div className="muted">Loading what you can sync…</div>;', errors: 1 },
    { code: 'const c = <p>{ready ? list : "Waiting for the first read."}</p>;', errors: 1 },
    { code: "const d = <section>{empty && 'Nothing to show'}</section>;", errors: 1 },
    { code: "const e = <h2>{`No ${kind} found`}</h2>;", errors: 1 },
    // A comment first does not hide the text after it.
    { code: "const f = <p>{/* note */}No items</p>;", errors: 1 },
  ],
});
