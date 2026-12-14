import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { noNativeSelect } from "./no-native-select.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const errors = [{ message: /Use <Select> from src\/screens\/Select\.tsx/ }];

tester.run("no-native-select", noNativeSelect, {
  valid: [
    "const a = <Select value={v} options={o} onChange={set} />;",
    "const b = <Foo.select />;",
    'const c = <div role="listbox" />;',
    "const d = <input onFocus={(e) => e.currentTarget.select()} />;",
  ],
  invalid: [
    { code: "const a = <select />;", errors },
    { code: 'const b = <select value={v} onChange={set}><option value="a">A</option></select>;', errors },
  ],
});
