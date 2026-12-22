import { test } from "node:test";
import assert from "node:assert/strict";

import catalogue from "./keyline-catalogue.json" with { type: "json" };
import { FEATURED_ICONS, orderedNames, searchIcons, type Catalogue } from "./catalogue.ts";
import { ICON_GROUPS } from "./icon-groups.ts";
import { iconSections, pickerRows, stepIcon, type PickerRow } from "./icon-sections.ts";

// The curated picker (issue #57): every icon has one home, and the likely ones come first.

const all = catalogue as Catalogue;

test("every icon of the catalogue is in exactly one group, and no group names another", () => {
  const home = new Map<string, string>();
  const problems: string[] = [];
  for (const group of ICON_GROUPS) {
    for (const name of group.icons) {
      if (!(name in all)) problems.push(`${group.label}: ${name} is not in the catalogue`);
      if (home.has(name)) problems.push(`${name} is in ${home.get(name)} and in ${group.label}`);
      home.set(name, group.label);
    }
  }
  for (const name of Object.keys(all)) if (!home.has(name)) problems.push(`${name} is in no group`);
  assert.deepEqual(problems.slice(0, 20), [], `${problems.length} problems`);
});

test("the groups are few enough to scan and none is a leftover drawer", () => {
  assert.ok(ICON_GROUPS.length >= 14 && ICON_GROUPS.length <= 22, `${ICON_GROUPS.length} groups`);
  assert.equal(new Set(ICON_GROUPS.map((g) => g.id)).size, ICON_GROUPS.length);
  assert.equal(new Set(ICON_GROUPS.map((g) => g.label)).size, ICON_GROUPS.length);
  for (const { label, icons } of ICON_GROUPS) {
    assert.doesNotMatch(label, /other|misc|more|general/i);
    assert.ok(icons.length >= 20 && icons.length <= 350, `${label} has ${icons.length}`);
  }
  assert.equal(ICON_GROUPS[0]?.id, "development");
});

test("a plain icon comes before its variants", () => {
  const VARIANT = /-(off|plus|minus|x|check|cog|warning|alert)$/;
  const late: string[] = [];
  for (const { icons } of ICON_GROUPS) {
    const at = new Map(icons.map((name, index) => [name, index]));
    for (const [name, index] of at) {
      const base = name.replace(VARIANT, "");
      const plain = base === name ? undefined : at.get(base);
      if (plain !== undefined && plain > index) late.push(`${name} before ${base}`);
    }
  }
  assert.deepEqual(late, []);
});

test("the suggested icons are five full rows of different things", () => {
  assert.equal(FEATURED_ICONS.length, 40);
  assert.equal(new Set(FEATURED_ICONS).size, 40);
});

test("the picker's order is the suggested icons, then the groups, every icon once", () => {
  const ordered = orderedNames(all);
  assert.equal(ordered.length, Object.keys(all).length);
  assert.equal(new Set(ordered).size, ordered.length);
  assert.deepEqual(ordered.slice(0, 40), FEATURED_ICONS);
  const featured = new Set<string>(FEATURED_ICONS);
  assert.deepEqual(ordered.slice(40), ICON_GROUPS.flatMap((g) => g.icons).filter((name) => !featured.has(name)));
});

test("an icon no group knows still shows, at the end", () => {
  const drawing = all["box"] ?? [];
  const ordered = orderedNames({ ...all, "zz-new": drawing, "aa-new": drawing });
  assert.deepEqual(ordered.slice(-2), ["aa-new", "zz-new"]);
});

test("among equal matches a search puts the likely icon first", () => {
  const found = searchIcons(orderedNames(all), "git");
  assert.ok(found.indexOf("git-branch") < found.indexOf("git-branch-plus"));
});

test("the sections are Suggested, then the groups whole", () => {
  const sections = iconSections(all);
  assert.deepEqual(sections.map((s) => s.label), ["Suggested", ...ICON_GROUPS.map((g) => g.label)]);
  assert.deepEqual(sections[0]?.icons, FEATURED_ICONS);
  assert.deepEqual(sections[1]?.icons, ICON_GROUPS[0]?.icons);
  const few = iconSections({ box: all["box"] ?? [], rocket: all["rocket"] ?? [] });
  assert.deepEqual(few.flatMap((s) => s.icons).filter((name) => name !== "box" && name !== "rocket"), []);
  assert.ok(few.every((s) => s.icons.length > 0), "no empty section");
});

// Two sections in a grid of three: Suggested (5 icons) and Work (4 icons).
//   Suggested   0 1 2
//               3 4
//   Work        5 6 7
//               8
const ROWS = pickerRows(
  [
    { label: "Suggested", icons: ["a", "b", "c", "d", "e"] },
    { label: "Work", icons: ["f", "g", "h", "i"] },
  ],
  3,
);

test("a section starts its own row, under its heading", () => {
  assert.deepEqual(ROWS, [
    { kind: "heading", label: "Suggested" },
    { kind: "icons", start: 0, icons: ["a", "b", "c"] },
    { kind: "icons", start: 3, icons: ["d", "e"] },
    { kind: "heading", label: "Work" },
    { kind: "icons", start: 5, icons: ["f", "g", "h"] },
    { kind: "icons", start: 8, icons: ["i"] },
  ] satisfies PickerRow[]);
});

test("the arrows walk the grid across headings and short rows, and stop at the ends", () => {
  const walk = (at: number, move: "left" | "right" | "up" | "down") => stepIcon(ROWS, at, move);
  assert.equal(walk(0, "right"), 1);
  assert.equal(walk(4, "right"), 5, "right goes on into the next section");
  assert.equal(walk(5, "left"), 4);
  assert.equal(walk(1, "down"), 4);
  assert.equal(walk(2, "down"), 4, "a short row takes its last icon");
  assert.equal(walk(4, "down"), 6, "down crosses the heading in the same column");
  assert.equal(walk(6, "up"), 4);
  assert.equal(walk(7, "down"), 8);
  assert.equal(walk(0, "left"), 0);
  assert.equal(walk(1, "up"), 1);
  assert.equal(walk(8, "right"), 8);
  assert.equal(walk(8, "down"), 8);
});
