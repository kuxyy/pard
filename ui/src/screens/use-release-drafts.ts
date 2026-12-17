import { useCallback, useEffect, useRef, useState } from "react";
import { commands, events, type LocalReleaseDraftView_Serialize } from "../ipc/bindings.ts";
import { problemText, useEvent } from "../ipc/use-event.ts";
import { keptDraft, type DraftFormState } from "./releases.ts";

const NONE: readonly LocalReleaseDraftView_Serialize[] = [];

/**
 * The release drafts pard keeps for `repo`: the list, and the two ways it changes. Every edit is
 * kept as it is typed, one after the other, so the last one typed is the one on disk.
 */
export function useReleaseDrafts(repo: string) {
  const [loaded, setLoaded] = useState({ repo, drafts: NONE });
  // The last edit `state.db` did not keep: it is still in the form, but would not survive a restart.
  const [problem, setProblem] = useState<string | null>(null);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const lastSave = useRef(0);
  const lastLoad = useRef(0);

  const load = useCallback(() => {
    if (repo === "") return;
    const asked = ++lastLoad.current;
    void commands.localReleaseDrafts(repo).then(
      (drafts) => {
        if (asked === lastLoad.current) setLoaded({ repo, drafts });
      },
      () => {},
    );
  }, [repo]);
  useEffect(load, [load]);
  // A send that GitHub took or refused, and a discard, change what is left in pard.
  useEvent(events.changed, (ev) => {
    if (ev.entity === "Releases") load();
  });

  const keep = useCallback(
    (form: DraftFormState) => {
      const save = ++lastSave.current;
      queue.current = queue.current
        .then(() => commands.saveLocalReleaseDraft(keptDraft(form)))
        .then(
          () => {
            if (save === lastSave.current) setProblem(null);
            load();
          },
          (e: unknown) => {
            if (save === lastSave.current) setProblem(problemText(e));
          },
        );
    },
    [load],
  );

  /** Drops what pard keeps under `draftId`, after any edit still being kept. Rejects when it stays. */
  const discard = useCallback(
    async (draftId: string) => {
      await queue.current;
      await commands.discardReleaseDraft(repo, draftId);
      load();
    },
    [repo, load],
  );

  const forgetProblem = useCallback(() => setProblem(null), []);
  return { drafts: loaded.repo === repo ? loaded.drafts : NONE, keep, discard, problem, forgetProblem };
}
