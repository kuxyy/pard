// Architecture rule 14 (docs/architecture.md): a detail a person can open is already in memory, so
// the UI asks the engine to revalidate one in a single place, `src/detail/request.ts`, which asks
// only when the cached detail is not fresh. A screen that calls the request commands itself would
// ask on every open again.

const COMMANDS = new Set(["requestPrDetail", "requestPrDetailAll", "actionsRequestRunDetail"]);

const MESSAGE =
  "Ask for a detail only through requestDetail() in src/detail/request.ts (architecture rule 14): a detail already in memory is opened without asking; call requestDetail from the screen's detail hook, only for a detail that is not fresh.";

/** @type {import("eslint").Rule.RuleModule} */
export const detailRequests = {
  meta: {
    type: "problem",
    docs: { description: "Detail requests to the engine go through src/detail/request.ts only" },
    schema: [],
  },
  create(context) {
    return {
      CallExpression(node) {
        const { callee } = node;
        if (
          callee.type === "MemberExpression" &&
          !callee.computed &&
          callee.property.type === "Identifier" &&
          COMMANDS.has(callee.property.name)
        ) {
          context.report({ node, message: MESSAGE });
        }
      },
    };
  },
};
