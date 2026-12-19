import { test } from "node:test";
import assert from "node:assert/strict";
import { activeEntry, activePage, hasNewFailure } from "./app-shell.ts";

const main = { screen: "main" as const, inbox: false, prs: false, releasesOpen: false };

test("each screen state highlights its own sidebar entry", () => {
  assert.equal(activePage(main), "issues");
  assert.equal(activePage({ ...main, inbox: true }), "inbox");
  assert.equal(activePage({ ...main, prs: true }), "prs");
  assert.equal(activePage({ ...main, viewsOpen: true }), "views");
  assert.equal(activePage({ ...main, releasesOpen: true }), "releases");
  assert.equal(activePage({ ...main, screen: "actions" }), "actions");
  assert.equal(activePage({ ...main, screen: "sources" }), "sources");
});

test("what is on top of the main screen wins over what it keeps underneath", () => {
  assert.equal(activePage({ ...main, inbox: true, prs: true, releasesOpen: true }), "inbox");
  assert.equal(activePage({ ...main, prs: true, releasesOpen: true }), "prs");
  assert.equal(activePage({ ...main, viewsOpen: true, releasesOpen: true }), "views");
  // Sources and Actions cover the main screen, whatever it keeps.
  assert.equal(activePage({ screen: "sources", inbox: true, prs: true, releasesOpen: true }), "sources");
  assert.equal(activePage({ screen: "actions", inbox: true, prs: false, releasesOpen: false }), "actions");
});

test("a dismissed failure stays quiet until a new one arrives", () => {
  const dismissed = new Set(["issues of a/b: not found"]);
  assert.equal(hasNewFailure([], dismissed), false);
  assert.equal(hasNewFailure(["issues of a/b: not found"], dismissed), false);
  assert.equal(hasNewFailure(["issues of a/b: not found", "links of a/b: timeout"], dismissed), true);
});

test("on the issues the open view or scope entry is current; elsewhere the page's", () => {
  const app = { kind: "project", id: "PVT_app" } as const;
  assert.equal(activeEntry("issues", { kind: "all" }), "all");
  assert.equal(activeEntry("issues", app), "project:PVT_app");
  assert.equal(activeEntry("issues", app, "sv_1"), "view:sv_1");
  assert.equal(activeEntry("views", app, "sv_1"), "views");
  assert.equal(activeEntry("releases", app), "releases");
});
