import { useCallback, useEffect, useMemo, useState } from "react";
import { commands, type IssueView } from "../ipc/bindings.ts";
import type { Comment } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { avatarOf, newLocalId, runCommentWrite, withDeleted, withEdited, withPosted } from "./comment-write.ts";

/** Post, edit and delete comments, shown at once (ADR-0005), and who the viewer is. */
export interface CommentWrites {
  /** The signed-in user's login; `null` until the engine said. */
  viewer: string | null;
  /** The viewer's avatar, from a comment of theirs; empty when none is loaded. */
  viewerAvatar: string;
  /**
   * Posts `body` on `issue`, shown at once; the command goes once `after` settled (the box's
   * last draft save). Rejects, with the reason, when nothing was queued.
   */
  post: (issue: IssueView, body: string, after?: Promise<unknown>) => Promise<void>;
  /** Replaces the body of one of the viewer's comments. Rejects when nothing was queued. */
  edit: (comment: Comment, body: string) => Promise<void>;
  /** Deletes one of the viewer's comments. Rejects when nothing was queued. */
  remove: (comment: Comment) => Promise<void>;
}

export function useCommentWrites(handle: StoreHandle): CommentWrites {
  const { store, loaded, edit: editStore, refresh } = handle;
  const [viewer, setViewer] = useState<string | null>(null);

  // Asked once the store is there (signed in); the engine keeps it after the first time.
  useEffect(() => {
    if (!loaded || viewer !== null) return;
    let live = true;
    commands.viewer().then(
      (login) => live && setViewer(login),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [loaded, viewer]);

  const viewerAvatar = useMemo(() => avatarOf(store, viewer), [store, viewer]);

  const write = useCallback(
    (change: Parameters<StoreHandle["edit"]>[0], id: string, send: () => Promise<unknown>) =>
      runCommentWrite({ edit: editStore, refresh }, change, id, send),
    [editStore, refresh],
  );

  const post = useCallback(
    (issue: IssueView, body: string, after: Promise<unknown> = Promise.resolve()) => {
      const localId = newLocalId();
      const author = { login: viewer ?? "you", avatarUrl: viewerAvatar };
      return write(
        (s) => withPosted(s, issue, localId, body, author, new Date()),
        localId,
        () => after.then(() => commands.postComment(issue.node_id, localId, body)),
      );
    },
    [viewer, viewerAvatar, write],
  );

  const edit = useCallback(
    (comment: Comment, body: string) =>
      write(
        (s) => withEdited(s, comment.node_id, body),
        comment.node_id,
        () => commands.editComment(comment.node_id, body),
      ),
    [write],
  );

  const remove = useCallback(
    (comment: Comment) =>
      write(
        (s) => withDeleted(s, comment.node_id),
        comment.node_id,
        () => commands.deleteComment(comment.node_id),
      ),
    [write],
  );

  return { viewer, viewerAvatar, post, edit, remove };
}
