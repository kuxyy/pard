import { test } from "node:test";
import assert from "node:assert/strict";

import { hoverMenu, moveMenu, openLevels, placeAt, type MenuEntry, type MenuState, menuAt } from "./context-menu.ts";

const ENTRIES: MenuEntry[] = [
  { label: "Status", children: [{ label: "Todo" }, { label: "Done", checked: true }] },
  { label: "Priority", disabled: true, children: [{ label: "Urgent" }] },
  { separator: true },
  { label: "Open" },
  { label: "Copy", children: [{ separator: true }, { label: "Link" }] },
];

function after(state: MenuState, ...moves: Parameters<typeof moveMenu>[2][]): MenuState {
  return moves.reduce((now, move) => moveMenu(ENTRIES, now, move), state);
}

test("up and down skip separators and disabled items, and go around the ends", () => {
  assert.deepEqual(after([-1], "down"), [0]);
  assert.deepEqual(after([-1], "up"), [4]);
  assert.deepEqual(after([0], "down"), [3]);
  assert.deepEqual(after([3], "up"), [0]);
  assert.deepEqual(after([4], "down"), [0]);
  assert.deepEqual(after([0], "up"), [4]);
});

test("first and last land on the first and the last item that can be chosen", () => {
  assert.deepEqual(after([3], "first"), [0]);
  assert.deepEqual(after([0], "last"), [4]);
  const disabledEnds: MenuEntry[] = [{ label: "a", disabled: true }, { label: "b" }, { label: "c", disabled: true }];
  assert.deepEqual(moveMenu(disabledEnds, [-1], "first"), [1]);
  assert.deepEqual(moveMenu(disabledEnds, [-1], "last"), [1]);
  assert.deepEqual(moveMenu([{ label: "a", disabled: true }], [-1], "down"), [-1]);
});

test("in opens a submenu on its checked item, or its first; out goes back to the parent", () => {
  assert.deepEqual(after([0], "in"), [0, 1]);
  assert.equal(openLevels(ENTRIES, [0, 1]).length, 2);
  assert.deepEqual(after([4], "in"), [4, 1]);
  assert.deepEqual(after([0], "in", "down"), [0, 0]);
  assert.deepEqual(after([0], "in", "out"), [0]);
  assert.deepEqual(after([0], "out"), [0]);
});

test("in does nothing on an item without a submenu, a disabled one or nothing", () => {
  assert.deepEqual(after([3], "in"), [3]);
  assert.deepEqual(after([1], "in"), [1]);
  assert.deepEqual(after([-1], "in"), [-1]);
  assert.equal(openLevels(ENTRIES, [1, 0]).length, 1);
});

test("the pointer activates an item, shows its submenu and leaves a disabled one alone", () => {
  assert.deepEqual(hoverMenu(ENTRIES, [-1], 0, 0), [0, -1]);
  assert.deepEqual(hoverMenu(ENTRIES, [0, -1], 1, 0), [0, 0]);
  // Back on the parent: what is active in its submenu stays.
  assert.deepEqual(hoverMenu(ENTRIES, [0, 0], 0, 0), [0, 0]);
  assert.deepEqual(hoverMenu(ENTRIES, [0, 0], 0, 3), [3]);
  assert.deepEqual(hoverMenu(ENTRIES, [3], 0, 1), [3]);
  assert.deepEqual(hoverMenu(ENTRIES, [3], 0, 2), [3]);
});

const VIEW = { width: 1000, height: 600 };
const BOX = { width: 190, height: 200 };

test("the menu opens right and down from the pointer, growing from that corner", () => {
  assert.deepEqual(placeAt({ x: 100, y: 100 }, BOX, VIEW), { left: 100, top: 100, origin: "left top" });
});

test("near an edge it opens to the other side, and grows from the side it opens", () => {
  assert.deepEqual(placeAt({ x: 900, y: 100 }, BOX, VIEW), { left: 710, top: 100, origin: "right top" });
  assert.deepEqual(placeAt({ x: 100, y: 500 }, BOX, VIEW), { left: 100, top: 300, origin: "left bottom" });
  assert.deepEqual(placeAt({ x: 900, y: 500 }, BOX, VIEW), { left: 710, top: 300, origin: "right bottom" });
});

test("it stays inside the window, however small", () => {
  assert.deepEqual(placeAt({ x: 5, y: 5 }, BOX, VIEW), { left: 8, top: 8, origin: "left top" });
  const small = { width: 200, height: 150 };
  assert.deepEqual(placeAt({ x: 100, y: 100 }, BOX, small), { left: 8, top: 8, origin: "right bottom" });
});

test("a submenu with no room on the right sits beside its parent, on the left", () => {
  // Parent from 700 to 890: the submenu ends where the parent starts.
  assert.equal(placeAt({ x: 890, y: 100 }, BOX, VIEW, 700).left, 510);
});

test("a row's menu opens at the pointer, or under the row when a key opened it", () => {
  const view = { width: 900, height: 600 };
  const row = { left: 100, top: 156, bottom: 200 };
  assert.deepEqual(menuAt({ x: 5, y: 7 }, row, view), { x: 5, y: 7, keyboard: false });
  assert.deepEqual(menuAt(null, row, view), { x: 148, y: 200, keyboard: true, flipY: 156 });
  assert.deepEqual(menuAt(null, undefined, view), { x: 450, y: 200, keyboard: true });
});

test("near the bottom edge a row's keyboard menu opens above the row, not over it", () => {
  const view = { width: 1200, height: 800 };
  const at = menuAt(null, { left: 0, top: 740, bottom: 784 }, view);
  const placed = placeAt(at, BOX, view, at.x, at.flipY);
  assert.equal(placed.top + BOX.height, 740);
  assert.equal(placed.origin, "left bottom");
});
