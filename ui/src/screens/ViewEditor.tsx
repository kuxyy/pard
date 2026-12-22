import "./ViewEditor.css";
import { useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { VIEW_DEFAULT_ICON } from "../icons/catalogue.ts";
import { commands } from "../ipc/bindings.ts";
import { parseRefusal, type Refusal } from "../ipc/use-event.ts";
import { chips, pressed } from "../shortcuts/registry.ts";
import type { Store } from "../store/store.ts";
import { DialogShell } from "./DialogShell.tsx";
import { IconPicker } from "./IconPicker.tsx";
import type { PardProject } from "./project-sources.ts";
import {
  summarizeView,
  VIEW_NAME_MAX,
  viewMatchCount,
  type SavedView,
  type ViewFilters,
  type ViewLayout,
} from "./saved-views.ts";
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

const ALL_SCOPE = "\u0000all";

/** The four ways a view can open its issues, as the view switch names them. */
const LAYOUTS: readonly { value: ViewLayout; label: string }[] = [
  { value: "List", label: "List" },
  { value: "Board", label: "Board" },
  { value: "Timeline", label: "Timeline" },
  { value: "Split", label: "Split" },
];

/**
 * Dialog to create or edit a saved view: its icon and name, its project (or All issues), how it
 * opens (List, Board, Timeline or Split) and whether it is pinned in the sidebar. The filters are
 * the ones on the list when it was made; they change from the list's filter menu, then Update view.
 */
export function ViewEditor({ seed, projects, repos, store, onSaved, onClose }: Props) {
  const [name, setName] = useState(seed.view?.name ?? "");
  const [icon, setIcon] = useState(seed.icon);
  const [color, setColor] = useState(seed.color);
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
  const nameLabelId = useId();

  useLayoutEffect(() => {
    nameRef.current?.focus();
  }, []);

  const count = useMemo(
    () => viewMatchCount({ project_id: projectId, filters }, store, projects, repos),
    [projectId, filters, store, projects, repos],
  );

  const filterSummary = useMemo(() => {
    const parts = summarizeView({ layout: "List", filters });
    return parts.length === 1 && parts[0] === "All issues"
      ? "None yet. Set them from the filter menu on the list, then Update view."
      : parts.join(" · ");
  }, [filters]);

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
      icon,
      color,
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
            icon,
            color,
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
        <div className="view-editor-field">
          <span className="view-editor-label" id={nameLabelId}>
            Name
          </span>
          <div className="view-editor-name">
            <IconPicker icon={icon} fallback={VIEW_DEFAULT_ICON} label="View icon" onPick={setIcon} color={color} onColor={setColor} />
            <input
              ref={nameRef}
              type="text"
              className="field view-editor-input"
              maxLength={VIEW_NAME_MAX}
              placeholder="e.g. Urgent bugs"
              aria-labelledby={nameLabelId}
              aria-invalid={nameRefused || undefined}
              aria-describedby={nameRefused ? nameErrorId : undefined}
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                setRefusal(null);
              }}
            />
          </div>
          {nameRefused && (
            <p id={nameErrorId} className="problem view-editor-error" role="alert">
              {refusal.message}
            </p>
          )}
        </div>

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
                if (nextProject !== projectId) setFilters((f) => ({ ...f, repo: null }));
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
              onChange={(value) => setLayout(LAYOUTS.find((l) => l.value === value)?.value ?? "List")}
              options={LAYOUTS}
            />
          </div>
        </div>

        <div className="view-editor-field">
          <span className="view-editor-label">Filters</span>
          <span className="view-editor-filters secondary">{filterSummary}</span>
        </div>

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
