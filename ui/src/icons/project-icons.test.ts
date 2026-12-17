import { test } from "node:test";
import assert from "node:assert/strict";

import { PROJECT_ICON_DRAWINGS, PROJECT_ICONS, UNFILED_DRAWING } from "./project-icons.ts";

// The icons the engine knows (`ProjectIcon::ALL` in crates/engine/src/pard_projects.rs).
const ENGINE_ICONS = ["Cube", "Rocket", "Bolt", "Bug", "Book", "Globe", "Terminal", "Palette", "Wrench", "Flask", "Star", "Heart"];

test("every icon the engine knows is drawn, in the engine's order", () => {
  assert.deepEqual(PROJECT_ICONS, ENGINE_ICONS);
});

test("each icon has real path data, and no two are the same drawing", () => {
  const drawings = new Set<string>();
  for (const icon of PROJECT_ICONS) {
    const { paths, fills = [] } = PROJECT_ICON_DRAWINGS[icon];
    assert.ok(paths.length + fills.length > 0, `${icon} draws nothing`);
    for (const d of [...paths, ...fills]) assert.match(d, /^[Mm][\d\s.,a-zA-Z-]+$/, `${icon} has a malformed path`);
    drawings.add([...paths, ...fills].join("|"));
  }
  assert.equal(drawings.size, ENGINE_ICONS.length);
});

test("Not in a project has a drawing of its own, apart from the twelve (and so from the cube)", () => {
  assert.ok(UNFILED_DRAWING.paths.length > 0);
  for (const d of UNFILED_DRAWING.paths) assert.match(d, /^[Mm][\d\s.,a-zA-Z-]+$/);
  const own = UNFILED_DRAWING.paths.join("|");
  for (const icon of PROJECT_ICONS) assert.notEqual(PROJECT_ICON_DRAWINGS[icon].paths.join("|"), own, `same as ${icon}`);
});
