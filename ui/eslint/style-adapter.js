// The inline styles of TS and TSX, read as CSS declarations: `style={...}` objects (spreads,
// ternaries, local constants and `useMemo` followed), `element.style.name = ...` and
// `element.style.setProperty(...)`. A value only known at run time is skipped; the computed part
// of a template or an arithmetic value reads as `…`.

const COMPUTED = "…";

// The properties React leaves a bare number in; in any other it writes pixels.
const UNITLESS = new Set([
  "animation-iteration-count", "column-count", "fill-opacity", "flex", "flex-grow", "flex-shrink",
  "font-weight", "line-height", "opacity", "order", "scale", "stroke-opacity", "tab-size", "z-index",
  "zoom",
]);

/** `fontSize` as `font-size`, vendor prefix dropped; custom properties stay as written. */
function cssName(name) {
  if (name.startsWith("--")) return name;
  return name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`).replace(/^-?(webkit|moz|ms)-/, "");
}

function unwrap(node) {
  const wrappers = ["TSAsExpression", "TSSatisfiesExpression", "TSNonNullExpression", "ChainExpression"];
  return wrappers.includes(node.type) ? unwrap(node.expression) : node;
}

function keyName(node, computed) {
  if (node.type === "Literal") return String(node.value);
  return !computed && node.type === "Identifier" ? node.name : null;
}

const isStyle = (node) => node.type === "MemberExpression" && keyName(node.property, node.computed) === "style";

/**
 * ESLint visitors that call `check(node, property, value)` for every inline style declaration
 * whose value is written in the source.
 */
export function styleVisitors(context, check) {
  const seen = new Set();

  /** What a `const` of this file was initialised with, or null. */
  const constant = (node) => {
    for (let scope = context.sourceCode.getScope(node); scope; scope = scope.upper) {
      const definition = scope.set.get(node.name)?.defs[0];
      if (!scope.set.has(node.name)) continue;
      return definition?.type === "Variable" && definition.parent.kind === "const" ? definition.node.init : null;
    }
    return null;
  };

  const alternatives = (node) => {
    if (node.type === "ConditionalExpression") return [node.consequent, node.alternate];
    if (node.type === "LogicalExpression") return [node.left, node.right];
    return null;
  };

  /** One operand of a template or of arithmetic, as text. */
  const operand = (node) => (node.type === "Literal" ? String(node.value) : COMPUTED);

  /** The values `expression` can be written as; `[]` when only run time knows. */
  const values = (expression, property) => {
    const node = unwrap(expression);
    const branches = alternatives(node);
    if (branches) return branches.flatMap((branch) => values(branch, property));
    switch (node.type) {
      case "Literal":
        if (typeof node.value === "string") return [node.value];
        if (typeof node.value !== "number") return [];
        return [node.value === 0 || UNITLESS.has(property) ? String(node.value) : `${node.value}px`];
      case "UnaryExpression":
        return node.operator === "-" ? values(node.argument, property).map((value) => `-${value}`) : [];
      case "TemplateLiteral":
        return [node.quasis.map((quasi) => quasi.value.cooked ?? "").join(COMPUTED)];
      case "BinaryExpression":
        return [`${operand(node.left)} ${node.operator} ${operand(node.right)}`];
      case "Identifier": {
        const init = constant(node);
        return init ? values(init, property) : [];
      }
      default:
        return [];
    }
  };

  const declare = (node, name, expression) => {
    const property = cssName(name);
    for (const value of values(expression, property)) check(node, property, value.trim());
  };

  const object = (expression) => {
    const node = unwrap(expression);
    const branches = alternatives(node);
    if (branches) return branches.forEach(object);
    if (node.type === "Identifier") {
      const init = constant(node);
      return init ? object(init) : undefined;
    }
    if (node.type === "CallExpression" && node.callee.name === "useMemo") {
      const factory = node.arguments[0];
      return factory?.body && factory.body.type !== "BlockStatement" ? object(factory.body) : undefined;
    }
    // A constant shared by several elements is reported once.
    if (node.type !== "ObjectExpression" || seen.has(node)) return undefined;
    seen.add(node);
    for (const property of node.properties) {
      if (property.type === "SpreadElement") {
        object(property.argument);
        continue;
      }
      const name = keyName(property.key, property.computed);
      if (name !== null) declare(property, name, property.value);
    }
    return undefined;
  };

  return {
    JSXAttribute(node) {
      if (node.name.name !== "style" || node.value?.type !== "JSXExpressionContainer") return;
      object(node.value.expression);
    },
    AssignmentExpression(node) {
      const target = node.left;
      if (target.type !== "MemberExpression" || !isStyle(target.object)) return;
      const name = keyName(target.property, target.computed);
      if (name !== null) declare(node, name, node.right);
    },
    CallExpression(node) {
      const callee = node.callee;
      if (callee.type !== "MemberExpression" || !isStyle(callee.object)) return;
      if (keyName(callee.property, callee.computed) !== "setProperty") return;
      const [name, value] = node.arguments;
      if (name?.type === "Literal" && value) declare(node, String(name.value), value);
    },
  };
}
