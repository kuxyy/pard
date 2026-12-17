import { test } from "node:test";
import assert from "node:assert/strict";
import {
  createdName,
  matchingRepos,
  refusalFor,
  reposOffered,
  showRepoSearch,
  showSyncButton,
  stateLine,
  SYNC_OFF,
  syncMood,
  syncRefusalPlace,
  syncTooltip,
  targetOf,
  type ProjectSync,
} from "./project-sync.ts";

const on = (status: ProjectSync["status"]): ProjectSync => ({ repo: "kuxyy/pard-data", status });
const NOW = Date.parse("2026-12-17T12:00:00Z");

test("the tooltip says the state in words, for every state", () => {
  assert.equal(syncTooltip(SYNC_OFF), "Projects stay on this computer");
  assert.equal(syncTooltip(on({ state: "in_step", at: NOW })), "Projects saved in kuxyy/pard-data");
  assert.equal(syncTooltip(on({ state: "waiting" })), "Waiting for the first read of kuxyy/pard-data");
  assert.equal(syncTooltip(on({ state: "failed", reason: "It is public now." })), "It is public now.");
});

test("the icon follows the state: off, on or a problem", () => {
  assert.equal(syncMood(SYNC_OFF), "off");
  assert.equal(syncMood(on({ state: "waiting" })), "on");
  assert.equal(syncMood(on({ state: "in_step", at: null })), "on");
  assert.equal(syncMood(on({ state: "failed", reason: "x" })), "problem");
});

test("the button shows while a project exists or the sync is on, and not before", () => {
  assert.equal(showSyncButton(0, SYNC_OFF), false);
  assert.equal(showSyncButton(1, SYNC_OFF), true);
  assert.equal(showSyncButton(0, on({ state: "waiting" })), true);
  assert.equal(showSyncButton(0, on({ state: "failed", reason: "x" })), true, "a problem is never hidden");
});

test("the dialog's state line, for every state", () => {
  assert.equal(stateLine(SYNC_OFF, NOW), null);
  assert.deepEqual(stateLine(on({ state: "waiting" }), NOW), { text: "Waiting for the first read", problem: false });
  assert.deepEqual(stateLine(on({ state: "in_step", at: NOW - 2 * 60_000 }), NOW), {
    text: "Up to date, checked 2 minutes ago",
    problem: false,
  });
  assert.deepEqual(stateLine(on({ state: "in_step", at: NOW }), NOW), {
    text: "Up to date, checked just now",
    problem: false,
  });
  assert.deepEqual(stateLine(on({ state: "in_step", at: null }), NOW), { text: "Up to date", problem: false });
  assert.deepEqual(stateLine(on({ state: "failed", reason: "GitHub refused." }), NOW), {
    text: "GitHub refused.",
    problem: true,
  });
});

test("the repositories offered are private, not archived, by name and ignoring case", () => {
  const repo = (full_name: string, isPrivate: boolean, archived = false) => ({ full_name, private: isPrivate, archived });
  assert.deepEqual(
    reposOffered([
      repo("acme/Zeta", true),
      repo("acme/open", false),
      repo("acme/old", true, true),
      repo("acme/alpha", true),
      repo("Acme/beta", true),
    ]),
    ["acme/alpha", "Acme/beta", "acme/Zeta"],
  );
  assert.deepEqual(reposOffered([]), []);
});

test("the choice becomes the command's target, and an empty pick is not sendable", () => {
  assert.deepEqual(targetOf({ kind: "create" }), { kind: "create" });
  assert.deepEqual(targetOf({ kind: "existing", repo: "acme/notes" }), { kind: "existing", repo: "acme/notes" });
  assert.equal(targetOf({ kind: "existing", repo: null }), null);
  assert.equal(createdName("kuxyy"), "kuxyy/pard-data");
  assert.equal(createdName(null), "your-login/pard-data");
});

test("a refusal shows under the choice it is about, by code", () => {
  for (const code of ["public-repository", "not-writable", "not-found"]) assert.equal(syncRefusalPlace(code), "pick");
  for (const code of ["github", "storage", "anything-else"]) assert.equal(syncRefusalPlace(code), "foot");
  const refusal = { code: "public-repository", message: "pard keeps projects only in a private repository.", choice: "existing" } as const;
  assert.equal(refusalFor(refusal, "existing", "pick"), refusal.message);
  assert.equal(refusalFor(refusal, "existing", "foot"), null);
  assert.equal(refusalFor(refusal, "create", "pick"), null, "the other choice shows nothing");
  assert.equal(refusalFor(null, "existing", "pick"), null);
  const github = { code: "github", message: "Offline.", choice: "create" } as const;
  assert.equal(refusalFor(github, "create", "foot"), "Offline.");
});

test("many repositories get a search that ignores case, and the picked one stays in the list", () => {
  const repos = ["acme/api", "acme/Web", "acme/docs"];
  assert.equal(showRepoSearch(repos), false);
  assert.equal(showRepoSearch(Array.from({ length: 9 }, (_, i) => `a/r${i}`)), true);
  assert.deepEqual(matchingRepos(repos, "WEB", null), ["acme/Web"]);
  assert.deepEqual(matchingRepos(repos, "acme  do", null), ["acme/docs"]);
  assert.deepEqual(matchingRepos(repos, "web", "acme/api"), ["acme/api", "acme/Web"]);
  assert.deepEqual(matchingRepos(repos, "  ", null), repos);
});
