import { memo, useCallback, useDeferredValue, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import Markdown, { type Options } from "react-markdown";
import { commands, type IssueView } from "../ipc/bindings.ts";
import type { Comment } from "../store/store.ts";
import { Avatar } from "./Avatar.tsx";
import {
  boxAction,
  canChange,
  commentNote,
  isRefusedPost,
  mergeRefused,
  modifierLabel,
  newRefusals,
  shownComments,
} from "./comment-write.ts";
import { longDate } from "./issue-detail.ts";
import type { CommentWrites } from "./use-comment-writes.ts";
import { Tooltip } from "./Tooltip.tsx";

/** How Markdown renders here: the description's pipeline (`IssueDetail.tsx`). */
export type MarkdownSetup = Pick<Options, "remarkPlugins" | "rehypePlugins" | "components">;

interface Props {
  issue: IssueView;
  /** Oldest first, with the posts not confirmed yet at the end. */
  comments: readonly Comment[];
  writes: CommentWrites;
  markdown: MarkdownSetup;
  /** `Esc` in the box: the focus goes back to the detail, so its keys work again. */
  onLeave: () => void;
}

const NO_COMMENTS: readonly Comment[] = [];
const DRAFT_SAVE_MS = 400;
const MODIFIER = modifierLabel(typeof navigator === "undefined" ? "" : navigator.platform);

/**
 * The issue's comments, oldest first, below the description, and the comment box under them
 * (docs/design.md › Comments). The list renders just after the detail (a deferred value), so an
 * issue with many comments still opens at once; the detail remounts this for a new issue, so it
 * never shows the previous issue's comments or draft.
 */
export function IssueComments({ issue, comments, writes, markdown, onLeave }: Props) {
  const visible = shownComments(comments);
  // Deferred only when the detail opens, so an issue with many comments still opens at once; a
  // comment written or read afterwards shows in the same frame.
  const deferred = useDeferredValue(visible, NO_COMMENTS);
  const [opened, setOpened] = useState(false);
  if (!opened && deferred === visible) setOpened(true);
  const shown = opened ? visible : deferred;
  // Kept above CommentItem: an optimistic delete unmounts the row, so a refusal must survive its remount.
  const [problems, setProblems] = useState<ReadonlyMap<string, string>>(() => new Map());
  const setProblem = useCallback((id: string, message: string | null) => {
    setProblems((prev) => {
      if (message === null) {
        if (!prev.has(id)) return prev;
        const next = new Map(prev);
        next.delete(id);
        return next;
      }
      const next = new Map(prev);
      next.set(id, message);
      return next;
    });
  }, []);
  return (
    <section className="detail-comments" aria-label="Comments">
      {visible.length > 0 && (
        <>
          <h2 className="detail-section-heading">
            Comments <span className="secondary">{visible.length}</span>
          </h2>
          <ol className="comment-list">
            {shown.map((c) => (
              <CommentItem
                key={c.node_id}
                comment={c}
                own={canChange(c, writes.viewer)}
                onEdit={writes.edit}
                onRemove={writes.remove}
                problem={problems.get(c.node_id) ?? null}
                onProblem={setProblem}
                markdown={markdown}
              />
            ))}
          </ol>
        </>
      )}
      <CommentBox issue={issue} comments={comments} writes={writes} onLeave={onLeave} />
    </section>
  );
}

/** One comment; a patch re-renders only the comments it replaced. */
const CommentItem = memo(function CommentItem({
  comment: c,
  own,
  onEdit,
  onRemove,
  problem,
  onProblem,
  markdown,
}: {
  comment: Comment;
  own: boolean;
  onEdit: CommentWrites["edit"];
  onRemove: CommentWrites["remove"];
  problem: string | null;
  onProblem: (id: string, message: string | null) => void;
  markdown: MarkdownSetup;
}) {
  const [mode, setMode] = useState<"view" | "edit" | "confirm">("view");
  const note = commentNote(c.write);
  const back = () => setMode("view");
  const save = (body: string) => {
    back();
    if (body.trim() === "" || body === c.body) return;
    onProblem(c.node_id, null);
    onEdit(c, body).catch((e: Error) => onProblem(c.node_id, e.message));
  };
  const remove = () => {
    back();
    onProblem(c.node_id, null);
    onRemove(c).catch((e: Error) => onProblem(c.node_id, e.message));
  };
  return (
    <li className="comment" aria-label={`Comment by ${c.author_login}`}>
      <div className="comment-head">
        <Avatar assignee={{ login: c.author_login, avatar_url: c.author_avatar_url }} size={18} />
        <span className="comment-author">{c.author_login}</span>
        <Tooltip label={c.created_at}>
          {(trigger) => (
            <time className="secondary" dateTime={c.created_at} {...trigger}>
              {longDate(c.created_at)}
            </time>
          )}
        </Tooltip>
        {note !== null && (
          <Tooltip label={note.text}>
            {(trigger) => (
              <span className={`write-mark ${note.kind}`} role="img" aria-label={note.text} {...trigger} />
            )}
          </Tooltip>
        )}
        {own && mode === "view" && (
          <span className="comment-actions">
            <button type="button" className="comment-action" data-command="Edit comment"
                data-preview={c.body.slice(0, 64)} onClick={() => setMode("edit")}>
              Edit
            </button>
            <button type="button" className="comment-action" data-command="Delete comment"
                data-preview={c.body.slice(0, 64)} onClick={() => setMode("confirm")}>
              Delete
            </button>
          </span>
        )}
      </div>
      {mode === "edit" ? (
        <EditBox initial={c.body} onSave={save} onCancel={back} />
      ) : (
        c.body.trim() !== "" && (
          <div className="markdown comment-body">
            <Markdown {...markdown}>{c.body}</Markdown>
          </div>
        )
      )}
      {mode === "confirm" && <ConfirmDelete onDelete={remove} onCancel={back} />}
      {note !== null && note.text !== "Saving to GitHub…" && (
        <Line kind={note.kind} role={note.kind === "refused" ? "alert" : "status"}>
          {note.text}
        </Line>
      )}
      {problem !== null && (
        <Line kind="refused" role="alert">
          {problem}
        </Line>
      )}
    </li>
  );
});

/** A comment's body, edited in place: the box's keys save (`Ctrl+Enter`) and cancel (`Esc`). */
function EditBox({ initial, onSave, onCancel }: { initial: string; onSave: (body: string) => void; onCancel: () => void }) {
  const [text, setText] = useState(initial);
  const input = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    const action = boxAction(e);
    if (action === null) return;
    e.preventDefault();
    e.stopPropagation();
    if (action === "post") onSave(text);
    else onCancel();
  };
  return (
    <div className="comment-compose editing">
      <textarea
        ref={input}
        className="comment-input"
        aria-label="Edit comment"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKeyDown}
      />
      <div className="comment-compose-foot">
        <Keys action="save" />
        <button type="button" className="button tertiary" onClick={onCancel}>
          Cancel
        </button>
        <button type="button" className="button secondary" disabled={text.trim() === ""} onClick={() => onSave(text)}>
          Save
        </button>
      </div>
    </div>
  );
}

/** Asks before a delete; the focus starts on Delete, `Esc` cancels. */
function ConfirmDelete({ onDelete, onCancel }: { onDelete: () => void; onCancel: () => void }) {
  const confirm = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => confirm.current?.focus(), []);
  return (
    <div
      className="comment-confirm"
      role="group"
      aria-label="Delete this comment?"
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        onCancel();
      }}
    >
      <span>Delete this comment? GitHub keeps no copy.</span>
      <button type="button" className="button tertiary" onClick={onCancel}>
        Cancel
      </button>
      <button ref={confirm} type="button" className="button secondary danger" onClick={onDelete}>
        Delete
      </button>
    </div>
  );
}

/**
 * The comment box under the comments (the kit's comment subsection, `113:6259`): plain Markdown
 * text. `R` from the detail focuses it, `Ctrl+Enter` (`Cmd+Enter` on macOS) posts and `Esc`
 * leaves, keeping the text. The text is the issue's draft: kept in `state.db` as it is typed, so
 * it survives closing the detail and restarting. A post GitHub refuses comes back in front of it.
 */
function CommentBox({
  issue,
  comments,
  writes,
  onLeave,
}: {
  issue: IssueView;
  comments: readonly Comment[];
  writes: CommentWrites;
  onLeave: () => void;
}) {
  const [text, setTextState] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const current = useRef("");
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  // The last draft save sent: a post waits for it, so the save cannot land after the post
  // cleared the draft.
  const saving = useRef<Promise<unknown>>(Promise.resolve());
  // Refused posts whose text is in the box (or was in the draft when it opened).
  const seen = useRef<Set<string> | null>(null);
  seen.current ??= new Set(comments.filter(isRefusedPost).map((c) => c.node_id));
  const issueId = issue.node_id;

  const setText = useCallback((value: string) => {
    current.current = value;
    setTextState(value);
  }, []);
  const save = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    const body = current.current;
    saving.current = saving.current.then(() => commands.setCommentDraft(issueId, body)).catch(() => {});
  }, [issueId]);
  const saveSoon = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(save, DRAFT_SAVE_MS);
  }, [save]);

  // The draft left from before, unless something was typed already.
  useEffect(() => {
    let live = true;
    commands.commentDraft(issueId).then(
      (draft) => {
        if (live && current.current === "" && draft !== "") setText(draft);
      },
      () => {},
    );
    return () => {
      live = false;
      // Closing the detail keeps what was typed.
      if (timer.current !== null) save();
    };
  }, [issueId, save, setText]);

  // A post GitHub refused: its text comes back in front of the box's, with the reason.
  useEffect(() => {
    const seenNow = seen.current;
    if (seenNow === null) return;
    const refused = newRefusals(comments, seenNow);
    if (refused.length === 0) return;
    let next = current.current;
    for (const c of refused) {
      seenNow.add(c.node_id);
      next = mergeRefused(c.body, next);
    }
    setText(next);
    const last = refused.at(-1)?.write;
    setProblem(`GitHub refused the comment: ${last?.state === "Rejected" ? last.reason : ""}`);
  }, [comments, setText]);

  const post = () => {
    const body = current.current;
    if (body.trim() === "") return;
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    setText("");
    setProblem(null);
    writes.post(issue, body, saving.current).catch((e: Error) => {
      // Nothing was queued: the text goes back, and stays in the draft.
      setText(mergeRefused(body, current.current));
      setProblem(e.message);
      save();
    });
  };
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    const action = boxAction(e);
    if (action === null) return;
    e.preventDefault();
    e.stopPropagation();
    if (action === "post") post();
    else {
      if (timer.current !== null) save();
      onLeave();
    }
  };

  return (
    <div className="comment-box">
      <Avatar assignee={{ login: writes.viewer ?? "", avatar_url: writes.viewerAvatar }} size={24} />
      <div className="comment-box-main">
        <div className="comment-compose">
          <textarea
            className="comment-input"
            aria-label="Comment"
            aria-keyshortcuts="R"
            placeholder="Leave a comment..."
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              saveSoon();
            }}
            onKeyDown={onKeyDown}
          />
          <div className="comment-compose-foot">
            <Keys action="comment" />
            <button type="button" className="button secondary" disabled={text.trim() === ""} onClick={post}>
              Comment
            </button>
          </div>
        </div>
        {problem !== null && (
          <Line kind="refused" role="alert">
            {problem}
          </Line>
        )}
      </div>
    </div>
  );
}

function Keys({ action }: { action: string }) {
  return (
    <span className="comment-keys secondary">
      <kbd className="key">{MODIFIER}</kbd>
      <kbd className="key">Enter</kbd> {action} <kbd className="key">Esc</kbd> {action === "comment" ? "leave" : "cancel"}
    </span>
  );
}

function Line({ kind, role, children }: { kind: "sending" | "refused"; role: "alert" | "status"; children: ReactNode }) {
  return (
    <p className={`comment-note ${kind}`} role={role}>
      {children}
    </p>
  );
}
