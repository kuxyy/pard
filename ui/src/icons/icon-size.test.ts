import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const scale = readFileSync(new URL("../themes/scale.css", import.meta.url), "utf8");

function px(name: string): number | undefined {
  const found = new RegExp(`--${name}:\\s*(\\d+(?:\\.\\d+)?)px`).exec(scale);
  return found ? Number(found[1]) : undefined;
}

test("icons have one size, a few px above the interface text", () => {
  const iconTokens = [...scale.matchAll(/--(size-icon[\w-]*):/g)].map((m) => m[1]);
  assert.deepEqual(iconTokens, ["size-icon"], "one icon size token, --size-icon, and no variants");
  const icon = px("size-icon");
  const text = px("type-ui-size");
  assert.ok(icon !== undefined && text !== undefined);
  assert.ok(icon - text >= 2 && icon - text <= 4, `--size-icon ${icon}px is 2 to 4 px above the ${text}px text`);
});
