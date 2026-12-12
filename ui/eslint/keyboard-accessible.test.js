import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { keyboardAccessible } from "./keyboard-accessible.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tester.run("keyboard-accessible", keyboardAccessible, {
  valid: [
    'const mark = <span className="checkbox" aria-hidden="true" />;',
    'const visible = <button type="button" aria-hidden={false}>Open</button>;',
    'const a = <button type="button" onClick={save}>Save</button>;',
    'const b = <button type="submit">Create</button>;',
    'const c = <button {...props}>Spread</button>;',
    'const d = <div role="option" aria-selected={true} onClick={pick}>Todo</div>;',
    'const e = <div role="menuitem" tabIndex={-1} onClick={pick}>Lines</div>;',
    'const f = <div tabIndex={0} onClick={open} onKeyDown={onKey}>Custom widget</div>;',
    'const g = <div tabIndex={-1} className="detail-main" />;',
    'const h = <label onClick={focusInput}>Label</label>;',
    'const i = <a href="https://github.com/kuxyy/pard" onClick={stop}>Docs</a>;',
  ],
  invalid: [
    {
      code: 'const mark = <button type="button" tabIndex={-1} aria-hidden="true" />;',
      errors: [{ message: /Remove aria-hidden/ }],
    },
    {
      code: 'const hidden = <button type="button" aria-hidden={true}>Edit</button>;',
      errors: [{ message: /Remove aria-hidden/ }],
    },
    {
      code: "const a = <div onClick={open}>Issue #1</div>;",
      errors: [{ message: /Use a <button type="button"> instead of a clickable <div>/ }],
    },
    {
      code: "const b = <span onClick={remove}>×</span>;",
      errors: [{ message: /Use a <button type="button"> instead of a clickable <span>/ }],
    },
    {
      code: "const c = <li onDoubleClick={open}>Row</li>;",
      errors: [{ message: /Use a <button type="button"> instead of a clickable <li>/ }],
    },
    {
      code: 'const d = <div role="button" onClick={open}>Fake button</div>;',
      errors: [{ message: /Use a <button type="button"> instead of a clickable <div>/ }],
    },
    {
      code: "const e = <div onClick={open} onKeyDown={onKey}>Missing tabIndex</div>;",
      errors: [{ message: /Use a <button type="button"> instead of a clickable <div>/ }],
    },
    {
      code: "const f = <div tabIndex={1} />;",
      errors: [{ message: /Avoid positive tabIndex \(1\)/ }],
    },
    {
      code: 'const g = <button type="button" tabIndex="2">Jump</button>;',
      errors: [{ message: /Avoid positive tabIndex \(2\)/ }],
    },
    {
      code: "const h = <button onClick={save}>Save</button>;",
      errors: [{ message: /Specify an explicit type/ }],
    },
  ],
});
