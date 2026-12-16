import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { oneIconSize } from "./one-icon-size.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const icon = [{ message: /Icons are one size, var\(--size-icon\)/ }];
const svg = [{ message: /An icon's <svg> takes its size from var\(--size-icon\)/ }];

tester.run("one-icon-size", oneIconSize, {
  valid: [
    'const a = <StatusIcon status="todo" />;',
    'const b = <ChevronIcon direction="right" className="group-chevron" />;',
    // An avatar is a picture, not an icon.
    "const c = <Avatar assignee={a} size={18} />;",
    'const d = <svg className="icon" viewBox="0 0 16 16" aria-hidden="true" />;',
    // A shape inside the drawing has its own geometry.
    'const e = <svg className="icon" viewBox="0 0 16 16"><rect x="2" y="2" width="3" height="11" /></svg>;',
    'const f = <Foo size={14} />;',
  ],
  invalid: [
    { code: "const a = <PlusIcon size={14} />;", errors: icon },
    { code: 'const b = <ChevronIcon direction="right" size={12} />;', errors: icon },
    { code: "const c = <StatusMark status={s} conclusion={c} size={16} />;", errors: icon },
    { code: "const d = <CheckIcon tone={t} width={14} height={14} />;", errors: [...icon, ...icon] },
    { code: 'const e = <svg width="16" height="16" viewBox="0 0 16 16" />;', errors: [...svg, ...svg] },
    { code: "const f = <svg width={size} height={size} viewBox=\"0 0 24 24\" />;", errors: [...svg, ...svg] },
  ],
});
