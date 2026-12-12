import type { CommentWriteView, IssueView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { Comment, Store } from "../store/store.ts";

// Writing comments in the issue detail (milestone 3): post, edit and delete, optimistic like
// every write (ADR-0005). Pure: the comment box and the comments only render what these return.

/** The id a post carries until GitHub gives it one; the engine keeps the same. */
export const LOCAL_PREFIX = "pending:";

export function newLocalId(uuid: () => string = () => crypto.randomUUID()): string {
  return `${LOCAL_PREFIX}${uuid()}`;
}

/** A post not confirmed by GitHub yet: it has no id GitHub knows, so it cannot be edited. */
export function isLocal(comment: Pick<Comment, "node_id">): boolean {
  return comment.node_id.startsWith(LOCAL_PREFIX);
}

/** Who writes: the signed-in user's login and avatar. */
export interface Author {
  login: string;
  avatarUrl: string;
}

/**
 * The store as it is once the post is made: the comment shows at the end of the issue's list,
 * with the viewer as author and a pending mark, before the engine answers (ADR-0005 point 1).
 */
export function withPosted(
  store: Store,
  issue: Pick<IssueView, "repo" | "number">,
  localId: string,
  body: string,
  author: Author,
  now: Date,
): Store {
  const at = now.toISOString();
  const posted: Comment = {
    node_id: localId,
    repo: issue.repo,
    issue_number: issue.number,
    author_login: author.login,
    author_avatar_url: author.avatarUrl,
    body,
    created_at: at,
    updated_at: at,
    write: { state: "Pending" },
  };
  const comments = new Map(store.comments);
  comments.set(localId, posted);
  return { ...store, comments };
}

/** The store with the comment's new body shown and a pending mark. */
export function withEdited(store: Store, commentId: string, body: string): Store {
  const comment = store.comments.get(commentId);
  if (comment === undefined) return store;
  const comments = new Map(store.comments);
  comments.set(commentId, { ...comment, body, write: { state: "Pending" } });
  return { ...store, comments };
}

/** The store without the comment. */
export function withDeleted(store: Store, commentId: string): Store {
  if (!store.comments.has(commentId)) return store;
  const comments = new Map(store.comments);
  comments.delete(commentId);
  return { ...store, comments };
}

/** What the list shows: a refused post leaves it, since its text is back in the box. */
export function shownComments(comments: readonly Comment[]): readonly Comment[] {
  return comments.some(isRefusedPost) ? comments.filter((c) => !isRefusedPost(c)) : comments;
}

export function isRefusedPost(comment: Comment): boolean {
  return isLocal(comment) && comment.write?.state === "Rejected";
}

/** The viewer's own comments can be edited and deleted, once GitHub has them. */
export function canChange(comment: Comment, viewer: string | null): boolean {
  return viewer !== null && comment.author_login === viewer && !isLocal(comment);
}

/** The avatar GitHub gave `login` on any comment the store holds; empty when none. */
export function avatarOf(store: Store, login: string | null): string {
  if (login === null) return "";
  for (const c of store.comments.values()) {
    if (c.author_login === login && c.author_avatar_url !== "") return c.author_avatar_url;
  }
  return "";
}

/** A refused text in front of what was typed since, as the engine keeps it in the draft. */
export function mergeRefused(refused: string, typed: string): string {
  return typed.trim() === "" ? refused : `${refused}\n\n${typed}`;
}

/** What a comment says about its write: the mark, and a line when there is more to say. */
export interface CommentNote {
  /** `sending`: not confirmed yet; `refused`: GitHub said no, GitHub's comment shows again. */
  kind: "sending" | "refused";
  text: string;
}

export function commentNote(write: CommentWriteView | null | undefined): CommentNote | null {
  switch (write?.state) {
    case undefined:
      return null;
    case "Pending":
      return { kind: "sending", text: "Saving to GitHub…" };
    case "Unconfirmed":
      return { kind: "sending", text: "Sent; GitHub has not answered, checking whether it got it…" };
    case "Retrying":
      return { kind: "sending", text: `Not saved yet, trying again: ${write.error}` };
    case "Rejected":
      return { kind: "refused", text: `GitHub refused the change: ${write.reason}` };
  }
}

/** What a key press does in the comment box or an edit: post (or save), leave, or nothing. */
export type BoxAction = "post" | "leave";

/** `Ctrl+Enter` (`Cmd+Enter` on macOS) posts; `Esc` leaves. Any other key types. */
export function boxAction(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean }): BoxAction | null {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.altKey) return "post";
  if (e.key === "Escape" && !e.ctrlKey && !e.metaKey && !e.altKey) return "leave";
  return null;
}

/** The modifier people press with Enter: `⌘` on macOS, `Ctrl` elsewhere. */
export function modifierLabel(platform: string): string {
  return /mac|iphone|ipad/i.test(platform) ? "⌘" : "Ctrl";
}

/**
 * The refused posts the box has not taken back yet: their text goes back in front of the box's
 * text. `seen` holds the ids already taken back (or already in the draft when the box opened).
 */
export function newRefusals(comments: readonly Comment[], seen: ReadonlySet<string>): Comment[] {
  return comments.filter((c) => isRefusedPost(c) && !seen.has(c.node_id));
}

export interface CommentWriteStore {
  edit: (change: (store: Store) => Store) => () => void;
  refresh: (entity: "Comments", ids: string[]) => void;
}

/**
 * Applies an optimistic comment change, sends it to the engine, and reconciles:
 * - `true` (or non-false): releases the overlay; the engine's `changed` event brings the canonical copy.
 * - `false` (no-op — the engine already holds that state): releases the overlay BEFORE refreshing so
 *   the refresh does not replay the optimistic Pending overlay over the canonical copy.
 * - rejected: releases the overlay, refreshes, and rethrows with a readable message.
 */
export async function runCommentWrite(
  store: CommentWriteStore,
  change: (store: Store) => Store,
  id: string,
  send: () => Promise<unknown>,
): Promise<void> {
  const engineHasIt = store.edit(change);
  try {
    const queued = await send();
    engineHasIt();
    if (queued === false) store.refresh("Comments", [id]);
  } catch (e: unknown) {
    engineHasIt();
    store.refresh("Comments", [id]);
    throw new Error(problemText(e), { cause: e });
  }
}
