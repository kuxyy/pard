import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue, item, project } from "../test/fixtures.ts";
import { isItem, type MenuItem } from "./context-menu.ts";
import { OPEN_LIMIT, issueMenu, type IssueMenuActions } from "./issue-menu.ts";

const ROADMAP = project("P1", "Roadmap", {
  status: [
    ["Todo", "Todo"],
    ["Done", "Done"],
  ],
  priorityName: "Priority",
  priority: [["Urgent", "Urgent"]],
});

function store() {
  return loadStore({
    pull_requests: [],
    comments: [],
    issues: [
      issue(1),
      issue(2),
      issue(3, { repo: "kuxyy/other" }),
      issue(4, { number: 0 }),
      ...Array.from({ length: OPEN_LIMIT }, (_, n) => issue(10 + n)),
    ],
    project_items: [item(1, "P1", { Status: "Todo" }), item(2, "P1", { Status: "Done" })],
    projects: [ROADMAP],
  });
}

function build(keys: string[]) {
  const asked: unknown[] = [];
  const actions: IssueMenuActions = {
    marker: (choice) => choice.name,
    setField: (target, choice) => asked.push(["set", target.role, target.items.length, choice.id]),
    explain: (role) => asked.push(["explain", role]),
    openOnGithub: (urls) => asked.push(["open", urls]),
    copy: (text) => asked.push(["copy", text]),
  };
  const items = issueMenu(store(), keys, ["P1"], actions).filter(isItem);
  const find = (label: string): MenuItem => {
    const found = items.find((entry) => entry.label === label);
    assert.ok(found, `no item ${label} in ${items.map((i) => i.label).join(", ")}`);
    return found;
  };
  return { asked, find, items };
}

test("Status offers the S menu's options with the current one checked, and picking writes it", () => {
  const { asked, find } = build(["kuxyy/pard#1"]);
  const status = find("Status");
  assert.equal(status.shortcut, "list.status");
  const options = (status.children ?? []).filter(isItem);
  assert.deepEqual(
    options.map((o) => [o.label, o.checked]),
    [
      ["Todo", true],
      ["Done", false],
      ["No status", false],
    ],
  );
  options[1]?.run?.();
  assert.deepEqual(asked, [["set", "Status", 1, "P1_status_1"]]);
});

test("on a selection, Status and Priority change every issue in it", () => {
  const { asked, find } = build(["kuxyy/pard#1", "kuxyy/pard#2"]);
  (find("Priority").children ?? []).filter(isItem).at(-1)?.run?.();
  assert.deepEqual(asked, [["set", "Priority", 2, "P1_priority_0"]]);
});

test("where S cannot open its menu, the item has no submenu and says why", () => {
  const { asked, find } = build(["kuxyy/other#3"]);
  assert.equal(find("Status").children, undefined);
  find("Status").run?.();
  assert.deepEqual(asked, [["explain", "Status"]]);
});

test("the links and numbers of one issue", () => {
  const { asked, find } = build(["kuxyy/pard#1"]);
  find("Open on GitHub").run?.();
  find("Copy link").run?.();
  find("Copy number").run?.();
  assert.deepEqual(asked, [
    ["open", ["https://github.com/kuxyy/pard/issues/1"]],
    ["copy", "https://github.com/kuxyy/pard/issues/1"],
    ["copy", "#1"],
  ]);
});

test("a selection across repositories copies one line each, with the repository", () => {
  const { asked, find } = build(["kuxyy/pard#1", "kuxyy/other#3"]);
  find("Open 2 on GitHub").run?.();
  find("Copy links").run?.();
  find("Copy numbers").run?.();
  assert.deepEqual(asked, [
    ["open", ["https://github.com/kuxyy/pard/issues/1", "https://github.com/kuxyy/other/issues/3"]],
    ["copy", "https://github.com/kuxyy/pard/issues/1\nhttps://github.com/kuxyy/other/issues/3"],
    ["copy", "kuxyy/pard#1\nkuxyy/other#3"],
  ]);
});

test("an issue GitHub has not numbered yet has no page to open or copy", () => {
  const { find } = build([`kuxyy/pard#new-4`]);
  for (const label of ["Open on GitHub", "Copy link", "Copy number"]) assert.equal(find(label).disabled, true, label);
});

test(`past ${OPEN_LIMIT} issues, Open on GitHub is disabled and says why; copying is not`, () => {
  const many = Array.from({ length: OPEN_LIMIT }, (_, n) => `kuxyy/pard#${10 + n}`);
  const atLimit = build(many).find(`Open ${OPEN_LIMIT} on GitHub`);
  assert.equal(atLimit.disabled, false);
  assert.equal(atLimit.reason, undefined);

  const { find } = build([...many, "kuxyy/pard#1"]);
  const open = find(`Open ${OPEN_LIMIT + 1} on GitHub`);
  assert.equal(open.disabled, true);
  assert.equal(open.reason, "Up to 10 at a time");
  assert.equal(find("Copy links").disabled, false);
});
