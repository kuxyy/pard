import { test } from "node:test";
import assert from "node:assert/strict";

import {
  allIssues,
  applyFetched,
  EMPTY_STORE,
  issueById,
  issueByKey,
  issueKey,
  itemsOfIssue,
  allProjects,
  commentsOfIssue,
  followKey,
  loadStore,
  planningOf,
  projectById,
  type RepoPlanning,
  SYNC_OFF,
  type Issue,
  type PardProject,
  type ProjectItem,
  type Snapshot,
} from "./store.ts";
import { storeSync, type StoreState } from "./sync.ts";
import { comment, issue as fixtureIssue, item as fixtureItem, project, unreadProject } from "../test/fixtures.ts";

function issue(number: number, title = `Issue ${number}`): Issue {
  return fixtureIssue(number, { title });
}

function item(number: number, status: string, project = "P"): ProjectItem {
  return fixtureItem(number, project, { Status: status });
}

const SNAPSHOT: Snapshot = { pull_requests: [],
  issues: [issue(1), issue(2), issue(3)],
  project_items: [item(1, "Todo"), item(2, "Done"), item(1, "Next", "Q")],
  projects: [project("P", "Roadmap"), unreadProject("Q")],
  comments: [],
};

const titles = (issues: Issue[]) => issues.map((i) => i.title);

test("loading holds exactly the snapshot, in its order", () => {
  const store = loadStore(SNAPSHOT);
  assert.deepEqual(titles(allIssues(store)), ["Issue 1", "Issue 2", "Issue 3"]);
  assert.equal(issueById(store, "I_2")?.title, "Issue 2");
  assert.equal(issueById(store, "I_9"), undefined);
  assert.equal(issueKey(issue(12)), "kuxyy/pard#12");
  assert.equal(issueByKey(store, "kuxyy/pard#3")?.node_id, "I_3");
  assert.equal(issueByKey(store, "kuxyy/other#3"), undefined);
  assert.deepEqual(
    itemsOfIssue(store, "I_1").map((p) => p.fields.Status),
    ["Todo", "Next"],
    "one item per Project the issue is in",
  );
  assert.deepEqual(itemsOfIssue(store, "I_3"), []);
  assert.deepEqual(allIssues(EMPTY_STORE), []);
  assert.deepEqual(
    allProjects(store).map((p) => p.id),
    ["P", "Q"],
    "Projects in source order",
  );
  assert.equal(projectById(store, "P")?.title, "Roadmap");
  assert.equal(projectById(store, "Q")?.fields_loaded, false);
  assert.equal(projectById(store, "Z"), undefined);
  assert.deepEqual(allProjects(EMPTY_STORE), []);
});

test("a changed Project replaces its copy, a new one is added and a missing one is dropped", () => {
  const before = loadStore(SNAPSHOT);
  const renamed = { ...project("P", "Roadmap 2027"), priority_field_name: "Prioridade" };
  const after = applyFetched(before, "Projects", ["P", "R", "Q"], { pull_requests: [],
    issues: [],
    project_items: [],
    projects: [renamed, project("R", "Design System")],
    comments: [],
  });
  assert.deepEqual(
    allProjects(after).map((p) => [p.id, p.title]),
    [
      ["P", "Roadmap 2027"],
      ["R", "Design System"],
    ],
  );
  assert.equal(projectById(after, "P")?.priority_field_name, "Prioridade");
  assert.equal(after.issues, before.issues, "Projects do not touch the issues");
  assert.equal(after.items, before.items, "nor the items");
  assert.equal(projectById(before, "P")?.title, "Roadmap", "the old store is not changed");
  // Issues and items leave the Projects alone.
  assert.equal(applyFetched(before, "Issues", ["I_1"], { issues: [], project_items: [], projects: [], comments: [], pull_requests: [] }).projects, before.projects);
});

test("a fetched issue replaces the old copy in place and leaves the rest alone", () => {
  const before = loadStore(SNAPSHOT);
  const after = applyFetched(before, "Issues", ["I_2"], { issues: [issue(2, "Renamed")], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.deepEqual(titles(allIssues(after)), ["Issue 1", "Renamed", "Issue 3"]);
  assert.equal(issueByKey(after, "kuxyy/pard#2")?.title, "Renamed", "the key index follows the patch");
  assert.equal(issueById(before, "I_2")?.title, "Issue 2", "the old store is not changed");
  assert.equal(after.items, before.items, "issues do not touch the items");
});

test("a fetched id the store did not have is inserted", () => {
  const after = applyFetched(loadStore(SNAPSHOT), "Issues", ["I_4"], { issues: [issue(4)], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.deepEqual(titles(allIssues(after)), ["Issue 1", "Issue 2", "Issue 3", "Issue 4"]);
});

test("an id the fetch left out is dropped", () => {
  const store = loadStore(SNAPSHOT);
  const issues = applyFetched(store, "Issues", ["I_1", "I_3"], { issues: [issue(3)], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.deepEqual(titles(allIssues(issues)), ["Issue 2", "Issue 3"]);
  const items = applyFetched(store, "ProjectItems", ["PVTI_P_2"], { issues: [], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.equal(items.items.has("PVTI_P_2"), false);
  assert.equal(items.issues, store.issues);
});

test("a moved Project item reaches its issue's items", () => {
  const store = loadStore(SNAPSHOT);
  assert.deepEqual(itemsOfIssue(store, "I_2").map((p) => p.fields.Status), ["Done"]);
  const moved = applyFetched(store, "ProjectItems", ["PVTI_P_2"], { pull_requests: [],
    issues: [],
    project_items: [item(2, "In progress")],
    projects: [],
    comments: [],
  });
  assert.deepEqual(itemsOfIssue(moved, "I_2").map((p) => p.fields.Status), ["In progress"]);
});

test("changed links fetch the issue again", () => {
  const linked = { ...issue(1), sub_issues: ["I_2"] };
  const after = applyFetched(loadStore(SNAPSHOT), "Links", ["I_1"], { issues: [linked], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.deepEqual(issueById(after, "I_1")?.sub_issues, ["I_2"]);
});

/** A fake engine: answers come back when the test resolves them, in any order. */
function fakeEngine() {
  const pending: { what: string; resolve: (s: Snapshot) => void; reject: (e: unknown) => void }[] = [];
  const ask = (what: string) => new Promise<Snapshot>((resolve, reject) => pending.push({ what, resolve, reject }));
  return {
    source: {
      snapshot: () => ask("snapshot"),
      fetch: (entity: string, ids: string[]) => ask(`${entity} ${ids.join(",")}`),
    },
    pending,
  };
}

/** Lets every settled microtask run its callbacks without real timers. */
const settle = async () => {
  await Promise.resolve();
  await Promise.resolve();
};

/** The oldest question the engine was asked and has not answered. */
async function asked(engine: ReturnType<typeof fakeEngine>) {
  await settle();
  const question = engine.pending.shift();
  assert.ok(question, "the engine was asked something");
  return question;
}

test("a change heard before the snapshot arrived is fetched after it", async () => {
  const engine = fakeEngine();
  const states: StoreState[] = [];
  const sync = storeSync(engine.source, (s) => states.push(s));
  const loading = sync.load();
  const changing = sync.changed("Issues", ["I_2"]);
  await settle();
  assert.deepEqual(engine.pending.map((p) => p.what), ["snapshot"], "one at a time");

  (await asked(engine)).resolve(SNAPSHOT);
  await loading;
  assert.equal(states.at(-1)?.loaded, true);
  assert.equal(states.at(-1)?.store.issues.size, 3);
  await settle();
  assert.deepEqual(engine.pending.map((p) => p.what), ["Issues I_2"]);

  (await asked(engine)).resolve({ issues: [issue(2, "Renamed")], project_items: [], projects: [], comments: [], pull_requests: [] });
  await changing;
  const last = states.at(-1);
  assert.ok(last);
  assert.equal(issueById(last.store, "I_2")?.title, "Renamed");
});

test("fetches serialize in the order the changes came", async () => {
  const engine = fakeEngine();
  let state: StoreState | undefined;
  const sync = storeSync(engine.source, (s) => (state = s));
  const loading = sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  await loading;
  const first = sync.changed("Issues", ["I_1"]);
  const second = sync.changed("Issues", ["I_1"]);
  await settle();
  assert.equal(engine.pending.length, 1, "the second waits for the first");
  (await asked(engine)).resolve({ issues: [issue(1, "First")], project_items: [], projects: [], comments: [], pull_requests: [] });
  await first;
  await settle();
  (await asked(engine)).resolve({ issues: [issue(1, "Second")], project_items: [], projects: [], comments: [], pull_requests: [] });
  await second;
  assert.equal(state && issueById(state.store, "I_1")?.title, "Second");
});

test("a failed fetch is reported and the next change still applies", async () => {
  const engine = fakeEngine();
  let state: StoreState | undefined;
  const sync = storeSync(engine.source, (s) => (state = s));
  void sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  const failing = sync.changed("Issues", ["I_1"]);
  await settle();
  (await asked(engine)).reject("database is locked");
  await failing;
  assert.equal(state?.problem, "database is locked");
  assert.equal(state?.store.issues.size, 3, "the store is kept");

  const next = sync.changed("Issues", ["I_3"]);
  await settle();
  (await asked(engine)).resolve({ issues: [issue(3, "Fixed")], project_items: [], projects: [], comments: [], pull_requests: [] });
  await next;
  assert.equal(state?.problem, null);
  assert.equal(state && issueById(state.store, "I_3")?.title, "Fixed");
});

test("a stopped sync publishes nothing more", async () => {
  const engine = fakeEngine();
  const states: StoreState[] = [];
  const sync = storeSync(engine.source, (s) => states.push(s));
  const loading = sync.load();
  await settle();
  sync.stop();
  (await asked(engine)).resolve(SNAPSHOT);
  await loading;
  assert.deepEqual(states, []);
});

const bodies = (store: ReturnType<typeof loadStore>, key: string) => commentsOfIssue(store, key).map((c) => c.body);

test("comments are held by issue key, oldest first, even before their issue arrives", () => {
  const store = loadStore({
    ...SNAPSHOT,
    comments: [comment(3, 1, 30), comment(1, 1, 10), comment(2, 2, 20), comment(9, 99, 5)],
  });
  assert.deepEqual(bodies(store, "kuxyy/pard#1"), ["Comment 1", "Comment 3"]);
  assert.deepEqual(bodies(store, "kuxyy/pard#2"), ["Comment 2"]);
  assert.deepEqual(bodies(store, "kuxyy/pard#99"), ["Comment 9"], "the issue is not in the store yet");
  assert.deepEqual(commentsOfIssue(store, "kuxyy/pard#3"), []);
});

test("a fetched comment is edited in place, a new one joins its issue and a missing one is dropped", () => {
  const before = loadStore({ ...SNAPSHOT, comments: [comment(1, 1, 10), comment(2, 1, 20), comment(3, 2, 30)] });
  const after = applyFetched(before, "Comments", ["IC_1", "IC_3", "IC_4"], { pull_requests: [],
    issues: [],
    project_items: [],
    projects: [],
    comments: [comment(1, 1, 10, { body: "Edited", updated_at: "2026-12-09T05:00:00Z" }), comment(4, 1, 15)],
  });
  assert.deepEqual(bodies(after, "kuxyy/pard#1"), ["Edited", "Comment 4", "Comment 2"], "by when each was written");
  assert.deepEqual(bodies(after, "kuxyy/pard#2"), [], "left out of the answer");
  assert.deepEqual(bodies(before, "kuxyy/pard#1"), ["Comment 1", "Comment 2"], "the old store is not changed");
  assert.equal(after.issues, before.issues, "issues are left alone");
  // Issues leave the comments alone.
  assert.equal(applyFetched(after, "Issues", ["I_1"], { issues: [issue(1)], project_items: [], projects: [], comments: [], pull_requests: [] }).comments, after.comments);
});

test("an edit shows at once, and once the engine holds it the engine's copy replaces it", async () => {
  const engine = fakeEngine();
  const states: StoreState[] = [];
  const sync = storeSync(engine.source, (s) => states.push(s));
  // Before the snapshot there is nothing to edit.
  sync.edit((s) => ({ ...s, issues: new Map() }));
  assert.equal(states.length, 0);

  const loading = sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  await loading;
  const engineHasIt = sync.edit((s) => ({ ...s, issues: new Map([...s.issues].map(([id, i]) => [id, { ...i, title: `${i.title}!` }])) }));
  assert.equal(issueById(states.at(-1)?.store ?? EMPTY_STORE, "I_1")?.title, "Issue 1!", "without waiting for the engine");
  engineHasIt();
  const changing = sync.changed("Issues", ["I_2"]);

  (await asked(engine)).resolve({ issues: [issue(2, "From the engine")], project_items: [], projects: [], comments: [], pull_requests: [] });
  await changing;
  const last = states.at(-1)?.store ?? EMPTY_STORE;
  assert.equal(issueById(last, "I_2")?.title, "From the engine");
  assert.equal(issueById(last, "I_1")?.title, "Issue 1!");
});

/** The user sets item 1's status, as `withChange` does: shown at once, waiting for GitHub. */
const setStatus = (status: string) => (s: ReturnType<typeof loadStore>) => {
  const items = new Map(s.items);
  const old = items.get("PVTI_P_1");
  if (old) items.set(old.node_id, { ...old, fields: { ...old.fields, Status: status }, write: { state: "Pending" } });
  return { ...s, items };
};
const statusOf = (state: StoreState | undefined) => state?.store.items.get("PVTI_P_1")?.fields.Status;
const itemsAnswer = (status: string): Snapshot => ({ issues: [], project_items: [item(1, status)], projects: [], comments: [], pull_requests: [] });

test("a fetch asked before an edit does not take the edit back", async () => {
  const engine = fakeEngine();
  let state: StoreState | undefined;
  const sync = storeSync(engine.source, (s) => (state = s));
  void sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  // A periodic read changed the item; its fetch is on the way when the user picks Done.
  const reading = sync.changed("ProjectItems", ["PVTI_P_1"]);
  await settle();
  const engineHasIt = sync.edit(setStatus("Done"));
  assert.equal(statusOf(state), "Done");

  (await asked(engine)).resolve(itemsAnswer("Todo"));
  await reading;
  assert.equal(statusOf(state), "Done", "the older answer did not flicker it back");

  // Once the engine holds the change, its copy is the one shown, whatever it says.
  engineHasIt();
  const after = sync.changed("ProjectItems", ["PVTI_P_1"]);
  (await asked(engine)).resolve(itemsAnswer("Todo"));
  await after;
  assert.equal(statusOf(state), "Todo");
});

test("a fetch asked after an edit but before the engine took it keeps the edit too", async () => {
  const engine = fakeEngine();
  let state: StoreState | undefined;
  const sync = storeSync(engine.source, (s) => (state = s));
  const loading = sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  await loading;
  sync.edit(setStatus("Done"));
  const reading = sync.changed("ProjectItems", ["PVTI_P_1"]);
  (await asked(engine)).resolve(itemsAnswer("Todo"));
  await reading;
  assert.equal(statusOf(state), "Done");
});

test("a new issue has a temporary key, and keys follow it once GitHub gives it a number", () => {
  const draft = fixtureIssue(0, { node_id: "new-1", title: "Crash" });
  assert.equal(issueKey(draft), "kuxyy/pard#new-1");
  const before = loadStore({ issues: [issue(1), draft], project_items: [], projects: [], comments: [], pull_requests: [] });
  const renamed = new Map<string, string>();
  assert.equal(followKey(before, "kuxyy/pard#new-1", renamed), "kuxyy/pard#new-1");
  assert.equal(followKey(before, "kuxyy/pard#1", renamed), "kuxyy/pard#1");

  // GitHub answered with I_7; the store has it once its fetch arrived.
  renamed.set("new-1", "I_7");
  const between = loadStore({ issues: [issue(1)], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.equal(followKey(between, "kuxyy/pard#new-1", renamed), "kuxyy/pard#new-1", "waits for the fetch");
  const after = loadStore({ issues: [issue(1), issue(7, "Crash")], project_items: [], projects: [], comments: [], pull_requests: [] });
  assert.equal(followKey(after, "kuxyy/pard#new-1", renamed), "kuxyy/pard#7");

  assert.equal(followKey(after, "kuxyy/pard#new-2", renamed), undefined, "a refused one that left");
  assert.equal(followKey(after, "kuxyy/pard#3", renamed), undefined);
});

test("two overlapping edits settling out of order replay in UI order across a snapshot reload", async () => {
  const engine = fakeEngine();
  let state: StoreState | undefined;
  const sync = storeSync(engine.source, (s) => (state = s));
  const loading = sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  await loading;

  const doneFirst = sync.edit(setStatus("In progress"));
  const doneSecond = sync.edit(setStatus("Done"));
  assert.equal(statusOf(state), "Done");

  // A second snapshot starts while both edits are still in flight; first edit settles before second.
  const reload = sync.load();
  doneFirst();
  (await asked(engine)).resolve(SNAPSHOT);
  await reload;
  assert.equal(statusOf(state), "Done", "the second edit still replays over the reloaded snapshot");

  // Once the second edit also settles, the next authoritative fetch wins.
  doneSecond();
  const refresh = sync.changed("ProjectItems", ["PVTI_P_1"]);
  (await asked(engine)).resolve(itemsAnswer("Todo"));
  await refresh;
  assert.equal(statusOf(state), "Todo");
});

test("a failed initial load recovers on retry and stop suppresses queued fetches", async () => {
  const engine = fakeEngine();
  const states: StoreState[] = [];
  const sync = storeSync(engine.source, (s) => states.push(s));

  const failed = sync.load();
  (await asked(engine)).reject("disk busy");
  await failed;
  assert.equal(states.at(-1)?.loaded, false);
  assert.equal(states.at(-1)?.problem, "disk busy");

  const retry = sync.load();
  (await asked(engine)).resolve(SNAPSHOT);
  await retry;
  assert.equal(states.at(-1)?.loaded, true);
  assert.equal(states.at(-1)?.problem, null);

  // Queue two changes, stop before the first finishes: the second must never hit the engine.
  const first = sync.changed("Issues", ["I_1"]);
  const second = sync.changed("Issues", ["I_2"]);
  const q = await asked(engine);
  sync.stop();
  q.resolve({ issues: [issue(1, "Late")], project_items: [], projects: [], comments: [], pull_requests: [] });
  await Promise.all([first, second]);
  assert.equal(engine.pending.length, 0, "queued fetch suppressed after stop");
  assert.equal(issueById(states.at(-1)?.store ?? EMPTY_STORE, "I_1")?.title, "Issue 1", "no publish after stop");
});

const pardProject = (id: string, name = id): PardProject => ({
  id,
  name,
  icon: "Cube",
  sources: [{ repo: "kuxyy/pard", label: null }],
});

test("pard projects load in the order the engine gave", () => {
  const store = loadStore({ ...SNAPSHOT, pard_projects: [pardProject("b"), pardProject("a")] });
  assert.deepEqual(store.pardProjects.map((p) => p.id), ["b", "a"]);
  assert.deepEqual(loadStore(SNAPSHOT).pardProjects, [], "a snapshot without them holds none");
  assert.deepEqual(EMPTY_STORE.pardProjects, []);
});

test("a fetched list of pard projects replaces the old one: order, edits and deletes are right", () => {
  const store = loadStore({ ...SNAPSHOT, pard_projects: [pardProject("a"), pardProject("b"), pardProject("c")] });
  const reordered = applyFetched(store, "PardProjects", ["a", "b", "c"], {
    ...SNAPSHOT,
    pard_projects: [pardProject("c"), pardProject("a", "Renamed")],
  });
  assert.deepEqual(reordered.pardProjects.map((p) => [p.id, p.name]), [["c", "c"], ["a", "Renamed"]]);
  assert.equal(reordered.issues, store.issues, "nothing else moves");
  assert.deepEqual(applyFetched(store, "PardProjects", [], SNAPSHOT).pardProjects, [], "a fetch without them empties the list");
});

const offers = (repo: string, priority: string[]): RepoPlanning => ({
  repo,
  statuses: [{ id: "IS_kgAC", name: "Backlog", category: "Backlog" }],
  priority: { id: "F_p", options: priority.map((name) => ({ id: `O_${name}`, name, color: "RED" })) },
  effort: null,
});

test("what a repository offers to plan with is kept by repository and patched by fetch", () => {
  const store = loadStore({
    ...SNAPSHOT,
    planning: [offers("kuxyy/pard", ["High"]), offers("kuxyy/other", ["Low"])],
  });
  assert.equal(planningOf(store, "kuxyy/pard")?.priority?.options[0]?.name, "High");
  assert.equal(planningOf(store, "kuxyy/missing"), undefined, "until its options are first read");

  const after = applyFetched(store, "Planning", ["kuxyy/pard"], {
    ...SNAPSHOT,
    planning: [offers("kuxyy/pard", ["High", "Medium"])],
  });

  assert.deepEqual(
    planningOf(after, "kuxyy/pard")?.priority?.options.map((o) => o.name),
    ["High", "Medium"],
  );
  assert.equal(planningOf(after, "kuxyy/other"), planningOf(store, "kuxyy/other"), "the others are untouched");
  const dropped = applyFetched(after, "Planning", ["kuxyy/other"], { ...SNAPSHOT, planning: [] });
  assert.equal(planningOf(dropped, "kuxyy/other"), undefined, "a repository left out is dropped");
});

test("an issue's planning rides on the issue the engine sent", () => {
  const planned: Issue = {
    ...issue(1),
    planning: { status: { name: "Done", category: "Completed" }, priority: "High", effort: null, milestone: null },
  };
  const store = loadStore({ ...SNAPSHOT, issues: [planned] });
  assert.equal(issueById(store, "I_1")?.planning.status?.category, "Completed");
});

test("the projects sync loads off, and a snapshot's view is kept as it came", () => {
  assert.deepEqual(loadStore(SNAPSHOT).projectSync, SYNC_OFF, "a snapshot without it holds it off");
  assert.deepEqual(EMPTY_STORE.projectSync, { repo: null, status: { state: "off" } });
  const failed = { repo: "octo/pard-data", status: { state: "failed", reason: "It is public now." } } as const;
  assert.deepEqual(loadStore({ ...SNAPSHOT, project_sync: failed }).projectSync, failed);
});

test("a fetched projects sync replaces the old one and leaves the projects alone", () => {
  const store = loadStore({ ...SNAPSHOT, pard_projects: [pardProject("a")] });
  const stepped = { repo: "octo/pard-data", status: { state: "in_step", at: 5 } } as const;
  const next = applyFetched(store, "ProjectSync", ["project_sync"], { ...SNAPSHOT, project_sync: stepped });
  assert.deepEqual(next.projectSync, stepped);
  assert.equal(next.pardProjects, store.pardProjects, "nothing else moves");
  assert.deepEqual(applyFetched(next, "ProjectSync", ["project_sync"], SNAPSHOT).projectSync, SYNC_OFF, "turned off");
});
