import "./ViewEditor.css";
import { useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands } from "../ipc/bindings.ts";
import { parseRefusal, type Refusal } from "../ipc/use-event.ts";
import { chips, pressed } from "../shortcuts/registry.ts";
import type { Store } from "../store/store.ts";
import { DialogShell } from "./DialogShell.tsx";
import { facets, listIssues, NO_MILESTONE, NO_PRIORITY } from "./issue-list.ts";
import { fieldOptions, milestoneOptions, statusEntries } from "./planning.ts";
import type { PardProject } from "./project-sources.ts";
import {
  VIEW_NAME_MAX,
  viewMatchCount,
  viewScope,
  type SavedView,
  type ViewFilters,
  type ViewLayout,
} from "./saved-views.ts";
import { scopeIssues, scopeRepos } from "./scope.ts";
import { Select } from "./Select.tsx";
import { plural } from "./sync-info.ts";
import { Tooltip } from "./Tooltip.tsx";
import type { ViewEditorSeed } from "./use-views.ts";

interface Props {
  seed: ViewEditorSeed;
  projects: readonly PardProject[];
  repos: readonly string[];
  store: Store;
  onSaved: (saved: SavedView, created: boolean) => void;
  onClose: () => void;
}

const ANY = "\u0000any";
const ALL_SCOPE = "\u0000all";

/**
 * Dialog to create or edit a saved view (name, project/All issues scope, List/Board layout,
 * filters, and whether to pin it in the sidebar).
 */
export function ViewEditor({ seed, projects, repos, store, onSaved, onClose }: Props) {
  const [name, setName] = useState(seed.view?.name ?? "");
  const [projectId, setProjectId] = useState<string | null>(seed.projectId);
  const [pinned, setPinned] = useState(seed.pinned);
  const [layout, setLayout] = useState<ViewLayout>(seed.layout);
  const [filters, setFilters] = useState<ViewFilters>(seed.filters);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [saving, setSaving] = useState(false);
  const sending = useRef(false);
  const nameRef = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const nameErrorId = useId();

  useLayoutEffect(() => {
    nameRef.current?.focus();
  }, []);

  const targetScope = useMemo(() => viewScope({ project_id: projectId }, projects), [projectId, projects]);
  const targetRepos = useMemo(() => scopeRepos(targetScope, projects, repos), [targetScope, projects, repos]);

  const scopeList = useMemo(() => {
    const allowed = new Set(scopeIssues([...store.issues.values()], targetScope, projects, repos).map((i) => i.node_id));
    return listIssues(store).filter((item) => allowed.has(item.issue.node_id));
  }, [store, targetScope, projects, repos]);

  const statusChoices = useMemo(
    () => statusEntries(store, targetRepos, scopeList.map((i) => i.issue)).map((e) => e.name),
    [store, targetRepos, scopeList],
  );
  const menus = useMemo(
    () =>
      facets(scopeList, {
        priorities: fieldOptions(store, targetRepos, "priority"),
        milestones: milestoneOptions(store, targetRepos).map((m) => m.title),
      }),
    [scopeList, store, targetRepos],
  );

  const count = useMemo(
    () => viewMatchCount({ project_id: projectId, filters }, store, projects, repos),
    [projectId, filters, store, projects, repos],
  );

  const chosenProject = projectId === null ? null : (projects.find((p) => p.id === projectId) ?? null);
  const pinLabel =
    chosenProject !== null
      ? `Pin inside ${chosenProject.name} in sidebar`
      : "Pin under Views in sidebar";

  const nameRefused =
    refusal !== null && (refusal.code === "name-empty" || refusal.code === "name-too-long" || refusal.code === "name-taken");

  const save = () => {
    if (sending.current) return;
    sending.current = true;
    setSaving(true);
    setRefusal(null);
    const trimmed = name.trim();
    const draft = {
      id: seed.view?.id ?? null,
      name: trimmed,
      project_id: projectId,
      pinned,
      layout,
      filters: {
        ...filters,
        text: filters.text.trim(),
      },
    };
    commands.saveSavedView(draft).then(
      (id) => {
        onSaved(
          {
            id,
            name: trimmed,
            project_id: projectId,
            pinned,
            layout,
            filters: draft.filters,
          },
          seed.view === null,
        );
      },
      (error: unknown) => {
        sending.current = false;
        setSaving(false);
        const why = parseRefusal(error);
        setRefusal(why);
        if (why.code === "name-empty" || why.code === "name-too-long" || why.code === "name-taken") {
          nameRef.current?.focus();
        }
      },
    );
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (pressed(e, "editor.save")) {
      e.preventDefault();
      e.stopPropagation();
      save();
    }
  };

  return (
    <DialogShell titleId={titleId} className="view-editor" onCancel={onClose} onKeyDown={onKeyDown}>
      <h2 id={titleId} className="view-editor-title">
        {seed.view === null ? "New view" : "Edit view"}
      </h2>

      <div className="view-editor-body">
        <label className="view-editor-field">
          <span className="view-editor-label">Name</span>
          <input
            ref={nameRef}
            type="text"
            className="field view-editor-input"
            maxLength={VIEW_NAME_MAX}
            placeholder="e.g. Urgent bugs"
            aria-invalid={nameRefused || undefined}
            aria-describedby={nameRefused ? nameErrorId : undefined}
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setRefusal(null);
            }}
          />
          {nameRefused && (
            <p id={nameErrorId} className="problem view-editor-error" role="alert">
              {refusal.message}
            </p>
          )}
        </label>

        <div className="view-editor-grid">
          <div className="view-editor-field">
            <span className="view-editor-label">Project</span>
            <Select
              className="field view-editor-select"
              aria-label="View project"
              value={projectId ?? ALL_SCOPE}
              onChange={(value) => {
                const nextProject = value === ALL_SCOPE ? null : value;
                setProjectId(nextProject);
                // Clear repo filter if switching scope so it never traps the user.
                setFilters((f) => ({ ...f, repo: null }));
                setRefusal(null);
              }}
              options={[
                { value: ALL_SCOPE, label: "All issues" },
                ...projects.map((p) => ({ value: p.id, label: p.name })),
              ]}
            />
          </div>

          <div className="view-editor-field">
            <span className="view-editor-label">Layout</span>
            <Select
              className="field view-editor-select"
              aria-label="View layout"
              value={layout}
              onChange={(value) => setLayout(value === "Board" ? "Board" : "List")}
              options={[
                { value: "List", label: "List" },
                { value: "Board", label: "Board" },
              ]}
            />
          </div>
        </div>

        <label className="view-editor-field">
          <span className="view-editor-label">Title contains</span>
          <input
            type="text"
            className="field view-editor-input"
            placeholder="Any title"
            value={filters.text}
            onChange={(e) => setFilters((f) => ({ ...f, text: e.target.value }))}
          />
        </label>

        <div className="view-editor-grid">
          <div className="view-editor-field">
            <span className="view-editor-label">Status</span>
            <Select
              className="field view-editor-select"
              aria-label="View status filter"
              value={filters.status ?? ANY}
              onChange={(value) => setFilters((f) => ({ ...f, status: value === ANY ? null : value }))}
              options={[
                { value: ANY, label: "Any status" },
                ...statusChoices.map((s) => ({ value: s, label: s })),
              ]}
            />
          </div>

          <div className="view-editor-field">
            <span className="view-editor-label">Priority</span>
            <Select
              className="field view-editor-select"
              aria-label="View priority filter"
              value={filters.priority ?? ANY}
              onChange={(value) => setFilters((f) => ({ ...f, priority: value === ANY ? null : value }))}
              options={[
                { value: ANY, label: "Any priority" },
                { value: NO_PRIORITY, label: "No priority" },
                ...menus.priorities.map((p) => ({ value: p, label: p })),
              ]}
            />
          </div>

          <div className="view-editor-field">
            <span className="view-editor-label">Label</span>
            <Select
              className="field view-editor-select"
              aria-label="View label filter"
              value={filters.label ?? ANY}
              onChange={(value) => setFilters((f) => ({ ...f, label: value === ANY ? null : value }))}
              options={[
                { value: ANY, label: "Any label" },
                ...menus.labels.map((l) => ({ value: l, label: l })),
              ]}
            />
          </div>

          <div className="view-editor-field">
            <span className="view-editor-label">Milestone</span>
            <Select
              className="field view-editor-select"
              aria-label="View milestone filter"
              value={filters.milestone ?? ANY}
              onChange={(value) => setFilters((f) => ({ ...f, milestone: value === ANY ? null : value }))}
              options={[
                { value: ANY, label: "Any milestone" },
                { value: NO_MILESTONE, label: "No milestone" },
                ...menus.milestones.map((m) => ({ value: m, label: m })),
              ]}
            />
          </div>
        </div>

        {targetRepos.length > 1 && (
          <div className="view-editor-field">
            <span className="view-editor-label">Repository</span>
            <Select
              className="field view-editor-select"
              aria-label="View repository filter"
              value={filters.repo ?? ANY}
              onChange={(value) => setFilters((f) => ({ ...f, repo: value === ANY ? null : value }))}
              options={[
                { value: ANY, label: "All repositories" },
                ...targetRepos.map((r) => ({ value: r, label: r })),
              ]}
            />
          </div>
        )}

        <label className="view-editor-pin">
          <input type="checkbox" checked={pinned} onChange={(e) => setPinned(e.target.checked)} />
          <span>{pinLabel}</span>
        </label>

        {refusal !== null && !nameRefused && (
          <p className="problem view-editor-error" role="alert">
            {refusal.message}
          </p>
        )}
      </div>

      <footer className="view-editor-footer">
        <span className="view-editor-count num">{plural(count, "matching issue", "matching issues")}</span>
        <div className="view-editor-actions">
          <Tooltip label="Cancel" keys={chips("dialog.cancel")} side="top">
            {(trigger) => (
              <button type="button" className="button tertiary" disabled={saving} onClick={onClose} {...trigger}>
                Cancel
              </button>
            )}
          </Tooltip>
          <Tooltip label="Save view" keys={chips("editor.save")} side="top">
            {(trigger) => (
              <button type="button" className="button primary" disabled={saving} onClick={save} {...trigger}>
                {saving ? "Saving…" : seed.view === null ? "Create view" : "Save"}
              </button>
            )}
          </Tooltip>
        </div>
      </footer>
    </DialogShell>
  );
}
