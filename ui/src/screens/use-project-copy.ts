// The state of the dialog that copies planning from a GitHub Project (ADR-0012): the steps
// (permission, picking, what it would do, done), the questions asked of the engine and the focus
// that goes back to where the person was. The rules and words are in `project-copy.ts`.

import { useRef, useState } from "react";
import {
  commands,
  events,
  type CopyableProjectView,
  type DeviceCodeView,
  type PlanningCopyPlanView,
} from "../ipc/bindings.ts";
import { useEvent } from "../ipc/use-event.ts";
import { parseRefusal } from "./project-editor.ts";
import {
  initialPicks,
  pointed,
  rememberUnmatched,
  toggled,
  choicesOf,
  type Kind,
  type Picks,
  type Unmatched,
} from "./project-copy.ts";

export type CopyStep =
  | { name: "loading" }
  | { name: "failed"; message: string }
  /** `problem`: why the last ask for the permission ended without it. */
  | { name: "permission"; problem: string | null }
  | { name: "code"; code: DeviceCodeView }
  | { name: "pick"; projects: CopyableProjectView[] }
  | { name: "done"; issues: number };

/** What the engine answered to the last question, and whether it is still the current one. */
export interface Preview {
  plan: PlanningCopyPlanView;
  /** False while a newer question is out: the numbers are the old ones. */
  current: boolean;
}

export function useProjectCopy() {
  const [open, setOpen] = useState(false);
  const [step, setStep] = useState<CopyStep>({ name: "loading" });
  const [picked, setPicked] = useState<string | null>(null);
  const [picks, setPicks] = useState<Picks>(initialPicks);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [unmatched, setUnmatched] = useState<Unmatched[]>([]);
  // Why the preview or the copy was refused, for the dialog to say.
  const [problem, setProblem] = useState<string | null>(null);
  const [copying, setCopying] = useState(false);
  // The last question failed: the numbers on screen are old, and only asking again helps.
  const [readFailed, setReadFailed] = useState(false);
  // Where the focus returns when the dialog closes.
  const opener = useRef<HTMLElement | null>(null);
  // The question that counts: an answer to an older one is dropped.
  const question = useRef(0);
  // Projects read again in this opening: what the engine holds may be from yesterday.
  const read = useRef(new Set<string>());
  const sending = useRef(false);
  // The opening that counts: closing ends it, so an answer to an older one changes nothing.
  const opening = useRef(0);
  /** Wraps an answer's handler so that it only runs while the opening that asked is still on. */
  const stillOpen = <T,>(then: (value: T) => void) => {
    const mine = opening.current;
    return (value: T) => {
      if (mine === opening.current) then(value);
    };
  };

  const load = () => {
    setStep({ name: "loading" });
    commands.copyableProjects().then(
      stillOpen((found) => {
        if (found.needs_permission) setStep({ name: "permission", problem: null });
        else {
          setStep({ name: "pick", projects: found.projects });
          const only = found.projects.length === 1 ? found.projects[0] : undefined;
          if (only !== undefined) choose(only.id, initialPicks());
        }
      }),
      stillOpen((e: unknown) => setStep({ name: "failed", message: parseRefusal(e).message })),
    );
  };

  /** Asks what copying `id` with `with_` would do. */
  const ask = (id: string, with_: Picks) => {
    const mine = ++question.current;
    const refresh = !read.current.has(id);
    read.current.add(id);
    setProblem(null);
    setReadFailed(false);
    setPreview((p) => (p === null ? null : { ...p, current: false }));
    commands.previewPlanningCopy(id, choicesOf(with_), refresh).then(
      (plan) => {
        if (mine !== question.current) return;
        setPreview({ plan, current: true });
        setUnmatched((known) => rememberUnmatched(known, plan));
      },
      (e: unknown) => {
        if (mine !== question.current) return;
        // Asked again, it reads again.
        read.current.delete(id);
        const refusal = parseRefusal(e);
        if (refusal.code === "needs-permission") setStep({ name: "permission", problem: null });
        else {
          setReadFailed(true);
          setProblem(refusal.message);
        }
      },
    );
  };

  const choose = (id: string, with_: Picks) => {
    setPicked(id);
    setPreview(null);
    setUnmatched([]);
    ask(id, with_);
  };

  const show = () => {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    question.current++;
    read.current = new Set();
    sending.current = false;
    setPicked(null);
    setPicks(initialPicks());
    setPreview(null);
    setUnmatched([]);
    setProblem(null);
    setReadFailed(false);
    setCopying(false);
    setOpen(true);
    load();
  };

  const hide = () => {
    // A request for the permission still waiting stops with the dialog.
    if (step.name === "code") void commands.cancelProjectAccess().catch(() => {});
    question.current++;
    opening.current++;
    setOpen(false);
    const back = opener.current;
    opener.current = null;
    requestAnimationFrame(() => back?.isConnected === true && back.focus());
  };

  // GitHub's answer to the permission: said by `authChanged`, with the problem when there is one.
  useEvent(events.authChanged, (auth) => {
    if (!open || step.name !== "code") return;
    if (auth.problem != null) setStep({ name: "permission", problem: auth.problem });
    else load();
  });

  const change = (next: Picks) => {
    setPicks(next);
    if (picked !== null) ask(picked, next);
  };

  return {
    open,
    step,
    picked,
    picks,
    preview,
    unmatched,
    problem,
    readFailed,
    copying,
    show,
    hide,
    choose: (id: string) => choose(id, picks),
    /** Starts the device flow for the permission. */
    allow: () => {
      setStep({ name: "permission", problem: null });
      const mine = opening.current;
      commands.allowProjectAccess().then(
        (code) => {
          if (mine === opening.current) setStep({ name: "code", code });
          // Closed before the code came: nobody will see it, so stop waiting for GitHub.
          else void commands.cancelProjectAccess().catch(() => {});
        },
        stillOpen((e: unknown) => setStep({ name: "permission", problem: parseRefusal(e).message })),
      );
    },
    toggle: (kind: Kind) => change(toggled(picks, kind)),
    point: (optionId: string, native: string | null) => change(pointed(picks, optionId, native)),
    /** Asks again, reading the Project again. */
    retry: () => {
      if (picked === null) return load();
      read.current.delete(picked);
      ask(picked, picks);
    },
    copy: () => {
      if (picked === null || sending.current) return;
      sending.current = true;
      setCopying(true);
      setProblem(null);
      commands.copyPlanning(picked, choicesOf(picks)).then(
        stillOpen((issues) => {
          sending.current = false;
          setCopying(false);
          setStep({ name: "done", issues });
        }),
        stillOpen((e: unknown) => {
          sending.current = false;
          setCopying(false);
          const refusal = parseRefusal(e);
          if (refusal.code === "needs-permission") setStep({ name: "permission", problem: null });
          else setProblem(refusal.message);
        }),
      );
    },
  };
}

export type ProjectCopy = ReturnType<typeof useProjectCopy>;
