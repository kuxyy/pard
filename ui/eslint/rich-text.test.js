import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { richText } from "./rich-text.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const text = [{ message: /GitHub bodies are Markdown: render them with <RichText> \(ui\/src\/screens\/RichText\.tsx\)\./ }];
const imports = [{ message: /Markdown packages are imported only by ui\/src\/screens\/RichText\.tsx/ }];

tester.run("rich-text", richText, {
  valid: [
    "const a = <RichText>{c.body}</RichText>;",
    "const b = <RichText>{remoteEdit.remote_body}</RichText>;",
    "const c = <textarea>{draft.body}</textarea>;",
    "const d = <Foo value={c.body} />;",
    "const e = <p>{c.title}</p>;",
    "const f = <p>{c.bodyText}</p>;",
    "const g = <p>{body}</p>;",
    'const h = <p>{c["body"]}</p>;',
    { code: 'import Markdown from "react-markdown";', filename: "src/screens/RichText.tsx" },
    { code: 'import remarkGfm from "remark-gfm";\nimport rehypeRaw from "rehype-raw";', filename: "/repo/ui/src/screens/RichText.tsx" },
    'import { Tooltip } from "./Tooltip.tsx";',
    'import x from "remarkable";',
  ],
  invalid: [
    { code: "const a = <p>{c.body}</p>;", errors: text },
    { code: "const a = <pre>{remoteEdit.remote_body}</pre>;", errors: text },
    { code: "const a = <p>{r?.body}</p>;", errors: text },
    { code: "const a = <div>{detail.notes.body}</div>;", errors: text },
    { code: "const a = <>{c.body}</>;", errors: text },
    { code: 'import Markdown from "react-markdown";', filename: "src/screens/PrDetail.tsx", errors: imports },
    { code: 'import remarkGfm from "remark-gfm";', filename: "src/screens/PrDetail.tsx", errors: imports },
    { code: 'import rehypeRaw from "rehype-raw";', filename: "src/screens/IssueComments.tsx", errors: imports },
  ],
});
