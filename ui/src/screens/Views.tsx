import "./Views.css";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { IssuesIcon, PinIcon } from "../icons/NavIcons.tsx";
import { ProjectIcon, SavedViewIcon } from "../icons/ProjectIcons.tsx";
import { isTyping } from "../shortcuts/go.ts";
import { hint } from "../shortcuts/hint-store.ts";
import { useHints } from "../shortcuts/Keys.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";
import type { Store } from "../store/store.ts";
import { EmptyState } from "./EmptyState.tsx";
import type { PardProject } from "./project-sources.ts";
import {
  groupViewsByScope,
  summarizeView,
  viewMatchCount,
  type SavedView,
} from "./saved-views.ts";
import { plural } from "./sync-info.ts";
import { Tooltip } from "./Tooltip.tsx";

interface Props {
  views: readonly SavedView[];
  projects: readonly PardProject[];
  repos: readonly string[];
  store: Store;
  note: string | null;
  keysOff: boolean;
  onOpenView: (view: SavedView) => void;
  onNewView: () => void;
  onEditView: (id: string) => void;
  onTogglePin: (id: string) => void;
  onDeleteView: (id: string) => void;
}

/**
 * The Views screen: lists every saved view grouped by project (and All issues), with search,
 * live issue counts, one-click pin/unpin to the sidebar (inside the view's project), and keyboard
 * navigation (`J`/`K`, `Enter` open, `C` new, `E` edit, `/` search).
 */
export function Views({
  views,
  projects,
  repos,
  store,
  note,
  keysOff,
  onOpenView,
  onNewView,
  onEditView,
  onTogglePin,
  onDeleteView,
}: Props) {
  const [query, setQuery] = useState("");
  const [activeId, setActiveId] = useState<string | null>(views[0]?.id ?? null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (q === "") return views;
    return views.filter((v) => {
      const projectName = v.project_id ? (projects.find((p) => p.id === v.project_id)?.name ?? "") : "all issues";
      const summary = summarizeView(v).join(" ");
      return `${v.name} ${projectName} ${summary}`.toLowerCase().includes(q);
    });
  }, [views, projects, query]);

  const groups = useMemo(() => groupViewsByScope(filtered, projects), [filtered, projects]);
  const flat = useMemo(() => groups.flatMap((g) => g.views), [groups]);
  const focusedId = flat.some((v) => v.id === activeId) ? activeId : (flat[0]?.id ?? null);
  const focusedView = flat.find((v) => v.id === focusedId) ?? null;

  useHints(
    "page",
    useMemo(
      () =>
        keysOff
          ? []
          : [
              hint("new view", "list.create"),
              ...(focusedView !== null
                ? [hint("open", "row.open"), hint("edit", "list.edit"), hint("move", "row.down", "row.up")]
                : []),
              hint("search", "list.search"),
            ],
      [keysOff, focusedView],
    ),
  );

  useLayoutEffect(() => {
    if (keysOff) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (isTyping(e.target)) {
        if (pressed(e, "field.leave")) {
          e.preventDefault();
          if (query !== "") setQuery("");
          else searchRef.current?.blur();
        }
        return;
      }
      if (pressed(e, "list.search")) {
        e.preventDefault();
        searchRef.current?.focus();
      } else if (pressed(e, "list.create")) {
        e.preventDefault();
        onNewView();
      } else if (pressed(e, "row.down", "row.up") && flat.length > 0) {
        e.preventDefault();
        const step = pressed(e, "row.down") ? 1 : -1;
        const idx = flat.findIndex((v) => v.id === focusedId);
        const next = idx < 0 ? 0 : Math.min(Math.max(idx + step, 0), flat.length - 1);
        const target = flat[next];
        if (target) setActiveId(target.id);
      } else if (pressed(e, "row.open") && focusedView !== null) {
        if (document.activeElement?.closest("button")) return;
        e.preventDefault();
        onOpenView(focusedView);
      } else if (pressed(e, "list.edit") && focusedView !== null) {
        e.preventDefault();
        onEditView(focusedView.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [keysOff, query, flat, focusedId, focusedView, onNewView, onOpenView, onEditView]);

  return (
    <div className="page">
      <section className="views-screen" aria-label="Views">
        <div className="views-toolbar">
          <div className="views-search">
            <input
              ref={searchRef}
              type="search"
              className="field"
              placeholder="Filter views"
              aria-label="Filter views"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <span className="views-spacer" />
          <Tooltip label="New view" keys={chips("list.create")} side="top">
            {(trigger) => (
              <button type="button" className="button primary" onClick={onNewView} {...trigger}>
                New view
              </button>
            )}
          </Tooltip>
        </div>

        {note !== null && (
          <p className="problem" role="alert">
            {note}
          </p>
        )}

        {views.length === 0 ? (
          <EmptyState
            title="No views yet"
            text="Save filtered lists or boards and pin them inside your projects in the sidebar."
          >
            <button type="button" className="button secondary" onClick={onNewView}>
              New view
            </button>
          </EmptyState>
        ) : groups.length === 0 ? (
          <EmptyState
            title="No views match"
            text="Try another search term or clear the filter."
          >
            <button type="button" className="button secondary" onClick={() => setQuery("")}>
              Clear filter
            </button>
          </EmptyState>
        ) : (
          <div ref={listRef} className="views-body">
            {groups.map((group) => (
              <div key={group.id} className="views-group">
                <h2 className="views-group-heading">
                  {group.project !== null ? <ProjectIcon icon={group.project.icon} color={group.project.color} /> : <IssuesIcon />}
                  <span>{group.label}</span>
                </h2>
                <div className="views-list" role="listbox" aria-label={`${group.label} views`}>
                  {group.views.map((view) => {
                    const active = view.id === focusedId;
                    const count = viewMatchCount(view, store, projects, repos);
                    const summary = summarizeView(view).join(" · ");
                    const pinTip = view.pinned
                      ? "Unpin from sidebar"
                      : group.project !== null
                        ? `Pin inside ${group.project.name}`
                        : "Pin under Views";
                    return (
                      <div
                        key={view.id}
                        role="option"
                        aria-selected={active}
                        tabIndex={active ? 0 : -1}
                        className={`views-row${active ? " active" : ""}`}
                        onClick={(e) => {
                          if (e.target instanceof Element && e.target.closest(".views-row-actions") !== null) return;
                          setActiveId(view.id);
                          onOpenView(view);
                        }}
                        onKeyDown={(e) => {
                          if (pressed(e, "row.open")) {
                            e.preventDefault();
                            onOpenView(view);
                          }
                        }}
                      >
                        <span className="views-row-icon">
                          <SavedViewIcon icon={view.icon} color={view.color} />
                        </span>
                        <span className="views-row-main">
                          <span className="views-row-name">{view.name}</span>
                          <span className="views-row-meta">{summary}</span>
                        </span>
                        <span className="views-row-count num">{plural(count, "issue", "issues")}</span>
                        <span className="views-row-actions">
                          <Tooltip label={pinTip} side="top">
                            {(trigger) => (
                              <button
                                type="button"
                                className="views-pin-btn"
                                aria-label={pinTip}
                                aria-pressed={view.pinned}
                                onClick={() => onTogglePin(view.id)}
                                {...trigger}
                              >
                                <PinIcon />
                              </button>
                            )}
                          </Tooltip>
                          <button
                            type="button"
                            className="button tertiary"
                            onClick={() => onEditView(view.id)}
                          >
                            Edit
                          </button>
                          <button
                            type="button"
                            className="button tertiary"
                            onClick={() => onDeleteView(view.id)}
                          >
                            Delete
                          </button>
                        </span>
                      </div>
                    );
                  })}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
