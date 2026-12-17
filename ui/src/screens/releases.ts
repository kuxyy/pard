// Pure logic for the Releases screen (Milestone 10): row building, default base selection,
// draft starting paths (tag vs milestone), status badges and diff computation.

import type { LocalReleaseDraftView_Deserialize, LocalReleaseDraftView_Serialize } from "../ipc/bindings.ts";
import type { Release, RepoMilestone, Tag } from "../store/store.ts";

export const NEW_RELEASE_PREFIX = "draft-release-";

/** A release to select when the screen opens, as an Inbox row names it. */
export interface ReleaseFocus {
  /** `owner/name`. */
  repo: string;
  /** The release `node_id`. */
  releaseId: string;
}

/** Where the focused release sits in its repository's rows, or `-1` when it is not there. */
export function releaseRowIndex(rows: readonly ReleaseListRow[], releaseId: string): number {
  return rows.findIndex((row) => row.kind === "release" && row.release.node_id === releaseId);
}

/** Whether GitHub never took this draft: its id is still the one pard gave it. */
export function onlyInPard(draftId: string): boolean {
  return draftId.startsWith(NEW_RELEASE_PREFIX);
}

/** The key of a draft's row: the same before and after it is sent, so the selection stays on it. */
export function draftRowKey(draftId: string): string {
  return `release:${draftId}`;
}

/**
 * A row in the Releases & Tags list: a draft never sent, a release (draft or published), or a tag
 * without a release.
 */
export type ReleaseListRow =
  | {
      kind: "unsent";
      key: string;
      draft: LocalReleaseDraftView_Serialize;
    }
  | {
      kind: "release";
      key: string;
      release: Release;
      tag: Tag | null;
      /** pard keeps text typed over this draft that was not sent. */
      unsentChanges: boolean;
    }
  | {
      kind: "tag";
      key: string;
      tag: Tag;
    };

/** Distinct visual/semantic state of a release row or editor. */
export interface ReleaseBadge {
  tone: "unsent" | "draft" | "pending" | "publishing" | "retrying" | "unconfirmed" | "conflict" | "rejected" | "prerelease" | "published";
  label: string;
  detail: string | null;
}

/** Starting path for creating a new release draft. */
export type DraftStartKind = "tag" | "milestone";

/** Editable draft form values. */
export interface DraftFormState {
  /** What pard keeps its text under: an id of its own from the start, the release's once GitHub has it. */
  draftId: string;
  /** `null` while the draft was never sent; `release.node_id` after. */
  releaseId: string | null;
  repo: string;
  startKind: DraftStartKind;
  tagName: string;
  targetCommitish: string;
  name: string;
  body: string;
  prerelease: boolean;
  /** Explicit previous tag override, or `null` to use default base (or none on first release). */
  previousTag: string | null;
  milestoneId: string | null;
  milestoneNumber: number | null;
}

/**
 * Selects the default base release for a target in `repo`: the most recently published earlier
 * non-draft, non-prerelease release other than the target itself. Returns `null` when none exists
 * (first release).
 */
export function defaultBaseRelease(
  releases: readonly Release[],
  repo: string,
  targetReleaseId: string | null,
  targetTag: string | null,
  targetPublishedAt: string | null,
): Release | null {
  let best: Release | null = null;
  for (const r of releases) {
    if (r.repo !== repo) continue;
    if (r.draft || r.prerelease) continue;
    if (targetReleaseId !== null && r.node_id === targetReleaseId) continue;
    if (targetTag !== null && r.tag_name === targetTag) continue;
    if (r.published_at === null) continue;
    if (targetPublishedAt !== null && r.published_at >= targetPublishedAt) continue;
    if (best === null || (best.published_at ?? "") < r.published_at) {
      best = r;
    }
  }
  return best;
}

/**
 * Builds the combined list of releases and tags for `repo`:
 * - Drafts never sent to GitHub first, the last one typed in on top
 * - Draft releases (including drafts whose tag is not materialized yet)
 * - Published & prerelease releases
 * - Tags that have no release attached
 */
export function buildReleaseRows(
  releases: readonly Release[],
  tags: readonly Tag[],
  repo: string,
  kept: readonly LocalReleaseDraftView_Serialize[],
): ReleaseListRow[] {
  const repoReleases = releases.filter((r) => r.repo === repo);
  const repoTags = tags.filter((t) => t.repo === repo);
  const tagByName = new Map(repoTags.map((t) => [t.name, t]));
  const releasedTags = new Set<string>();

  const keptById = new Map(kept.map((draft) => [draft.draft_id, draft]));
  const shown = new Set(repoReleases.map((r) => r.node_id));
  const rows: ReleaseListRow[] = kept
    .filter((draft) => onlyInPard(draft.draft_id) && !shown.has(draft.draft_id))
    .map((draft) => ({ kind: "unsent", key: draftRowKey(draft.draft_id), draft }));
  for (const release of repoReleases) {
    const matchedTag = release.tag_name ? (tagByName.get(release.tag_name) ?? null) : null;
    if (matchedTag !== null) releasedTags.add(matchedTag.name);
    rows.push({
      kind: "release",
      key: draftRowKey(release.node_id),
      release,
      tag: matchedTag,
      unsentChanges: hasUnsentChanges(release, keptById.get(release.node_id)),
    });
  }

  for (const tag of repoTags) {
    if (!releasedTags.has(tag.name)) {
      rows.push({
        kind: "tag",
        key: `tag:${tag.key}`,
        tag,
      });
    }
  }
  return rows;
}

/** Whether pard keeps text for the draft `release` that GitHub does not have and is not being sent. */
export function hasUnsentChanges(release: Release, kept: LocalReleaseDraftView_Serialize | undefined): boolean {
  return kept !== undefined && differs(release, draftFromKept(kept, release, [], []));
}

/** Whether the form says something its draft does not. A published release takes no edit here. */
export function differs(release: Release, form: DraftFormState): boolean {
  return release.draft && Object.values(diffDraftFields(release, form)).some((change) => change !== null);
}

/**
 * Whether a draft that was sent has something to discard: text not sent, or a new draft GitHub
 * refused. Never while a write is in flight, which may reach GitHub anyway.
 */
export function canDiscard(release: Release, unsentChanges: boolean): boolean {
  const refused = release.write?.state === "Rejected";
  if (release.write !== null && !refused && release.write.state !== "Conflict") return false;
  return unsentChanges || (refused && onlyInPard(release.node_id));
}

/** Distinct badge for every write/publication state so pending, rejected and published are never conflated. */
export function releaseBadge(release: Release): ReleaseBadge {
  if (release.write !== null) {
    switch (release.write.state) {
      case "Pending":
        return { tone: "pending", label: "Pending", detail: "Sending draft to GitHub…" };
      case "Publishing":
        return { tone: "publishing", label: "Publishing", detail: "Publishing release on GitHub…" };
      case "Retrying":
        return { tone: "retrying", label: "Retrying", detail: release.write.error };
      case "Unconfirmed":
        return { tone: "unconfirmed", label: "Reconciling", detail: release.write.reason };
      case "Rejected":
        return { tone: "rejected", label: "Rejected", detail: release.write.reason };
      case "Conflict":
        return {
          tone: "conflict",
          label: "Conflict",
          detail: `Remote edit conflicts on: ${release.write.fields.join(", ")}`,
        };
    }
  }
  if (release.draft) {
    return { tone: "draft", label: "Draft", detail: null };
  }
  if (release.prerelease) {
    return { tone: "prerelease", label: "Pre-release", detail: null };
  }
  return { tone: "published", label: "Published", detail: null };
}

/** A new draft with nothing in it, under an id of its own. */
export function blankDraft(repo: string, startKind: DraftStartKind, releases: readonly Release[]): DraftFormState {
  return {
    draftId: newReleaseDraftId(),
    releaseId: null,
    repo,
    startKind,
    tagName: "",
    targetCommitish: "",
    name: "",
    body: "",
    prerelease: false,
    previousTag: defaultBaseRelease(releases, repo, null, null, null)?.tag_name ?? null,
    milestoneId: null,
    milestoneNumber: null,
  };
}

/** Initializes a draft form from an existing git tag (supplies its resolved commit OID). */
export function draftFromTag(repo: string, tag: Tag, releases: readonly Release[]): DraftFormState {
  return {
    ...blankDraft(repo, "tag", releases),
    tagName: tag.name,
    targetCommitish: tag.commit_oid,
    name: tag.name,
    previousTag: defaultBaseRelease(releases, repo, null, tag.name, null)?.tag_name ?? null,
  };
}

/**
 * Initializes a draft form from a GitHub milestone.
 * Never infers a commit from the milestone title; requires explicit tag name and target commit.
 */
export function draftFromMilestone(
  repo: string,
  milestone: RepoMilestone,
  releases: readonly Release[],
): DraftFormState {
  return {
    ...blankDraft(repo, "milestone", releases),
    name: milestone.title,
    milestoneId: milestone.node_id,
    milestoneNumber: milestone.number,
  };
}

/** Initializes a draft form from an existing draft release. */
export function draftFromRelease(release: Release, releases: readonly Release[]): DraftFormState {
  const base = defaultBaseRelease(releases, release.repo, release.node_id, release.tag_name, release.published_at);
  return {
    draftId: release.node_id,
    releaseId: release.node_id,
    repo: release.repo,
    startKind: "tag",
    tagName: release.tag_name,
    targetCommitish: release.target_commitish,
    name: release.name,
    body: release.body,
    prerelease: release.prerelease,
    previousTag: base?.tag_name ?? null,
    milestoneId: null,
    milestoneNumber: null,
  };
}

/** Reopens what pard keeps of a draft: one never sent, or the text typed over `release`. */
export function draftFromKept(
  kept: LocalReleaseDraftView_Serialize,
  release: Release | null,
  releases: readonly Release[],
  milestones: readonly RepoMilestone[],
): DraftFormState {
  return {
    draftId: kept.draft_id,
    releaseId: release?.node_id ?? null,
    repo: kept.repo,
    startKind: kept.milestone_id === null ? "tag" : "milestone",
    tagName: kept.tag_name,
    targetCommitish: kept.target_commitish,
    name: kept.name,
    body: kept.body,
    prerelease: kept.prerelease,
    previousTag: kept.base_tag ?? (release === null ? null : draftFromRelease(release, releases).previousTag),
    milestoneId: kept.milestone_id,
    milestoneNumber: milestones.find((m) => m.node_id === kept.milestone_id)?.number ?? null,
  };
}

/** What pard keeps of a form, for `draftFromKept` to open again. */
export function keptDraft(form: DraftFormState): LocalReleaseDraftView_Deserialize {
  return {
    draft_id: form.draftId,
    repo: form.repo,
    tag_name: form.tagName,
    target_commitish: form.targetCommitish,
    name: form.name,
    body: form.body,
    prerelease: form.prerelease,
    base_tag: form.previousTag,
    milestone_id: form.milestoneId,
  };
}

/** Validates a draft form before queueing creation; returns an error message or `null`. */
export function validateDraftForm(form: DraftFormState): string | null {
  if (!form.tagName.trim()) {
    return "A tag name is required.";
  }
  if (!form.targetCommitish.trim()) {
    return "An explicit target commit or branch is required.";
  }
  return null;
}

/** Computes only the changed fields between `original` and `form` for `editReleaseDraft`. */
export function diffDraftFields(original: Release, form: DraftFormState) {
  return {
    tagName: form.tagName !== original.tag_name ? form.tagName : null,
    targetCommitish: form.targetCommitish !== original.target_commitish ? form.targetCommitish : null,
    name: form.name !== original.name ? form.name : null,
    body: form.body !== original.body ? form.body : null,
    prerelease: form.prerelease !== original.prerelease ? form.prerelease : null,
  };
}

/** An id for a new draft, its own across restarts: pard keeps its text, and sends it, under it. */
export function newReleaseDraftId(random: () => string = () => crypto.randomUUID()): string {
  return `${NEW_RELEASE_PREFIX}${random()}`;
}

/** The comparison a selection shows: one per repository, base, target and milestone. */
export function comparisonKey(selection: {
  repo: string;
  baseOid: string | null;
  targetOid: string;
  milestoneId: string | null;
}): string {
  return [selection.repo, selection.baseOid ?? "", selection.targetOid, selection.milestoneId ?? ""].join("|");
}

/** Where a release would be published: its tag's commit when the tag exists, else its target. */
export interface ReleaseTarget {
  oid: string;
  fromTag: boolean;
}

/** The release's target as the cache knows it now. */
export function releaseTarget(release: Pick<Release, "tag_name" | "target_commitish">, tags: readonly Tag[]): ReleaseTarget {
  const tag = tags.find((t) => t.name === release.tag_name);
  return tag ? { oid: tag.commit_oid, fromTag: true } : { oid: release.target_commitish, fromTag: false };
}

/**
 * What Publish sends as the expected tag commit: the one of the comparison the person reviewed,
 * never the cache's newer one, so the engine refuses a tag that moved since. `moved` says the
 * cache already knows it did: the updated comparison has to be reviewed before publishing.
 */
export function publishTarget(
  reviewed: ReleaseTarget,
  live: ReleaseTarget,
): { expectedTargetOid: string | null; moved: { from: string; to: string } | null } {
  const moved = reviewed.oid !== live.oid || reviewed.fromTag !== live.fromTag ? { from: reviewed.oid, to: live.oid } : null;
  return { expectedTargetOid: reviewed.fromTag ? reviewed.oid : null, moved };
}
