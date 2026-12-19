import { test } from "node:test";
import assert from "node:assert/strict";

import { ariaKeys, chips, keyText, modifierLabel, pressed, SHORTCUTS, type ShortcutId } from "./registry.ts";

const press = (
  key: string,
  extra: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {},
) => ({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...extra });

test("Ctrl+R and Cmd+R sync now; Shift or Alt, or another letter, leave the chord alone", () => {
  assert.equal(pressed(press("r", { ctrlKey: true }), "app.sync"), true);
  assert.equal(pressed(press("R", { metaKey: true }), "app.sync"), true);
  assert.equal(pressed(press("r"), "app.sync"), false, "R alone replies to a pull request");
  assert.equal(pressed(press("R", { ctrlKey: true, shiftKey: true }), "app.sync"), false);
  assert.equal(pressed(press("r", { ctrlKey: true, altKey: true }), "app.sync"), false);
  assert.equal(pressed(press("k", { ctrlKey: true }), "app.sync"), false);
});

test("Ctrl+K and Cmd+K open the commands; K alone and other chords do not", () => {
  assert.equal(pressed(press("k", { ctrlKey: true }), "app.commands"), true);
  assert.equal(pressed(press("K", { metaKey: true }), "app.commands"), true);
  assert.equal(pressed(press("k"), "app.commands"), false);
  assert.equal(pressed(press("k", { ctrlKey: true, altKey: true }), "app.commands"), false);
  assert.equal(pressed(press("K", { ctrlKey: true, shiftKey: true }), "app.commands"), false);
});

test("a letter matches in either case, and only the Shift key counts as Shift", () => {
  assert.equal(pressed(press("H"), "inbox.snooze"), true, "Caps Lock alone");
  assert.equal(pressed(press("H"), "inbox.hidden"), false, "Caps Lock alone");
  assert.equal(pressed(press("h", { shiftKey: true }), "inbox.hidden"), true);
});

test("E marks Inbox rows done and X checks one; with Shift or a modifier they do nothing", () => {
  assert.equal(pressed(press("e"), "inbox.done"), true);
  assert.equal(pressed(press("E"), "inbox.done"), true, "Caps Lock alone");
  assert.equal(pressed(press("e", { shiftKey: true }), "inbox.done"), false);
  assert.equal(pressed(press("e", { ctrlKey: true }), "inbox.done"), false);
  assert.equal(pressed(press("x"), "inbox.toggleSelect"), true);
  assert.equal(pressed(press("x", { shiftKey: true }), "inbox.toggleSelect"), false);
  assert.deepEqual(chips("inbox.done"), ["E"]);
  assert.deepEqual(chips("inbox.toggleSelect"), ["X"]);
});

test("Ctrl+A and Cmd+A select every Inbox row; A alone and Shift+Ctrl+A do not", () => {
  assert.equal(pressed(press("a", { ctrlKey: true }), "inbox.selectAll"), true);
  assert.equal(pressed(press("A", { metaKey: true }), "inbox.selectAll"), true);
  assert.equal(pressed(press("a"), "inbox.selectAll"), false);
  assert.equal(pressed(press("a", { ctrlKey: true, shiftKey: true }), "inbox.selectAll"), false);
});

test("two shortcuts of one scope never share a chord", () => {
  const ids = Object.keys(SHORTCUTS) as ShortcutId[];
  const scope = (id: ShortcutId) => id.slice(0, id.indexOf("."));
  const clashes: string[] = [];
  for (const [i, a] of ids.entries()) {
    for (const b of ids.slice(i + 1).filter((id) => scope(id) === scope(a))) {
      // Press every chord of `a` and see whether `b` answers to it.
      for (const chord of SHORTCUTS[a].chords as readonly { key: string; mod?: boolean; shift?: boolean }[]) {
        for (const shiftKey of chord.shift === undefined ? [false, true] : [chord.shift]) {
          if (pressed(press(chord.key, { ctrlKey: chord.mod === true, shiftKey }), b)) clashes.push(`${a} ${b}`);
        }
      }
    }
  }
  assert.deepEqual(clashes, []);
});

test("the modifier is ⌘ on macOS and Ctrl elsewhere, in chips, text and ARIA", () => {
  assert.equal(modifierLabel("MacIntel"), "⌘");
  assert.equal(modifierLabel("Win32"), "Ctrl");
  const mod = modifierLabel(typeof navigator === "undefined" ? "" : navigator.platform);
  assert.deepEqual(chips("review.requestChanges"), [mod, "Shift", "Enter"]);
  assert.equal(keyText("list.toggleState"), "Shift+C");
  assert.equal(ariaKeys("list.toggleState"), "Shift+C");
  assert.equal(ariaKeys("app.sync"), mod === "⌘" ? "Meta+R" : "Control+R");
  assert.equal(ariaKeys("list.clearSelection"), "Escape");
});

test("M sets the milestone and Shift+E the estimate, on the list and in the detail; E alone still edits the text", () => {
  for (const scope of ["list", "detail"] as const) {
    assert.equal(pressed(press("m"), `${scope}.milestone`), true);
    assert.equal(pressed(press("m", { shiftKey: true }), `${scope}.milestone`), false);
    assert.equal(pressed(press("e", { shiftKey: true }), `${scope}.estimate`), true);
    assert.equal(pressed(press("e"), `${scope}.estimate`), false);
    assert.equal(pressed(press("e"), `${scope}.edit`), true);
    assert.equal(pressed(press("E", { shiftKey: true }), `${scope}.edit`), false, "Shift+E is the estimate");
    assert.deepEqual(chips(`${scope}.estimate`), ["Shift", "E"]);
  }
});
