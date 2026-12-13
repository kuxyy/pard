import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import {
  commands,
  events,
  type PrDetailCollectionView,
  type PullRequestDetailView_Serialize,
  type ReviewEventView,
} from "../ipc/bindings.ts";
import { problemText, useEvent } from "../ipc/use-event.ts";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import type { PullRequest } from "../store/store.ts";
import { isTyping } from "../keys.ts";
import { modifierLabel } from "./comment-write.ts";
import { longDate } from "./issue-detail.ts";
import { checkSummary, reviewSummary } from "./pr-list.ts";
import {
  checksSignature,
  checkTone,
  deleteBranchProblem,
  failedStepText,
  mergeMethodText,
  mergeProblem,
  refusedReview,
  retryTargets,
  reviewProblem,
  reviewStateText,
  sentOutcome,
  sentWrite,
  shortOid,
  sortChecks,
  type Check,
  type ClosingIssue,
  type SentWrite,
  type WriteItem,
} from "./pr-detail.ts";
import { Tooltip } from "./Tooltip.tsx";

type Detail = PullRequestDetailView_Serialize;

const COLLECTIONS: readonly PrDetailCollectionView[] = ["Checks", "Reviews", "Comments", "Files", "Timeline"];
const DRAFT_SAVE_MS = 400;
const MODIFIER = modifierLabel(typeof navigator === "undefined" ? "" : navigator.platform);

interface Props {
  pr: PullRequest;
  /** The signed-in login: own PRs cannot be approved, and refused reviews are the viewer's. */
  viewer: string | null;
  /** The issues the PR closes, named from the store (`closingIssues`). */
  closes: readonly ClosingIssue[];
  onBack: () => void;
  /** Opens an issue the PR closes, by its `node_id`. */
  onOpenIssue: (nodeId: string) => void;
  /** A problem for the line under the title: a refused command. */
  keysOff: boolean;
  /** Opens on the checks section (an Inbox check alert), with the keys still on the page. */
  focusChecks?: boolean;
}

/**
 * The detail of one pull request, from the cache: the engine reads its collections on the next
 * `advance` and says `changed` for the PR, which reads the detail again. The summary comes from
 * the store, so the group, checks rollup and state never wait for the detail.
 */
export function PrDetail({ pr, viewer, closes, onBack, onOpenIssue, keysOff, focusChecks = false }: Props) {
  const { detail, error: loadError, reload } = usePrDetail(pr.node_id);
  const main = useRef<HTMLDivElement>(null);
  const checksSection = useRef<HTMLElement>(null);
  const [box, setBox] = useState<"comment" | "review" | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  // The head and check results the retry was asked against: a Reader that sees new results on
  // the same head allows it again.
  const [retried, setRetried] = useState<string | null>(null);
  const deleteButton = useRef<HTMLButtonElement>(null);
  const merging = useRef(false);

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
  const landOnChecks = useRef(focusChecks);
  useLayoutEffect(() => {
    if (landOnChecks.current && checksSection.current) {
      checksSection.current.focus();
      checksSection.current.scrollIntoView({ block: "start" });
    } else main.current?.focus();
  }, []);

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

  const onKey = (e: KeyboardEvent) => {
    if (keysOff || confirming || e.ctrlKey || e.metaKey || e.altKey || isTyping(e.target)) return;
    const key = e.key.toLowerCase();
    if (e.key === "Escape") onBack();
    else if (key === "r" && !e.shiftKey) setBox("comment");
    else if (key === "v") setBox("review");
    else if (key === "d") toggleDraft();
    else if (key === "t") retry();
    else if (key === "m") {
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

  return (
    <section className="pr-detail" aria-label={`Pull request ${pr.repo}#${pr.number}`}>
      <div className="detail-main" ref={main} tabIndex={-1} onKeyDown={onKey}>
        <nav className="detail-crumbs secondary" aria-label="Breadcrumbs">
          <button type="button" className="crumb" onClick={onBack}>
            Pull requests
          </button>
          <span aria-hidden="true">›</span>
          <span className="mono">
            {pr.repo}#{pr.number}
          </span>
          <span className="spacer" />
          <span className="detail-hint">
            <kbd className="key">R</kbd> comment <kbd className="key">V</kbd> review <kbd className="key">M</kbd> merge{" "}
            <kbd className="key">Esc</kbd> back
          </span>
        </nav>
        <h1 className="detail-title">{pr.title}</h1>
        <p className="detail-meta">
          <span className={`state-badge ${pr.state === "open" ? "open" : "closed"}`}>
            {pr.state === "open" ? (pr.is_draft ? "Draft" : "Open") : pr.state === "merged" ? "Merged" : "Closed"}
          </span>
          <span className="secondary">
            {pr.author.login} wants to merge <span className="mono">{pr.head_ref_name}</span> into{" "}
            <span className="mono">{pr.base_ref_name}</span>
          </span>
        </p>
        <div className="pr-actions" role="toolbar" aria-label="Pull request actions">
          {pr.state === "open" && (
            <>
              <Tooltip label={pr.is_draft ? "Ready for review" : "Convert to draft"} keys={["D"]}>
                {(trigger) => (
                  <button type="button" className="button secondary" onClick={toggleDraft} aria-keyshortcuts="D" {...trigger}>
                    {pr.is_draft ? "Ready for review" : "Convert to draft"}
                  </button>
                )}
              </Tooltip>
              <Tooltip label={mergeMethodText(pr)} keys={["M"]}>
                {(trigger) => (
                  <button
                    type="button"
                    className="button primary"
                    disabled={mergeWhy !== null}
                    onClick={() => setConfirming(true)}
                    aria-keyshortcuts="M"
                    {...trigger}
                  >
                    {mergeMethodText(pr)}
                  </button>
                )}
              </Tooltip>
              {mergeWhy !== null && <span className="secondary pr-note">{mergeWhy}</span>}
            </>
          )}
          {pr.state === "merged" && deleteWhy === null && (
            <button type="button" className="button secondary danger" ref={deleteButton} onClick={deleteBranch}>
              Delete branch {pr.head_ref_name}
            </button>
          )}
          {pr.state === "merged" && deleteWhy !== null && <span className="secondary">{deleteWhy}</span>}
        </div>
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
        {closes.length > 0 && (
          <p className="pr-closes">
            <span className="secondary">Closes</span>
            {closes.map((issue) =>
              issue.title === null ? (
                <span key={issue.id} className="secondary">
                  {issue.label}
                </span>
              ) : (
                <button
                  key={issue.id}
                  type="button"
                  className="side-link inline"
                  aria-label={`Open ${issue.key} ${issue.title}`}
                  onClick={() => onOpenIssue(issue.id)}
                >
                  <span className="mono secondary">{issue.label}</span>
                  <span className="side-link-title">{issue.title}</span>
                </button>
              ),
            )}
          </p>
        )}
        <div className="markdown pr-body" aria-label="Description">
          {detail === null && loadError !== null ? (
            <p className="problem" role="alert">
              Could not read the pull request: {loadError}{" "}
              <button type="button" className="button tertiary" onClick={reload}>
                Try again
              </button>
            </p>
          ) : detail === null || detail.body.trim() === "" ? (
            // eslint-disable-next-line pard/empty-state -- a line in the description's place, not a screen
            <p className="secondary">{detail === null ? "Reading the description…" : "No description."}</p>
          ) : (
            <p className="pr-body-text">{detail.body}</p>
          )}
        </div>

        <section className="pr-section" aria-label="Checks" ref={checksSection} tabIndex={-1}>
          <h2 className="detail-section-heading">
            Checks <span className="secondary">{rollup.text}</span>
            {targets.length > 0 && (
              <Tooltip label={retryAsked ? "Re-run requested" : "Re-run failed"} keys={["T"]}>
                {(trigger) => (
                  <button
                    type="button"
                    className="button tertiary"
                    disabled={retryAsked}
                    onClick={retry}
                    aria-keyshortcuts="T"
                    {...trigger}
                  >
                    {retryAsked ? "Re-run requested" : "Re-run failed"}
                  </button>
                )}
              </Tooltip>
            )}
          </h2>
          <LoadNote detail={detail} collection="checks" />
          <ul className="check-list">
            {checks.map((c) => (
              <CheckRow key={c.context_key} check={c} />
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
                  {reviewStateText(r.state)} at <span className="mono">{shortOid(r.commit_oid)}</span>
                </span>
                {r.write?.state === "Rejected" && (
                  <span className="write-note inline refused" role="alert">
                    GitHub refused: {r.write.reason}
                  </span>
                )}
                {r.write?.state === "Pending" && <span className="write-note inline">Sending…</span>}
                {r.body.trim() !== "" && <p className="review-body">{r.body}</p>}
              </li>
            ))}
          </ul>
          {refused && box !== "review" && (
            <Tooltip label="Edit the refused review" keys={["V"]}>
              {(trigger) => (
                <button type="button" className="button secondary" onClick={() => setBox("review")} aria-keyshortcuts="V" {...trigger}>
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

        <section className="pr-section" aria-label="Files">
          <h2 className="detail-section-heading">
            Files <span className="secondary">{detail?.files.length ?? 0}</span>
          </h2>
          <LoadNote detail={detail} collection="files" />
          <ul className="file-list">
            {(detail?.files ?? []).map((f) => (
              <li key={f.path} className="file-item">
                <span className="mono file-path">{f.path}</span>
                <span className="mono file-added">+{f.additions}</span>
                <span className="mono file-removed">−{f.deletions}</span>
              </li>
            ))}
          </ul>
        </section>

        <section className="pr-section" aria-label="Conversation">
          <h2 className="detail-section-heading">
            Comments <span className="secondary">{detail?.comments.length ?? 0}</span>
          </h2>
          <ol className="comment-list">
            {(detail?.comments ?? []).map((c) => (
              <li key={c.node_id} className="comment">
                <p className="comment-head">
                  <span className="comment-author">{c.author_login}</span>{" "}
                  <span className="secondary">{longDate(c.created_at)}</span>
                  {c.write !== null && <span className="write-note inline"> {c.write.state}</span>}
                </p>
                <p className="comment-text pr-comment-text">{c.body}</p>
              </li>
            ))}
          </ol>
          {(detail?.timeline.length ?? 0) > 0 && (
            <ul className="timeline-list secondary" aria-label="Timeline">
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
            <Tooltip label="Comment" keys={["R"]}>
              {(trigger) => (
                <button type="button" className="button secondary" onClick={() => setBox("comment")} aria-keyshortcuts="R" {...trigger}>
                  Comment
                </button>
              )}
            </Tooltip>
          )}
        </section>
      </div>
    </section>
  );
}

/** One check, with the failed step or why there is none. */
export function CheckRow({ check }: { check: Check }) {
  const tone = checkTone(check);
  const { steps, note } = failedStepText(check);
  return (
    <li className={`check-row ${tone}`}>
      <CheckIcon tone={tone} />
      <span className="check-name">{check.name}</span>
      <span className="secondary check-provider">{check.provider}</span>
      {steps.length > 0 && (
        <span className="check-steps">
          <span className="secondary">Failed at</span>
          {steps.map((s) => (
            <span key={s} className="mono check-step">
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
        if (e.key === "Escape") {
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

/** Reads the detail from the cache, asks the engine for its collections, and reads it again on `changed`. */
function usePrDetail(prId: string): { detail: Detail | null; error: string | null; reload: () => void } {
  const [state, setState] = useState<{ prId: string; detail: Detail | null; error: string | null }>({
    prId,
    detail: null,
    error: null,
  });
  const current = useRef(prId);
  const load = useCallback(() => {
    const asked = prId;
    commands.prDetail(asked).then(
      (d) => {
        // A late answer for a PR no longer open is dropped.
        if (current.current === asked) setState((s) => ({ prId: asked, detail: d, error: d === null && s.prId === asked ? s.error : null }));
      },
      (e: unknown) => {
        if (current.current === asked) setState((s) => ({ prId: asked, detail: s.prId === asked ? s.detail : null, error: problemText(e) }));
      },
    );
  }, [prId]);
  const request = useCallback(() => {
    const asked = prId;
    for (const c of COLLECTIONS) {
      commands.requestPrDetail(asked, c, null).catch((e: unknown) => {
        if (current.current === asked) setState((s) => ({ prId: asked, detail: s.prId === asked ? s.detail : null, error: problemText(e) }));
      });
    }
  }, [prId]);
  useEffect(() => {
    current.current = prId;
    load();
    request();
  }, [prId, load, request]);
  useEvent(events.changed, (c) => {
    if (c.entity === "PullRequests" && c.ids.includes(prId)) load();
  });
  const reload = useCallback(() => {
    setState((s) => (s.prId === prId ? { ...s, error: null } : s));
    load();
    request();
  }, [prId, load, request]);
  const mine = state.prId === prId;
  return { detail: mine ? state.detail : null, error: mine ? state.error : null, reload };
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
  const input = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => input.current?.focus(), []);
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
  return (
    <div className="comment-box pr-compose-box">
      {restored !== null && <p className="secondary pr-note">GitHub refused your comment. Edit it and send it again.</p>}
      <div className="comment-compose">
        <textarea
          ref={input}
          className="comment-input"
          aria-label="Comment"
          placeholder="Leave a comment..."
          value={text}
          onChange={(e) => change(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
              e.preventDefault();
              send();
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              void flush(text).catch(() => {});
              onDone();
            }
          }}
        />
        <div className="comment-compose-foot">
          <span className="comment-keys secondary">
            <kbd className="key">{MODIFIER}</kbd>
            <kbd className="key">Enter</kbd> comment <kbd className="key">Esc</kbd> leave
          </span>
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
  const input = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => input.current?.focus(), []);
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
  return (
    <div className="comment-box pr-compose-box review-box" role="group" aria-label="Review">
      {refused && <p className="secondary pr-note">Your review was refused. Edit it and send it again.</p>}
      <div className="comment-compose">
        <textarea
          ref={input}
          className="comment-input"
          aria-label="Review text"
          placeholder={`Review of ${shortOid(pr.head_oid)}`}
          value={text}
          onChange={(e) => change(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
              e.preventDefault();
              send(e.shiftKey ? "RequestChanges" : "Approve");
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              void flush(text).catch(() => {});
              onDone();
            }
          }}
        />
        <div className="comment-compose-foot review-actions">
          <span className="comment-keys secondary">
            <kbd className="key">{MODIFIER}</kbd>
            <kbd className="key">Enter</kbd> approve <kbd className="key">{MODIFIER}</kbd>
            <kbd className="key">Shift</kbd>
            <kbd className="key">Enter</kbd> request changes <kbd className="key">Esc</kbd> leave
          </span>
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
