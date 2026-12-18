import { commands } from "../ipc/bindings.ts";

/**
 * The one place the UI asks the engine to revalidate a detail (architecture rule 14, enforced by
 * `pard/detail-requests`). A detail the person can open is already in memory, so a screen reads it
 * from the cache first and calls this only for a detail that is not fresh: the request never
 * stands between the click and the first frame.
 */
export type DetailTarget =
  | { kind: "pr"; prId: string; force: boolean }
  | { kind: "run"; repo: string; runId: string; attempt: number };

export function requestDetail(target: DetailTarget): Promise<unknown> {
  switch (target.kind) {
    case "pr":
      return commands.requestPrDetailAll(target.prId, target.force);
    case "run":
      return commands.actionsRequestRunDetail(target.repo, target.runId, target.attempt);
  }
}
