// Design rule: text the user writes is Markdown, typed in <MarkdownEditor> (ADR-0007). A bare
// <textarea> shows no formatting and rewrites nothing, so only src/editor/ may use one. A field
// that is not Markdown (a theme's JSON) says so in place, with the reason.

const MESSAGE = "Text the user writes is Markdown: use <MarkdownEditor> from ui/src/editor/.";

/** @type {import("eslint").Rule.RuleModule} */
export const markdownEditor = {
  meta: {
    type: "suggestion",
    docs: { description: "<textarea> only inside src/editor/; users write Markdown through <MarkdownEditor>" },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type === "JSXIdentifier" && opening.name.name === "textarea") {
          context.report({ node: opening, message: MESSAGE });
        }
      },
    };
  },
};
