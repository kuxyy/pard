import { test } from "node:test";
import assert from "node:assert/strict";

import type { PullRequest } from "../store/store.ts";
import { isItem, type MenuItem } from "./context-menu.ts";
import { prMenu, type PrMenuActions } from "./pr-menu.ts";

function build(state: PullRequest["state"]) {
  const asked: unknown[] = [];
  const actions: PrMenuActions = {
    requestReviewer: () => asked.push(["reviewer"]),
    openOnGithub: (url) => asked.push(["open", url]),
    copy: (text) => asked.push(["copy", text]),
  };
  const pr = { state, url: "https://github.com/kuxyy/pard/pull/12", head_ref_name: "agent/pr-12" } as PullRequest;
  const items = prMenu(pr, actions).filter(isItem);
  const find = (label: string): MenuItem => {
    const found = items.find((entry) => entry.label === label);
    assert.ok(found, `no item ${label} in ${items.map((i) => i.label).join(", ")}`);
    return found;
  };
  return { asked, find, items };
}

test("the entries of an open pull request and what each one asks for", () => {
  const { asked, items } = build("open");
  assert.deepEqual(
    items.map((i) => [i.label, i.disabled ?? false]),
    [
      ["Request reviewer", false],
      ["Open on GitHub", false],
      ["Copy link", false],
      ["Copy branch name", false],
    ],
  );
  for (const item of items) item.run?.();
  assert.deepEqual(asked, [
    ["reviewer"],
    ["open", "https://github.com/kuxyy/pard/pull/12"],
    ["copy", "https://github.com/kuxyy/pard/pull/12"],
    ["copy", "agent/pr-12"],
  ]);
});

test("a merged or closed pull request takes no reviewer", () => {
  for (const state of ["merged", "closed"] as const) assert.equal(build(state).find("Request reviewer").disabled, true, state);
});
