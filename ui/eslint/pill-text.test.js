import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { pillText } from "./pill-text.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const errors = [{ message: /wrap it in <span className="pill-text">/ }];

tester.run("pill-text", pillText, {
  valid: [
    'const a = <span className="pill"><span className="pill-text">Tag only</span></span>;',
    'const b = <span className="pill row-pill"><Icon /><span className="pill-text">{label}</span></span>;',
    'const c = <span className="pill row-pill-size-icon" data-text={name} />;',
    'const d = <span className="pill">{open && <Icon />}</span>;',
    'const e = <span className="pill">{items.map((i) => <b key={i} />)}</span>;',
    'const f = <span className="pill">{cond ? <A /> : null}</span>;',
    'const g = <span className="pillow">words</span>;',
    'const h = <span className="row-pill-text">words</span>;',
    "const i = <span>words</span>;",
    'const j = <span className="pill">{/* a note */}</span>;',
    'const k = <span className="pill">   </span>;',
  ],
  invalid: [
    { code: 'const a = <span className="pill">Tag only</span>;', errors },
    { code: 'const b = <span className="pill dotted release-badge">{label}</span>;', errors },
    { code: 'const c = <span className="pill">{badge.label}</span>;', errors },
    { code: 'const d = <span className="pill">{"Merged PR"}</span>;', errors },
    { code: 'const e = <span className="pill">{`#${n}`}</span>;', errors },
    { code: 'const f = <span className="pill">{merged ? "Merged PR" : "Unmerged PR"}</span>;', errors },
    { code: 'const g = <span className={`pill dotted ${tone}`}>{text}</span>;', errors },
    { code: 'const h = <li className="pill">{repo}</li>;', errors },
    { code: 'const i = <span className="pill"><Icon />+{more}</span>;', errors },
    { code: 'const j = <span className={cond ? "pill on" : "pill off"}>{name()}</span>;', errors },
  ],
});
