import { test } from "node:test";
import assert from "node:assert/strict";

import { inSource, labelsForNewIssue, projectIssues, unfiledIssues } from "./project-sources.ts";
import type { PardProject, ProjectSource } from "./project-sources.ts";
import { issue } from "../test/fixtures.ts";
import type { Issue } from "../store/store.ts";

const whole = (repo: string): ProjectSource => ({ repo, label: null });
const label = (repo: string, name: string): ProjectSource => ({ repo, label: name });
const project = (id: string, ...sources: ProjectSource[]): PardProject => ({ id, name: id, icon: "Cube", color: null, sources });
const inRepo = (number: number, repo: string, ...labels: string[]): Issue =>
  issue(number, { repo, labels: labels.map((name) => ({ name, color: "" })) });
const numbers = (issues: readonly Issue[]) => issues.map((i) => i.number);

test("a whole-repository source holds every issue of that repository and no other", () => {
  const source = whole("acme/api");
  assert.equal(inSource(inRepo(1, "acme/api"), source), true);
  assert.equal(inSource(inRepo(2, "acme/api", "bug"), source), true);
  assert.equal(inSource(inRepo(3, "acme/web"), source), false);
});

test("a label source holds only the issues with that label", () => {
  const source = label("acme/api", "bug");
  assert.equal(inSource(inRepo(1, "acme/api", "bug", "ui"), source), true);
  assert.equal(inSource(inRepo(2, "acme/api", "ui"), source), false);
  assert.equal(inSource(inRepo(3, "acme/api"), source), false);
  assert.equal(inSource(inRepo(4, "acme/web", "bug"), source), false, "the label of another repository does not count");
});

test("repositories and labels compare ignoring case", () => {
  assert.equal(inSource(inRepo(1, "Acme/API", "Bug"), label("acme/api", "BUG")), true);
  assert.equal(inSource(inRepo(2, "ACME/api"), whole("acme/Api")), true);
});

test("a project with two labels of one repository holds the issues with either", () => {
  const p = project("p", label("acme/api", "bug"), label("acme/api", "ux"));
  const issues = [inRepo(1, "acme/api", "bug"), inRepo(2, "acme/api", "ux"), inRepo(3, "acme/api", "other"), inRepo(4, "acme/api", "bug", "ux")];
  assert.deepEqual(numbers(projectIssues(issues, p)), [1, 2, 4]);
});

test("a project with a whole repository and a label of another holds both, in the order given", () => {
  const p = project("p", whole("acme/api"), label("acme/web", "ui"));
  const issues = [inRepo(1, "acme/web", "ui"), inRepo(2, "acme/web"), inRepo(3, "acme/api"), inRepo(4, "acme/docs", "ui")];
  assert.deepEqual(numbers(projectIssues(issues, p)), [1, 3]);
});

test("an issue can be in several projects", () => {
  const issues = [inRepo(1, "acme/api", "bug"), inRepo(2, "acme/api")];
  const everything = project("all", whole("acme/api"));
  const bugs = project("bugs", label("acme/api", "bug"));
  assert.deepEqual(numbers(projectIssues(issues, everything)), [1, 2]);
  assert.deepEqual(numbers(projectIssues(issues, bugs)), [1]);
  assert.deepEqual(numbers(unfiledIssues(issues, [everything, bugs], ["acme/api"])), []);
});

test("unfiled issues are the ones of chosen repositories that no project holds", () => {
  const issues = [inRepo(1, "acme/api", "bug"), inRepo(2, "acme/api", "ui"), inRepo(3, "acme/web")];
  const bugs = project("bugs", label("acme/api", "bug"));
  assert.deepEqual(numbers(unfiledIssues(issues, [bugs], ["acme/api", "acme/web"])), [2, 3]);
});

test("with no project at all nothing is unfiled", () => {
  const issues = [inRepo(1, "acme/api"), inRepo(2, "acme/web")];
  assert.deepEqual(unfiledIssues(issues, [], ["acme/api", "acme/web"]), []);
});

test("an issue of an unchosen repository is never unfiled, and chosen ones compare ignoring case", () => {
  const issues = [inRepo(1, "acme/gone"), inRepo(2, "Acme/API"), inRepo(3, "acme/api", "bug")];
  const bugs = project("bugs", label("acme/api", "bug"));
  assert.deepEqual(numbers(unfiledIssues(issues, [bugs], ["ACME/api"])), [2]);
});

test("a project keeps the issues of a repository that is no longer chosen", () => {
  const issues = [inRepo(1, "acme/gone")];
  assert.deepEqual(numbers(projectIssues(issues, project("p", whole("acme/gone")))), [1]);
});

test("a new issue gets the label of a source that holds its repository only by label", () => {
  const p = project("p", label("acme/api", "bug"), whole("acme/web"));
  assert.deepEqual(labelsForNewIssue(p, "acme/api"), ["bug"]);
  assert.deepEqual(labelsForNewIssue(p, "ACME/API"), ["bug"]);
});

test("with several labels of the same repository the first one is used", () => {
  const p = project("p", label("acme/api", "bug"), label("acme/api", "ux"));
  assert.deepEqual(labelsForNewIssue(p, "acme/api"), ["bug"]);
});

test("a whole-repository source needs no label, even beside a label source of it", () => {
  const p = project("p", whole("acme/web"), label("acme/web", "ui"));
  assert.deepEqual(labelsForNewIssue(p, "acme/web"), []);
});

test("a repository the project does not hold needs no label", () => {
  const p = project("p", label("acme/api", "bug"));
  assert.deepEqual(labelsForNewIssue(p, "acme/web"), []);
});
