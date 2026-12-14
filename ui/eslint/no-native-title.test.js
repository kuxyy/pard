import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { noNativeTitle } from "./no-native-title.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const errors = [{ message: /Use <Tooltip> so hover hints match the theme/ }];

tester.run("no-native-title", noNativeTitle, {
  valid: [
    // A component's prop, not an attribute.
    'const a = <EmptyState title="No issues" text="Nothing yet." />;',
    'const b = <Foo.Bar title="x" />;',
    // A frame's title is its accessible name.
    'const c = <iframe title="Preview" />;',
    // SVG names its drawing with a child element.
    "const d = <svg><title>Logo</title></svg>;",
    'const e = <span aria-label="Manual">M</span>;',
  ],
  invalid: [
    { code: 'const a = <span title="Press D to run">Manual</span>;', errors },
    { code: "const b = <button type=\"button\" title={why ?? undefined}>Merge</button>;", errors },
    { code: "const c = <time title={at} />;", errors },
    { code: "const d = <a href={href} title={href}>x</a>;", errors },
  ],
});
