// The keys of typing, fed straight to an EditorState: `|` is the cursor, «…» a selection.

import { test } from "node:test";
import assert from "node:assert/strict";
import { EditorSelection, EditorState, type TransactionSpec } from "@codemirror/state";

import { continueMarkup, indentItems, insertLink, outdentItems, pasteLink, toggleTask, wrapSelection, type Target } from "./commands.ts";
import { markdownLanguageSupport } from "./language.ts";
import { openMarkdown, readMarkdown } from "./source.ts";

/** A state holding `marked` without its markers, the selection where they were. */
function at(marked: string): EditorState {
  const from = marked.replace("|", "«»").indexOf("«");
  const to = marked.replace("|", "«»").indexOf("»") - 1;
  const text = marked.replace("|", "").replace("«", "").replace("»", "");
  const state = openMarkdown(text, markdownLanguageSupport());
  return state.update({ selection: EditorSelection.single(from, to) }).state;
}

/** The text of `state` with the selection marked again. */
function show(state: EditorState): string {
  const text = readMarkdown(state);
  const { from, to } = state.selection.main;
  return from === to ? `${text.slice(0, from)}|${text.slice(from)}` : `${text.slice(0, from)}«${text.slice(from, to)}»${text.slice(to)}`;
}

function run(marked: string, command: (target: Target) => boolean): { handled: boolean; result: string } {
  const target: Target = {
    state: at(marked),
    dispatch(spec: TransactionSpec) {
      target.state = target.state.update(spec).state;
    },
  };
  const handled = command(target);
  return { handled, result: show(target.state) };
}

test("Enter continues a bullet list", () => {
  assert.equal(run("- one|", continueMarkup).result, "- one\n- |");
});

test("Enter continues a numbered list with the next number", () => {
  assert.equal(run("1. one|", continueMarkup).result, "1. one\n2. |");
});

test("Enter continues a task list with an unchecked box", () => {
  assert.equal(run("- [x] done|", continueMarkup).result, "- [x] done\n- [ ] |");
});

test("Enter continues a quote", () => {
  assert.equal(run("> said|", continueMarkup).result, "> said\n> |");
});

test("Enter on an empty item ends the list", () => {
  assert.equal(run("- one\n- |", continueMarkup).result, "- one\n|");
});

test("Enter outside a list is left to the editor", () => {
  assert.equal(run("plain|", continueMarkup).handled, false);
});

test("Tab nests a list item under the one above", () => {
  assert.equal(run("- one\n- tw|o", indentItems).result, "- one\n  - tw|o");
});

test("Tab nests a numbered item by the width of its marker", () => {
  assert.equal(run("1. one\n2. t|wo", indentItems).result, "1. one\n   2. t|wo");
});

test("Tab nests every item of a selection", () => {
  assert.equal(run("- a\n«- b\n- c»", indentItems).result, "- a\n  «- b\n  - c»");
});

test("Tab outside a list is left to the page, so focus can move on", () => {
  assert.equal(run("plain|", indentItems).handled, false);
});

test("Shift+Tab lifts a nested item", () => {
  assert.equal(run("- one\n  - tw|o", outdentItems).result, "- one\n- tw|o");
});

test("Shift+Tab on a top-level item changes nothing but is still handled", () => {
  assert.deepEqual(run("- on|e", outdentItems), { handled: true, result: "- on|e" });
});

test("Ctrl+B wraps the selection in bold", () => {
  assert.equal(run("say «hi» now", (t) => wrapSelection(t, "**")).result, "say **«hi»** now");
});

test("Ctrl+B takes bold off a selection that is already bold", () => {
  assert.equal(run("say **«hi»** now", (t) => wrapSelection(t, "**")).result, "say «hi» now");
});

test("Ctrl+B with nothing selected leaves the cursor between the marks", () => {
  assert.equal(run("say |", (t) => wrapSelection(t, "**")).result, "say **|**");
});

test("Ctrl+I wraps in one star and Ctrl+E in backticks", () => {
  assert.equal(run("«a»", (t) => wrapSelection(t, "*")).result, "*«a»*");
  assert.equal(run("«a»", (t) => wrapSelection(t, "`")).result, "`«a»`");
});

test("Ctrl+K makes the selection a link's text and leaves the cursor for the URL", () => {
  assert.equal(run("see «docs» here", insertLink).result, "see [docs](|) here");
});

test("Ctrl+K with nothing selected writes an empty link", () => {
  assert.equal(run("|", insertLink).result, "[](|)");
});

test("pasting a URL over a selection makes a link", () => {
  const spec = pasteLink(at("see «docs» here"), "https://example.com/a?b=1");
  assert.ok(spec);
  assert.equal(readMarkdown(at("see «docs» here").update(spec).state), "see [docs](https://example.com/a?b=1) here");
});

test("pasting a URL with nothing selected, or text that is not a URL, is left to the editor", () => {
  assert.equal(pasteLink(at("a|b"), "https://example.com"), null);
  assert.equal(pasteLink(at("«a»"), "not a url"), null);
  assert.equal(pasteLink(at("«a»"), "https://x.y and more"), null);
});

test("a task's checkbox flips its `[ ]` and `[x]` in the source", () => {
  const state = at("- [ ] one\n- [x] two|");
  const off = toggleTask(state, 2);
  assert.ok(off);
  assert.equal(readMarkdown(state.update(off).state), "- [x] one\n- [x] two");
  const on = toggleTask(state, 12);
  assert.ok(on);
  assert.equal(readMarkdown(state.update(on).state), "- [ ] one\n- [ ] two");
  assert.equal(toggleTask(state, 0), null);
});
