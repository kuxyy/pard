import { useCallback, useRef, useState, type DragEvent, type KeyboardEvent, type MouseEvent } from "react";
import { CloudAlertIcon, CloudIcon, CloudOffIcon } from "../icons/NavIcons.tsx";
import { ProjectIcon, UnfiledIcon } from "../icons/ProjectIcons.tsx";
import { pressed } from "../shortcuts/registry.ts";
import { ContextMenu, type ContextMenuRequest } from "./ContextMenu.tsx";
import { menuAt } from "./context-menu.ts";
import type { PardProject } from "./project-sources.ts";
import { showSyncButton, SYNC_BUTTON, syncMood, syncTooltip } from "./project-sync.ts";
import type { ProjectSync } from "../store/store.ts";
import { scopeKey, UNFILED, UNFILED_TITLE, type Scope } from "./scope.ts";
import { dropOrder, projectMenu } from "./sidebar-projects.ts";
import { Tooltip, type TooltipLine } from "./Tooltip.tsx";

interface Props {
  projects: readonly PardProject[];
  /** The open issues no project holds. */
  unfiled: number;
  scope: Scope;
  /** The scope's issues are on screen: only then is its entry the current page. */
  onIssues: boolean;
  /** A dialog or a menu of the page holds the keys. */
  busy: boolean;
  /** The tooltip of a scope's entry: its name, and the keys that reach the open one's views. */
  lines: (scope: Scope, name: string) => readonly TooltipLine[];
  /** Why the last reorder was refused, until the next change. */
  note: string | null;
  onOpenScope: (scope: Scope) => void;
  onNew: () => void;
  /** How the projects are kept (ADR-0013), and the dialog that says so. */
  sync: ProjectSync;
  onSync: () => void;
  onEdit: (id: string) => void;
  onMove: (id: string, by: "up" | "down") => void;
  onReorder: (ids: string[]) => void;
  onDelete: (id: string) => void;
}

/**
 * The sidebar's Projects section: the user's projects in their order, then "Not in a project"
 * while some open issue is unfiled. Each project has a context menu (right click, `Shift+F10` or
 * the menu key) and moves by dragging, with an insertion line, or through the menu.
 */
export function SidebarProjects({
  projects, unfiled, scope, onIssues, busy, lines, note,
  onOpenScope, onNew, sync, onSync, onEdit, onMove, onReorder, onDelete,
}: Props) {
  const ids = projects.map((p) => p.id);
  const [menu, setMenu] = useState<ContextMenuRequest | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  // Where the dragged project would land: before this project, or `null` at the end.
  const [before, setBefore] = useState<string | null | undefined>(undefined);

  const closeMenu = useCallback(() => {
    setMenu(null);
    opener.current?.focus();
  }, []);

  const openMenu = (project: PardProject, target: HTMLElement, pointer: { x: number; y: number } | null) => {
    opener.current = target;
    const box = target.getBoundingClientRect();
    setMenu({
      label: `${project.name} actions`,
      entries: projectMenu(ids, project.id, {
        edit: () => onEdit(project.id),
        move: (by) => onMove(project.id, by),
        remove: () => onDelete(project.id),
      }),
      ...menuAt(pointer, pointer === null ? box : undefined, { width: window.innerWidth, height: window.innerHeight }),
    });
  };

  const onDragOver = (e: DragEvent<HTMLElement>, id: string) => {
    if (dragging === null) return;
    e.preventDefault();
    const box = e.currentTarget.getBoundingClientRect();
    const upper = e.clientY < box.top + box.height / 2;
    const next = upper ? id : (ids[ids.indexOf(id) + 1] ?? null);
    setBefore(next);
  };
  const endDrag = () => {
    setDragging(null);
    setBefore(undefined);
  };
  const finishDrag = () => {
    if (dragging !== null && before !== undefined) {
      const order = dropOrder(ids, dragging, before);
      if (order !== null) onReorder(order);
    }
    endDrag();
  };

  const entry = (of: Scope, name: string, icon: React.ReactNode, extra?: React.ReactNode, project?: PardProject) => {
    const key = scopeKey(of);
    return (
      <Tooltip lines={lines(of, name)} side="right">
        {(trigger) => (
          <button
            type="button"
            className="sidebar-item hoverable"
            data-entry={key}
            data-drop={project !== undefined && dragging !== null && before === project.id ? "before" : undefined}
            aria-current={onIssues && scopeKey(scope) === key ? "page" : undefined}
            disabled={busy}
            draggable={project !== undefined && !busy}
            {...trigger}
            onClick={() => onOpenScope(of)}
            {...(project === undefined
              ? {}
              : {
                  onContextMenu: (e: MouseEvent<HTMLElement>) => {
                    e.preventDefault();
                    openMenu(project, e.currentTarget, { x: e.clientX, y: e.clientY });
                  },
                  onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
                    if (!pressed(e, "list.menu")) return;
                    // The list under it listens on the window for the same key: this one is the entry's.
                    e.stopPropagation();
                    e.preventDefault();
                    openMenu(project, e.currentTarget, null);
                  },
                  onDragStart: (e: DragEvent<HTMLElement>) => {
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/plain", project.id);
                    setDragging(project.id);
                  },
                  onDragOver: (e: DragEvent<HTMLElement>) => onDragOver(e, project.id),
                  // Only a drop saves; a drag cancelled with Esc, or let go outside the list, just ends.
                  onDragEnd: endDrag,
                  onDrop: (e: DragEvent<HTMLElement>) => {
                    e.preventDefault();
                    finishDrag();
                  },
                })}
          >
            {icon}
            <span className="sidebar-label">{name}</span>
            {extra}
          </button>
        )}
      </Tooltip>
    );
  };

  return (
    <nav aria-label="Projects" className="sidebar-nav sidebar-projects">
      <div className="sidebar-heading-row">
        <h2 className="sidebar-heading">Projects</h2>
        <div className="sidebar-heading-actions">
        {showSyncButton(projects.length, sync) && (
          <Tooltip label={syncTooltip(sync)} side="right">
            {(trigger) => (
              <button
                type="button"
                className={`icon-button sidebar-add hoverable${syncMood(sync) === "problem" ? " failed" : ""}`}
                aria-label={SYNC_BUTTON}
                data-sync-button=""
                data-mood={syncMood(sync)}
                disabled={busy}
                onClick={onSync}
                {...trigger}
              >
                {syncMood(sync) === "off" ? <CloudOffIcon /> : syncMood(sync) === "on" ? <CloudIcon /> : <CloudAlertIcon />}
              </button>
            )}
          </Tooltip>
        )}
        <Tooltip label="New project" side="right">
          {(trigger) => (
            <button
              type="button"
              className="icon-button sidebar-add hoverable"
              aria-label="New project"
              disabled={busy}
              onClick={onNew}
              {...trigger}
            >
              <PlusIcon />
            </button>
          )}
        </Tooltip>
        </div>
      </div>
      {projects.length === 0 ? (
        <button type="button" className="sidebar-item sidebar-quiet hoverable" disabled={busy} onClick={onNew}>
          <span className="sidebar-label">New project</span>
        </button>
      ) : (
        <div
          className="sidebar-project-list"
          onDragOver={(e) => {
            // Past the last entry: the project goes to the end.
            if (dragging !== null && e.target === e.currentTarget) {
              e.preventDefault();
              setBefore(null);
            }
          }}
          onDragLeave={(e) => {
            // Let go out there, nothing is saved: no line says otherwise.
            if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setBefore(undefined);
          }}
          onDrop={(e) => {
            if (e.target !== e.currentTarget) return;
            e.preventDefault();
            finishDrag();
          }}
        >
          {projects.map((project) => (
            <div key={project.id} className="sidebar-project">
              {entry({ kind: "project", id: project.id }, project.name, <ProjectIcon icon={project.icon} />, undefined, project)}
            </div>
          ))}
          <div className="sidebar-drop-end" data-drop={dragging !== null && before === null ? "end" : undefined} />
          {(unfiled > 0 || scope.kind === "unfiled") &&
            entry(
              UNFILED,
              UNFILED_TITLE,
              <UnfiledIcon className="muted" />,
              unfiled > 0 ? <span className="sidebar-count">{unfiled}</span> : undefined,
            )}
        </div>
      )}
      {note !== null && (
        <p className="problem sidebar-note" role="alert">
          {note}
        </p>
      )}
      <ContextMenu request={menu} onClose={closeMenu} />
    </nav>
  );
}

/** Lucide `plus`, 16 px. */
function PlusIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.25" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M5 12h14" />
      <path d="M12 5v14" />
    </svg>
  );
}

