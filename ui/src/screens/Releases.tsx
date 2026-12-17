import "./Releases.css";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  commands,
  events,
  type ReleaseComparisonView_Serialize,
  type ReleaseNotesStateView_Serialize,
} from "../ipc/bindings.ts";
import { problemText, useEvent } from "../ipc/use-event.ts";
import { isTyping } from "../shortcuts/go.ts";
import { Select } from "./Select.tsx";
import {
  milestonesOfRepo,
  releasesOfRepo,
  tagsOfRepo,
  type Release,
  type Store,
} from "../store/store.ts";
import { EmptyState } from "./EmptyState.tsx";
import { shortDate } from "./issue-list.ts";
import {
  buildReleaseRows,
  comparisonKey,
  defaultBaseRelease,
  diffDraftFields,
  draftFromMilestone,
  draftFromRelease,
  draftFromTag,
  nextTemporaryReleaseId,
  publishTarget,
  releaseBadge,
  releaseRowIndex,
  releaseTarget,
  validateDraftForm,
  type DraftFormState,
  type ReleaseFocus,
  type ReleaseListRow,
  type ReleaseTarget,
} from "./releases.ts";
import { Tooltip } from "./Tooltip.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";

interface Props {
  repos: readonly string[];
  store: Store;
  /** A release to select, as an Inbox row opened it; a new object selects it again. */
  focus?: ReleaseFocus | null;
  /** A dialog over the page holds the keys. */
  keysOff: boolean;
}

export function Releases({ repos, store, focus = null, keysOff }: Props) {
  const [selectedRepo, setSelectedRepo] = useState<string>(focus?.repo ?? repos[0] ?? "");
  const activeRepo = repos.includes(selectedRepo) ? selectedRepo : (repos[0] ?? "");

  const releases = useMemo(() => releasesOfRepo(store, activeRepo), [store, activeRepo]);
  const tags = useMemo(() => tagsOfRepo(store, activeRepo), [store, activeRepo]);
  const milestones = useMemo(() => milestonesOfRepo(store, activeRepo), [store, activeRepo]);
  const rows = useMemo(() => buildReleaseRows(releases, tags, activeRepo), [releases, tags, activeRepo]);

  const [focusedIndex, setFocusedIndex] = useState(0);
  // An Inbox row opened a release: its repository, then its row, once that row is in the list.
  const [pendingFocus, setPendingFocus] = useState<ReleaseFocus | null>(focus);
  const [lastFocus, setLastFocus] = useState(focus);
  if (lastFocus !== focus) {
    setLastFocus(focus);
    setPendingFocus(focus);
    if (focus !== null) setSelectedRepo(focus.repo);
  }
  const listRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (lastFocus === null) return;
    listRef.current?.querySelector<HTMLElement>('[role="option"][aria-selected="true"]')?.focus();
  }, [lastFocus, focusedIndex]);
  const clampedIndex = rows.length === 0 ? 0 : Math.min(focusedIndex, rows.length - 1);
  const selectedRow: ReleaseListRow | null = rows[clampedIndex] ?? null;

  // Explicit previous tag override for comparison (`undefined` = default base, `""` = none / first release).
  const [baseOverride, setBaseOverride] = useState<string | undefined>(undefined);
  // The comparison with the selection it was asked for: one asked for another selection is never shown.
  const [comparison, setComparison] = useState<{ key: string; view: ReleaseComparisonView_Serialize } | null>(null);

  // Composer / editor state.
  const [form, setForm] = useState<DraftFormState | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  // An edit `state.db` did not keep: it is still in the form, but would not survive a restart.
  const [persistError, setPersistError] = useState<string | null>(null);
  const saveSeqRef = useRef(0);
  const [notesState, setNotesState] = useState<ReleaseNotesStateView_Serialize | null>(null);
  const [previewDismissed, setPreviewDismissed] = useState(false);
  const focusedRow = pendingFocus !== null && pendingFocus.repo === activeRepo
    ? releaseRowIndex(rows, pendingFocus.releaseId)
    : -1;
  if (pendingFocus !== null && focusedRow >= 0) {
    setPendingFocus(null);
    setFocusedIndex(focusedRow);
    setForm(null);
    setBaseOverride(undefined);
  }

  const draftCounterRef = useRef(1);
  const notesCounterRef = useRef(1);
  const activeNotesIdRef = useRef<string | null>(null);

  // When a local draft takes GitHub's real node_id, follow it seamlessly in the open editor.
  useEvent(events.releaseCreatedEvent, (ev) => {
    setForm((current) =>
      current !== null && current.releaseId === ev.temporary_id
        ? { ...current, releaseId: ev.node_id }
        : current,
    );
  });

  // Resolve target OID and base release for the currently selected row (or active draft).
  const targetInfo = useMemo(() => {
    if (form !== null) {
      const matchedTag = tags.find((t) => t.name === form.tagName) ?? null;
      const targetOid = matchedTag?.commit_oid ?? form.targetCommitish.trim();
      const baseRel =
        form.previousTag !== null
          ? releases.find((r) => r.tag_name === form.previousTag) ?? null
          : defaultBaseRelease(releases, activeRepo, form.releaseId, form.tagName || null, null);
      const baseTagName = form.previousTag ?? baseRel?.tag_name ?? null;
      const baseOid = baseTagName ? (tags.find((t) => t.name === baseTagName)?.commit_oid ?? null) : null;
      return {
        targetRef: form.tagName || form.targetCommitish || "draft",
        targetOid,
        baseTag: baseTagName,
        baseReleaseId: baseRel?.node_id ?? null,
        baseOid,
        milestoneId: form.milestoneId,
        milestoneNumber: form.milestoneNumber,
      };
    }
    if (selectedRow === null) return null;
    if (selectedRow.kind === "tag") {
      const baseRel =
        baseOverride === ""
          ? null
          : baseOverride !== undefined
            ? releases.find((r) => r.tag_name === baseOverride) ?? null
            : defaultBaseRelease(releases, activeRepo, null, selectedRow.tag.name, null);
      const baseTagName = baseOverride === "" ? null : (baseOverride ?? baseRel?.tag_name ?? null);
      const baseOid = baseTagName ? (tags.find((t) => t.name === baseTagName)?.commit_oid ?? null) : null;
      return {
        targetRef: selectedRow.tag.name,
        targetOid: selectedRow.tag.commit_oid,
        baseTag: baseTagName,
        baseReleaseId: baseRel?.node_id ?? null,
        baseOid,
        milestoneId: null,
        milestoneNumber: null,
      };
    }
    const rel = selectedRow.release;
    const baseRel =
      baseOverride === ""
        ? null
        : baseOverride !== undefined
          ? releases.find((r) => r.tag_name === baseOverride) ?? null
          : defaultBaseRelease(releases, activeRepo, rel.node_id, rel.tag_name, rel.published_at);
    const baseTagName = baseOverride === "" ? null : (baseOverride ?? baseRel?.tag_name ?? null);
    const baseOid = baseTagName ? (tags.find((t) => t.name === baseTagName)?.commit_oid ?? null) : null;
    const targetOid = selectedRow.tag?.commit_oid ?? rel.target_commitish;
    return {
      targetRef: rel.tag_name || rel.target_commitish,
      targetOid,
      baseTag: baseTagName,
      baseReleaseId: baseRel?.node_id ?? null,
      baseOid,
      milestoneId: null,
      milestoneNumber: null,
    };
  }, [form, selectedRow, tags, releases, activeRepo, baseOverride]);

  const selectionKey =
    activeRepo && targetInfo && targetInfo.targetOid
      ? comparisonKey({
          repo: activeRepo,
          baseOid: targetInfo.baseOid,
          targetOid: targetInfo.targetOid,
          milestoneId: targetInfo.milestoneId,
        })
      : null;
  const selectionKeyRef = useRef(selectionKey);
  useLayoutEffect(() => {
    selectionKeyRef.current = selectionKey;
  }, [selectionKey]);

  useEffect(() => {
    if (!activeRepo || !targetInfo || !targetInfo.targetOid) return;
    const key = comparisonKey({
      repo: activeRepo,
      baseOid: targetInfo.baseOid,
      targetOid: targetInfo.targetOid,
      milestoneId: targetInfo.milestoneId,
    });
    let active = true;
    void commands
      .requestReleaseComparison({
        repo: activeRepo,
        base_tag: targetInfo.baseTag,
        base_release_id: targetInfo.baseReleaseId,
        base_oid: targetInfo.baseOid,
        target_ref: targetInfo.targetRef,
        target_oid: targetInfo.targetOid,
        milestone_id: targetInfo.milestoneId,
        milestone_number: targetInfo.milestoneNumber,
        page_cursor: null,
      })
      .then((res) => {
        if (active && key === selectionKeyRef.current) setComparison({ key, view: res });
      }, () => {});
    return () => {
      active = false;
    };
  }, [activeRepo, targetInfo]);

  // Only the comparison of the current selection shows: a change of base, target or milestone hides
  // the previous one at once.
  const visibleComparison = comparison !== null && comparison.key === selectionKey ? comparison.view : null;

  // Refresh comparison or notes when `advance` reports completion.
  useEvent(events.changed, (ev) => {
    if (ev.entity === "ReleaseComparisons" && activeRepo && targetInfo && targetInfo.targetOid) {
      const key = comparisonKey({
        repo: activeRepo,
        baseOid: targetInfo.baseOid,
        targetOid: targetInfo.targetOid,
        milestoneId: targetInfo.milestoneId,
      });
      void commands
        .getReleaseComparison(activeRepo, targetInfo.baseOid, targetInfo.targetOid, targetInfo.milestoneId)
        .then((fresh) => {
          // A late answer for a selection no longer shown is dropped.
          if (fresh !== null && key === selectionKeyRef.current) setComparison({ key, view: fresh });
        }, () => {});
    }
    if (ev.entity === "ReleaseNotes") {
      void commands.getReleaseNotes().then((fresh) => {
        // Discard late response for a superseded selection!
        if (fresh !== null && fresh.request_id === activeNotesIdRef.current) {
          setNotesState(fresh);
          setPreviewDismissed(false);
        }
      }, () => {});
    }
  });

  const openNewFromTag = useCallback(() => {
    if (!activeRepo) return;
    const tag =
      selectedRow?.kind === "tag"
        ? selectedRow.tag
        : selectedRow?.kind === "release" && selectedRow.tag !== null
          ? selectedRow.tag
          : (tags[0] ?? null);
    activeNotesIdRef.current = null;
    setNotesState(null);
    setPreviewDismissed(false);
    setFormError(null);
    setPersistError(null);
    if (tag !== null) {
      setForm(draftFromTag(activeRepo, tag, releases));
    } else {
      const base = defaultBaseRelease(releases, activeRepo, null, null, null);
      setForm({
        releaseId: null,
        repo: activeRepo,
        startKind: "tag",
        tagName: "",
        targetCommitish: "",
        name: "",
        body: "",
        prerelease: false,
        previousTag: base?.tag_name ?? null,
        milestoneId: null,
        milestoneNumber: null,
      });
    }
  }, [activeRepo, selectedRow, tags, releases]);

  const openNewFromMilestone = useCallback(() => {
    if (!activeRepo) return;
    const ms = milestones[0] ?? null;
    activeNotesIdRef.current = null;
    setNotesState(null);
    setPreviewDismissed(false);
    setFormError(null);
    setPersistError(null);
    if (ms !== null) {
      setForm(draftFromMilestone(activeRepo, ms, releases));
    } else {
      const base = defaultBaseRelease(releases, activeRepo, null, null, null);
      setForm({
        releaseId: null,
        repo: activeRepo,
        startKind: "milestone",
        tagName: "",
        targetCommitish: "",
        name: "",
        body: "",
        prerelease: false,
        previousTag: base?.tag_name ?? null,
        milestoneId: null,
        milestoneNumber: null,
      });
    }
  }, [activeRepo, milestones, releases]);

  const openEditRelease = useCallback(
    (release: Release) => {
      activeNotesIdRef.current = null;
      setNotesState(null);
      setPreviewDismissed(false);
      setFormError(null);
      setPersistError(null);
      setForm(draftFromRelease(release, releases));
    },
    [releases],
  );

  const updateForm = (patch: Partial<DraftFormState>, selectionChanged = false) => {
    if (form === null) return;
    const next = { ...form, ...patch };
    setForm(next);
    if (selectionChanged) {
      // Supersede any in-flight generate-notes request so a late result cannot apply to a new selection.
      activeNotesIdRef.current = null;
      setNotesState(null);
      void commands.cancelReleaseNotes(null).catch(() => {});
    }
    // Persist unsent edits to state.db across restart or refusal. The latest save decides: a
    // refused one says so, as the edit would not survive a restart.
    const seq = ++saveSeqRef.current;
    void commands
        .saveLocalReleaseDraft({
          draft_id: next.releaseId ?? "composer",
          repo: next.repo,
          tag_name: next.tagName,
          target_commitish: next.targetCommitish,
          name: next.name,
          body: next.body,
          prerelease: next.prerelease,
          base_tag: next.previousTag,
          milestone_id: next.milestoneId,
        })
        .then(
          () => {
            if (seq === saveSeqRef.current) setPersistError(null);
          },
          (e: unknown) => {
            if (seq === saveSeqRef.current) setPersistError(problemText(e));
          },
        );
  };

  const handleGenerateNotes = useCallback(() => {
    if (form === null) return;
    const validation = validateDraftForm(form);
    if (validation !== null) {
      setFormError(validation);
      return;
    }
    setFormError(null);
    const reqId = `notes-${notesCounterRef.current++}`;
    activeNotesIdRef.current = reqId;
    setPreviewDismissed(false);
    void commands
      .requestReleaseNotes(
        reqId,
        form.repo,
        form.tagName.trim(),
        form.targetCommitish.trim(),
        form.previousTag,
      )
      .then((state) => {
        if (state.request_id === activeNotesIdRef.current) {
          setNotesState(state);
        }
      }, (e: unknown) => {
        // A late failure for a superseded selection says nothing about the form now open.
        if (reqId === activeNotesIdRef.current) setFormError(problemText(e));
      });
  }, [form]);

  const handleApplyNotes = () => {
    if (notesState?.notes == null) return;
    updateForm({
      name: notesState.notes.name,
      body: notesState.notes.body,
    });
    setPreviewDismissed(true);
  };

  const handleDismissNotes = () => {
    // Preserves all manual edits in `form`!
    setPreviewDismissed(true);
    activeNotesIdRef.current = null;
    void commands.cancelReleaseNotes(null).catch(() => {});
  };

  const handleSaveDraft = async () => {
    if (form === null) return;
    const validation = validateDraftForm(form);
    if (validation !== null) {
      setFormError(validation);
      return;
    }
    setFormError(null);
    if (form.releaseId === null) {
      const tempId = nextTemporaryReleaseId(draftCounterRef.current++);
      try {
        await commands.createReleaseDraft(
          tempId,
          form.repo,
          form.tagName.trim(),
          form.targetCommitish.trim(),
          form.name.trim() || form.tagName.trim(),
          form.body,
          form.prerelease,
        );
        setForm((current) => (current ? { ...current, releaseId: tempId } : null));
      } catch (e: unknown) {
        setFormError(problemText(e));
      }
      return;
    }
    const existing = store.releases.get(form.releaseId);
    if (!existing) {
      setFormError("Draft release is no longer in the store.");
      return;
    }
    const diff = diffDraftFields(existing, form);
    try {
      await commands.editReleaseDraft(
        form.releaseId,
        diff.tagName,
        diff.targetCommitish,
        diff.name,
        diff.body,
        diff.prerelease,
      );
    } catch (e: unknown) {
      setFormError(problemText(e));
    }
  };

  // The target each draft's comparison was reviewed at, by release id: bound when the draft is
  // first shown, and moved only when the person reviews the updated comparison.
  const [reviewedTargets, setReviewedTargets] = useState<Readonly<Record<string, ReleaseTarget>>>({});
  const shownDraft = (() => {
    const shown = form !== null ? (form.releaseId ? (store.releases.get(form.releaseId) ?? null) : null) : selectedRow?.kind === "release" ? selectedRow.release : null;
    return shown !== null && shown.draft ? shown : null;
  })();
  if (shownDraft !== null && reviewedTargets[shownDraft.node_id] === undefined) {
    setReviewedTargets({ ...reviewedTargets, [shownDraft.node_id]: releaseTarget(shownDraft, tags) });
  }
  const publishInfo = (release: Release) =>
    publishTarget(reviewedTargets[release.node_id] ?? releaseTarget(release, tags), releaseTarget(release, tags));
  const reviewUpdatedTarget = (release: Release) => {
    setFormError(null);
    setReviewedTargets({ ...reviewedTargets, [release.node_id]: releaseTarget(release, tags) });
  };

  const handlePublish = async (release: Release) => {
    setFormError(null);
    const { expectedTargetOid, moved } = publishInfo(release);
    if (moved !== null) return;
    try {
      await commands.publishRelease(release.node_id, release.updated_at, expectedTargetOid);
    } catch (e: unknown) {
      setFormError(problemText(e));
    }
  };

  // Keyboard shortcuts on the Releases screen (never fire while typing in a field).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (keysOff) return;
      if (pressed(e, "dialog.cancel")) {
        if (notesState !== null && !previewDismissed) {
          e.preventDefault();
          handleDismissNotes();
          return;
        }
        if (form !== null) {
          e.preventDefault();
          setForm(null);
          setFormError(null);
          return;
        }
        return;
      }
      if (isTyping(e.target)) return;
      if (pressed(e, "row.down")) {
        if (rows.length > 0) {
          e.preventDefault();
          setFocusedIndex((i) => Math.min(rows.length - 1, i + 1));
          setBaseOverride(undefined);
          setFormError(null);
        }
      } else if (pressed(e, "row.up")) {
        if (rows.length > 0) {
          e.preventDefault();
          setFocusedIndex((i) => Math.max(0, i - 1));
          setBaseOverride(undefined);
          setFormError(null);
        }
      } else if (pressed(e, "releases.fromTag")) {
        e.preventDefault();
        openNewFromTag();
      } else if (pressed(e, "releases.fromMilestone")) {
        e.preventDefault();
        openNewFromMilestone();
      } else if (pressed(e, "releases.edit") && selectedRow?.kind === "release" && selectedRow.release.draft) {
        e.preventDefault();
        openEditRelease(selectedRow.release);
      } else if (pressed(e, "releases.notes") && form !== null) {
        e.preventDefault();
        handleGenerateNotes();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    keysOff,
    rows.length,
    selectedRow,
    form,
    notesState,
    previewDismissed,
    openNewFromTag,
    openNewFromMilestone,
    openEditRelease,
    handleGenerateNotes,
  ]);

  const activeDraftRelease = form?.releaseId ? (store.releases.get(form.releaseId) ?? null) : null;
  // Esc dismisses an open notes preview before it closes the composer; its key chip follows.
  const previewOpen = notesState !== null && !previewDismissed;
  const now = new Date();
  const remoteEdit = activeDraftRelease?.write?.state === "Conflict" ? activeDraftRelease.write : null;

  if (repos.length === 0) {
    return (
      <section className="releases-screen" aria-label="Releases">
        <EmptyState
          title="No repositories chosen"
          text="Choose a repository in Sources to view its releases, tags and drafts."
        />
      </section>
    );
  }

  return (
    <section className="releases-screen" aria-label="Releases">
      <header className="releases-header">
        <div className="releases-header-left">
          {repos.length > 1 && (
            <Select
              aria-label="Repository"
              className="release-select"
              value={activeRepo}
              onChange={(value) => {
                setSelectedRepo(value);
                setFocusedIndex(0);
                setForm(null);
                setBaseOverride(undefined);
              }}
              options={repos.map((r) => ({ value: r, label: r }))}
            />
          )}
        </div>
        <div className="releases-header-actions">
          <Tooltip label="Draft from tag" keys={chips("releases.fromTag")}>
            {(trigger) => (
              <button type="button" className="button secondary" onClick={openNewFromTag} {...trigger}>
                Draft from tag
              </button>
            )}
          </Tooltip>
          <Tooltip label="Draft from milestone" keys={chips("releases.fromMilestone")}>
            {(trigger) => (
              <button type="button" className="button secondary" onClick={openNewFromMilestone} {...trigger}>
                Draft from milestone
              </button>
            )}
          </Tooltip>
        </div>
      </header>

      <div className={rows.length === 0 ? "releases-layout single" : "releases-layout"}>
        {rows.length > 0 && (
        <div className="releases-list" role="listbox" aria-label="Releases and tags" ref={listRef}>
          {rows.map((row, index) => {
              const active = index === clampedIndex && form === null;
              if (row.kind === "tag") {
                return (
                  <button
                    key={row.key}
                    type="button"
                    role="option"
                    aria-selected={active}
                    className={active ? "release-row hoverable active" : "release-row hoverable"}
                    onClick={() => {
                      setFocusedIndex(index);
                      setForm(null);
                      setBaseOverride(undefined);
                    }}
                  >
                    <div className="release-row-head">
                      <Tooltip label={row.tag.name} truncated>
                        {(trigger) => (
                          <span className="release-row-title branch" {...trigger}>{row.tag.name}</span>
                        )}
                      </Tooltip>
                      <span className="pill release-badge"><span className="pill-text">Tag only</span></span>
                    </div>
                    <div className="release-row-meta">
                      <span className="sha">{row.tag.commit_oid.slice(0, 7)}</span>
                    </div>
                  </button>
                );
              }
              const badge = releaseBadge(row.release);
              return (
                <button
                  key={row.key}
                  type="button"
                  role="option"
                  aria-selected={active}
                  className={active ? "release-row hoverable active" : "release-row hoverable"}
                  onClick={() => {
                    setFocusedIndex(index);
                    setForm(null);
                    setBaseOverride(undefined);
                  }}
                >
                  <div className="release-row-head">
                    <Tooltip label={row.release.name || undefined} truncated>
                      {(trigger) => (
                        <span className="release-row-title" {...trigger}>
                          {row.release.name || row.release.tag_name || "Untitled draft"}
                        </span>
                      )}
                    </Tooltip>
                    <span className={`pill dotted release-badge ${badge.tone}`}><span className="pill-text">{badge.label}</span></span>
                  </div>
                  <div className="release-row-meta">
                    <TagName tag={row.release.tag_name} />
                    <Tooltip label={row.release.published_at ?? row.release.created_at}>
                      {(trigger) => (
                        <span {...trigger}>
                          {shortDate(row.release.published_at ?? row.release.created_at, now)}
                        </span>
                      )}
                    </Tooltip>
                  </div>
                </button>
              );
            })}
        </div>
        )}

        {/* With nothing to list, its empty state stands in the list area: no pane around it. */}
        <div className={rows.length === 0 && form === null ? "release-detail-pane bare" : "release-detail-pane"}>
          {form !== null ? (
            <div className="release-section" aria-label="Release draft composer">
              <div className="release-actions-row">
                <h3 className="release-section-title">
                  {form.releaseId === null ? "New release draft" : "Edit release draft"}
                </h3>
                {activeDraftRelease && (
                  <span className={`pill dotted release-badge ${releaseBadge(activeDraftRelease).tone}`}>
                    <span className="pill-text">{releaseBadge(activeDraftRelease).label}</span>
                  </span>
                )}
              </div>

              {form.releaseId === null && (
                <div className="release-start-tabs" role="tablist" aria-label="Draft starting path">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={form.startKind === "tag"}
                    className={form.startKind === "tag" ? "button secondary" : "button tertiary"}
                    onClick={openNewFromTag}
                  >
                    From tag
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={form.startKind === "milestone"}
                    className={form.startKind === "milestone" ? "button secondary" : "button tertiary"}
                    onClick={openNewFromMilestone}
                  >
                    From milestone
                  </button>
                </div>
              )}

              {form.startKind === "tag" && form.releaseId === null && tags.length > 0 && (
                <div className="release-field">
                  <label htmlFor="release-start-tag">Existing tag</label>
                  <Select
                    id="release-start-tag"
                    className="release-select"
                    value={form.tagName}
                    onChange={(value) => {
                      const chosen = tags.find((t) => t.name === value);
                      if (chosen) {
                        updateForm(
                          {
                            tagName: chosen.name,
                            targetCommitish: chosen.commit_oid,
                            name: form.name || chosen.name,
                          },
                          true,
                        );
                      }
                    }}
                    options={tags.map((t) => ({ value: t.name, label: `${t.name} (${t.commit_oid.slice(0, 7)})` }))}
                  />
                </div>
              )}

              {form.startKind === "milestone" && form.releaseId === null && (
                <div className="release-field">
                  <label htmlFor="release-start-milestone">GitHub milestone</label>
                  <Select
                    id="release-start-milestone"
                    className="release-select"
                    value={form.milestoneId ?? ""}
                    onChange={(value) => {
                      const chosen = milestones.find((m) => m.node_id === value) ?? null;
                      updateForm(
                        {
                          milestoneId: chosen?.node_id ?? null,
                          milestoneNumber: chosen?.number ?? null,
                          name: chosen ? chosen.title : form.name,
                        },
                        true,
                      );
                    }}
                    options={[
                      { value: "", label: "Select a milestone…" },
                      ...milestones.map((m) => ({
                        value: m.node_id,
                        label: `${m.title} (${m.closed_issues} closed, ${m.open_issues} open)`,
                      })),
                    ]}
                  />
                </div>
              )}

              <div className="release-field-grid">
                <div className="release-field">
                  <label htmlFor="release-tag-input">Tag name</label>
                  <input
                    id="release-tag-input"
                    className="release-input branch"
                    value={form.tagName}
                    placeholder="v1.0.0"
                    onChange={(e) => updateForm({ tagName: e.target.value }, true)}
                  />
                </div>
                <div className="release-field">
                  <label htmlFor="release-target-input">Target commit or branch</label>
                  <input
                    id="release-target-input"
                    className="release-input branch"
                    value={form.targetCommitish}
                    placeholder="main or commit SHA"
                    onChange={(e) => updateForm({ targetCommitish: e.target.value }, true)}
                  />
                </div>
              </div>

              <div className="release-field-grid">
                <div className="release-field">
                  <label htmlFor="release-name-input">Release title</label>
                  <input
                    id="release-name-input"
                    className="release-input"
                    value={form.name}
                    placeholder="Release title"
                    onChange={(e) => updateForm({ name: e.target.value })}
                  />
                </div>
                <div className="release-field">
                  <label htmlFor="release-prev-tag">Previous tag (for comparison & notes)</label>
                  <Select
                    id="release-prev-tag"
                    className="release-select"
                    value={form.previousTag ?? ""}
                    onChange={(value) => updateForm({ previousTag: value === "" ? null : value }, true)}
                    options={[
                      { value: "", label: "None (first release)" },
                      ...tags.map((t) => ({ value: t.name, label: t.name })),
                    ]}
                  />
                </div>
              </div>

              <div className="release-field">
                <label htmlFor="release-body-input">Release notes (Markdown)</label>
                <textarea
                  id="release-body-input"
                  className="release-textarea"
                  value={form.body}
                  placeholder="Write release notes or generate them from GitHub…"
                  onChange={(e) => updateForm({ body: e.target.value })}
                />
              </div>

              <label className="release-row-meta">
                <input
                  type="checkbox"
                  checked={form.prerelease}
                  onChange={(e) => updateForm({ prerelease: e.target.checked })}
                />
                Mark as pre-release
              </label>

              {previewOpen && (
                <div className="release-notes-preview" aria-label="Generated notes preview">
                  <div className="release-actions-row">
                    <strong className="release-section-title">Generated notes preview</strong>
                    <div className="release-header-actions">
                      {notesState.status.state === "Complete" && notesState.notes !== null && (
                        <button type="button" className="button primary" onClick={handleApplyNotes}>
                          Apply notes
                        </button>
                      )}
                      <Tooltip label="Dismiss" keys={chips("dialog.cancel")}>
                        {(trigger) => (
                          <button type="button" className="button tertiary" onClick={handleDismissNotes} {...trigger}>
                            Dismiss
                          </button>
                        )}
                      </Tooltip>
                    </div>
                  </div>
                  {notesState.status.state === "Loading" && (
                    <p className="release-row-meta">Generating release notes on GitHub…</p>
                  )}
                  {notesState.status.state === "Failed" && (
                    <p className="release-alert danger" role="alert">
                      Could not generate notes: {notesState.status.error}
                    </p>
                  )}
                  {notesState.notes !== null && (
                    <>
                      <div className="release-row-meta">
                        Proposed title: <strong>{notesState.notes.name}</strong>
                      </div>
                      <pre>{notesState.notes.body}</pre>
                    </>
                  )}
                </div>
              )}

              {remoteEdit !== null && (
                <div className="release-conflict-box" role="alert" aria-label="Release edit conflict">
                  <strong>Conflicting remote edit detected</strong>
                  <div className="release-conflict-grid">
                    <div>
                      <Tooltip label={remoteEdit.remote_updated_at}>
                        {(trigger) => (
                          <div className="release-row-meta" {...trigger}>
                            Remote version ({shortDate(remoteEdit.remote_updated_at, now)})
                          </div>
                        )}
                      </Tooltip>
                      <div>{remoteEdit.remote_name}</div>
                      <pre className="release-text">{remoteEdit.remote_body}</pre>
                    </div>
                    <div>
                      <div className="release-row-meta">Your local version</div>
                      <div>{remoteEdit.local_name}</div>
                      <pre className="release-text">{remoteEdit.local_body}</pre>
                    </div>
                  </div>
                </div>
              )}

              {activeDraftRelease?.write &&
                activeDraftRelease.write.state !== "Conflict" &&
                releaseBadge(activeDraftRelease).detail && (
                  <div
                    role="alert"
                    className={
                      activeDraftRelease.write.state === "Rejected"
                        ? "release-alert danger"
                        : "release-alert"
                    }
                  >
                    {releaseBadge(activeDraftRelease).detail}
                  </div>
                )}

              {persistError !== null && (
                <div className="release-alert danger" role="alert">
                  Could not keep this edit in pard: {persistError}. It is still in the form, but would be lost on restart.
                </div>
              )}

              {activeDraftRelease !== null && activeDraftRelease.draft && (
                <TargetMoved release={activeDraftRelease} moved={publishInfo(activeDraftRelease).moved} onReview={reviewUpdatedTarget} />
              )}

              {formError !== null && (
                <div className="release-alert danger" role="alert">
                  {formError}
                </div>
              )}

              <div className="release-actions-row">
                <div className="release-header-actions">
                  <Tooltip label="Generate notes" keys={chips("releases.notes")}>
                    {(trigger) => (
                      <button type="button" className="button secondary" onClick={handleGenerateNotes} {...trigger}>
                        Generate notes
                      </button>
                    )}
                  </Tooltip>
                </div>
                <div className="release-header-actions">
                  <Tooltip label={previewOpen ? undefined : "Close"} keys={chips("dialog.cancel")}>
                    {(trigger) => (
                      <button type="button" className="button tertiary" onClick={() => setForm(null)} {...trigger}>
                        Close
                      </button>
                    )}
                  </Tooltip>
                  <button type="button" className="button primary" onClick={() => void handleSaveDraft()}>
                    {form.releaseId === null ? "Create draft" : "Save draft"}
                  </button>
                  {activeDraftRelease !== null && activeDraftRelease.draft && (
                    <button
                      type="button"
                      className="button secondary"
                      disabled={
                        activeDraftRelease.write?.state === "Conflict" ||
                        activeDraftRelease.write?.state === "Publishing" ||
                        publishInfo(activeDraftRelease).moved !== null
                      }
                      onClick={() => void handlePublish(activeDraftRelease)}
                    >
                      Publish release
                    </button>
                  )}
                </div>
              </div>
            </div>
          ) : selectedRow !== null ? (
            <div className="release-section">
              {selectedRow.kind === "release" ? (
                <>
                  <div className="release-actions-row">
                    <div>
                      <h3 className="release-title">
                        {selectedRow.release.name || selectedRow.release.tag_name || "Untitled draft"}
                      </h3>
                      <div className="release-row-meta">
                        <TagName tag={selectedRow.release.tag_name} />
                        <span className="branch">{selectedRow.release.target_commitish}</span>
                      </div>
                    </div>
                    <div className="release-header-actions">
                      <span className={`pill dotted release-badge ${releaseBadge(selectedRow.release).tone}`}>
                        <span className="pill-text">{releaseBadge(selectedRow.release).label}</span>
                      </span>
                      {selectedRow.release.draft && (
                        <>
                          <Tooltip label="Edit draft" keys={chips("releases.edit")}>
                            {(trigger) => (
                              <button
                                type="button"
                                className="button secondary"
                                onClick={() => openEditRelease(selectedRow.release)}
                                {...trigger}
                              >
                                Edit draft
                              </button>
                            )}
                          </Tooltip>
                          <button
                            type="button"
                            className="button primary"
                            disabled={
                              selectedRow.release.write?.state === "Conflict" ||
                              selectedRow.release.write?.state === "Publishing" ||
                              publishInfo(selectedRow.release).moved !== null
                            }
                            onClick={() => void handlePublish(selectedRow.release)}
                          >
                            Publish release
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                  {releaseBadge(selectedRow.release).detail && (
                    <div
                      role="alert"
                      className={
                        selectedRow.release.write?.state === "Rejected" ||
                        selectedRow.release.write?.state === "Conflict"
                          ? "release-alert danger"
                          : "release-alert"
                      }
                    >
                      {releaseBadge(selectedRow.release).detail}
                    </div>
                  )}
                  {selectedRow.release.draft && (
                    <TargetMoved release={selectedRow.release} moved={publishInfo(selectedRow.release).moved} onReview={reviewUpdatedTarget} />
                  )}
                  {formError !== null && (
                    <div className="release-alert danger" role="alert">
                      {formError}
                    </div>
                  )}
                  {selectedRow.release.body && <pre className="release-text">{selectedRow.release.body}</pre>}
                </>
              ) : (
                <div className="release-actions-row">
                  <div>
                    <h3 className="release-title">{selectedRow.tag.name}</h3>
                    <div className="release-row-meta">
                      <span>
                        Commit <span className="sha">{selectedRow.tag.commit_oid}</span>
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="button primary"
                    onClick={() => setForm(draftFromTag(activeRepo, selectedRow.tag, releases))}
                  >
                    Create draft from tag
                  </button>
                </div>
              )}
            </div>
          ) : (
            // Rows always select one, so this is the repository with no release and no tag.
            <EmptyState
              title="No releases or tags yet"
              text="Create a draft from a tag or milestone, or wait for the next sync."
            />
          )}

          {/* Explicit comparison section */}
          {targetInfo !== null && (
            <div className="release-section" aria-label="Comparison preview">
              <div className="release-compare-bar">
                <span>
                  Base:{" "}
                  <strong className={targetInfo.baseTag === null ? undefined : "branch"}>
                    {targetInfo.baseTag ?? "Repository root (first release)"}
                  </strong>
                </span>
                <span>→</span>
                <span>
                  Target: <strong className="branch">{targetInfo.targetRef}</strong>
                  {targetInfo.targetOid ? ` (${targetInfo.targetOid.slice(0, 7)})` : ""}
                </span>
                {form === null && (
                  <Select
                    aria-label="Compare base tag"
                    className="release-select"
                    value={baseOverride === undefined ? "__default__" : baseOverride}
                    onChange={(v) => setBaseOverride(v === "__default__" ? undefined : v)}
                    options={[
                      { value: "__default__", label: "Default previous release" },
                      { value: "", label: "None (first release)" },
                      ...tags.map((t) => ({ value: t.name, label: t.name })),
                    ]}
                  />
                )}
              </div>

              {visibleComparison?.status.state === "Loading" && (
                <div className="release-compare-loading">
                  <EmptyState
                    title="Loading comparison"
                    text="Resolving commits, merged PRs and linked closed issues."
                  />
                </div>
              )}
              {visibleComparison?.status.state === "Failed" && (
                <div className="release-alert danger" role="alert">
                  Comparison failed: {visibleComparison.status.error}
                </div>
              )}
              {visibleComparison?.coverage.kind === "Incomplete" && (
                <div className="release-alert warning" role="status">
                  Incomplete coverage: {visibleComparison.coverage.reasons.join(" ")}
                </div>
              )}

              {visibleComparison !== null && visibleComparison.status.state !== "Loading" && (
                <>
                  <div className="release-section">
                    <h4 className="release-section-title">
                      Merged PRs ({visibleComparison.merged_prs.length})
                    </h4>
                    <ul className="release-item-list">
                      {visibleComparison.merged_prs.map((pr) => (
                        <li key={pr.node_id} className="hoverable">
                          <span>
                            <span className="id">#{pr.number}</span> {pr.title}
                          </span>
                          <span className="release-row-meta">{pr.author_login}</span>
                        </li>
                      ))}
                    </ul>
                  </div>

                  <div className="release-section">
                    <h4 className="release-section-title">
                      Closed issues ({visibleComparison.closed_issues.length})
                    </h4>
                    <ul className="release-item-list">
                      {visibleComparison.closed_issues.map((issue) => (
                        <li key={issue.node_id} className="hoverable">
                          <span>
                            <span className="id">#{issue.number}</span> {issue.title}
                          </span>
                          <span className="release-row-meta">{issue.state}</span>
                        </li>
                      ))}
                    </ul>
                  </div>

                  {visibleComparison.milestone_candidates.length > 0 && (
                    <div className="release-section" aria-label="Milestone candidates">
                      <h4 className="release-section-title">
                        Milestone candidates ({visibleComparison.milestone_candidates.length}) — separate from included commits
                      </h4>
                      <ul className="release-item-list">
                        {visibleComparison.milestone_candidates.map((cand) => (
                          <li key={cand.node_id} className="hoverable">
                            <span>
                              <span className="id">#{cand.number}</span> {cand.title}
                            </span>
                            <span className="pill release-badge">
                              <span className="pill-text">
                                {cand.kind === "pull_request"
                                  ? cand.merged
                                    ? "Merged PR"
                                    : "Unmerged PR"
                                  : cand.state}
                              </span>
                            </span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </>
              )}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}

/** A release's tag in the monospace font, or words in the UI font while it has none. */
function TagName({ tag }: { tag: string | null | undefined }) {
  return tag ? <span className="branch">{tag}</span> : <span>No tag</span>;
}

/**
 * The draft's tag moved since its comparison was reviewed: Publish waits until the person has
 * looked at the updated comparison below and says so.
 */
function TargetMoved({
  release,
  moved,
  onReview,
}: {
  release: Release;
  moved: { from: string; to: string } | null;
  onReview: (release: Release) => void;
}) {
  if (moved === null) return null;
  return (
    <div className="release-alert warning" role="alert" aria-label="Release target moved">
      <span>
        {release.tag_name || "The target"} moved from <span className="sha">{moved.from.slice(0, 7)}</span> to{" "}
        <span className="sha">{moved.to.slice(0, 7)}</span> since its comparison was reviewed. Review the updated
        comparison below before publishing.
      </span>{" "}
      <button type="button" className="button secondary" onClick={() => onReview(release)}>
        I reviewed the updated comparison
      </button>
    </div>
  );
}
