// Design rule: monospace means "this is literally code or git". Issue ids, numbers, dates and keys
// stay in the UI font. The classes live in src/base.css, where each use says why next to it.
import { styleVisitors } from "./style-adapter.js";

const MONO = /var\(\s*--font-mono\b/i;

const MESSAGE =
  "Monospace is only for code and git: use the .code, .code-block, .sha, .branch or .diff class from src/base.css (ids take .id, aligned numbers .num).";

/** @type {import("eslint").Rule.RuleModule} */
export const monoOnlyForCode = {
  meta: {
    type: "problem",
    docs: { description: "var(--font-mono) only in the type utilities" },
    schema: [],
  },
  create(context) {
    const check = (node, _property, value) => {
      if (MONO.test(value)) context.report({ node, message: MESSAGE });
    };
    return {
      Declaration(node) {
        check(node, node.property, context.sourceCode.getText(node.value));
      },
      ...styleVisitors(context, check),
    };
  },
};
