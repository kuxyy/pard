// Design rule: monospace means "this is literally code or git". Issue ids, numbers, dates and keys
// stay in the UI font. eslint.config.js leaves out src/base.css, where the classes live.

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
    return {
      Declaration(node) {
        if (MONO.test(context.sourceCode.getText(node.value))) context.report({ node, message: MESSAGE });
      },
    };
  },
};
