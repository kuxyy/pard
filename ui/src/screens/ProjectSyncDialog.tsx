import "./ProjectSync.css";
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { commands, type SyncTargetView } from "../ipc/bindings.ts";
import { pressed } from "../shortcuts/registry.ts";
import type { ProjectSync } from "../store/store.ts";
import { DialogShell, trapTab } from "./DialogShell.tsx";
import { parseRefusal } from "./project-editor.ts";
import {
  createdName,
  matchingRepos,
  OFF_INTRO,
  refusalFor,
  repoUrl,
  reposOffered,
  showRepoSearch,
  stateLine,
  SYNC_TITLE,
  targetOf,
  TURN_OFF_NOTE,
  type SyncChoice,
} from "./project-sync.ts";
import { Select } from "./Select.tsx";

interface Props {
  sync: ProjectSync;
  /** The signed-in account, for the name a new repository would have. */
  login: string | null;
  onEnable: (target: SyncTargetView) => Promise<void>;
  onDisable: () => Promise<void>;
  /** Reads again how the sync stands, so "checked … ago" is true. */
  onLook: () => void;
  /** The same as Sync now. */
  onTryAgain: () => void;
  onClose: () => void;
}

type Repos = { state: "loading" } | { state: "failed" } | { state: "ready"; repos: string[] };

/**
 * "Projects on every computer": turns the sync of the pard projects on, in a private repository
 * the user's account owns, and says how it stands. The engine's refusals show under the choice
 * they are about, and what was picked stays.
 */
export function ProjectSyncDialog({ sync, login, onEnable, onDisable, onLook, onTryAgain, onClose }: Props) {
  const on = sync.status.state !== "off";
  const titleId = useId();
  const root = useRef<HTMLElement>(null);
  const sending = useRef(false);
  const [choice, setChoice] = useState<SyncChoice>({ kind: "create" });
  const [refusal, setRefusal] = useState<{ code: string; message: string; choice: SyncChoice["kind"] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [query, setQuery] = useState("");
  const now = useLook(on, onLook);
  const repos = useRepos(!on);

  // The first control, or the primary action once it is on.
  useLayoutEffect(() => {
    root.current?.querySelector<HTMLElement>(on ? ".project-sync-close" : 'input[type="radio"]:checked')?.focus();
    // Only when the dialog opens, and when the sync turns on or off under it.
  }, [on]);

  const submit = () => {
    const target = targetOf(choice);
    if (sending.current || target === null) return;
    sending.current = true;
    setBusy(true);
    setRefusal(null);
    onEnable(target).then(
      () => {
        sending.current = false;
        setBusy(false);
      },
      (error: unknown) => {
        sending.current = false;
        setBusy(false);
        setRefusal({ ...parseRefusal(error), choice: choice.kind });
      },
    );
  };
  const turnOff = () => {
    if (sending.current) return;
    sending.current = true;
    setBusy(true);
    onDisable().then(
      () => {
        sending.current = false;
        setBusy(false);
      },
      (error: unknown) => {
        sending.current = false;
        setBusy(false);
        setRefusal({ ...parseRefusal(error), choice: choice.kind });
      },
    );
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    if (pressed(e, "dialog.cancel")) {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (pressed(e, "dialog.next", "dialog.previous")) {
      trapTab(e, root.current);
    } else if (!on && pressed(e, "dialog.confirm") && (e.target as HTMLElement).tagName === "INPUT") {
      e.preventDefault();
      e.stopPropagation();
      submit();
    }
  };

  const picked = choice.kind === "existing" ? choice.repo : null;
  const offered = repos.state === "ready" ? repos.repos : [];
  const shown = matchingRepos(offered, query, picked);
  const line = stateLine(sync, now);
  const pickRefusal = (kind: SyncChoice["kind"]) => refusalFor(refusal, kind, "pick");
  const footRefusal = refusal === null ? null : refusalFor(refusal, refusal.choice, "foot");
  const noneOfMine = repos.state === "ready" && offered.length === 0;

  return (
    <DialogShell titleId={titleId} className="project-sync" rootRef={root} onKeyDown={onKeyDown}>
      <h2 id={titleId} className="project-sync-title">
        {SYNC_TITLE}
      </h2>

      {on ? (
        <>
          <p className="project-sync-repo">
            Saved in{" "}
            <a
              className="link"
              href={repoUrl(sync.repo ?? "")}
              onClick={(e) => {
                e.preventDefault();
                void commands.openOnGithub(repoUrl(sync.repo ?? "")).catch(() => {});
              }}
            >
              {sync.repo}
            </a>
          </p>
          {line !== null && (
            <div className="project-sync-state" role="status" aria-live="polite">
              <p className={line.problem ? "problem" : "secondary"}>{line.text}</p>
              {line.problem && (
                <button type="button" className="button secondary project-sync-retry" onClick={onTryAgain}>
                  Try again
                </button>
              )}
            </div>
          )}
          {footRefusal !== null && (
            <p className="problem project-sync-error" role="alert">
              {footRefusal}
            </p>
          )}
          <p className="secondary project-sync-note">{TURN_OFF_NOTE}</p>
          <div className="editor-actions">
            <span className="spacer" />
            <button type="button" className="button secondary" disabled={busy} onClick={turnOff}>
              Turn off
            </button>
            <button type="button" className="button primary project-sync-close" onClick={onClose}>
              Close
            </button>
          </div>
        </>
      ) : (
        <>
          <p className="secondary project-sync-intro">{OFF_INTRO}</p>
          <div role="radiogroup" aria-label="Where to keep them" className="project-sync-choices">
            <div className="project-sync-choice">
              <label className="project-sync-option">
                <input
                  type="radio"
                  name={`${titleId}-where`}
                  className="project-sync-radio"
                  checked={choice.kind === "create"}
                  onChange={() => {
                    setRefusal(null);
                    setChoice({ kind: "create" });
                  }}
                />
                <span>Create a private repository</span>
              </label>
              <p className="secondary project-sync-sub">{createdName(login)}</p>
              {pickRefusal("create") !== null && (
                <p className="problem project-sync-error" role="alert">
                  {pickRefusal("create")}
                </p>
              )}
            </div>
            <div className="project-sync-choice">
              <label className="project-sync-option">
                <input
                  type="radio"
                  name={`${titleId}-where`}
                  className="project-sync-radio"
                  checked={choice.kind === "existing"}
                  onChange={() => {
                    setRefusal(null);
                    setChoice({ kind: "existing", repo: picked });
                  }}
                />
                <span>Use one of mine</span>
              </label>
              {choice.kind === "existing" && (
                <>
                  {/* eslint-disable-next-line pard/empty-state -- an inline note under a field, not a screen */}
                  {repos.state === "loading" && <p className="secondary project-sync-sub">Loading your repositories…</p>}
                  {repos.state === "failed" && (
                    <p className="problem project-sync-error" role="alert">
                      Your repositories could not be loaded.
                    </p>
                  )}
                  {noneOfMine && (
                    // eslint-disable-next-line pard/empty-state -- an inline note under a field, not a screen
                    <p className="secondary project-sync-sub">No private repository you can write to.</p>
                  )}
                  {offered.length > 0 && (
                    <>
                      {showRepoSearch(offered) && (
                        <input
                          className="field project-sync-search"
                          type="search"
                          aria-label="Search repositories"
                          placeholder="Search repositories"
                          value={query}
                          onChange={(e) => setQuery(e.target.value)}
                        />
                      )}
                      <Select
                        className="field project-sync-select"
                        aria-label="Private repository"
                        aria-invalid={pickRefusal("existing") !== null || undefined}
                        value={picked ?? ""}
                        onChange={(repo) => {
                          setRefusal(null);
                          setChoice({ kind: "existing", repo });
                        }}
                        options={[
                          ...(picked === null ? [{ value: "", label: "Choose a repository" }] : []),
                          ...shown.map((r) => ({ value: r, label: r })),
                        ]}
                      />
                    </>
                  )}
                  {pickRefusal("existing") !== null && (
                    <p className="problem project-sync-error" role="alert">
                      {pickRefusal("existing")}
                    </p>
                  )}
                </>
              )}
            </div>
          </div>
          {footRefusal !== null && (
            <p className="problem project-sync-error" role="alert">
              {footRefusal}
            </p>
          )}
          <div className="editor-actions">
            <span className="spacer" />
            <button type="button" className="button tertiary project-sync-close" onClick={onClose}>
                Close
              </button>
            <button
              type="button"
              className="button primary"
              aria-busy={busy || undefined}
              disabled={targetOf(choice) === null}
              onClick={submit}
            >
              {busy ? "Turning on…" : "Turn on"}
            </button>
          </div>
        </>
      )}
    </DialogShell>
  );
}

const LOOK_MS = 60_000;

/** The time, while looking again at the sync now and once a minute. */
function useLook(on: boolean, look: () => void): number {
  const [now, setNow] = useState(() => Date.now());
  const latest = useRef(look);
  useEffect(() => {
    latest.current = look;
  });
  useEffect(() => {
    if (!on) return;
    latest.current();
    const timer = setInterval(() => {
      latest.current();
      setNow(Date.now());
    }, LOOK_MS);
    return () => clearInterval(timer);
  }, [on]);
  return now;
}

/** The private repositories the account can pick, asked once while the dialog is off. */
function useRepos(wanted: boolean): Repos {
  const [repos, setRepos] = useState<Repos>({ state: "loading" });
  useEffect(() => {
    if (!wanted) return;
    let active = true;
    commands.availableSources().then(
      (available) => active && setRepos({ state: "ready", repos: reposOffered(available.repos) }),
      () => active && setRepos({ state: "failed" }),
    );
    return () => {
      active = false;
    };
  }, [wanted]);
  return repos;
}
