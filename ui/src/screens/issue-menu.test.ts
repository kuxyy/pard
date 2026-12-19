import { test } from "node:test";
import assert from "node:assert/strict";

import { issue, milestone, planned, planningStore, repoPlanning } from "../test/fixtures.ts";
import { isItem, type MenuItem } from "./context-menu.ts";
import { OPEN_LIMIT, issueMenu, type IssueMenuActions } from "./issue-menu.ts";

function store() {
  return planningStore(
    [
      planned(1, { status: ["Todo", "Planned"], priority: "High", milestone: [1, "v1"] }),
      planned(2, { status: ["Done", "Completed"] }),
      issue(3, { repo: "kuxyy/other" }),
      issue(4, { number: 0 }),
      issue(5, { repo: "acme/web", node_id: "I_w5" }),
      ...Array.from({ length: OPEN_LIMIT }, (_, n) => issue(10 + n)),
    ],
    [repoPlanning("kuxyy/pard"), repoPlanning("acme/web", { priority: null })],
    [milestone("kuxyy/pard", 1, "v1", "2000-01-01"), milestone("kuxyy/pard", 2, "v2", "2999-12-30")],
  );
}

function build(keys: string[]) {
  const asked: unknown[] = [];
  const actions: IssueMenuActions = {
    marker: (choice) => choice.name,
    setField: (target, choice) => asked.push(["set", target.field, target.issueIds.length, choice.id]),
    explain: (field) => asked.push(["explain", field]),
    openOnGithub: (urls) => asked.push(["open", urls]),
    copy: (text) => asked.push(["copy", text]),
    remove: () => asked.push(["delete"]),
  };
  const items = issueMenu(store(), keys, actions).filter(isItem);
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
      ["Backlog", false],
      ["Todo", true],
      ["In progress", false],
      ["In review", false],
      ["Done", false],
      ["Not planned", false],
    ],
  );
  options[4]?.run?.();
  assert.deepEqual(asked, [["set", "Status", 1, "Done"]]);
});

test("the menu has Status, Priority, Estimate and Milestone, each with its shortcut", () => {
  const { items } = build(["kuxyy/pard#1"]);
  assert.deepEqual(
    items.slice(0, 4).map((i) => [i.label, i.shortcut]),
    [
      ["Status", "list.status"],
      ["Priority", "list.priority"],
      ["Estimate", "list.estimate"],
      ["Milestone", "list.milestone"],
    ],
  );
});

test("Milestone lists the open milestones with their dates, overdue in words, and No milestone", () => {
  const { asked, find } = build(["kuxyy/pard#1"]);
  const options = (find("Milestone").children ?? []).filter(isItem);
  assert.deepEqual(
    options.map((o) => [o.label, o.checked]),
    [
      ["No milestone", false],
      ["v1 · Jan 1, 2000 · overdue", true],
      ["v2 · Dec 30, 2999", false],
    ],
  );
  options[0]?.run?.();
  assert.deepEqual(asked, [["set", "Milestone", 1, null]]);
});

test("on a selection, every field changes every issue in it", () => {
  const { asked, find } = build(["kuxyy/pard#1", "kuxyy/pard#2"]);
  (find("Priority").children ?? []).filter(isItem).at(-1)?.run?.();
  (find("Estimate").children ?? []).filter(isItem).at(-1)?.run?.();
  assert.deepEqual(asked, [
    ["set", "Priority", 2, "Low"],
    ["set", "Estimate", 2, "L"],
  ]);
});

test("across repositories an option one of them lacks is disabled and says why", () => {
  const { find } = build(["kuxyy/pard#1", "acme/web#5"]);
  const priority = (find("Priority").children ?? []).filter(isItem);
  assert.ok(priority.every((o) => o.disabled === true && o.reason === "acme/web has no Priority field"));
});

test("where a menu cannot open, the item has no submenu and says why", () => {
  const { asked, find } = build(["kuxyy/other#3"]);
  assert.equal(find("Status").children, undefined);
  find("Status").run?.();
  assert.deepEqual(asked, [["explain", "Status"]]);
  // An owner with no Priority field has no options to list either.
  const none = build(["acme/web#5"]);
  assert.equal(none.find("Priority").children, undefined);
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

test("Delete asks to delete the issue, or every issue of the selection, by the Delete key", () => {
  const one = build(["kuxyy/pard#1"]);
  const item = one.find("Delete issue");
  assert.equal(item.shortcut, "list.discard");
  item.run?.();
  assert.deepEqual(one.asked, [["delete"]]);
  assert.equal(build(["kuxyy/pard#1", "kuxyy/other#3"]).find("Delete 2 issues").disabled, false);
  assert.equal(build(["kuxyy/pard#new-4"]).find("Delete issue").disabled, true, "not on GitHub yet");
});
