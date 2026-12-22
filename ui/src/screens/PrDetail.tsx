import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import {
  commands,
  events,
  type PullRequestDetailView_Serialize,
  type ReviewEventView,
} from "../ipc/bindings.ts";
import { requestDetail } from "../detail/request.ts";
import { problemText, useEvent } from "../ipc/use-event.ts";
import { MarkdownEditor } from "../editor/index.ts";
import { EditableBody, EditableTitle, EditBar, useInPlaceText, type EditAt } from "../editor/EditableText.tsx";
import { ConfirmDelete, EditBox } from "./IssueComments.tsx";
import { commentNote, isLocal } from "./comment-write.ts";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import { BackArrowIcon, BranchIcon, CheckMarkIcon, IssueStateIcon, PlusIcon, PrStateIcon } from "../icons/GitHubIcons.tsx";
import type { PullRequest } from "../store/store.ts";
import { isTyping } from "../shortcuts/go.ts";
import { longDate } from "./issue-detail.ts";
import { Avatar } from "./Avatar.tsx";
import { checkSummary, diffStats, prIconState, reviewSummary } from "./pr-list.ts";
import {
  branchStatusText,
  checkGroups,
  checksSignature,
  checkTone,
  deleteBranchProblem,
  failedStepText,
  mergeMethodText,
  mergeProblem,
  refusedReview,
  rerunAllText,
  retryTargets,
  reviewerMatches,
  reviewProblem,
  reviewStateText,
  sentOutcome,
  sentWrite,
  shortOid,
  sortChecks,
  type Check,
  type ClosingIssue,
  type ReviewerChoice,
  type SentWrite,
  type WriteItem,
} from "./pr-detail.ts";
import { formatStepDuration } from "./relative-time.ts";
import { placeBox } from "./select-menu.ts";
import { usePresence } from "./use-presence.ts";
import { RichText } from "./RichText.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { useFocusHints, useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";

type Detail = PullRequestDetailView_Serialize;

const DRAFT_SAVE_MS = 400;
/** A PR shown while the list has the keys asks for its collections only once the focus rests on it. */
const PREVIEW_DWELL_MS = 400;

type Tab = "overview" | "files";

interface Props {
  pr: PullRequest;
  /** The signed-in login: own PRs cannot be approved, and refused reviews are the viewer's. */
  viewer: string | null;
  /** The issues the PR closes, named from the store (`closingIssues`). */
  closes: readonly ClosingIssue[];
  /**
   * Open, the detail has the keys and asks for its collections at once. Not open, it shows the
   * list's focused row and leaves the keys to the list until something in it takes the focus.
   */
  active?: boolean;
  /** Something in a detail that is not open took the focus: it opens. */
  onActivate?: () => void;
  onBack: () => void;
  /** Opens an issue the PR closes, by its `node_id`. */
  onOpenIssue: (nodeId: string) => void;
  /** A problem for the line under the title: a refused command. */
  keysOff: boolean;
  /** Opens on the checks section (an Inbox check alert), with the keys still on the page. */
  focusChecks?: boolean;
  /** The people the reviewer popover offers (`suggestedReviewers`). */
  reviewerChoices?: readonly ReviewerChoice[];
  /** Asked from outside (the row's menu): opens the reviewer popover, then says so. */
  addReviewer?: boolean;
  onAddingReviewer?: () => void;
  /** The title and description are in the editor, or left it. */
  onEditingChange?: (editing: boolean) => void;
}

/** How long a check picked in the checks popover stays highlighted. */
const HIGHLIGHT_MS = 2000;

/**
 * The detail of one pull request, from the cache: the engine reads its collections on the next
 * `advance` and says `changed` for the PR, which reads the detail again. The summary comes from
 * the store, so the group, checks rollup and state never wait for the detail.
 */
export function PrDetail({
  pr,
  viewer,
  closes,
  active = true,
  onActivate,
  onBack,
  onOpenIssue,
  keysOff,
  focusChecks = false,
  reviewerChoices = [],
  addReviewer = false,
  onAddingReviewer,
  onEditingChange,
}: Props) {
  const { detail, error: loadError, reload, refresh } = usePrDetail(pr.node_id, active);
  // The title and description edited where they are read, once the body is known.
  const [editing, setEditing] = useState(false);
  const [editAt, setEditAt] = useState<EditAt | null>(null);
  useLayoutEffect(() => {
    onEditingChange?.(editing);
    return () => onEditingChange?.(false);
  }, [editing, onEditingChange]);
  // The description is in the list's snapshot, so it is known, and editable, on the first frame; a
  // detail read whole replaces it.
  const body = detail?.body ?? pr.body;
  const startEdit = (at: EditAt | null) => {
    if (!active) return;
    setEditAt(at);
    setEditing(true);
  };
  const text = useInPlaceText({
    editing,
    title: pr.title,
    body,
    problem: (title) => (title.trim() === "" ? "A pull request needs a title." : null),
    changed: (title, edited) => title !== pr.title || edited !== body,
    onSave: (title, edited) => {
      const changed = { title: title !== pr.title ? title : null, body: edited !== body ? edited : null };
      if (changed.title === null && changed.body === null) {
        setEditing(false);
        return;
      }
      setProblem(null);
      // The editor closes once the edit is queued; a failure shows in its bar, over the text.
      return commands.editPr(pr.node_id, changed.title, changed.body).then(refresh);
    },
    onCancel: () => setEditing(false),
    at: editAt,
  });
  const main = useRef<HTMLDivElement>(null);
  // Out of the editor, the keys go back to the page, unless something else was clicked.
  const wasEditing = useRef(editing);
  useLayoutEffect(() => {
    const lost = document.activeElement === null || document.activeElement === document.body;
    if (wasEditing.current && !editing && lost) main.current?.focus();
    wasEditing.current = editing;
  }, [editing]);
  const checksSection = useRef<HTMLElement>(null);
  const [tab, setTab] = useState<Tab>("overview");
  const [box, setBoxState] = useState<"comment" | "review" | null>(null);
  // The boxes live on the Overview: opening one shows it.
  const setBox = (next: "comment" | "review" | null) => {
    if (next !== null) setTab("overview");
    setBoxState(next);
  };
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  // The head and check results the retry was asked against: a Reader that sees new results on
  // the same head allows it again.
  const [retried, setRetried] = useState<string | null>(null);
  const deleteButton = useRef<HTMLButtonElement>(null);
  const merging = useRef(false);
  // The checks and reviewer popovers, each under its trigger in the metadata strip.
  // Closed, it stays until its exit motion ends; `id` makes the next opening a fresh one.
  const [popover, setPopover] = useState<PopoverState | null>(null);
  const checksTrigger = useRef<HTMLButtonElement>(null);
  const reviewersTrigger = useRef<HTMLButtonElement>(null);
  // The check picked in the checks popover, highlighted in the Checks section for a moment.
  const [highlight, setHighlight] = useState<string | null>(null);

  // The comment and review sent from here, followed by `local_id` until GitHub answers. A sent
  // comment's text is kept until GitHub takes it and comes back into the box if it is refused; a
  // review's draft stays in `state.db` until GitHub takes that very review.
  const [sentComment, setSentComment] = useState<SentWrite | null>(null);
  const [sentReview, setSentReview] = useState<SentWrite | null>(null);
  const [restored, setRestored] = useState<{ body: string; at: number } | null>(null);
  const [reviewRefused, setReviewRefused] = useState(false);
  const [reviewTaken, setReviewTaken] = useState<string | null>(null);
  const refusal = detail?.summary.write?.state === "Rejected" ? detail.summary.write.reason : null;
  const [followed, setFollowed] = useState<Detail | null>(null);
  if (detail !== null && followed !== detail) {
    setFollowed(detail);
    if (sentComment !== null) {
      const { outcome, seen } = sentOutcome(sentComment, commentItems(detail, viewer), refusal);
      if (outcome === "waiting") {
        if (seen !== sentComment.seen) setSentComment({ ...sentComment, seen });
      } else {
        setSentComment(null);
        if (outcome === "refused") {
          setRestored({ body: sentComment.body, at: (restored?.at ?? 0) + 1 });
          setBox("comment");
        }
      }
    }
    if (sentReview !== null) {
      const { outcome, seen } = sentOutcome(sentReview, reviewItems(detail, viewer), refusal);
      if (outcome === "waiting") {
        if (seen !== sentReview.seen) setSentReview({ ...sentReview, seen });
      } else {
        setSentReview(null);
        if (outcome === "refused") setReviewRefused(true);
        else setReviewTaken(sentReview.localId);
      }
    }
  }
  // GitHub took the review sent from here: its draft is no longer needed.
  useEffect(() => {
    if (reviewTaken !== null) commands.setPrReviewDraft(pr.node_id, "").catch(() => {});
  }, [reviewTaken, pr.node_id]);

  // Mounted per PR (`key`), so each opens with the keys on its page and nothing left over.
  // An Inbox check alert lands on the checks; only on mount, later the focus follows the keys.
  // A detail shown beside the list takes the keys only once it opens, and keeps a focus already
  // inside it (the button that opened it).
  const landOnChecks = useRef(focusChecks);
  useLayoutEffect(() => {
    if (!active) return;
    if (landOnChecks.current && checksSection.current) {
      landOnChecks.current = false;
      checksSection.current.focus();
      checksSection.current.scrollIntoView({ block: "start" });
    } else if (!main.current?.parentElement?.contains(document.activeElement)) main.current?.focus();
  }, [active]);

  // A merge GitHub confirmed: the next step is the branch, so its button takes the focus.
  const merged = pr.state === "merged";
  useLayoutEffect(() => {
    if (merged && merging.current) {
      merging.current = false;
      if (deleteButton.current) deleteButton.current.focus();
      else main.current?.focus();
    }
  }, [merged]);

  const checks = sortChecks(detail?.checks.filter((c) => c.head_oid === pr.head_oid) ?? []);
  const targets = retryTargets(checks);
  const signature = checksSignature(pr.head_oid, checks);
  const retryAsked = retried === signature;

  const toggleDraft = () => {
    setProblem(null);
    commands.setPrDraft(pr.node_id, !pr.is_draft).catch((e: unknown) => setProblem(problemText(e)));
  };
  const retry = () => {
    if (targets.length === 0) return;
    if (retryAsked) return;
    setProblem(null);
    setRetried(signature);
    void Promise.allSettled(targets.map((t) => commands.retryFailedCheck(pr.node_id, pr.head_oid, t))).then((results) => {
      const failed = results.find((r) => r.status === "rejected");
      if (failed && failed.status === "rejected") {
        setRetried(null);
        setProblem(problemText(failed.reason));
      }
    });
  };
  const togglePopover = (kind: "checks" | "reviewers", trigger: RefObject<HTMLButtonElement | null>) => {
    if (popover?.open && popover.kind === kind) {
      hidePopover();
      return;
    }
    const anchor = trigger.current?.getBoundingClientRect();
    if (anchor) setPopover({ kind, anchor, open: true, id: (popover?.id ?? 0) + 1 });
  };
  const hidePopover = () => setPopover((p) => (p === null ? null : { ...p, open: false }));
  // Asked from outside: the same press of "Add reviewer", which is on the Overview.
  if (addReviewer && tab !== "overview") setTab("overview");
  useLayoutEffect(() => {
    if (!addReviewer || tab !== "overview") return;
    reviewersTrigger.current?.scrollIntoView({ block: "nearest" });
    reviewersTrigger.current?.click();
    onAddingReviewer?.();
  }, [addReviewer, tab, onAddingReviewer]);
  /** Closes the popover and gives the focus back to its trigger. */
  const closePopover = () => {
    const trigger = popover?.kind === "reviewers" ? reviewersTrigger : checksTrigger;
    hidePopover();
    trigger.current?.focus({ preventScroll: true });
  };
  const showCheck = (contextKey: string) => {
    hidePopover();
    setTab("overview");
    setHighlight(contextKey);
    checksTrigger.current?.focus({ preventScroll: true });
  };
  useLayoutEffect(() => {
    if (highlight === null) return;
    checksSection.current
      ?.querySelector(`[data-check="${CSS.escape(highlight)}"]`)
      ?.scrollIntoView({ block: "center" });
    const timer = setTimeout(() => setHighlight(null), HIGHLIGHT_MS);
    return () => clearTimeout(timer);
  }, [highlight]);
  const requestReviewer = (login: string) => {
    closePopover();
    setProblem(null);
    commands.requestPrReviewer(pr.node_id, login).catch((e: unknown) => setProblem(problemText(e)));
  };

  const merge = () => {
    setConfirming(false);
    setProblem(null);
    merging.current = true;
    commands.mergePr(pr.node_id, pr.head_oid, pr.default_merge_method).then(
      () => main.current?.focus(),
      (e: unknown) => {
        merging.current = false;
        setProblem(problemText(e));
        main.current?.focus();
      },
    );
  };
  const deleteBranch = () => {
    if (pr.head_repo === null || pr.head_ref_id === null) return;
    setProblem(null);
    commands
      .deletePrBranch(pr.node_id, pr.head_repo, pr.head_ref_id, pr.head_ref_name, pr.head_oid)
      .catch((e: unknown) => setProblem(problemText(e)));
  };

  useHints(
    "over",
    active
      ? [hint("comment", "pr.comment"), hint("edit", "pr.edit"), hint("review", "pr.review"), hint("merge", "pr.merge"), hint("back", "pr.back")]
      : [],
  );
  const onKey = (e: KeyboardEvent) => {
    if (!active || keysOff || confirming || popover?.open || isTyping(e.target)) return;
    if (pressed(e, "pr.back")) onBack();
    else if (pressed(e, "pr.comment")) setBox("comment");
    else if (pressed(e, "pr.edit")) startEdit(null);
    else if (pressed(e, "pr.review")) setBox("review");
    else if (pressed(e, "pr.draft")) toggleDraft();
    else if (pressed(e, "pr.retry")) retry();
    else if (pressed(e, "pr.merge")) {
      const why = mergeProblem(pr);
      if (why === null) setConfirming(true);
      else setProblem(why);
    } else return;
    e.preventDefault();
  };

  const rollup = checkSummary(pr);
  const mergeWhy = mergeProblem(pr);
  const deleteWhy = deleteBranchProblem(pr);
  const refused = refusedReview(detail?.reviews ?? [], viewer) !== undefined || reviewRefused;
  const pendingWrite = pr.write;
  const files = detail?.files ?? [];
  const stats = diffStats(files);
  const state = prIconState(pr);
  const stateText = state === "open" ? "Open" : state === "draft" ? "Draft" : state === "merged" ? "Merged" : "Closed";
  const approved = (detail?.reviews ?? []).filter((r) => r.state === "approved").map((r) => r.author);

  const retryButton = (className: string) => (
    <Tooltip label={retryAsked ? "Re-run requested" : "Re-run failed"} keys={chips("pr.retry")}>
      {(trigger) => (
        <button
          type="button"
          className={className}
          disabled={retryAsked}
          onClick={retry}
          aria-keyshortcuts={ariaKeys("pr.retry")}
          {...trigger}
        >
          {retryAsked ? "Re-run requested" : "Re-run failed"}
        </button>
      )}
    </Tooltip>
  );

  return (
    <section
      className={active ? "pr-detail" : "pr-detail preview"}
      aria-label={`Pull request ${pr.repo}#${pr.number}`}
      onKeyDown={onKey}
      onFocus={(e) => {
        text.focusProps.onFocus(e);
        if (!active) onActivate?.();
      }}
      onBlur={text.focusProps.onBlur}
    >
      <header className="pr-topbar">
        {editing && <EditBar edit={text} saveText="Save" discardText="Discard your changes?" />}
        <nav className="pr-crumbs secondary" aria-label="Breadcrumbs">
          <button type="button" className="crumb" onClick={onBack}>
            {closes.length > 0 ? `${closes.length} ${closes.length === 1 ? "issue" : "issues"}` : pr.repo}
          </button>
          <span aria-hidden="true">›</span>
          <PrStateIcon state={state} />
          <Tooltip label={pr.title} truncated>
            {(trigger) => (
              <span className="pr-crumb-title" {...trigger}>
                {pr.title}
              </span>
            )}
          </Tooltip>
        </nav>
        {stats.files > 0 && (
          <span className="num pr-diffstat" aria-label={`${stats.additions} lines added, ${stats.deletions} removed`}>
            <span className="diff-added">+{stats.additions}</span>
            <span className="diff-removed">−{stats.deletions}</span>
          </span>
        )}
        <span className="spacer" />
        <span className="id secondary pr-topbar-number">
          <PrStateIcon state={state} />#{pr.number}
        </span>
      </header>
      <div className="pr-subbar">
        <div className="pr-tabs" role="tablist" aria-label="Pull request views">
          <button
            type="button"
            role="tab"
            aria-selected={tab === "overview"}
            className={tab === "overview" ? "pr-tab on" : "pr-tab"}
            onClick={() => setTab("overview")}
          >
            Overview
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "files"}
            className={tab === "files" ? "pr-tab on" : "pr-tab"}
            onClick={() => setTab("files")}
          >
            Files <span className="pr-tab-count num">{stats.files}</span>
          </button>
        </div>
        <span className="spacer" />
        <div className="pr-actions" role="toolbar" aria-label="Pull request actions">
          {pr.state === "open" && (
            <>
              {mergeWhy !== null && <span className="secondary pr-note">{mergeWhy}</span>}
              <Tooltip label={pr.is_draft ? "Ready for review" : "Convert to draft"} keys={chips("pr.draft")}>
                {(trigger) => (
                  <button type="button" className="button secondary" onClick={toggleDraft} aria-keyshortcuts={ariaKeys("pr.draft")} {...trigger}>
                    {pr.is_draft ? "Ready for review" : "Convert to draft"}
                  </button>
                )}
              </Tooltip>
              <Tooltip label={mergeMethodText(pr)} keys={chips("pr.merge")}>
                {(trigger) => (
                  <button
                    type="button"
                    className="button primary"
                    disabled={mergeWhy !== null}
                    onClick={() => setConfirming(true)}
                    aria-keyshortcuts={ariaKeys("pr.merge")}
                    {...trigger}
                  >
                    {mergeMethodText(pr)}
                  </button>
                )}
              </Tooltip>
            </>
          )}
          {pr.state === "merged" && deleteWhy === null && (
            <button type="button" className="button secondary danger" ref={deleteButton} onClick={deleteBranch}>
              <Tooltip label={`Delete branch ${pr.head_ref_name}`} truncated>
                {(trigger) => (
                  <span className="pr-action-text" {...trigger}>
                    Delete branch {pr.head_ref_name}
                  </span>
                )}
              </Tooltip>
            </button>
          )}
          {pr.state === "merged" && deleteWhy !== null && <span className="secondary pr-note">{deleteWhy}</span>}
        </div>
      </div>
      <div className="detail-main" ref={main} tabIndex={-1}>
        {confirming && (
          <ConfirmMerge
            text={`${mergeMethodText(pr)} ${pr.repo}#${pr.number} at ${shortOid(pr.head_oid)}?`}
            onConfirm={merge}
            onCancel={() => {
              setConfirming(false);
              main.current?.focus();
            }}
          />
        )}
        {pendingWrite !== null && (
          <p className={`write-note ${pendingWrite.state === "Rejected" ? "refused" : "sending"}`} role={pendingWrite.state === "Rejected" ? "alert" : "status"}>
            <span className={`write-mark ${pendingWrite.state === "Rejected" ? "refused" : "sending"}`} aria-hidden="true" />
            {pendingWrite.state === "Rejected"
              ? `GitHub refused: ${pendingWrite.reason}`
              : pendingWrite.state === "Retrying"
                ? `Sending again: ${pendingWrite.error}`
                : "Sending to GitHub…"}
          </p>
        )}
        {problem !== null && (
          <p className="problem" role="alert">
            {problem}
          </p>
        )}

        {tab === "files" ? (
          <section className="pr-files" aria-label="Files">
            <p className="pr-files-summary">
              <span>
                {stats.files} {stats.files === 1 ? "file" : "files"} changed
              </span>
              <span className="num diff-added">+{stats.additions}</span>
              <span className="num diff-removed">−{stats.deletions}</span>
            </p>
            <LoadNote detail={detail} collection="files" />
            <ul className="file-list">
              {files.map((f) => (
                <li key={f.path} className="file-item">
                  <span className="file-path">{f.path}</span>
                  <span className="num file-added">+{f.additions}</span>
                  <span className="num file-removed">−{f.deletions}</span>
                </li>
              ))}
            </ul>
          </section>
        ) : (
          <div className="pr-overview">
            <EditableTitle
              value={text.title}
              editing={editing}
              onChange={text.setTitle}
              onEdit={!active ? undefined : () => startEdit("title")}
              onSubmit={text.save}
              onCancel={text.leave}
              onNext={() => text.bodyRef.current?.focus(0)}
              onUndo={text.undoTitle}
              onRedo={text.redoTitle}
              label="Title"
              inputRef={text.titleRef}
            />
            <p className="pr-byline">
              <Avatar assignee={pr.author} size={16} />
              <span className="pr-author-login">{pr.author.login}</span>
              <span className="branch secondary pr-branches">
                <BranchIcon />
                {pr.base_ref_name}
                <BackArrowIcon size={12} />
                {pr.head_ref_name}
              </span>
            </p>

            <dl className="pr-meta">
              <div className="pr-meta-item">
                <dt>Status</dt>
                <dd>
                  <span className={`pill pr-state-badge ${state}`}>
                    <PrStateIcon state={state} />
                    <span className="pill-text">{stateText}</span>
                  </span>
                </dd>
              </div>
              <div className="pr-meta-item">
                <dt>Reviewers</dt>
                <dd>
                  {(approved.length > 0 || pr.requested_reviewers.length > 0) && (
                    <span className="pr-reviewers" aria-hidden="true">
                      {[...approved, ...pr.requested_reviewers].slice(0, 4).map((r, i) => (
                        <Avatar key={`${r.login}-${i}`} assignee={r} size={16} />
                      ))}
                    </span>
                  )}
                  <span className="pr-meta-text">{reviewSummary(pr)}</span>
                  {pr.state === "open" && (
                    <button
                      ref={reviewersTrigger}
                      type="button"
                      className="pr-meta-trigger hoverable pr-add-reviewer"
                      aria-haspopup="dialog"
                      aria-expanded={popover?.open === true && popover.kind === "reviewers"}
                      onClick={() => togglePopover("reviewers", reviewersTrigger)}
                    >
                      <PlusIcon />
                      Add reviewer
                    </button>
                  )}
                </dd>
              </div>
              <div className="pr-meta-item">
                <dt>Checks</dt>
                <dd>
                  <button
                    ref={checksTrigger}
                    type="button"
                    className="pr-meta-trigger hoverable pr-checks-trigger"
                    aria-haspopup="dialog"
                    aria-expanded={popover?.open === true && popover.kind === "checks"}
                    onClick={() => togglePopover("checks", checksTrigger)}
                  >
                    <CheckIcon tone={rollup.tone} />
                    <span className="pr-meta-text">{rollup.text}</span>
                  </button>
                  {targets.length > 0 && retryButton("button tertiary pr-meta-action")}
                </dd>
              </div>
              <div className="pr-meta-item">
                <dt>Branch</dt>
                <dd>
                  <BranchIcon className={`pr-branch-icon ${pr.merge_eligibility}`} />
                  <span className="pr-meta-text">{branchStatusText(pr)}</span>
                </dd>
              </div>
            </dl>

            {closes.length > 0 && (
              <div className="pr-resolves" role="group" aria-label="Resolves">
                <h2 className="pr-card-heading">Resolves</h2>
                <ul className="pr-resolves-list">
                  {closes.map((issue) => (
                    <li key={issue.id}>
                      {issue.title === null ? (
                        <span className="pr-resolves-item secondary">
                          <IssueStateIcon state="open" />
                          {issue.label}
                        </span>
                      ) : (
                        <button
                          type="button"
                          className="pr-resolves-item hoverable"
                          aria-label={`Open ${issue.key} ${issue.title}`}
                          onClick={() => onOpenIssue(issue.id)}
                        >
                          <IssueStateIcon state="open" />
                          <span className="id secondary">{issue.label}</span>
                          <span className="pr-resolves-title">{issue.title}</span>
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            )}

            {detail === null && loadError !== null ? (
              <div className="pr-body" aria-label="Description">
                <p className="problem" role="alert">
                  Could not read the pull request: {loadError}{" "}
                  <button type="button" className="button tertiary" onClick={reload}>
                    Try again
                  </button>
                </p>
              </div>
            ) : (
              <EditableBody
                value={text.body}
                editing={editing}
                onChange={text.setBody}
                onEdit={active ? startEdit : undefined}
                onSubmit={text.save}
                onCancel={text.leave}
                label="Description"
                placeholder="Add description…"
                // eslint-disable-next-line pard/empty-state -- a line in the description's place, not a screen
                empty={<p className="secondary">No description.</p>}
                cursor={typeof editAt === "number" ? editAt : undefined}
                editorRef={text.bodyRef}
              />
            )}

            <section className="pr-section" aria-label="Checks" ref={checksSection} tabIndex={-1}>
              <h2 className="detail-section-heading">
                Checks <span className="secondary">{rollup.text}</span>
                {targets.length > 0 && retryButton("button tertiary")}
              </h2>
              <LoadNote detail={detail} collection="checks" />
              <ul className="check-list">
                {checks.map((c) => (
                  <CheckRow key={c.context_key} check={c} highlighted={c.context_key === highlight} />
                ))}
              </ul>
            </section>

            <section className="pr-section" aria-label="Reviews">
              <h2 className="detail-section-heading">
                Reviews <span className="secondary">{reviewSummary(pr)}</span>
              </h2>
              {pr.requested_reviewers.length > 0 && (
                <p className="secondary pr-note">Requested: {pr.requested_reviewers.map((r) => r.login).join(", ")}</p>
              )}
              <ul className="review-list">
                {(detail?.reviews ?? []).map((r) => (
                  <li key={r.node_id} className="review-item">
                    <span className="review-author">{r.author.login}</span>
                    <span className="secondary">
                      {reviewStateText(r.state)} at <span className="sha">{shortOid(r.commit_oid)}</span>
                    </span>
                    {r.write?.state === "Rejected" && (
                      <span className="write-note inline refused" role="alert">
                        GitHub refused: {r.write.reason}
                      </span>
                    )}
                    {r.write?.state === "Pending" && <span className="write-note inline">Sending…</span>}
                    {r.body.trim() !== "" && <RichText className="review-body">{r.body}</RichText>}
                  </li>
                ))}
              </ul>
              {refused && box !== "review" && (
                <Tooltip label="Edit the refused review" keys={chips("pr.review")}>
                  {(trigger) => (
                    <button type="button" className="button secondary" onClick={() => setBox("review")} aria-keyshortcuts={ariaKeys("pr.review")} {...trigger}>
                      Edit the refused review
                    </button>
                  )}
                </Tooltip>
              )}
              {box === "review" && (
                <ReviewBox
                  pr={pr}
                  viewer={viewer}
                  refused={refused}
                  onSent={(localId, body) => {
                    setReviewRefused(false);
                    setReviewTaken(null);
                    setSentReview(sentWrite(localId, body, reviewItems(detail, viewer), refusal));
                  }}
                  onDone={() => {
                    setBox(null);
                    main.current?.focus();
                  }}
                />
              )}
            </section>

            <section className="pr-section" aria-label="Conversation">
              <h2 className="detail-section-heading">
                Comments <span className="secondary">{detail?.comments.length ?? 0}</span>
              </h2>
              <ol className="comment-list">
                {(detail?.comments ?? []).map((c) => (
                  <PrCommentItem key={c.node_id} comment={c} own={viewer !== null && c.author_login === viewer && !isLocal(c)} onChanged={refresh} />
                ))}
              </ol>
              {(detail?.timeline.length ?? 0) > 0 && (
                <ul className="timeline-list" aria-label="Timeline">
                  {(detail?.timeline ?? []).map((t) => (
                    <li key={t.node_id}>
                      {t.actor_login ?? "Someone"} {t.detail || t.kind.toLowerCase()} · {longDate(t.created_at)}
                    </li>
                  ))}
                </ul>
              )}
              {box === "comment" ? (
                <CommentBox
                  key={restored?.at ?? 0}
                  prId={pr.node_id}
                  restored={restored?.body ?? null}
                  onSent={(localId, body) => {
                    setRestored(null);
                    setSentComment(sentWrite(localId, body, commentItems(detail, viewer), refusal));
                  }}
                  onDone={() => {
                    setBox(null);
                    main.current?.focus();
                  }}
                />
              ) : (
                <Tooltip label="Comment" keys={chips("pr.comment")}>
                  {(trigger) => (
                    <button type="button" className="button secondary pr-comment-open" onClick={() => setBox("comment")} aria-keyshortcuts={ariaKeys("pr.comment")} {...trigger}>
                      Comment
                    </button>
                  )}
                </Tooltip>
              )}
            </section>
          </div>
        )}
      </div>
      {popover?.kind === "checks" && (
        <ChecksPopover
          key={popover.id}
          open={popover.open}
          anchor={popover.anchor}
          trigger={checksTrigger}
          checks={checks}
          rerun={targets.length > 0 ? { asked: retryAsked, run: retry } : null}
          onShow={showCheck}
          onClose={closePopover}
        />
      )}
      {popover?.kind === "reviewers" && (
        <ReviewerPopover
          key={popover.id}
          open={popover.open}
          anchor={popover.anchor}
          trigger={reviewersTrigger}
          choices={reviewerChoices}
          requested={pr.requested_reviewers}
          author={pr.author.login}
          onPick={requestReviewer}
          onClose={closePopover}
        />
      )}
    </section>
  );
}

interface PopoverState {
  kind: "checks" | "reviewers";
  anchor: DOMRect;
  open: boolean;
  id: number;
}

/** docs/design.md › Menu with search, after Linear's checks and people menus: 300 px wide. */
const POPOVER_WIDTH = 300;
const POPOVER_SEARCH = 36;
const POPOVER_ROW = 32;
const POPOVER_HEADING = 28;
/** Rows shown before the list scrolls. */
const POPOVER_VISIBLE = 10;

/** One row of a popover: what it reads as, how it looks, and what picking it does. */
interface PopoverRow {
  id: string;
  label: string;
  content: ReactNode;
  /** Shown, never picked (a reviewer already requested). */
  disabled?: boolean;
  onPick: () => void;
}

/** Rows under an optional heading; a thin line parts one section from the next. */
interface PopoverSection {
  id: string;
  heading: string | null;
  rows: PopoverRow[];
}

/**
 * A searchable popover under its trigger, in a portal so the page's containers never clip it: a
 * 36 px search that keeps the focus, then sections of 32 px rows. `↑`/`↓` move over the rows that
 * can be picked, `Enter` picks, `Esc` (or Tab, or a click outside) closes.
 */
function PrPopover({
  open,
  label,
  placeholder,
  anchor,
  trigger,
  query,
  onQuery,
  sections,
  empty,
  onClose,
}: {
  /** `false` while it leaves: it takes no click and is gone once its motion ends. */
  open: boolean;
  label: string;
  placeholder: string;
  anchor: DOMRect;
  trigger: RefObject<HTMLButtonElement | null>;
  query: string;
  onQuery: (query: string) => void;
  sections: readonly PopoverSection[];
  empty: string;
  onClose: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const present = usePresence(open, root);
  const [at, setAt] = useState(0);
  const pickable = sections.flatMap((s) => s.rows).filter((r) => !r.disabled);
  const active = pickable.length === 0 ? -1 : Math.min(at, pickable.length - 1);
  const activeId = active < 0 ? null : (pickable[active]?.id ?? null);
  const listId = `pr-popover-${label.toLowerCase().replaceAll(/[^a-z0-9]+/g, "-")}`;

  const rows = sections.reduce((n, s) => n + s.rows.length, 0);
  const headings = sections.filter((s) => s.heading !== null).length;
  const height = POPOVER_SEARCH + 8 + POPOVER_ROW * Math.min(Math.max(rows, 1), POPOVER_VISIBLE) + POPOVER_HEADING * headings;
  const place = placeBox(anchor, { width: POPOVER_WIDTH, height }, { width: window.innerWidth, height: window.innerHeight });

  useLayoutEffect(() => {
    if (activeId === null) return;
    list.current?.querySelector(`[data-row="${CSS.escape(activeId)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [activeId]);

  // A click anywhere else closes it; a click on its trigger is the trigger's own toggle.
  useLayoutEffect(() => {
    if (!open) return;
    const onDown = (e: globalThis.MouseEvent) => {
      if (!(e.target instanceof Node)) return;
      if (root.current?.contains(e.target) || trigger.current?.contains(e.target)) return;
      onClose();
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [open, onClose, trigger]);

  const onKey = (e: KeyboardEvent) => {
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      if (pickable.length > 0) setAt((active + (pressed(e, "menu.down") ? 1 : -1) + pickable.length) % pickable.length);
    } else if (pressed(e, "menu.choose")) {
      e.preventDefault();
      pickable[active]?.onPick();
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  };

  if (!present) return null;
  return createPortal(
    <div
      ref={root}
      data-state={open ? "open" : "closed"}
      className="menu field-menu pr-popover surface"
      role="dialog"
      aria-label={label}
      style={{ top: place.top, left: place.left }}
      onKeyDown={onKey}
      onMouseDown={(e) => {
        if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
      }}
    >
      <input
        className="field-menu-search pr-popover-search"
        role="combobox"
        aria-label={placeholder.replace(/\.+$/, "")}
        aria-expanded="true"
        aria-controls={listId}
        aria-activedescendant={activeId === null ? undefined : `${listId}-${activeId}`}
        placeholder={placeholder}
        autoFocus
        value={query}
        onChange={(e) => {
          onQuery(e.target.value);
          setAt(0);
        }}
      />
      <div ref={list} id={listId} className="pr-popover-list" role="listbox" aria-label={label}>
        {rows === 0 ? (
          <div className="field-menu-empty secondary">{empty}</div>
        ) : (
          sections.map((section, i) => (
            <div key={section.id} role="group" aria-label={section.heading ?? undefined} className={i > 0 ? "pr-popover-section parted" : "pr-popover-section"}>
              {section.heading !== null && (
                <div className="pr-popover-heading" aria-hidden="true">
                  {section.heading}
                </div>
              )}
              {section.rows.map((row) => (
                <div
                  key={row.id}
                  id={`${listId}-${row.id}`}
                  data-row={row.id}
                  role="option"
                  aria-selected={row.id === activeId}
                  aria-disabled={row.disabled ? true : undefined}
                  aria-label={row.label}
                  className={`option pr-popover-row${row.id === activeId ? " active" : ""}${row.disabled ? " disabled" : ""}`}
                  onMouseEnter={() => {
                    const index = pickable.indexOf(row);
                    if (index >= 0) setAt(index);
                  }}
                  onClick={() => {
                    if (!row.disabled) row.onPick();
                  }}
                >
                  {row.content}
                </div>
              ))}
            </div>
          ))
        )}
      </div>
    </div>,
    document.body,
  );
}

/**
 * The checks of the head, grouped (failed, running, successful, skipped) under a search, with
 * the re-run of every failing check on top. Picking a check shows it in the Checks section.
 */
function ChecksPopover({
  open,
  anchor,
  trigger,
  checks,
  rerun,
  onShow,
  onClose,
}: {
  open: boolean;
  anchor: DOMRect;
  trigger: RefObject<HTMLButtonElement | null>;
  checks: readonly Check[];
  /** The failing checks that can be re-run, and whether that was asked already. */
  rerun: { asked: boolean; run: () => void } | null;
  onShow: (contextKey: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  // A running check's duration counts to when the popover opened.
  const [now] = useState(() => Date.now());
  const groups = checkGroups(checks, query);
  const failing = checks.filter((c) => checkTone(c) === "failure").length;
  const searching = query.trim() !== "";
  const sections: PopoverSection[] = [];
  if (rerun !== null && failing > 0 && !searching) {
    sections.push({
      id: "actions",
      heading: null,
      rows: [
        {
          id: "rerun",
          label: rerun.asked ? "Re-run requested" : rerunAllText(failing),
          disabled: rerun.asked,
          content: (
            <span className="option-label pr-popover-action">{rerun.asked ? "Re-run requested" : rerunAllText(failing)}</span>
          ),
          onPick: () => {
            rerun.run();
            onClose();
          },
        },
      ],
    });
  }
  for (const group of groups) {
    sections.push({
      id: group.kind,
      heading: searching ? null : group.title,
      rows: group.checks.map((c) => {
        const tone = checkTone(c);
        const duration = formatStepDuration(c.started_at, c.completed_at, now);
        return {
          id: c.context_key,
          label: c.provider === "" ? c.name : `${c.provider} / ${c.name}`,
          content: (
            <>
              <CheckIcon tone={tone} size={14} />
              <span className="option-label pr-popover-check">
                {c.provider !== "" && <span className="secondary">{c.provider} / </span>}
                <span className="pr-popover-check-name">{c.name}</span>
              </span>
              <span className="spacer" />
              {duration !== "" && <span className="num pr-popover-duration">{duration}</span>}
            </>
          ),
          onPick: () => onShow(c.context_key),
        };
      }),
    });
  }
  return (
    <PrPopover
      open={open}
      label="Checks"
      placeholder="Open pull request checks..."
      anchor={anchor}
      trigger={trigger}
      query={query}
      onQuery={setQuery}
      sections={sections}
      empty={checks.length === 0 ? "No checks" : "No matching checks"}
      onClose={onClose}
    />
  );
}

/**
 * The people who can be asked to review, under a search: the ones seen in the repository, and
 * any GitHub login typed. The ones already requested show checked and cannot be picked again.
 */
function ReviewerPopover({
  open,
  anchor,
  trigger,
  choices,
  requested,
  author,
  onPick,
  onClose,
}: {
  open: boolean;
  anchor: DOMRect;
  trigger: RefObject<HTMLButtonElement | null>;
  choices: readonly ReviewerChoice[];
  requested: PullRequest["requested_reviewers"];
  author: string;
  onPick: (login: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  // The PR's own requested reviewers count even when the store saw them nowhere else.
  const asked = new Set(requested.filter((r) => !r.is_team).map((r) => r.login.toLowerCase()));
  const all: ReviewerChoice[] = [
    ...choices.map((c) => ({ ...c, requested: c.requested || asked.has(c.login.toLowerCase()) })),
    ...requested
      .filter((r) => !r.is_team && !choices.some((c) => c.login.toLowerCase() === r.login.toLowerCase()))
      .map((r) => ({ login: r.login, avatar_url: r.avatar_url, requested: true })),
  ];
  const { people, typed } = reviewerMatches(all, query, author);
  const rows: PopoverRow[] = people.map((p) => ({
    id: `user:${p.login}`,
    label: p.requested ? `${p.login}, requested` : p.login,
    disabled: p.requested,
    content: (
      <>
        <span className={p.requested ? "pr-popover-box checked" : "pr-popover-box"} aria-hidden="true">
          {p.requested && <CheckMarkIcon size={10} />}
        </span>
        <Avatar assignee={p} size={16} />
        <span className="option-label">{p.login}</span>
      </>
    ),
    onPick: () => onPick(p.login),
  }));
  if (typed !== null) {
    rows.push({
      id: `typed:${typed}`,
      label: `Request @${typed}`,
      content: (
        <>
          <PlusIcon className="pr-popover-plus" />
          <span className="option-label">Request @{typed}</span>
        </>
      ),
      onPick: () => onPick(typed),
    });
  }
  return (
    <PrPopover
      open={open}
      label="Add reviewer"
      placeholder="Select people..."
      anchor={anchor}
      trigger={trigger}
      query={query}
      onQuery={setQuery}
      sections={rows.length === 0 ? [] : [{ id: "people", heading: null, rows }]}
      empty="No matching reviewers"
      onClose={onClose}
    />
  );
}

/** One check, with the failed step or why there is none. */
export function CheckRow({ check, highlighted = false }: { check: Check; highlighted?: boolean }) {
  const tone = checkTone(check);
  const { steps, note } = failedStepText(check);
  return (
    <li className={`check-row ${tone}${highlighted ? " highlighted" : ""}`} data-check={check.context_key}>
      <CheckIcon tone={tone} />
      <span className="check-name">{check.name}</span>
      <span className="secondary check-provider">{check.provider}</span>
      {steps.length > 0 && (
        <span className="check-steps">
          <span className="secondary">Failed at</span>
          {steps.map((s) => (
            <span key={s} className="check-step">
              {s}
            </span>
          ))}
        </span>
      )}
      {note !== null && <span className="secondary check-note">{note}</span>}
    </li>
  );
}

const isViewer = (login: string, viewer: string | null) => viewer !== null && login.toLowerCase() === viewer.toLowerCase();

/** One comment of a pull request; the viewer's own can be edited and deleted, as an issue's are. */
function PrCommentItem({ comment: c, own, onChanged }: { comment: Detail["comments"][number]; own: boolean; onChanged: () => void }) {
  const [mode, setMode] = useState<"view" | "edit" | "confirm">("view");
  const [problem, setProblem] = useState<string | null>(null);
  const note = commentNote(c.write);
  const back = () => setMode("view");
  const run = (send: () => Promise<boolean>) => {
    back();
    setProblem(null);
    send().then(onChanged, (e: unknown) => setProblem(problemText(e)));
  };
  return (
    <li className="comment" aria-label={`Comment by ${c.author_login}`}>
      <p className="comment-head">
        <span className="comment-author">{c.author_login}</span>{" "}
        <span className="secondary">{longDate(c.created_at)}</span>
        {c.write !== null && <span className="write-note inline"> {c.write?.state}</span>}
        {own && mode === "view" && (
          <span className="comment-actions">
            <button type="button" className="comment-action" data-command="Edit comment" data-preview={c.body.slice(0, 64)} onClick={() => setMode("edit")}>
              Edit
            </button>
            <button type="button" className="comment-action" data-command="Delete comment" data-preview={c.body.slice(0, 64)} onClick={() => setMode("confirm")}>
              Delete
            </button>
          </span>
        )}
      </p>
      {mode === "edit" ? (
        <EditBox
          initial={c.body}
          onSave={(body) => {
            if (body.trim() === "" || body === c.body) back();
            else run(() => commands.editComment(c.node_id, body));
          }}
          onCancel={back}
        />
      ) : (
        <RichText className="comment-body pr-comment-text">{c.body}</RichText>
      )}
      {mode === "confirm" && <ConfirmDelete onDelete={() => run(() => commands.deleteComment(c.node_id))} onCancel={back} />}
      {note !== null && note.kind === "refused" && (
        <p className="comment-note refused" role="alert">
          {note.text}
        </p>
      )}
      {problem !== null && (
        <p className="comment-note refused" role="alert">
          {problem}
        </p>
      )}
    </li>
  );
}

/** The detail's comments, as a sent comment is followed. */
function commentItems(detail: Detail | null, viewer: string | null): WriteItem[] {
  return (detail?.comments ?? []).map((c) => ({ node_id: c.node_id, body: c.body, own: isViewer(c.author_login, viewer), write: c.write }));
}

/** The detail's reviews, as a sent review is followed. */
function reviewItems(detail: Detail | null, viewer: string | null): WriteItem[] {
  return (detail?.reviews ?? []).map((r) => ({ node_id: r.node_id, body: r.body, own: isViewer(r.author.login, viewer), write: r.write }));
}

/** Loading, partial and failed reads of one detail collection, apart from what is shown. */
function LoadNote({ detail, collection }: { detail: Detail | null; collection: string }) {
  const state = detail?.load_states[collection];
  if (state === undefined || state.state === "Complete" || state.state === "Idle") return null;
  if (state.state === "Failed") {
    return (
      <p className="problem pr-note" role="alert">
        Could not read the {collection}: {state.error}
      </p>
    );
  }
  return (
    <p className="secondary pr-note" role="status">{state.state === "Loading" ? `Reading the ${collection}…` : `Part of the ${collection} read.`}</p>
  );
}

function ConfirmMerge({ text, onConfirm, onCancel }: { text: string; onConfirm: () => void; onCancel: () => void }) {
  const confirm = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => confirm.current?.focus(), []);
  return (
    <div
      className="pr-confirm"
      role="alertdialog"
      aria-label="Merge"
      onKeyDown={(e) => {
        if (pressed(e, "dialog.cancel")) {
          e.preventDefault();
          e.stopPropagation();
          onCancel();
        }
      }}
    >
      <p>{text}</p>
      <button type="button" className="button primary" ref={confirm} onClick={onConfirm}>
        Merge
      </button>
      <button type="button" className="button secondary" onClick={onCancel}>
        Cancel
      </button>
    </div>
  );
}

/**
 * Reads the detail from the cache and, when it is not fresh (not read whole at the PR's current
 * `updated_at`), asks the engine for all of it in one read; then reads it again on `changed`.
 * A fresh detail asks for nothing: opening it is a read from `cache.db` and a paint. Not `eager`
 * (a preview), it asks only once the PR stays shown `PREVIEW_DWELL_MS`, so walking the list does
 * not queue reads for every row passed.
 */
function usePrDetail(prId: string, eager: boolean): { detail: Detail | null; error: string | null; reload: () => void; refresh: () => void } {
  const [state, setState] = useState<{ prId: string; detail: Detail | null; error: string | null; loaded: boolean }>({
    prId,
    detail: null,
    error: null,
    loaded: false,
  });
  const current = useRef(prId);
  const load = useCallback(() => {
    const asked = prId;
    commands.prDetail(asked).then(
      (d) => {
        // A late answer for a PR no longer open is dropped.
        if (current.current === asked) setState((s) => ({ prId: asked, detail: d, error: d === null && s.prId === asked ? s.error : null, loaded: true }));
      },
      (e: unknown) => {
        if (current.current === asked) setState((s) => ({ prId: asked, detail: s.prId === asked ? s.detail : null, error: problemText(e), loaded: true }));
      },
    );
  }, [prId]);
  const request = useCallback(
    (force: boolean) => {
      const asked = prId;
      requestDetail({ kind: "pr", prId: asked, force }).catch((e: unknown) => {
        if (current.current === asked) setState((s) => ({ prId: asked, detail: s.prId === asked ? s.detail : null, error: problemText(e), loaded: true }));
      });
    },
    [prId],
  );
  useEffect(() => {
    current.current = prId;
    load();
  }, [prId, load]);
  const mine = state.prId === prId;
  const detail = mine ? state.detail : null;
  const loaded = mine && state.loaded;
  // Stale or never read: one read of everything. Fresh: nothing. Asked again when the PR moves on
  // GitHub (its `updated_at` changes the freshness) and the page is still open.
  const stale = loaded && (detail === null || !detail.fresh);
  const asking = useRef<string | null>(null);
  useEffect(() => {
    if (!stale) {
      asking.current = null;
      return;
    }
    const key = `${prId}:${detail?.summary.updated_at ?? ""}`;
    if (asking.current === key) return;
    const ask = () => {
      asking.current = key;
      request(false);
    };
    if (eager) {
      ask();
      return;
    }
    const timer = setTimeout(ask, PREVIEW_DWELL_MS);
    return () => clearTimeout(timer);
  }, [prId, eager, stale, detail?.summary.updated_at, request]);
  useEvent(events.changed, (c) => {
    if (c.entity === "PullRequests" && c.ids.includes(prId)) load();
  });
  const reload = useCallback(() => {
    setState((s) => (s.prId === prId ? { ...s, error: null } : s));
    load();
    request(true);
  }, [prId, load, request]);
  return { detail, error: mine ? state.error : null, reload, refresh: load };
}

/**
 * The text of a box and its draft in `state.db`. `restored` is a refused write's text, put back
 * in the box and saved as the draft, before what the draft held since.
 */
function useDraft(
  prId: string,
  read: (id: string) => Promise<string>,
  save: (id: string, body: string) => Promise<null>,
  restored: string | null = null,
) {
  const [text, setText] = useState(restored ?? "");
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    let active = true;
    read(prId).then(
      (d) => {
        if (!active) return;
        if (restored === null) {
          setText((t) => (t === "" ? d : t));
          return;
        }
        const merged = d.trim() === "" || d === restored ? restored : `${restored}\n\n${d}`;
        setText((t) => (t === restored ? merged : t));
        void save(prId, merged).catch(() => {});
      },
      () => {
        if (active && restored !== null) void save(prId, restored).catch(() => {});
      },
    );
    return () => {
      active = false;
    };
  }, [prId, read, save, restored]);
  const change = (next: string) => {
    setText(next);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void save(prId, next).catch(() => {}), DRAFT_SAVE_MS);
  };
  /** Saves the draft now; rejects when `state.db` did not take it. */
  const flush = (body: string) => {
    clearTimeout(timer.current);
    return save(prId, body);
  };
  return { text, setText, change, flush };
}

function CommentBox({
  prId,
  restored,
  onSent,
  onDone,
}: {
  prId: string;
  /** A refused comment's text, back in the box to edit and send again. */
  restored: string | null;
  onSent: (localId: string, body: string) => void;
  onDone: () => void;
}) {
  const { text, setText, change, flush } = useDraft(prId, commands.prCommentDraft, commands.setPrCommentDraft, restored);
  const [problem, setProblem] = useState<string | null>(null);
  const send = () => {
    const body = text;
    if (body.trim() === "") return;
    setProblem(null);
    const localId = `local-${Date.now()}`;
    commands.postPrComment(prId, localId, body).then(
      () => {
        // Queued, not taken: the detail keeps its text until GitHub answers.
        onSent(localId, body);
        setText("");
        onDone();
      },
      (e: unknown) => setProblem(problemText(e)),
    );
  };
  const hints = useFocusHints([hint("comment", "box.post"), hint("leave", "box.leave")]);
  return (
    <div className="comment-box pr-compose-box">
      {restored !== null && <p className="secondary pr-note">GitHub refused your comment. Edit it and send it again.</p>}
      <div className="comment-compose">
        <MarkdownEditor
          variant="comment"
          label="Comment"
          placeholder="Leave a comment..."
          value={text}
          onChange={change}
          hints={hints}
          onSubmit={send}
          onCancel={() => {
            void flush(text).catch(() => {});
            onDone();
          }}
          autoFocus
        />
        <div className="comment-compose-foot">
          <button type="button" className="button secondary" disabled={text.trim() === ""} onClick={send}>
            Comment
          </button>
        </div>
      </div>
      {problem !== null && (
        <p className="problem" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}

/**
 * Approve or request changes, against the head the viewer sees. The text is a draft in
 * `state.db` until GitHub takes the review, so a refused one opens again with it.
 */
function ReviewBox({
  pr,
  viewer,
  refused,
  onSent,
  onDone,
}: {
  pr: PullRequest;
  viewer: string | null;
  refused: boolean;
  onSent: (localId: string, body: string) => void;
  onDone: () => void;
}) {
  const { text, change, flush } = useDraft(pr.node_id, commands.prReviewDraft, commands.setPrReviewDraft);
  const [problem, setProblem] = useState<string | null>(null);
  const send = (event: ReviewEventView) => {
    const why = reviewProblem(pr, viewer, event, text);
    if (why !== null) {
      setProblem(why);
      return;
    }
    setProblem(null);
    const body = text;
    const localId = `local-review-${Date.now()}`;
    // The draft is the review's way back if GitHub refuses it: without it saved, nothing is sent.
    flush(body).then(
      () =>
        commands.submitPrReview(pr.node_id, localId, pr.head_oid, event, body).then(
          () => {
            onSent(localId, body);
            onDone();
          },
          (e: unknown) => setProblem(problemText(e)),
        ),
      (e: unknown) => setProblem(`Could not save the review draft, so it was not sent: ${problemText(e)}`),
    );
  };
  const hints = useFocusHints([
    hint("approve", "review.approve"),
    hint("request changes", "review.requestChanges"),
    hint("leave", "box.leave"),
  ]);
  return (
    <div className="comment-box pr-compose-box review-box" role="group" aria-label="Review">
      {refused && <p className="secondary pr-note">Your review was refused. Edit it and send it again.</p>}
      <div className="comment-compose">
        <div
          onKeyDown={(e) => {
            // Ctrl/Cmd+Enter approves in the editor; this is the other review key, which it leaves alone.
            if (!pressed(e, "review.requestChanges")) return;
            e.preventDefault();
            send("RequestChanges");
          }}
        >
          <MarkdownEditor
            variant="comment"
            label="Review text"
            placeholder={`Review of ${shortOid(pr.head_oid)}`}
            value={text}
            onChange={change}
            hints={hints}
            submitKey="review.approve"
            onSubmit={() => send("Approve")}
            onCancel={() => {
              void flush(text).catch(() => {});
              onDone();
            }}
            autoFocus
          />
        </div>
        <div className="comment-compose-foot review-actions">
          <button type="button" className="button secondary" onClick={() => send("RequestChanges")}>
            Request changes
          </button>
          <button type="button" className="button primary" onClick={() => send("Approve")}>
            Approve
          </button>
        </div>
      </div>
      {problem !== null && (
        <p className="problem" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}
