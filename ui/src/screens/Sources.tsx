import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import "./Sources.css";
import { commands, type AvailableView, type SourcesView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import {
  chosenKeys,
  filterItems,
  groupByOwner,
  nameOf,
  sourceItems,
  toSourcesView,
  type OwnerGroup,
  type SourceItem,
} from "./sources-list.ts";
import type { PardProject } from "./project-sources.ts";
import { EmptyState } from "./EmptyState.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { HintBar, useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";

type Load =
  | { name: "loading" }
  | { name: "failed"; problem: string }
  | { name: "ready"; items: SourceItem[]; available: AvailableView };

interface Props {
  initial: SourcesView;
  /** The signed-in user's login: their own repositories come first. `null` while unknown. */
  viewer: string | null;
  /** The pard projects, to say which hold each repository. */
  pardProjects: readonly PardProject[];
  /** Saved: the sources as the engine now has them. */
  onSaved: (sources: SourcesView) => void;
  /** Null on the first run, when there is nothing to go back to. */
  onBack: (() => void) | null;
  /** Opens the copy of a GitHub Project's planning; offered only once repositories are saved. */
  onCopy?: (() => void) | undefined;
}

/**
 * Picks the repositories to sync (ADR-0012 decision 6). Nothing is checked by default, so the
 * views are not flooded; what is already chosen starts checked. The repositories sit under their
 * owner: the user's own first, then the organizations by name. Up/Down move, Space toggles, Enter
 * saves, `/` searches and Esc goes back (or leaves the search). Saving keeps the GitHub Projects
 * the sources already had, which the engine still reads, without showing them.
 */
export function Sources({ initial, viewer, pardProjects, onSaved, onBack, onCopy }: Props) {
  const [load, setLoad] = useState<Load>({ name: "loading" });
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => chosenKeys(initial));
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [saving, setSaving] = useState<{ problem: string | null } | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const fetchAvailable = useCallback(() => {
    commands.availableSources().then(
      (available) => setLoad({ name: "ready", items: sourceItems(available, initial, pardProjects), available }),
      (e: unknown) => setLoad({ name: "failed", problem: problemText(e) }),
    );
  }, [initial, pardProjects]);

  useEffect(fetchAvailable, [fetchAvailable]);

  const retry = () => {
    setLoad({ name: "loading" });
    fetchAvailable();
  };

  const groups = useMemo(
    () => (load.name === "ready" ? groupByOwner(filterItems(load.items, query), viewer) : []),
    [load, query, viewer],
  );
  // The keys walk the groups in the order they are drawn.
  const shown = useMemo(() => groups.flatMap((g) => g.items), [groups]);
  const current = Math.min(active, Math.max(shown.length - 1, 0));

  useEffect(() => {
    if (load.name === "ready") list.current?.focus();
  }, [load.name]);

  useEffect(() => {
    document.getElementById(optionId(current))?.scrollIntoView({ block: "nearest" });
  }, [shown, current]);

  const toggle = (item: SourceItem | undefined) => {
    if (!item) return;
    setChosen((now) => {
      const next = new Set(now);
      if (next.has(item.key)) next.delete(item.key);
      else next.add(item.key);
      return next;
    });
  };

  const save = async () => {
    if (saving && saving.problem === null) return;
    const sources = toSourcesView(chosen, initial.projects);
    setSaving({ problem: null });
    try {
      await commands.setSources(sources);
    } catch (e) {
      setSaving({ problem: problemText(e) });
      return;
    }
    onSaved(sources);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const inSearch = e.target === search.current;
    // A focused button keeps its own Enter and Space.
    if (e.target instanceof HTMLButtonElement && pressed(e, "sources.save", "sources.toggle")) return;
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      setActive(Math.min(Math.max(current + step, 0), Math.max(shown.length - 1, 0)));
    } else if (pressed(e, "sources.toggle") && !inSearch) {
      e.preventDefault();
      toggle(shown[current]);
    } else if (pressed(e, "sources.save")) {
      e.preventDefault();
      void save();
    } else if (pressed(e, "sources.search") && !inSearch) {
      e.preventDefault();
      search.current?.focus();
    } else if (pressed(e, "sources.back")) {
      e.preventDefault();
      if (inSearch) list.current?.focus();
      else onBack?.();
    }
  };

  useHints("page", [hint("search", "sources.search")]);
  const count = chosen.size;

  const body = (
    <>
      <header className="sources-header">
        {/* Inside the app shell the title row names the page. */}
        {onBack === null && <h1 className="title2">Sources</h1>}
        <p className="secondary">Choose the repositories pard syncs.</p>
      </header>

      <span className="search">
        <input
          ref={search}
          className="field"
          type="search"
          placeholder="Search repositories"
          aria-label="Search sources" data-command="Search sources"
          aria-keyshortcuts={ariaKeys("sources.search")}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(0);
          }}
        />
      </span>

      {load.name === "loading" && (
        <div className="options-area">
          <EmptyState title="Loading what you can sync" text="Your repositories show up here in a moment." />
        </div>
      )}
      {load.name === "failed" && (
        <div className="stack-left">
          <p className="problem" role="alert">
            {load.problem}
          </p>
          <button type="button" className="button secondary" onClick={retry} data-command="Retry loading sources">
            Retry
          </button>
        </div>
      )}
      {load.name === "ready" && (
        <div className="source-frame">
          <div
            ref={list}
            className="source-list"
            role="listbox"
            aria-label="Sources"
            aria-multiselectable="true"
            tabIndex={0}
            aria-activedescendant={shown[current] ? optionId(current) : undefined}
          >
            {groups.length === 0 && (
              <div className="source-empty secondary">{emptyText(query)}</div>
            )}
            {groups.map(section)}
          </div>
        </div>
      )}

      <footer className="bar sources-footer">
        <span className="secondary" aria-live="polite">
          {count === 1 ? "1 chosen" : `${count} chosen`}
        </span>
        {saving?.problem && (
          <span className="problem" role="alert">
            {saving.problem}
          </span>
        )}
        <span className="spacer" />
        {onBack !== null && onCopy !== undefined && (
          <button type="button" className="button tertiary" onClick={onCopy}>
            Copy from a GitHub Project
          </button>
        )}
        {onBack && (
          <Tooltip label="Back" keys={chips("sources.back")}>
            {(trigger) => (
              <button type="button" className="button secondary" onClick={onBack} {...trigger}>
                Back
              </button>
            )}
          </Tooltip>
        )}
        <Tooltip label="Save" keys={chips("sources.save")}>
          {(trigger) => (
            <button
              type="button"
              className="button primary"
              onClick={() => void save()}
              data-command="Save sources"
              {...trigger}
            >
              Save
            </button>
          )}
        </Tooltip>
      </footer>
    </>
  );

  // The first setup has the whole window; later, Sources is a page inside the app shell.
  return onBack === null ? (
    <main className="screen sources" onKeyDown={onKeyDown}>
      {body}
      <HintBar />
    </main>
  ) : (
    <div className="page sources" onKeyDown={onKeyDown}>
      {body}
    </div>
  );

  /** The repositories of one owner, under its name. */
  function section(group: OwnerGroup) {
    return (
      <div key={group.owner} role="group" aria-label={group.owner} className="source-section">
        <div className="source-heading" aria-hidden="true">
          {group.owner}
        </div>
        <div className="source-card">{group.items.map(source)}</div>
      </div>
    );
  }

  function source(item: SourceItem) {
    const index = shown.indexOf(item);
    const checked = chosen.has(item.key);
    return (
      <div key={item.key} className="source-item">
        <div className={`source-row hoverable${index === current ? " active" : ""}`}>
          <div
            id={optionId(index)}
            role="option"
            aria-selected={checked}
            aria-label={[item.label, ...item.notes].join(", ")}
            data-command={`${checked ? "Remove" : "Choose"} ${item.label}`}
            className="source-option"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              setActive(index);
              toggle(item);
              list.current?.focus();
            }}
          >
            <span className={`checkbox${checked ? " checked" : ""}`} aria-hidden="true" />
            <span className="source-name">{nameOf(item.value)}</span>
            {item.notes.map((note) => (
              <span key={note} className="source-note">
                {note}
              </span>
            ))}
          </div>
        </div>
      </div>
    );
  }
}

function emptyText(query: string): string {
  return query.trim() ? "No repository matches." : "No repositories to show.";
}

/** By position in the filtered list: keys may hold characters an id should not. */
function optionId(index: number): string {
  return `source-${index}`;
}
