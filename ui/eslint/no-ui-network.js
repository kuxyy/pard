// Architecture rule 5 & offline tests (docs/architecture.md, AGENTS.md › Tests):
// The UI never talks to the network or the file system directly; all data comes from the Rust
// engine through typed IPC in src/ipc/, and UI tests run offline.

const GLOBAL_RECEIVERS = new Set(["window", "globalThis", "self"]);
const NETWORK_CTORS = new Set(["WebSocket", "XMLHttpRequest", "EventSource"]);
const FORBIDDEN_NODE_MODULES = new Set([
  "http",
  "https",
  "net",
  "tls",
  "dgram",
  "fs",
  "fs/promises",
  "child_process",
]);

const NETWORK_MESSAGE =
  "The UI must not call the network directly (docs/architecture.md › Parts, rule 5). Talk to GitHub through the Rust engine via src/ipc/.";

const NODE_IO_MESSAGE =
  "The UI must not access the network, file system or child processes directly (docs/architecture.md › Parts). Keep I/O in the Rust engine.";

function isShadowed(context, node, name) {
  let scope = context.sourceCode.getScope(node);
  while (scope && scope.type !== "global") {
    if (scope.set.has(name)) return true;
    scope = scope.upper;
  }
  return false;
}

function isGlobalMember(node, propName) {
  return (
    node.type === "MemberExpression" &&
    !node.computed &&
    node.object.type === "Identifier" &&
    GLOBAL_RECEIVERS.has(node.object.name) &&
    node.property.type === "Identifier" &&
    node.property.name === propName
  );
}

function normalizeNodeSpecifier(specifier) {
  return specifier.startsWith("node:") ? specifier.slice(5) : specifier;
}

/** @type {import("eslint").Rule.RuleModule} */
export const noUiNetwork = {
  meta: {
    type: "problem",
    docs: { description: "Forbid direct network and filesystem/process I/O in UI code and tests" },
    schema: [],
  },
  create(context) {
    return {
      CallExpression(node) {
        const { callee } = node;
        if (callee.type === "Identifier" && callee.name === "fetch" && !isShadowed(context, node, "fetch")) {
          context.report({ node, message: NETWORK_MESSAGE });
          return;
        }
        if (isGlobalMember(callee, "fetch")) {
          context.report({ node, message: NETWORK_MESSAGE });
          return;
        }
        if (
          callee.type === "MemberExpression" &&
          !callee.computed &&
          callee.property.type === "Identifier" &&
          callee.property.name === "sendBeacon" &&
          ((callee.object.type === "Identifier" && callee.object.name === "navigator") ||
            isGlobalMember(callee.object, "navigator"))
        ) {
          context.report({ node, message: NETWORK_MESSAGE });
        }
      },
      NewExpression(node) {
        const { callee } = node;
        if (
          callee.type === "Identifier" &&
          NETWORK_CTORS.has(callee.name) &&
          !isShadowed(context, node, callee.name)
        ) {
          context.report({ node, message: NETWORK_MESSAGE });
          return;
        }
        if (
          callee.type === "MemberExpression" &&
          !callee.computed &&
          callee.object.type === "Identifier" &&
          GLOBAL_RECEIVERS.has(callee.object.name) &&
          callee.property.type === "Identifier" &&
          NETWORK_CTORS.has(callee.property.name)
        ) {
          context.report({ node, message: NETWORK_MESSAGE });
        }
      },
      ImportDeclaration(node) {
        if (typeof node.source.value !== "string") return;
        if (FORBIDDEN_NODE_MODULES.has(normalizeNodeSpecifier(node.source.value))) {
          context.report({ node: node.source, message: NODE_IO_MESSAGE });
        }
      },
    };
  },
};
