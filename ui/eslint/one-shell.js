// Design rule: one app shell (docs/design.md › App shell). The window's frame is drawn once, by
// AppShell.tsx: a page that brings its own <main> or its own full-window `screen` layout would
// leave the sidebar, or put a second frame inside it.
//
// The full-window screens without the sidebar are sign-in, the starting screen (App.tsx) and the
// first setup of the sources (Sources.tsx).

const ALLOWED = ["AppShell.tsx", "SignIn.tsx", "App.tsx", "Sources.tsx"];

const MESSAGE =
  "Pages render inside <AppShell>, which draws the one <main>: use a <div>, <section> with the `page` class (or the page's own class) instead of <main> or `screen`, and wrap it in <AppShell> in App.tsx.";

/** The class names a className value surely holds. */
function staticClasses(value) {
  if (value.type === "Literal" && typeof value.value === "string") return value.value.split(/\s+/);
  if (value.type !== "JSXExpressionContainer") return [];
  const expr = value.expression;
  if (expr.type === "Literal" && typeof expr.value === "string") return expr.value.split(/\s+/);
  if (expr.type === "TemplateLiteral") {
    const marked = expr.quasis.map((q) => q.value.cooked ?? q.value.raw).join("\u0000");
    return marked.split(/\s+/).filter((word) => !word.includes("\u0000"));
  }
  return [];
}

/** @type {import("eslint").Rule.RuleModule} */
export const oneShell = {
  meta: {
    type: "problem",
    docs: { description: "Pages render inside the one app shell" },
    schema: [],
  },
  create(context) {
    const file = context.filename.split(/[\\/]/).pop();
    if (ALLOWED.includes(file)) return {};
    return {
      JSXOpeningElement(opening) {
        if (opening.name.type !== "JSXIdentifier") return;
        if (opening.name.name === "main") {
          context.report({ node: opening, message: MESSAGE });
          return;
        }
        const className = opening.attributes.find(
          (a) => a.type === "JSXAttribute" && a.name.type === "JSXIdentifier" && a.name.name === "className",
        );
        if (className?.value && staticClasses(className.value).includes("screen")) {
          context.report({ node: className, message: MESSAGE });
        }
      },
    };
  },
};
