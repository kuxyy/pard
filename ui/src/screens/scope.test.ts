import { test } from "node:test";
import assert from "node:assert/strict";

import {
  ALL_ISSUES,
  emptyScopeText,
  openScope,
  scopeFor,
  scopeIssues,
  scopeKey,
  scopeRepos,
  scopeTitle,
  UNFILED,
  UNFILED_TITLE,
} from "./scope.ts";
import type { PardProject, ProjectSource } from "./project-sources.ts";
import { issue } from "../test/fixtures.ts";
import type { Issue } from "../store/store.ts";

const whole = (repo: string): ProjectSource => ({ repo, label: null });
const label = (repo: string, name: string): ProjectSource => ({ repo, label: name });
const project = (id: string, ...sources: ProjectSource[]): PardProject => ({ id, name: id.toUpperCase(), icon: "Cube", color: null, sources });
const inRepo = (number: number, repo: string, ...labels: string[]): Issue =>
  issue(number, { repo, labels: labels.map((name) => ({ name, color: "" })) });
const numbers = (issues: readonly Issue[]) => issues.map((i) => i.number);

const BACKEND = project("backend", whole("acme/api"));
const WEB = project("web", label("acme/web", "ui"));
const REPOS = ["acme/api", "acme/web", "acme/docs"];
const ISSUES = [
  inRepo(1, "acme/api"),
  inRepo(2, "acme/web", "ui"),
  inRepo(3, "acme/web"),
  inRepo(4, "acme/docs"),
  inRepo(5, "elsewhere/x"),
];

test("a scope has a stable key and a title", () => {
  assert.equal(scopeKey(ALL_ISSUES), "all");
  assert.equal(scopeKey({ kind: "project", id: "p1" }), "project:p1");
  assert.equal(scopeKey(UNFILED), "unfiled");
  assert.equal(scopeTitle(ALL_ISSUES, [BACKEND]), "All issues");
  assert.equal(scopeTitle({ kind: "project", id: "backend" }, [BACKEND]), "BACKEND");
  assert.equal(scopeTitle({ kind: "project", id: "gone" }, [BACKEND]), "All issues");
  assert.equal(scopeTitle(UNFILED, [BACKEND]), UNFILED_TITLE);
  assert.equal(UNFILED_TITLE, "Not in a project");
});

test("All issues lists everything the store holds", () => {
  assert.deepEqual(numbers(scopeIssues(ISSUES, ALL_ISSUES, [BACKEND, WEB], REPOS)), [1, 2, 3, 4, 5]);
});

test("a project lists what its sources hold, and nothing else", () => {
  assert.deepEqual(numbers(scopeIssues(ISSUES, { kind: "project", id: "web" }, [BACKEND, WEB], REPOS)), [2]);
  assert.deepEqual(numbers(scopeIssues(ISSUES, { kind: "project", id: "backend" }, [BACKEND, WEB], REPOS)), [1]);
});

test("Not in a project lists the issues of chosen repositories that no project holds", () => {
  assert.deepEqual(numbers(scopeIssues(ISSUES, UNFILED, [BACKEND, WEB], REPOS)), [3, 4]);
});

test("a scope whose project is gone lists everything, like All issues", () => {
  assert.deepEqual(numbers(scopeIssues(ISSUES, { kind: "project", id: "gone" }, [BACKEND], REPOS)), [1, 2, 3, 4, 5]);
});

test("with no scope picked, the app opens on the first project, or on All issues with none", () => {
  assert.deepEqual(openScope(null, [BACKEND, WEB]), { kind: "project", id: "backend" });
  assert.deepEqual(openScope(null, []), ALL_ISSUES);
});

test("a picked scope stays while it exists", () => {
  assert.deepEqual(openScope(ALL_ISSUES, [BACKEND]), ALL_ISSUES);
  assert.deepEqual(openScope({ kind: "project", id: "web" }, [BACKEND, WEB]), { kind: "project", id: "web" });
  assert.deepEqual(openScope(UNFILED, [BACKEND]), UNFILED);
});

test("a project that was deleted falls back to All issues, not to another project", () => {
  assert.deepEqual(openScope({ kind: "project", id: "gone" }, [BACKEND, WEB]), ALL_ISSUES);
});

test("Not in a project falls back to All issues when the last project is gone", () => {
  assert.deepEqual(openScope(UNFILED, []), ALL_ISSUES);
});

test("an issue opened from elsewhere keeps the open scope when it holds the issue", () => {
  const web = { kind: "project", id: "web" } as const;
  assert.deepEqual(scopeFor(web, [BACKEND, WEB], REPOS, inRepo(2, "acme/web", "ui")), web);
  assert.deepEqual(scopeFor(ALL_ISSUES, [BACKEND, WEB], REPOS, inRepo(3, "acme/web")), ALL_ISSUES);
  assert.deepEqual(scopeFor(UNFILED, [BACKEND, WEB], REPOS, inRepo(3, "acme/web")), UNFILED);
});

test("an issue the open scope does not hold goes to the first project that does", () => {
  const both = project("both", whole("acme/web"));
  const web = { kind: "project", id: "web" } as const;
  assert.deepEqual(scopeFor(web, [BACKEND, both, WEB], REPOS, inRepo(1, "acme/api")), { kind: "project", id: "backend" });
  assert.deepEqual(scopeFor(web, [BACKEND, both, WEB], REPOS, inRepo(3, "acme/web")), { kind: "project", id: "both" });
  assert.deepEqual(scopeFor(UNFILED, [BACKEND, WEB], REPOS, inRepo(1, "acme/api")), { kind: "project", id: "backend" });
});

test("an issue no project holds goes to Not in a project", () => {
  assert.deepEqual(scopeFor({ kind: "project", id: "web" }, [BACKEND, WEB], REPOS, inRepo(3, "acme/web")), UNFILED);
  assert.deepEqual(scopeFor({ kind: "project", id: "web" }, [BACKEND, WEB], REPOS, inRepo(4, "acme/docs")), UNFILED);
});

test("an issue outside the chosen repositories goes to All issues", () => {
  assert.deepEqual(scopeFor({ kind: "project", id: "web" }, [BACKEND, WEB], REPOS, inRepo(5, "elsewhere/x")), ALL_ISSUES);
});

test("with no project, an issue opened from elsewhere goes to All issues", () => {
  assert.deepEqual(scopeFor(ALL_ISSUES, [], REPOS, inRepo(1, "acme/api")), ALL_ISSUES);
});

test("the repositories of a scope: a project's sources, or every chosen repository", () => {
  const several = project("several", whole("acme/api"), label("acme/web", "ui"), label("acme/web", "bug"));
  assert.deepEqual(scopeRepos({ kind: "project", id: "several" }, [several], REPOS), ["acme/api", "acme/web"]);
  assert.deepEqual(scopeRepos(ALL_ISSUES, [several], REPOS), REPOS);
  assert.deepEqual(scopeRepos(UNFILED, [several], REPOS), REPOS);
  assert.deepEqual(scopeRepos({ kind: "project", id: "gone" }, [several], REPOS), REPOS);
});

test("an empty scope says so in the words of the sidebar, never 'scope'", () => {
  assert.equal(emptyScopeText({ kind: "all" }), "The chosen repositories have no issues yet.");
  assert.equal(emptyScopeText({ kind: "project", id: "pp_1" }), "No issue in this project yet.");
  assert.equal(emptyScopeText(UNFILED), "Every issue is in a project.");
});
