// Design rule: a GitHub body is Markdown plus a safe HTML subset, so it is drawn by one component,
// <RichText>. Rendering it as text shows raw `<!-- -->`, `<details>` and `**` to the reader, and a
// second Markdown pipeline would drift from the first.

const MESSAGE = "GitHub bodies are Markdown: render them with <RichText> (ui/src/screens/RichText.tsx).";
const IMPORT_MESSAGE = "Markdown packages are imported only by ui/src/screens/RichText.tsx: render GitHub bodies with <RichText>.";
const MODULE = /^(react-markdown|remark-.*|rehype-.*)$/;

function isBodyName(name) {
  return name === "body" || name.endsWith("_body");
}

function elementName(opening) {
  return opening.name.type === "JSXIdentifier" ? opening.name.name : null;
}

/** @type {import("eslint").Rule.RuleModule} */
export const richText = {
  meta: {
    type: "suggestion",
    docs: { description: "GitHub bodies render through <RichText>; Markdown packages stay inside it" },
    schema: [],
  },
  create(context) {
    const inRichText = context.filename.replaceAll("\\", "/").endsWith("src/screens/RichText.tsx");
    return {
      ImportDeclaration(node) {
        if (!inRichText && MODULE.test(String(node.source.value))) {
          context.report({ node, message: IMPORT_MESSAGE });
        }
      },
      JSXExpressionContainer(node) {
        if (node.parent.type !== "JSXElement" && node.parent.type !== "JSXFragment") return;
        let expression = node.expression;
        if (expression.type === "ChainExpression") expression = expression.expression;
        if (expression.type !== "MemberExpression" || expression.computed) return;
        if (expression.property.type !== "Identifier" || !isBodyName(expression.property.name)) return;
        if (node.parent.type === "JSXElement") {
          const name = elementName(node.parent.openingElement);
          if (name === "RichText" || name === "textarea") return;
        }
        context.report({ node, message: MESSAGE });
      },
    };
  },
};
