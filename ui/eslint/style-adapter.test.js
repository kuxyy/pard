// The inline-style half of the scale lints: every family reads TSX through style-adapter.js.

import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { monoOnlyForCode } from "./mono-only-for-code.js";
import { noLiteralMotion } from "./no-literal-motion.js";
import { noLiteralShape } from "./no-literal-shape.js";
import { noLiteralSize } from "./no-literal-size.js";
import { noLiteralType } from "./no-literal-type.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const style = (object) => `const a = <div style={${object}} />;`;

tester.run("no-literal-type in TSX", noLiteralType, {
  valid: [
    style('{ fontSize: "var(--type-ui-size)", lineHeight: "normal", top: 13 }'),
    // Known only at run time.
    style("{ fontSize: size }"),
    "const options = { fontSize: 13 };",
  ],
  invalid: [
    { code: style("{ fontSize: 13 }"), errors: [{ message: /`13px` in font-size: Use var\(--type-/ }] },
    { code: style('{ fontSize: "13px" }'), errors: 1 },
    { code: style("{ fontWeight: 600, lineHeight: 1.4 }"), errors: 2 },
    { code: style('{ letterSpacing: "0.02em" }'), errors: 1 },
    { code: style('{ font: "13px var(--font-ui)" }'), errors: 1 },
    { code: style('({ fontSize: 13 } as CSSProperties)'), errors: 1 },
    { code: style('{ fontSize: big ? 15 : "var(--type-ui-size)" }'), errors: 1 },
    { code: style("{ ...(big && { fontSize: 15 }) }"), errors: 1 },
    { code: style("{ fontSize: `calc(${size}px * 0.62)` }"), errors: 1 },
    { code: style("{ lineHeight: size * 2 }"), errors: 1 },
    { code: "const s = { fontSize: 13 }; const a = <><i style={s} /><b style={s} /></>;", errors: 1 },
    { code: "const F = 13; const a = <i style={{ fontSize: F }} />;", errors: 1 },
    { code: "const s = useMemo(() => ({ fontSize: 13 }), []); const a = <i style={s} />;", errors: 1 },
    { code: 'element.style.fontSize = "13px";', errors: 1 },
    { code: 'element.style.setProperty("font-size", "13px");', errors: 1 },
  ],
});

tester.run("no-literal-shape in TSX", noLiteralShape, {
  valid: [style('{ borderRadius: "var(--radius-row)", boxShadow: "none" }'), style("{ borderRadius: 0 }")],
  invalid: [
    { code: style("{ borderRadius: 5 }"), errors: [{ message: /`5px` in border-radius/ }] },
    { code: style("{ borderTopLeftRadius: 5 }"), errors: 1 },
    { code: style('{ boxShadow: "0 0 0 1px var(--bg-app)" }'), errors: 1 },
    { code: style('{ WebkitFilter: "drop-shadow(0 0 2px var(--overlay))" }'), errors: 1 },
  ],
});

tester.run("no-literal-motion in TSX", noLiteralMotion, {
  valid: [style('{ transition: "opacity var(--speed-quick) var(--ease-out-quad)" }')],
  invalid: [
    { code: style('{ transition: "opacity 120ms ease-out" }'), errors: 1 },
    { code: style('{ transitionDuration: "120ms" }'), errors: 1 },
    { code: style('{ animation: "spin 1s linear infinite" }'), errors: 1 },
    { code: 'element.style.transitionDelay = "300ms";', errors: 1 },
  ],
});

tester.run("no-literal-size in TSX", noLiteralSize, {
  valid: [style('{ height: "var(--size-row)", width: 36 }'), style("{ height, width: `${percent}%` }")],
  invalid: [
    { code: style("{ height: 44 }"), errors: [{ message: /var\(--size-row\)/ }] },
    { code: style('{ minWidth: "28px" }'), errors: 1 },
  ],
});

tester.run("mono-only-for-code in TSX", monoOnlyForCode, {
  valid: [
    style('{ fontFamily: "var(--font-ui)" }'),
    // Setting the variable for a preview is not using it.
    style('{ "--font-mono": stack }'),
  ],
  invalid: [
    { code: style('{ fontFamily: "var(--font-mono)" }'), errors: [{ message: /\.sha/ }] },
    { code: style("{ font: `13px var(--font-mono)` }"), errors: 1 },
  ],
});
