import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { shortcutInTooltip } from "./shortcut-in-tooltip.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const errors = [{ message: /Show shortcuts in the button's <Tooltip>/ }];

tester.run("shortcut-in-tooltip", shortcutInTooltip, {
  valid: [
    'const a = <button type="button">Back</button>;',
    // A field hint, a legend line and the shortcut column of an option or menu row.
    'const b = <div className="search"><input /><kbd className="key search-key">/</kbd></div>;',
    'const c = <p><kbd className="key">U</kbd> read</p>;',
    'const d = <div role="option"><kbd className="palette-key">C</kbd></div>;',
    'const e = <li role="menuitem">Edit <kbd className="key">E</kbd></li>;',
    // Beside the button, as the tooltip's own chips are.
    'const f = <><button type="button">Save</button><kbd className="key">Enter</kbd></>;',
    // An issue key is not a keyboard key.
    'const g = <button type="button"><span className="appearance-specimen-key">pard#1</span></button>;',
  ],
  invalid: [
    { code: 'const a = <button type="button">Back <kbd className="key">Esc</kbd></button>;', errors },
    { code: 'const b = <button type="button">{ok && <span><kbd>Esc</kbd></span>}</button>;', errors },
    { code: 'const c = <div role="button">Run <kbd className="key">D</kbd></div>;', errors },
    { code: 'const d = <span role={"button"}><span className="key">D</span></span>;', errors },
    { code: 'const e = <button type="button"><kbd className="palette-key">K</kbd></button>;', errors },
  ],
});
