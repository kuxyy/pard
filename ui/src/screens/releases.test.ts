import assert from "node:assert/strict";
import test from "node:test";
import type { Release, RepoMilestone, Tag } from "../store/store.ts";
import {
  buildReleaseRows,
  comparisonKey,
  defaultBaseRelease,
  diffDraftFields,
  draftFromMilestone,
  draftFromTag,
  publishTarget,
  releaseBadge,
  releaseTarget,
  validateDraftForm,
} from "./releases.ts";

function makeRelease(overrides: Partial<Release> = {}): Release {
  return {
    node_id: "RE_1",
    database_id: "1",
    repo: "kuxyy/pard",
    tag_name: "v1.0.0",
    target_commitish: "main",
    name: "Release v1.0.0",
    body: "Initial notes",
    draft: false,
    prerelease: false,
    author_login: "kuxyy",
    author_avatar_url: "",
    created_at: "2026-12-01T00:00:00Z",
    published_at: "2026-12-01T00:00:00Z",
    updated_at: "2026-12-01T00:00:00Z",
    html_url: "https://github.com/kuxyy/pard/releases/tag/v1.0.0",
    write: null,
    ...overrides,
  };
}

test("defaultBaseRelease skips drafts and prereleases and returns null on first release", () => {
  const v1 = makeRelease({ node_id: "RE_1", tag_name: "v1.0.0", published_at: "2026-12-01T00:00:00Z" });
  const pre = makeRelease({
    node_id: "RE_2",
    tag_name: "v1.1.0-rc.1",
    prerelease: true,
    published_at: "2026-12-05T00:00:00Z",
  });
  const draft = makeRelease({
    node_id: "RE_3",
    tag_name: "v1.1.0",
    draft: true,
    published_at: null,
  });

  assert.equal(defaultBaseRelease([], "kuxyy/pard", null, "v0.1.0", null), null);
  assert.equal(
    defaultBaseRelease([v1, pre, draft], "kuxyy/pard", "RE_3", "v1.1.0", null)?.tag_name,
    "v1.0.0",
  );
});

test("buildReleaseRows preserves tags without releases and drafts without materialized tags", () => {
  const untaggedDraft = makeRelease({ node_id: "RE_d", tag_name: "", draft: true, published_at: null });
  const published = makeRelease({ node_id: "RE_1", tag_name: "v1.0.0" });
  const tags: Tag[] = [
    { key: "kuxyy/pard:v1.0.0", repo: "kuxyy/pard", name: "v1.0.0", commit_oid: "aaa111" },
    { key: "kuxyy/pard:v1.1.0", repo: "kuxyy/pard", name: "v1.1.0", commit_oid: "bbb222" },
  ];

  const rows = buildReleaseRows([untaggedDraft, published], tags, "kuxyy/pard");
  assert.equal(rows.length, 3);
  assert.equal(rows[0]?.kind, "release");
  assert.equal(rows[2]?.kind, "tag");
  if (rows[2]?.kind === "tag") {
    assert.equal(rows[2].tag.name, "v1.1.0");
  }
});

test("draftFromTag supplies commit OID while draftFromMilestone requires explicit tag and target", () => {
  const tag: Tag = { key: "kuxyy/pard:v1.1.0", repo: "kuxyy/pard", name: "v1.1.0", commit_oid: "bbb222" };
  const ms: RepoMilestone = {
    node_id: "MI_1",
    repo: "kuxyy/pard",
    number: 1,
    title: "v2.0.0",
    description: "",
    state: "open",
    due_on: null,
    open_issues: 2,
    closed_issues: 5,
    updated_at: "2026-12-10T00:00:00Z",
  };

  const fromTag = draftFromTag("kuxyy/pard", tag, []);
  assert.equal(fromTag.tagName, "v1.1.0");
  assert.equal(fromTag.targetCommitish, "bbb222");
  assert.equal(validateDraftForm(fromTag), null);

  const fromMs = draftFromMilestone("kuxyy/pard", ms, []);
  assert.equal(fromMs.tagName, "");
  assert.equal(fromMs.targetCommitish, "");
  assert.equal(fromMs.milestoneId, "MI_1");
  assert.notEqual(validateDraftForm(fromMs), null);
});

test("releaseBadge distinguishes pending, publishing, rejected, conflict and published states", () => {
  const pending = releaseBadge(makeRelease({ draft: true, write: { state: "Pending" } }));
  const publishing = releaseBadge(makeRelease({ draft: true, write: { state: "Publishing" } }));
  const rejected = releaseBadge(makeRelease({ draft: true, write: { state: "Rejected", reason: "422" } }));
  const published = releaseBadge(makeRelease({ draft: false, write: null }));

  assert.equal(pending.tone, "pending");
  assert.equal(publishing.tone, "publishing");
  assert.equal(rejected.tone, "rejected");
  assert.equal(published.tone, "published");
  assert.notEqual(pending.label, rejected.label);
  assert.notEqual(pending.label, published.label);
});

test("diffDraftFields only includes fields that actually changed", () => {
  const orig = makeRelease({ draft: true, name: "v1.0.0", body: "Old body" });
  const diff = diffDraftFields(orig, {
    releaseId: orig.node_id,
    repo: orig.repo,
    startKind: "tag",
    tagName: orig.tag_name,
    targetCommitish: orig.target_commitish,
    name: orig.name,
    body: "New body",
    prerelease: orig.prerelease,
    previousTag: null,
    milestoneId: null,
    milestoneNumber: null,
  });
  assert.deepEqual(diff, {
    tagName: null,
    targetCommitish: null,
    name: null,
    body: "New body",
    prerelease: null,
  });
});

test("releaseBadge names conflict, reconciling and retrying apart from pending", () => {
  const conflict = releaseBadge(
    makeRelease({
      draft: true,
      write: {
        state: "Conflict",
        fields: ["body", "name"],
        remote_tag_name: "v1.0.0",
        remote_target_commitish: "main",
        remote_name: "Remote",
        remote_body: "Remote body",
        remote_prerelease: false,
        remote_updated_at: "2026-12-11T01:00:00Z",
        local_tag_name: "v1.0.0",
        local_target_commitish: "main",
        local_name: "Local",
        local_body: "Local body",
        local_prerelease: false,
      },
    }),
  );
  const unconfirmed = releaseBadge(makeRelease({ draft: true, write: { state: "Unconfirmed", reason: "No answer" } }));
  const retrying = releaseBadge(makeRelease({ draft: true, write: { state: "Retrying", error: "offline" } }));
  const pending = releaseBadge(makeRelease({ draft: true, write: { state: "Pending" } }));

  assert.deepEqual(
    [conflict.tone, conflict.label, conflict.detail],
    ["conflict", "Conflict", "Remote edit conflicts on: body, name"],
  );
  assert.deepEqual([unconfirmed.tone, unconfirmed.label, unconfirmed.detail], ["unconfirmed", "Reconciling", "No answer"]);
  assert.deepEqual([retrying.tone, retrying.label, retrying.detail], ["retrying", "Retrying", "offline"]);
  assert.equal(new Set([conflict.label, unconfirmed.label, retrying.label, pending.label]).size, 4);
});

test("a comparison is keyed by repository, base, target and milestone", () => {
  const base = { repo: "kuxyy/pard", baseOid: "aaa", targetOid: "bbb", milestoneId: null };
  assert.equal(comparisonKey(base), comparisonKey({ ...base }));
  assert.notEqual(comparisonKey(base), comparisonKey({ ...base, baseOid: null }));
  assert.notEqual(comparisonKey(base), comparisonKey({ ...base, targetOid: "ccc" }));
  assert.notEqual(comparisonKey(base), comparisonKey({ ...base, milestoneId: "MI_1" }));
  assert.notEqual(comparisonKey(base), comparisonKey({ ...base, repo: "kuxyy/other" }));
});

test("publish expects the reviewed tag commit, and a moved tag is named instead of sent", () => {
  const tag: Tag = { key: "kuxyy/pard:v1.1.0", repo: "kuxyy/pard", name: "v1.1.0", commit_oid: "bbb" };
  const tags = [tag];
  const draft = makeRelease({ tag_name: "v1.1.0", target_commitish: "main", draft: true });
  const reviewed = releaseTarget(draft, tags);
  assert.deepEqual(reviewed, { oid: "bbb", fromTag: true });
  assert.deepEqual(publishTarget(reviewed, reviewed), { expectedTargetOid: "bbb", moved: null });

  const live = releaseTarget(draft, [{ ...tag, commit_oid: "ccc" }]);
  assert.deepEqual(publishTarget(reviewed, live), { expectedTargetOid: "bbb", moved: { from: "bbb", to: "ccc" } });

  // No tag yet: GitHub creates it at the target, so no commit is expected; a tag that appears is a move.
  const untagged = releaseTarget(draft, []);
  assert.deepEqual(publishTarget(untagged, untagged), { expectedTargetOid: null, moved: null });
  assert.deepEqual(publishTarget(untagged, reviewed).moved, { from: "main", to: "bbb" });
});
