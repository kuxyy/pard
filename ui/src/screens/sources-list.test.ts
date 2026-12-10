import { test } from "node:test";
import assert from "node:assert/strict";

import { chosenKeys, filterItems, sourceItems, toSourcesView } from "./sources-list.ts";

const available = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/old-site", private: true, archived: true },
  ],
  projects: [{ id: "PVT_1", title: "Roadmap", owner: "kuxyy", closed: true }],
};

test("rows list repositories first and note private, archived and closed", () => {
  const items = sourceItems(available);
  assert.deepEqual(
    items.map((i) => [i.key, i.notes]),
    [
      ["repo:kuxyy/pard", []],
      ["repo:kuxyy/old-site", ["private", "archived"]],
      ["project:PVT_1", ["kuxyy", "closed"]],
    ],
  );
});

test("the search keeps rows that contain every word, ignoring case", () => {
  const items = sourceItems(available);
  assert.deepEqual(filterItems(items, "OLD kuxyy").map((i) => i.key), ["repo:kuxyy/old-site"]);
  assert.deepEqual(filterItems(items, "road").map((i) => i.key), ["project:PVT_1"]);
  assert.equal(filterItems(items, "  ").length, 3);
});

test("save keeps a chosen source the engine no longer offers", () => {
  const chosen = chosenKeys({ repos: ["gone/repo"], projects: ["PVT_1"] });
  chosen.add("repo:kuxyy/pard");
  assert.deepEqual(toSourcesView(chosen), { repos: ["gone/repo", "kuxyy/pard"], projects: ["PVT_1"] });
});
