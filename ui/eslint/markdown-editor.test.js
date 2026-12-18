import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { markdownEditor } from "./markdown-editor.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const errors = [{ message: "Text the user writes is Markdown: use <MarkdownEditor> from ui/src/editor/." }];

tester.run("markdown-editor", markdownEditor, {
  valid: [
    'const a = <MarkdownEditor label="Comment" value={v} onChange={set} />;',
    "const b = <Foo.textarea />;",
    'const c = <input type="text" />;',
  ],
  invalid: [
    { code: "const a = <textarea />;", errors },
    { code: "const b = <textarea value={v} onChange={set} className=\"comment-input\" />;", errors },
  ],
});
