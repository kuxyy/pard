import { test } from "node:test";
import assert from "node:assert/strict";
// eslint-disable-next-line pard/no-ui-network -- a test that reads the app's own style sheets; nothing here ships
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

// A selection rests in --bg-selected-rest and only lights up to --bg-selected under the pointer
// (docs/design.md › Selection). So --bg-selected paints nothing outside a :hover selector.

const src = fileURLToPath(new URL(".", import.meta.url));

function cssFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return cssFiles(path);
    return entry.name.endsWith(".css") ? [path] : [];
  });
}

/** Each declaration that reads --bg-selected (not --bg-selected-rest), with its selector. */
function litDeclarations(css: string): { selector: string; declaration: string }[] {
  const found: { selector: string; declaration: string }[] = [];
  const withoutComments = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const block of withoutComments.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selector = (block[1] ?? "").trim();
    for (const declaration of (block[2] ?? "").split(";")) {
      if (/var\(--bg-selected\)/.test(declaration)) found.push({ selector, declaration: declaration.trim() });
    }
  }
  return found;
}

test("a selection lights up to --bg-selected only under the pointer", () => {
  const offenders: string[] = [];
  for (const file of cssFiles(src)) {
    for (const { selector, declaration } of litDeclarations(readFileSync(file, "utf8"))) {
      const everyPart = selector.split(",").every((part) => part.includes(":hover"));
      if (!everyPart) offenders.push(`${relative(src, file)}: \`${selector}\` { ${declaration} }`);
    }
  }
  assert.deepEqual(
    offenders,
    [],
    "A resting selection is var(--bg-selected-rest); var(--bg-selected) belongs to its :hover rule.",
  );
});

test("the scan sees a lit selection outside :hover", () => {
  assert.equal(litDeclarations(".row.checked { background: var(--bg-selected); }").length, 1);
  assert.equal(litDeclarations(".row.checked { background: var(--bg-selected-rest); }").length, 0);
});
