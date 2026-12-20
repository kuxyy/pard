import { test } from "node:test";
import assert from "node:assert/strict";

import catalogue from "./keyline-catalogue.json" with { type: "json" };
import {
  drawingOf,
  FEATURED_ICONS,
  iconLabel,
  iconName,
  LEGACY_ICONS,
  orderedNames,
  PROJECT_DEFAULT_ICON,
  searchIcons,
  VIEW_DEFAULT_ICON,
  type Catalogue,
} from "./catalogue.ts";
import { UNFILED_DRAWING } from "./project-icons.ts";

const all = catalogue as Catalogue;
const PATH = /^[Mm][\d\s.,a-zA-Z-]+$/;

test("the catalogue is the whole plain Keyline set, and every entry draws real path data", () => {
  const names = Object.keys(all);
  assert.ok(names.length > 2500, `only ${names.length} icons`);
  for (const name of names) {
    assert.match(name, /^[a-z0-9]+(-[a-z0-9]+)*$/, name);
    for (const style of ["fill", "duotone", "sharp", "two-tone"]) {
      const base = name.endsWith(`-${style}`) ? name.slice(0, -style.length - 1) : null;
      assert.ok(base === null || !(base in all), `${name} is the ${style} style of ${base}`);
    }
    const { paths, fills = [], evenOdd = [], thin = [] } = drawingOf(all[name] ?? []);
    const every = [...paths, ...fills, ...evenOdd, ...thin];
    assert.ok(every.length > 0, `${name} draws nothing`);
    for (const d of every) assert.match(d, PATH, `${name} has a malformed path`);
  }
});

test("the defaults, the featured icons and the first twelve names are all in the catalogue", () => {
  for (const name of [PROJECT_DEFAULT_ICON, VIEW_DEFAULT_ICON, ...FEATURED_ICONS, ...Object.values(LEGACY_ICONS)]) {
    assert.ok(name in all, `${name} is not in the catalogue`);
  }
  assert.equal(new Set(FEATURED_ICONS).size, FEATURED_ICONS.length);
  assert.equal(iconName("Flask"), "flask-conical");
  assert.equal(iconName("git-branch"), "git-branch");
});

test("the picker's order is the featured icons, then every other once, by name", () => {
  const ordered = orderedNames(all);
  assert.equal(ordered.length, Object.keys(all).length);
  assert.equal(new Set(ordered).size, ordered.length);
  assert.deepEqual(ordered.slice(0, FEATURED_ICONS.length), FEATURED_ICONS);
  const rest = ordered.slice(FEATURED_ICONS.length);
  assert.deepEqual(rest, [...rest].sort());
});

test("a search puts the exact name first, then names that start with it, then words, then the rest", () => {
  const ordered = ["git-branch", "branch", "box", "git-branch-plus", "checkbox", "branch-git", "rocket"];
  assert.deepEqual(searchIcons(ordered, "branch"), ["branch", "branch-git", "git-branch", "git-branch-plus"]);
  assert.deepEqual(searchIcons(ordered, "git branch"), ["git-branch", "git-branch-plus", "branch-git"]);
  assert.deepEqual(searchIcons(ordered, "box"), ["box", "checkbox"]);
  assert.deepEqual(searchIcons(ordered, "  "), ordered);
  assert.deepEqual(searchIcons(ordered, "ROCK"), ["rocket"]);
  assert.deepEqual(searchIcons(ordered, "dragon"), []);
  assert.equal(searchIcons(orderedNames(all), "rocket")[0], "rocket");
});

test("a name reads as words", () => {
  assert.equal(iconLabel("git-pull-request"), "Git pull request");
  assert.equal(iconLabel("box"), "Box");
});

test("Not in a project has a drawing of its own, apart from the cube", () => {
  assert.ok(UNFILED_DRAWING.paths.length > 0);
  assert.notDeepEqual(drawingOf(all[PROJECT_DEFAULT_ICON] ?? []).paths, UNFILED_DRAWING.paths);
});
