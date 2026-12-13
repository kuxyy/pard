import { test } from "node:test";
import assert from "node:assert/strict";
import { syncInfoLines } from "./sync-info.ts";

const state = { repos: 2, projects: 1, loaded: true, issues: 3, last: null, changedIds: 0, reading: false };

test("the sync info says what is synced, loaded and last read", () => {
  assert.deepEqual(syncInfoLines(state), [
    "Syncing 2 repositories and 1 Project.",
    "3 issues loaded.",
    "Waiting for the first read.",
    "0 ids changed since start.",
  ]);
  assert.deepEqual(
    syncInfoLines({
      ...state,
      repos: 1,
      projects: 0,
      issues: 1,
      changedIds: 1,
      last: { rest_requests: 1, graphql_points: 8, failures: [] },
    }),
    [
      "Syncing 1 repository and 0 Projects.",
      "1 issue loaded.",
      "Last read: 1 REST request, 8 GraphQL points.",
      "1 id changed since start.",
    ],
  );
});

test("before the local copy loads, and during the first read", () => {
  assert.equal(syncInfoLines({ ...state, loaded: false })[1], "Loading issues…");
  assert.deepEqual(syncInfoLines({ ...state, reading: true }), [
    "Syncing 2 repositories and 1 Project.",
    "3 issues loaded.",
  ]);
});
