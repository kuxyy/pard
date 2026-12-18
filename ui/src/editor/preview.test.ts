// Live preview over a state, without a browser: which marks are hidden and which lines are dressed.

import { test } from "node:test";
import assert from "node:assert/strict";
import { EditorSelection, type EditorState } from "@codemirror/state";

import { markdownLanguageSupport } from "./language.ts";
import { previewDecorations } from "./preview.ts";
import { openMarkdown } from "./source.ts";

interface Found {
  from: number;
  to: number;
  cls: string;
  replace: boolean;
}

/** The decorations over the whole text with the cursor at `cursor`. */
function dress(text: string, cursor: number): Found[] {
  const state: EditorState = openMarkdown(text, markdownLanguageSupport()).update({ selection: EditorSelection.single(cursor) }).state;
  const found: Found[] = [];
  previewDecorations(state, [{ from: 0, to: state.doc.length }]).between(0, state.doc.length, (from, to, deco) => {
    const spec = deco.spec as { class?: string; widget?: unknown };
    found.push({ from, to, cls: spec.class ?? "", replace: to > from && spec.class === undefined });
  });
  return found;
}

const hiddenRanges = (found: Found[]) => found.filter((f) => f.replace).map((f) => [f.from, f.to]);

test("bold's marks are hidden away from the cursor and shown in it", () => {
  const text = "say **bold** now\n\nnext";
  assert.deepEqual(hiddenRanges(dress(text, text.length)), [[4, 6], [10, 12]]);
  assert.deepEqual(hiddenRanges(dress(text, 8)), []);
  assert.ok(dress(text, text.length).some((f) => f.cls === "md-strong" && f.from === 4 && f.to === 12));
});

test("a heading's # is hidden off its line and shown on it", () => {
  const text = "# Title\n\nbody";
  assert.deepEqual(hiddenRanges(dress(text, text.length)), [[0, 2]]);
  assert.deepEqual(hiddenRanges(dress(text, 3)), []);
  assert.ok(dress(text, 3).some((f) => f.cls === "md-h md-h1"));
});

test("a link keeps its text and hides the rest until the cursor is in it", () => {
  const text = "see [docs](http://x.y) ok\n\nnext";
  assert.deepEqual(hiddenRanges(dress(text, text.length)), [[4, 5], [9, 22]]);
  assert.deepEqual(hiddenRanges(dress(text, 6)), []);
});

test("a task's brackets become a checkbox, and show again with the cursor on them", () => {
  const text = "- [ ] one\n- [x] two";
  const away = dress(text, text.length).filter((f) => f.from === 2 && f.to === 5);
  assert.equal(away.length, 1);
  assert.equal(away[0]?.cls, "");
  assert.ok(dress(text, 3).some((f) => f.from === 2 && f.cls === "md-mark"));
});

test("raw HTML, comments and fenced code are dressed, never dropped", () => {
  const text = "<!-- note -->\n\n```ts\nconst a = 1;\n```\n\n<details>\n<summary>x</summary>\n</details>\n";
  const found = dress(text, 0);
  assert.ok(found.some((f) => f.cls === "md-html"));
  assert.equal(found.filter((f) => f.cls.startsWith("code-block md-codeblock")).length, 3);
  assert.deepEqual(hiddenRanges(found), []);
});
