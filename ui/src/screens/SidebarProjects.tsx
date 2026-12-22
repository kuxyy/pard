import { useCallback, useRef, useState, type DragEvent, type KeyboardEvent, type MouseEvent } from "react";
import { PlusIcon } from "../icons/GitHubIcons.tsx";
import { CloudAlertIcon, CloudIcon, CloudOffIcon, IssuesIcon, SidebarChevron } from "../icons/NavIcons.tsx";
import { ProjectIcon, SavedViewIcon, UnfiledIcon } from "../icons/ProjectIcons.tsx";
import { pressed } from "../shortcuts/registry.ts";
import { ContextMenu, type ContextMenuRequest } from "./ContextMenu.tsx";
import { menuAt } from "./context-menu.ts";
import type { PardProject } from "./project-sources.ts";
import { showSyncButton, SYNC_BUTTON, syncMood, syncTooltip } from "./project-sync.ts";
import { pinnedViewsForProject, summarizeView, viewEntryKey, type SavedView } from "./saved-views.ts";
import type { ProjectSync } from "../store/store.ts";
import { scopeKey, UNFILED, UNFILED_TITLE, type Scope } from "./scope.ts";
import { dropOrder, pinnedViewMenu, projectMenu } from "./sidebar-projects.ts";
import { Tooltip, type TooltipLine } from "./Tooltip.tsx";

interface Props {
  projects: readonly PardProject[];
  /** Saved views across the workspace; pinned views of each project render inside it. */
  savedViews: readonly SavedView[];
  /** Currently open saved view id, when viewing issues through a saved view. */
  activeViewId: string | null;
  /** Project ids currently collapsed by the user. */
  collapsedProjects: readonly string[];
  /** The open issues no project holds. */
  unfiled: number;
  scope: Scope;
  /** The issues screen is visible (list, board or detail). */
  onIssues: boolean;
  /** A dialog or a menu of the page holds the keys. */
  busy: boolean;
  /** The tooltip of a scope's entry: its name, and the keys that reach the open one's views. */
  lines: (scope: Scope, name: string) => readonly TooltipLine[];
  /** Why the last reorder was refused, until the next change. */
  note: string | null;
  onOpenScope: (scope: Scope) => void;
  onToggleProject: (id: string) => void;
  onOpenView: (view: SavedView) => void;
  onNewViewForProject: (projectId: string) => void;
  onEditView: (id: string) => void;
  onUnpinView: (id: string) => void;
  onDeleteView: (id: string) => void;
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
 * The sidebar's Projects section: expandable project groups in the user's order, each showing
 * its Issues and any views pinned to it, followed by "Not in a project" while open issues sit
 * outside every project.
 */
export function SidebarProjects({
  projects,
  savedViews,
  activeViewId,
  collapsedProjects,
  unfiled,
  scope,
  onIssues,
  busy,
  lines,
  note,
  onOpenScope,
  onToggleProject,
  onOpenView,
  onNewViewForProject,
  onEditView,
  onUnpinView,
  onDeleteView,
  onNew,
  sync,
  onSync,
  onEdit,
  onMove,
  onReorder,
  onDelete,
}: Props) {
  const ids = projects.map((p) => p.id);
  const [menu, setMenu] = useState<ContextMenuRequest | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const draggingRef = useRef<string | null>(null);
  // Where the dragged project would land: before this project, or `null` at the end.
  const [before, setBefore] = useState<string | null | undefined>(undefined);

  const closeMenu = useCallback(() => {
    setMenu(null);
    opener.current?.focus();
  }, []);

  const openProjectMenu = (project: PardProject, target: HTMLElement, pointer: { x: number; y: number } | null) => {
    opener.current = target;
    const box = target.getBoundingClientRect();
    setMenu({
      label: `${project.name} actions`,
      entries: projectMenu(ids, project.id, {
        newView: () => onNewViewForProject(project.id),
        edit: () => onEdit(project.id),
        move: (by) => onMove(project.id, by),
        remove: () => onDelete(project.id),
      }),
      ...menuAt(pointer, pointer === null ? box : undefined, { width: window.innerWidth, height: window.innerHeight }),
    });
  };

  const openViewMenu = (view: SavedView, target: HTMLElement, pointer: { x: number; y: number } | null) => {
    opener.current = target;
    const box = target.getBoundingClientRect();
    setMenu({
      label: `${view.name} actions`,
      entries: pinnedViewMenu({
        edit: () => onEditView(view.id),
        unpin: () => onUnpinView(view.id),
        remove: () => onDeleteView(view.id),
      }),
      ...menuAt(pointer, pointer === null ? box : undefined, { width: window.innerWidth, height: window.innerHeight }),
    });
  };

  const onDragOver = (e: DragEvent<HTMLElement>, id: string) => {
    if (draggingRef.current === null) return;
    e.preventDefault();
    const box = e.currentTarget.getBoundingClientRect();
    const upper = e.clientY < box.top + box.height / 2;
    const next = upper ? id : (ids[ids.indexOf(id) + 1] ?? null);
    setBefore(next);
  };
  const endDrag = () => {
    draggingRef.current = null;
    setDragging(null);
    setBefore(undefined);
  };
  const finishDrag = () => {
    const active = draggingRef.current;
    if (active !== null && before !== undefined) {
      const order = dropOrder(ids, active, before);
      if (order !== null) onReorder(order);
    }
    endDrag();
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
            if (draggingRef.current !== null && e.target === e.currentTarget) {
              e.preventDefault();
              setBefore(null);
            }
          }}
          onDragLeave={(e) => {
            if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setBefore(undefined);
          }}
          onDrop={(e) => {
            if (e.target !== e.currentTarget) return;
            e.preventDefault();
            finishDrag();
          }}
        >
          {projects.map((project) => {
            const projectScope: Scope = { kind: "project", id: project.id };
            const key = scopeKey(projectScope);
            const expanded = !collapsedProjects.includes(project.id);
            const pinned = pinnedViewsForProject(savedViews, project.id);
            const isProjectIssuesCurrent = onIssues && activeViewId === null && scopeKey(scope) === key;
            const isPinnedViewCurrent = onIssues && activeViewId !== null && pinned.some((v) => v.id === activeViewId);
            const activeWhileCollapsed = !expanded && (isProjectIssuesCurrent || isPinnedViewCurrent);

            return (
              <div
                key={project.id}
                className="sidebar-project"
                onDragOver={(e) => {
                  if (draggingRef.current !== null) e.preventDefault();
                }}
              >
                <Tooltip label={project.name} side="right">
                  {(trigger) => (
                    <button
                      type="button"
                      className="sidebar-item sidebar-project-toggle hoverable"
                      data-project={project.id}
                      data-drop={dragging !== null && before === project.id ? "before" : undefined}
                      aria-expanded={expanded}
                      aria-current={activeWhileCollapsed ? "page" : undefined}
                      disabled={busy}
                      draggable={!busy}
                      {...trigger}
                      onClick={() => onToggleProject(project.id)}
                      onContextMenu={(e: MouseEvent<HTMLElement>) => {
                        e.preventDefault();
                        openProjectMenu(project, e.currentTarget, { x: e.clientX, y: e.clientY });
                      }}
                      onKeyDown={(e: KeyboardEvent<HTMLElement>) => {
                        if (!pressed(e, "list.menu")) return;
                        e.stopPropagation();
                        e.preventDefault();
                        openProjectMenu(project, e.currentTarget, null);
                      }}
                      onDragStart={(e: DragEvent<HTMLElement>) => {
                        e.dataTransfer.effectAllowed = "move";
                        e.dataTransfer.setData("text/plain", project.id);
                        draggingRef.current = project.id;
                        setDragging(project.id);
                      }}
                      onDragEnter={(e: DragEvent<HTMLElement>) => onDragOver(e, project.id)}
                      onDragOver={(e: DragEvent<HTMLElement>) => onDragOver(e, project.id)}
                      onDragEnd={endDrag}
                      onDrop={(e: DragEvent<HTMLElement>) => {
                        e.preventDefault();
                        finishDrag();
                      }}
                    >
                      <ProjectIcon icon={project.icon} color={project.color} />
                      <span className="sidebar-label">{project.name}</span>
                      <SidebarChevron expanded={expanded} />
                    </button>
                  )}
                </Tooltip>
                {expanded && (
                  <div className="sidebar-tree-children" role="group" aria-label={project.name}>
                    <Tooltip lines={lines(projectScope, `${project.name} issues`)} side="right">
                      {(trigger) => (
                        <button
                          type="button"
                          className="sidebar-item sidebar-child hoverable"
                          data-entry={key}
                          aria-current={isProjectIssuesCurrent ? "page" : undefined}
                          disabled={busy}
                          {...trigger}
                          onClick={() => onOpenScope(projectScope)}
                        >
                          <IssuesIcon />
                          <span className="sidebar-label">Issues</span>
                        </button>
                      )}
                    </Tooltip>
                    {pinned.map((view) => {
                      const vKey = viewEntryKey(view.id);
                      const summary = summarizeView(view).join(" · ");
                      return (
                        <Tooltip key={view.id} lines={[{ label: view.name }, { label: summary }]} side="right">
                          {(trigger) => (
                            <button
                              type="button"
                              className="sidebar-item sidebar-child hoverable"
                              data-entry={vKey}
                              aria-current={onIssues && activeViewId === view.id ? "page" : undefined}
                              disabled={busy}
                              {...trigger}
                              onClick={() => onOpenView(view)}
                              onContextMenu={(e: MouseEvent<HTMLElement>) => {
                                e.preventDefault();
                                openViewMenu(view, e.currentTarget, { x: e.clientX, y: e.clientY });
                              }}
                              onKeyDown={(e: KeyboardEvent<HTMLElement>) => {
                                if (!pressed(e, "list.menu")) return;
                                e.stopPropagation();
                                e.preventDefault();
                                openViewMenu(view, e.currentTarget, null);
                              }}
                            >
                              <SavedViewIcon icon={view.icon} color={view.color} />
                              <span className="sidebar-label">{view.name}</span>
                            </button>
                          )}
                        </Tooltip>
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })}
          <div className="sidebar-drop-end" data-drop={dragging !== null && before === null ? "end" : undefined} />
          {(unfiled > 0 || scope.kind === "unfiled") && (
            <Tooltip lines={lines(UNFILED, UNFILED_TITLE)} side="right">
              {(trigger) => (
                <button
                  type="button"
                  className="sidebar-item hoverable"
                  data-entry={scopeKey(UNFILED)}
                  aria-current={onIssues && activeViewId === null && scope.kind === "unfiled" ? "page" : undefined}
                  disabled={busy}
                  {...trigger}
                  onClick={() => onOpenScope(UNFILED)}
                >
                  <UnfiledIcon className="muted" />
                  <span className="sidebar-label">{UNFILED_TITLE}</span>
                  {unfiled > 0 && <span className="sidebar-count">{unfiled}</span>}
                </button>
              )}
            </Tooltip>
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
