import "./ProjectCopy.css";
import { useId, useLayoutEffect, useRef, type KeyboardEvent } from "react";
import { pressed } from "../shortcuts/registry.ts";
import { DialogShell, trapTab } from "./DialogShell.tsx";
import {
  copyLabel,
  COPY_TITLE,
  doneText,
  kindLines,
  LOOKING,
  LEAVE_OUT,
  NO_PROJECTS,
  NOTHING_TO_COPY,
  PERMISSION_TEXT,
  READING_PROJECT,
  STAYS_AS_IT_IS,
  statusChoices,
  statusLabel,
  stayOut,
  UNMATCHED_TITLE,
} from "./project-copy.ts";
import { Select } from "./Select.tsx";
import { DeviceCode } from "./SignIn.tsx";
import type { RepoPlanning } from "../store/store.ts";
import type { ProjectCopy } from "./use-project-copy.ts";

interface Props {
  copy: ProjectCopy;
  /** What the chosen repositories offer, for the statuses an unmatched one can go to. */
  planning: readonly RepoPlanning[];
  onOpenSources: () => void;
}

/**
 * "Copy from a GitHub Project": a thing a person does once, so one dialog in plain words
 * (ADR-0012): the permission, the Project, what copying would do and what stays out, then done.
 */
export function ProjectCopyDialog({ copy, planning, onOpenSources }: Props) {
  const { step } = copy;
  const titleId = useId();
  const root = useRef<HTMLElement>(null);

  const projectCount = step.name === "pick" ? step.projects.length : 0;
  const read = copy.preview !== null;
  // The first control of each step; Cancel until there is one, so Esc works from the start.
  useLayoutEffect(() => {
    const dialog = root.current;
    const first = dialog?.querySelector<HTMLElement>("[data-first], button.project-copy-select");
    (first ?? dialog?.querySelector<HTMLElement>("[data-cancel]"))?.focus();
  }, [step.name, projectCount, read]);
  // "Try again" goes away when pressed, and the focus with it: bring it back, so Esc still works.
  useLayoutEffect(() => {
    if (document.activeElement === document.body) root.current?.querySelector<HTMLElement>("[data-cancel]")?.focus();
  });

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    if (pressed(e, "dialog.cancel")) {
      e.preventDefault();
      e.stopPropagation();
      copy.hide();
    } else if (pressed(e, "dialog.next", "dialog.previous")) {
      trapTab(e, root.current);
    }
  };

  const done = step.name === "done";
  return (
    <DialogShell titleId={titleId} className="project-copy" rootRef={root} onKeyDown={onKeyDown}>
      <h2 id={titleId} className="project-copy-title">
        {COPY_TITLE}
      </h2>
      {step.name === "loading" && <p className="secondary project-copy-note">{LOOKING}</p>}
      {step.name === "failed" && (
        <p className="problem project-copy-note" role="alert">
          {step.message}
        </p>
      )}
      {step.name === "permission" && (
        <>
          <p className="project-copy-note">{PERMISSION_TEXT}</p>
          {step.problem !== null && (
            <p className="problem project-copy-note" role="alert">
              {step.problem}
            </p>
          )}
        </>
      )}
      {step.name === "code" && <DeviceCode code={step.code} />}
      {step.name === "pick" && <Pick copy={copy} planning={planning} onOpenSources={onOpenSources} />}
      {done && <p className="project-copy-note">{doneText(step.issues)}</p>}

      <div className="editor-actions">
        <span className="spacer" />
        {done ? (
          <button type="button" className="button primary" data-first onClick={copy.hide}>
            Close
          </button>
        ) : (
          <>
            <button type="button" className="button tertiary" data-cancel onClick={copy.hide}>
              Cancel
            </button>
            <Primary copy={copy} />
          </>
        )}
      </div>
    </DialogShell>
  );
}

function Primary({ copy }: { copy: ProjectCopy }) {
  const { step } = copy;
  if (step.name === "permission") {
    return (
      <button type="button" className="button primary" data-first onClick={copy.allow}>
        Allow on GitHub
      </button>
    );
  }
  if (step.name === "failed") {
    return (
      <button type="button" className="button primary" data-first onClick={copy.retry}>
        Try again
      </button>
    );
  }
  if (step.name !== "pick" || step.projects.length === 0) return null;
  const issues = copy.preview?.plan.issues_changed ?? null;
  return (
    <button
      type="button"
      className="button primary"
      disabled={issues === 0 || issues === null || copy.preview?.current !== true}
      // Not `disabled` while it copies: the focus would be lost, and Esc with it.
      aria-disabled={copy.copying || undefined}
      aria-busy={copy.copying || undefined}
      onClick={copy.copy}
    >
      {copyLabel(issues)}
    </button>
  );
}

function Pick({ copy, planning, onOpenSources }: Props) {
  if (copy.step.name !== "pick") return null;
  const { projects } = copy.step;
  if (projects.length === 0) {
    return <p className="secondary project-copy-note">{NO_PROJECTS}</p>;
  }
  const { preview, picks, problem } = copy;
  const only = projects.length === 1 ? projects[0] : undefined;
  const lines = preview === null ? [] : kindLines(preview.plan, picks);
  const out = preview === null ? null : stayOut(preview.plan.left_out);
  const native = statusChoices(planning);
  const aged = preview !== null && !preview.current;
  return (
    <>
      {only !== undefined ? (
        <p className="project-copy-project">
          {only.title} <span className="secondary">{only.owner}</span>
        </p>
      ) : (
        <Select
          className="field project-copy-select"
          aria-label="GitHub Project"
          value={copy.picked ?? ""}
          onChange={copy.choose}
          options={[
            ...(copy.picked === null ? [{ value: "", label: "Choose a Project" }] : []),
            ...projects.map((p) => ({ value: p.id, label: `${p.title} · ${p.owner}` })),
          ]}
        />
      )}
      {problem !== null && (
        <p className="problem project-copy-note" role="alert">
          {problem}
        </p>
      )}
      {copy.readFailed && (
        <button type="button" className="button secondary project-copy-retry" onClick={copy.retry}>
          Try again
        </button>
      )}
      {copy.picked !== null && preview === null && problem === null && (
        <p className="secondary project-copy-note" role="status">
          {READING_PROJECT}
        </p>
      )}
      {preview !== null && out !== null && (
        <div className="project-copy-plan" data-aged={aged || undefined}>
          <ul className="project-copy-kinds">
            {lines.map((line, at) => {
              const label = `${line.label}${line.from !== null ? ` from “${line.from}”` : ""}`;
              return (
                <li key={line.kind} className="project-copy-kind" data-state={line.state}>
                  <label>
                    <input
                      type="checkbox"
                      className="checkbox"
                      checked={line.state === "on"}
                      aria-disabled={line.state === "empty" || undefined}
                      data-first={only !== undefined && at === 0 ? true : undefined}
                      onChange={() => line.state !== "empty" && copy.toggle(line.kind)}
                    />
                    <span className="project-copy-label">{label}</span>
                  </label>
                  <span className="secondary project-copy-count">
                    {line.state === "empty" ? NOTHING_TO_COPY : line.state === "on" ? line.count : ""}
                  </span>
                </li>
              );
            })}
          </ul>
          {picks.kinds.status && copy.unmatched.length > 0 && (
            <section className="project-copy-unmatched" aria-label={UNMATCHED_TITLE}>
              <h3 className="project-copy-heading">{UNMATCHED_TITLE}</h3>
              {copy.unmatched.map((u) => (
                <div key={u.id} className="project-copy-status">
                  <span>{statusLabel(u)}</span>
                  <Select
                    className="field project-copy-native"
                    aria-label={`Where “${u.name}” goes`}
                    value={picks.statuses[u.id] ?? ""}
                    onChange={(value) => copy.point(u.id, value === "" ? null : value)}
                    options={[{ value: "", label: LEAVE_OUT }, ...native.map((n) => ({ value: n, label: n }))]}
                  />
                </div>
              ))}
            </section>
          )}
          <StaysOut out={out} onOpenSources={onOpenSources} />
          <p className="secondary project-copy-note">{STAYS_AS_IT_IS}</p>
        </div>
      )}
    </>
  );
}

function StaysOut({ out, onOpenSources }: { out: ReturnType<typeof stayOut>; onOpenSources: () => void }) {
  if (out.total === 0) return null;
  return (
    <details className="project-copy-out">
      <summary>
        What stays out <span className="secondary">{out.total}</span>
      </summary>
      <ul>
        {out.lines.map((l) => (
          <li key={l.text}>
            <span>{l.text}</span>
            <span className="secondary">{l.count}</span>
          </li>
        ))}
      </ul>
      {out.more > 0 && <p className="secondary">{`and ${out.more} more`}</p>}
      {out.opensSources && (
        <button type="button" className="button tertiary" onClick={onOpenSources}>
          Open Sources
        </button>
      )}
    </details>
  );
}
