import assert from "node:assert/strict";
import test from "node:test";
import type { LocalReleaseDraftView_Serialize } from "../ipc/bindings.ts";
import type { Release, RepoMilestone, Tag } from "../store/store.ts";
import {
  buildReleaseRows,
  canDiscard,
  comparisonKey,
  defaultBaseRelease,
  diffDraftFields,
  differs,
  draftFromKept,
  draftFromMilestone,
  draftFromRelease,
  draftFromTag,
  keptDraft,
  newReleaseDraftId,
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

  const rows = buildReleaseRows([untaggedDraft, published], tags, "kuxyy/pard", []);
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
    draftId: orig.node_id,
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

function makeKept(overrides: Partial<LocalReleaseDraftView_Serialize> = {}): LocalReleaseDraftView_Serialize {
  return {
    draft_id: "draft-release-a",
    repo: "kuxyy/pard",
    tag_name: "v2.0.0",
    target_commitish: "main",
    name: "Two",
    body: "Half written",
    prerelease: true,
    base_tag: "v1.0.0",
    milestone_id: "MI_2",
    saved_at: "2026-12-17T10:00:00Z",
    ...overrides,
  };
}

test("every draft pard keeps has a row: the unsent ones on top, text over a GitHub draft marked on its own", () => {
  const remote = makeRelease({ node_id: "RE_d", draft: true, published_at: null });
  const sending = makeRelease({ node_id: "draft-release-sent", draft: true, write: { state: "Pending" } });
  const typedOver = makeKept({ ...keptOf(remote), body: "Typed over it" });
  const rows = buildReleaseRows([sending, remote], [], "kuxyy/pard", [
    makeKept(),
    makeKept({ draft_id: "draft-release-b" }),
    // Being sent: the release row already stands for it.
    makeKept({ ...keptOf(sending) }),
    typedOver,
  ]);
  assert.deepEqual(
    rows.map((row) => [row.kind, row.key, row.kind === "release" && row.unsentChanges]),
    [
      ["unsent", "release:draft-release-a", false],
      ["unsent", "release:draft-release-b", false],
      ["release", "release:draft-release-sent", false],
      ["release", "release:RE_d", true],
    ],
  );
});

/** What pard keeps when the form is opened on `release` and nothing is changed. */
function keptOf(release: Release): LocalReleaseDraftView_Serialize {
  return { ...makeKept(), ...keptDraft(draftFromRelease(release, [])), saved_at: "2026-12-17T10:00:00Z" };
}

test("a kept draft opens again with everything typed, the previous tag and the milestone", () => {
  const milestone = { node_id: "MI_2", number: 7 } as RepoMilestone;
  const form = draftFromKept(makeKept(), null, [], [milestone]);
  assert.deepEqual(form, {
    draftId: "draft-release-a",
    releaseId: null,
    repo: "kuxyy/pard",
    startKind: "milestone",
    tagName: "v2.0.0",
    targetCommitish: "main",
    name: "Two",
    body: "Half written",
    prerelease: true,
    previousTag: "v1.0.0",
    milestoneId: "MI_2",
    milestoneNumber: 7,
  });
  assert.deepEqual({ ...keptDraft(form), saved_at: makeKept().saved_at }, makeKept());
  assert.equal(draftFromKept(makeKept({ draft_id: "RE_1" }), makeRelease(), [], []).releaseId, "RE_1");
});

test("two new drafts never share an id, so neither overwrites the other", () => {
  assert.notEqual(newReleaseDraftId(), newReleaseDraftId());
  assert.equal(newReleaseDraftId(() => "x"), "draft-release-x");
});

test("a sent draft has something to discard once its text was not taken, never while a write is in flight", () => {
  const onGithub = makeRelease({ draft: true });
  const refused = { state: "Rejected", reason: "422" } as const;
  assert.equal(canDiscard(onGithub, false), false);
  assert.equal(canDiscard(onGithub, true), true);
  assert.equal(canDiscard(makeRelease({ draft: true, write: refused }), true), true);
  assert.equal(canDiscard(makeRelease({ draft: true, write: { state: "Pending" } }), true), false);
  // A new draft GitHub refused exists only in pard, whether or not more was typed.
  assert.equal(canDiscard(makeRelease({ node_id: "draft-release-a", draft: true, write: refused }), false), true);
  assert.equal(canDiscard(makeRelease({ draft: true, write: refused }), false), false);
});

test("a published release takes no edit, so nothing typed over it counts as unsent", () => {
  const published = makeRelease({ draft: false });
  assert.equal(differs(published, { ...draftFromRelease(published, []), body: "Other" }), false);
  assert.equal(differs(makeRelease({ draft: true }), { ...draftFromRelease(published, []), body: "Other" }), true);
});
