import "./ProjectEditor.css";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { commands, type LabelView, type ProjectIconView } from "../ipc/bindings.ts";
import { CloseIcon } from "../icons/NavIcons.tsx";
import { ProjectIcon } from "../icons/ProjectIcons.tsx";
import { PROJECT_ICONS } from "../icons/project-icons.ts";
import { chips, pressed } from "../shortcuts/registry.ts";
import type { Issue } from "../store/store.ts";
import { EmptyState } from "./EmptyState.tsx";
import { ChoiceMenu, type Anchor } from "./FieldMenu.tsx";
import { labelColor } from "./issue-detail.ts";
import { plural } from "./sync-info.ts";
import {
  addLabel,
  draftCount,
  draftView,
  filterRepos,
  isDirty,
  labelsMissing,
  NAME_MAX,
  parseRefusal,
  refusalPlace,
  removeLabel,
  setIcon,
  setMode,
  setName,
  showSearch,
  startDraft,
  toggleRepo,
  type Draft,
  type Refusal,
} from "./project-editor.ts";
import type { PardProject } from "./project-sources.ts";
import { Select } from "./Select.tsx";
import { Tooltip } from "./Tooltip.tsx";

interface Props {
  /** The project to edit, or `null` for a new one. */
  project: PardProject | null;
  /** The repositories chosen in Sources, in order. */
  chosen: readonly string[];
  /** Every issue, for the live count and for the labels already seen. */
  issues: readonly Issue[];
  /** Saved: the project as the engine now holds it, and whether it is new. */
  onSaved: (saved: PardProject, created: boolean) => void;
  onClose: () => void;
  onOpenSources: () => void;
}

const NO_MATCH = "No repository matches.";
const ALL = "all";
const SOME = "labels";
/** Icons per row of the grid, for the vertical arrows. */
const ICON_COLUMNS = 4;

/**
 * The project editor (ADR-0013): a dialog with the icon, the name and what goes in. `Ctrl+Enter`
 * saves, `Esc` leaves and asks first when something would be lost. The engine's refusals show in
 * place, by their code, and nothing typed is lost.
 */
export function ProjectEditor({ project, chosen, issues, onSaved, onClose, onOpenSources }: Props) {
  const [start] = useState(() => startDraft(project, chosen));
  const [draft, setDraft] = useState<Draft>(start);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [tried, setTried] = useState(false);
  const [asking, setAsking] = useState(false);
  const [iconOpen, setIconOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [menu, setMenu] = useState<{ repo: string; anchor: Anchor; opener: HTMLElement } | null>(null);
  const [saving, setSaving] = useState(false);
  const sending = useRef(false);
  const nameField = useRef<HTMLInputElement>(null);
  const root = useRef<HTMLElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const nameErrorId = useId();
  const sourcesErrorId = useId();

  useLayoutEffect(() => nameField.current?.focus(), []);
  useLayoutEffect(() => {
    if (asking) discard.current?.focus();
  }, [asking]);

  const known = useKnownLabels(issues, draft);
  const dirty = isDirty(draft, start);
  const missing = labelsMissing(draft);
  const lines = showSearch(draft.repos) ? filterRepos(draft.repos, query) : draft.repos;
  const nameRefused = refusal !== null && refusalPlace(refusal.code) === "name";
  const sourcesRefused = refusal !== null && refusalPlace(refusal.code) === "sources";
  const footRefused = refusal !== null && refusalPlace(refusal.code) === "foot";
  const nothingToChoose = draft.repos.length === 0;

  const edit = (next: Draft) => {
    setDraft(next);
    setRefusal(null);
  };

  const save = () => {
    if (sending.current) return;
    setTried(true);
    if (missing.length > 0) {
      root.current?.querySelector<HTMLElement>('[data-needs-label="true"] button')?.focus();
      return;
    }
    sending.current = true;
    setSaving(true);
    setRefusal(null);
    const view = draftView(draft, project?.id ?? null);
    commands.savePardProject(view).then(
      (id) => onSaved({ id, name: view.name, icon: view.icon, sources: view.sources }, project === null),
      (error: unknown) => {
        sending.current = false;
        setSaving(false);
        const why = parseRefusal(error);
        setRefusal(why);
        if (refusalPlace(why.code) === "name") nameField.current?.focus();
      },
    );
  };
  const cancel = () => (dirty ? setAsking(true) : onClose());
  const keepEditing = () => {
    setAsking(false);
    nameField.current?.focus();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    // A menu or the icon grid took the key: it is not the dialog's.
    if (e.defaultPrevented) return;
    if (asking) {
      if (pressed(e, "dialog.cancel")) {
        e.preventDefault();
        e.stopPropagation();
        keepEditing();
      }
      return;
    }
    if (pressed(e, "editor.save")) {
      e.preventDefault();
      e.stopPropagation();
      save();
    } else if (pressed(e, "dialog.cancel")) {
      e.preventDefault();
      e.stopPropagation();
      cancel();
    } else if (pressed(e, "dialog.next", "dialog.previous")) {
      trap(e, root.current);
    }
  };

  const iconName = draft.icon;
  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <section
        ref={root}
        className="project-editor dialog"
        data-state="open"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
      >
        <h2 id={titleId} className="project-editor-title">
          {project === null ? "New project" : "Edit project"}
        </h2>

        <div className="project-editor-name">
          <IconPicker
            icon={iconName}
            open={iconOpen}
            onOpen={() => setIconOpen(true)}
            onClose={() => setIconOpen(false)}
            onPick={(icon) => {
              edit(setIcon(draft, icon));
              setIconOpen(false);
            }}
          />
          <input
            ref={nameField}
            className="field project-editor-input"
            type="text"
            aria-label="Name"
            placeholder="Project name"
            maxLength={NAME_MAX}
            value={draft.name}
            aria-invalid={nameRefused || undefined}
            aria-describedby={nameRefused ? nameErrorId : undefined}
            onChange={(e) => edit(setName(draft, e.target.value))}
          />
        </div>
        {nameRefused && (
          <p id={nameErrorId} className="problem project-editor-error" role="alert">
            {refusal.message}
          </p>
        )}

        <h3 className="project-editor-heading">What goes in</h3>
        {nothingToChoose ? (
          <EmptyState title="No repositories chosen" text="Choose the repositories pard syncs in Sources, then group them here.">
            <button type="button" className="button secondary" onClick={onOpenSources}>
              Choose repositories
            </button>
          </EmptyState>
        ) : (
          <>
            {showSearch(draft.repos) && (
              <input
                className="field project-editor-search"
                type="search"
                aria-label="Search repositories"
                placeholder="Search repositories"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            )}
            <div
              className="project-editor-lines"
              role="group"
              aria-label="Repositories"
              aria-invalid={sourcesRefused || undefined}
              aria-describedby={sourcesRefused ? sourcesErrorId : undefined}
            >
              {lines.length === 0 && <p className="secondary project-editor-none">{NO_MATCH}</p>}
              {lines.map((repo) => {
                const labels = draft.picks[repo];
                const checked = labels !== undefined;
                const narrowed = Array.isArray(labels);
                const unchosen = draft.unchosen.includes(repo);
                const lacking = tried && narrowed && labels.length === 0;
                return (
                  <div key={repo} className="project-editor-line">
                    <div className="project-editor-row">
                      <label className="project-editor-repo">
                        <input
                          type="checkbox"
                          className="checkbox"
                          checked={checked}
                          onChange={() => edit(toggleRepo(draft, repo))}
                        />
                        <span className="project-editor-name-text">{repo}</span>
                        {unchosen && <span className="source-note">Not in Sources</span>}
                      </label>
                      {checked && !unchosen && (
                        <Select
                          className="field project-editor-mode"
                          aria-label={`What goes in from ${repo}`}
                          value={narrowed ? SOME : ALL}
                          onChange={(mode) => edit(setMode(draft, repo, mode === SOME ? "labels" : "all"))}
                          options={[
                            { value: ALL, label: "All issues" },
                            { value: SOME, label: "Only some labels" },
                          ]}
                        />
                      )}
                    </div>
                    {narrowed && (
                      <div className="project-editor-labels" data-needs-label={lacking}>
                        {labels.map((label) => (
                          <span key={label} className="pill project-editor-pill">
                            <span
                              className="label-dot"
                              aria-hidden="true"
                              style={{ backgroundColor: known.color(repo, label) ?? "var(--text-muted)" }}
                            />
                            <span className="pill-text">{label}</span>
                            <button
                              type="button"
                              className="project-editor-remove"
                              aria-label={`Remove label ${label} from ${repo}`}
                              onClick={() => edit(removeLabel(draft, repo, label))}
                            >
                              <CloseIcon />
                            </button>
                          </span>
                        ))}
                        <button
                          type="button"
                          className="button tertiary project-editor-add"
                          aria-label={`Add a label from ${repo}`}
                          aria-haspopup="dialog"
                          onClick={(e) => {
                            const box = e.currentTarget.getBoundingClientRect();
                            setMenu({ repo, anchor: { left: box.left, top: box.top, bottom: box.bottom }, opener: e.currentTarget });
                          }}
                        >
                          Add label
                        </button>
                        {lacking && (
                          <span className="problem project-editor-lacking" role="alert">
                            Add a label
                          </span>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}
        {sourcesRefused && (
          <p id={sourcesErrorId} className="problem project-editor-error" role="alert">
            {refusal.message}
          </p>
        )}
        {footRefused && (
          <p className="problem project-editor-error" role="alert">
            {refusal.message}
          </p>
        )}

        {asking ? (
          <div className="editor-ask" role="alertdialog" aria-label="Discard your changes?">
            <span>Discard your changes?</span>
            <span className="spacer" />
            <Tooltip label="Keep editing" keys={chips("editor.cancel")}>
              {(trigger) => (
                <button ref={keep} type="button" className="button tertiary" onClick={keepEditing} {...trigger}>
                  Keep editing
                </button>
              )}
            </Tooltip>
            <Tooltip label="Discard" keys={chips("dialog.confirm")}>
              {(trigger) => (
                <button ref={discard} type="button" className="button secondary" onClick={onClose} {...trigger}>
                  Discard
                </button>
              )}
            </Tooltip>
          </div>
        ) : (
          <div className="editor-actions">
            <span className="secondary project-editor-count" aria-live="polite">
              {plural(draftCount(issues, draft), "issue", "issues")}
            </span>
            <span className="spacer" />
            <Tooltip label="Cancel" keys={chips("editor.cancel")}>
              {(trigger) => (
                <button type="button" className="button tertiary" onClick={cancel} {...trigger}>
                  Cancel
                </button>
              )}
            </Tooltip>
            <Tooltip label="Save" keys={chips("editor.save")}>
              {(trigger) => (
                <button type="button" className="button primary" aria-busy={saving || undefined} onClick={save} {...trigger}>
                  Save
                </button>
              )}
            </Tooltip>
          </div>
        )}
      </section>
      {menu !== null &&
        createPortal(
          <div className="project-editor-layer">
            <LabelMenu
              repo={menu.repo}
              anchor={menu.anchor}
              known={known.labels(menu.repo)}
              taken={draft.picks[menu.repo] ?? []}
              onPick={(name) => {
                edit(addLabel(draft, menu.repo, name));
                closeMenu();
              }}
              onClose={closeMenu}
            />
          </div>,
          document.body,
        )}
    </div>
  );

  function closeMenu() {
    menu?.opener.focus();
    setMenu(null);
  }
}

/** Tab stays inside the dialog. */
function trap(e: KeyboardEvent, dialog: HTMLElement | null) {
  const found = dialog?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), [tabindex='0']");
  if (found === undefined || found.length === 0) return;
  const first = found[0];
  const last = found[found.length - 1];
  const shift = pressed(e, "dialog.previous");
  if (shift && document.activeElement === first) {
    e.preventDefault();
    last?.focus();
  } else if (!shift && document.activeElement === last) {
    e.preventDefault();
    first?.focus();
  }
}

/** The labels each repository of the draft is known to have: the issues' and, once asked, GitHub's. */
function useKnownLabels(issues: readonly Issue[], draft: Draft) {
  const [fetched, setFetched] = useState<ReadonlyMap<string, readonly LabelView[]>>(new Map());
  const asked = useRef(new Set<string>());
  // An answer is kept while the editor is on screen, also when more repositories were narrowed
  // after it was asked for: the repositories it names are not asked again.
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const narrowedRepos = draft.repos.filter((repo) => Array.isArray(draft.picks[repo])).join("\n");
  useEffect(() => {
    const repos = narrowedRepos === "" ? [] : narrowedRepos.split("\n").filter((repo) => !asked.current.has(repo));
    if (repos.length === 0) return;
    for (const repo of repos) asked.current.add(repo);
    commands.repoIssueOptions(repos).then(
      (results) => {
        if (mounted.current) setFetched((now) => new Map([...now, ...results.map((r) => [r.repo, r.labels] as const)]));
      },
      () => {
        for (const repo of repos) asked.current.delete(repo);
      },
    );
  }, [narrowedRepos]);
  return useMemo(() => {
    const labels = (repo: string): LabelView[] => {
      const found = new Map<string, LabelView>();
      for (const label of fetched.get(repo) ?? []) found.set(label.name.toLowerCase(), label);
      for (const issue of issues) {
        if (issue.repo !== repo) continue;
        for (const label of issue.labels) if (!found.has(label.name.toLowerCase())) found.set(label.name.toLowerCase(), label);
      }
      return [...found.values()].sort((a, b) => a.name.localeCompare(b.name));
    };
    const color = (repo: string, name: string): string | null => {
      const label = labels(repo).find((l) => l.name.toLowerCase() === name.toLowerCase());
      return label === undefined ? null : labelColor(label.color);
    };
    return { labels, color };
  }, [fetched, issues]);
}

function LabelMenu({ repo, anchor, known, taken, onPick, onClose }: {
  repo: string;
  anchor: Anchor;
  known: readonly LabelView[];
  taken: readonly string[];
  onPick: (name: string) => void;
  onClose: () => void;
}) {
  const choices = known
    .filter((label) => !taken.some((t) => t.toLowerCase() === label.name.toLowerCase()))
    .map((label) => ({ name: label.name, id: label.name, label }));
  return (
    <ChoiceMenu
      anchor={anchor}
      title={`Add a label from ${repo}`}
      search="Find a label"
      placeholder="Find a label…"
      field="Labels"
      choices={choices}
      empty="No more labels"
      selected={() => false}
      marker={({ label }) => (
        <span aria-hidden="true" className="label-dot" style={{ backgroundColor: labelColor(label.color) ?? "var(--text-muted)" }} />
      )}
      onPick={(choice) => onPick(choice.name)}
      onClose={onClose}
    />
  );
}

/** The icon button and its grid: a radio group the arrows walk, `Enter` or `Space` pick. */
function IconPicker({ icon, open, onOpen, onClose, onPick }: {
  icon: ProjectIconView;
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
  onPick: (icon: ProjectIconView) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState(PROJECT_ICONS.indexOf(icon));
  const gridId = useId();
  useLayoutEffect(() => {
    if (open) grid.current?.querySelectorAll<HTMLElement>('[role="radio"]')[at]?.focus();
  }, [open, at]);
  const close = () => {
    onClose();
    button.current?.focus();
  };
  const move = (to: number) => setAt(Math.min(Math.max(to, 0), PROJECT_ICONS.length - 1));
  const onKey = (e: KeyboardEvent) => {
    if (pressed(e, "grid.right")) {
      e.preventDefault();
      move(at + 1);
    } else if (pressed(e, "grid.left")) {
      e.preventDefault();
      move(at - 1);
    } else if (pressed(e, "grid.down")) {
      e.preventDefault();
      move(at + ICON_COLUMNS);
    } else if (pressed(e, "grid.up")) {
      e.preventDefault();
      move(at - ICON_COLUMNS);
    } else if (pressed(e, "dialog.cancel")) {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (pressed(e, "dialog.next", "dialog.previous")) {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  };
  return (
    <div
      className="project-editor-icon"
      onBlur={(e) => {
        if (open && !e.currentTarget.contains(e.relatedTarget)) onClose();
      }}
    >
      <Tooltip label={`Icon: ${icon}`}>
        {(trigger) => (
          <button
            ref={button}
            type="button"
            className="icon-button hoverable project-editor-icon-button"
            aria-label={`Icon: ${icon}`}
            aria-haspopup="true"
            aria-expanded={open}
            aria-controls={open ? gridId : undefined}
            onClick={() => {
              setAt(PROJECT_ICONS.indexOf(icon));
              if (open) close();
              else onOpen();
            }}
            {...trigger}
          >
            <ProjectIcon icon={icon} />
          </button>
        )}
      </Tooltip>
      {open && (
        <div
          ref={grid}
          id={gridId}
          className="project-editor-grid surface"
          role="radiogroup"
          aria-label="Icon"
          onKeyDown={onKey}
        >
          {PROJECT_ICONS.map((name, index) => (
            <button
              key={name}
              type="button"
              role="radio"
              aria-checked={name === icon}
              aria-label={name}
              tabIndex={index === at ? 0 : -1}
              className={`icon-button hoverable${name === icon ? " chosen" : ""}`}
              onClick={() => {
                onPick(name);
                button.current?.focus();
              }}
            >
              <ProjectIcon icon={name} />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * Delete on a project asks first, and says its issues stay on GitHub. The focus starts on Cancel;
 * `Esc` keeps the project too.
 */
export function ConfirmDeleteProject({ name, onDelete, onCancel }: { name: string; onDelete: () => void; onCancel: () => void }) {
  const cancel = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => cancel.current?.focus(), []);
  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <div
        className="confirm-discard dialog"
        data-state="open"
        role="alertdialog"
        aria-modal="true"
        aria-label={`Delete ${name}?`}
        onKeyDown={(e) => {
          if (!pressed(e, "dialog.cancel")) return;
          e.preventDefault();
          e.stopPropagation();
          onCancel();
        }}
      >
        <span>
          Delete “{name}”? Its issues stay on GitHub.
        </span>
        <span className="spacer" />
        <Tooltip label="Cancel" keys={chips("dialog.cancel")}>
          {(trigger) => (
            <button ref={cancel} type="button" className="button tertiary" onClick={onCancel} {...trigger}>
              Cancel
            </button>
          )}
        </Tooltip>
        <button type="button" className="button secondary danger" onClick={onDelete}>
          Delete
        </button>
      </div>
    </div>
  );
}
