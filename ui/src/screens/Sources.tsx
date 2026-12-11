import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands, type AvailableView, type ProjectMappingView_Serialize, type SourcesView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { projectById, type Project, type Store } from "../store/store.ts";
import {
  chosenKeys,
  filterItems,
  projectTitles,
  sourceItems,
  toSourcesView,
  type SourceItem,
} from "./sources-list.ts";
import { ProjectMapping } from "./ProjectMapping.tsx";
import { EmptyState } from "./EmptyState.tsx";

type Load =
  | { name: "loading" }
  | { name: "failed"; problem: string }
  | { name: "ready"; items: SourceItem[]; available: AvailableView };

/** A mapping picked here, shown until the engine sends the Project again (`changed`). */
interface Picked {
  base: Project;
  mapping: ProjectMappingView_Serialize;
}

interface Props {
  initial: SourcesView;
  /** The chosen Projects' fields and mapping, for the line under each one. */
  store: Store;
  onSaved: (sources: SourcesView) => void;
  /** Null on the first run, when there is nothing to go back to. */
  onBack: (() => void) | null;
}

/**
 * Picks the repositories and Projects to sync. Nothing is checked by default, so the views are
 * not flooded; what is already chosen starts checked. Up/Down move, Space toggles, Enter saves,
 * `/` searches and Esc goes back (or leaves the search).
 */
export function Sources({ initial, store, onSaved, onBack }: Props) {
  const [load, setLoad] = useState<Load>({ name: "loading" });
  const [chosen, setChosen] = useState<Set<string>>(() => chosenKeys(initial));
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [saving, setSaving] = useState<{ problem: string | null } | null>(null);
  const [picked, setPicked] = useState<ReadonlyMap<string, Picked>>(new Map());
  const [mappingProblem, setMappingProblem] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const fetchAvailable = useCallback(() => {
    commands.availableSources().then(
      (available) => setLoad({ name: "ready", items: sourceItems(available), available }),
      (e: unknown) => setLoad({ name: "failed", problem: problemText(e) }),
    );
  }, []);

  useEffect(fetchAvailable, [fetchAvailable]);

  const retry = () => {
    setLoad({ name: "loading" });
    fetchAvailable();
  };

  const shown = useMemo(() => (load.name === "ready" ? filterItems(load.items, query) : []), [load, query]);
  const current = Math.min(active, Math.max(shown.length - 1, 0));
  const repos = shown.filter((i) => i.kind === "repo");
  const projects = shown.filter((i) => i.kind === "project");

  useEffect(() => {
    if (load.name === "ready") list.current?.focus();
  }, [load.name]);

  useEffect(() => {
    document.getElementById(optionId(current))?.scrollIntoView({ block: "nearest" });
  }, [shown, current]);

  const toggle = (item: SourceItem | undefined) => {
    if (!item) return;
    setChosen((prev) => {
      const next = new Set(prev);
      if (next.has(item.key)) next.delete(item.key);
      else next.add(item.key);
      return next;
    });
  };

  const save = async () => {
    if (saving && saving.problem === null) return;
    const sources = toSourcesView(chosen, projectTitles(initial, load.name === "ready" ? load.available : null));
    setSaving({ problem: null });
    try {
      await commands.setSources(sources);
      onSaved(sources);
    } catch (e) {
      setSaving({ problem: problemText(e) });
    }
  };

  const changeMapping = (project: Project, mapping: ProjectMappingView_Serialize) => {
    setMappingProblem(null);
    setPicked((prev) => new Map(prev).set(project.id, { base: project, mapping }));
    commands.setProjectMapping(project.id, mapping).catch((e: unknown) => {
      setPicked((prev) => {
        const next = new Map(prev);
        next.delete(project.id);
        return next;
      });
      setMappingProblem(problemText(e));
    });
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const inSearch = e.target === search.current;
    // Esc on a field of the mapping line gives the keys back to the list.
    if (e.key === "Escape" && e.target instanceof Element && e.target.closest(".mapping") !== null) {
      e.preventDefault();
      list.current?.focus();
      return;
    }
    // A focused button keeps its own Enter and Space.
    if (e.target instanceof HTMLButtonElement && (e.key === "Enter" || e.key === " ")) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      setActive(Math.min(Math.max(current + step, 0), Math.max(shown.length - 1, 0)));
    } else if (e.key === " " && !inSearch) {
      e.preventDefault();
      toggle(shown[current]);
    } else if (e.key === "Enter") {
      e.preventDefault();
      void save();
    } else if (e.key === "/" && !inSearch) {
      e.preventDefault();
      search.current?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (inSearch) list.current?.focus();
      else onBack?.();
    }
  };

  const count = chosen.size;

  return (
    <main className="screen sources" onKeyDown={onKeyDown}>
      <header className="bar">
        <h1 className="title2">Sources</h1>
        <p className="secondary">Choose what to sync. Nothing is chosen until you check it.</p>
      </header>

      <span className="search">
        <input
          ref={search}
          className="field"
          type="search"
          placeholder="Search repositories and Projects"
          aria-label="Search sources"
          aria-keyshortcuts="/"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(0);
          }}
        />
        <kbd className="key search-key" aria-hidden="true">
          /
        </kbd>
      </span>

      {load.name === "loading" && (
        <div className="options-area">
          <EmptyState title="Loading what you can sync" text="Your repositories and Projects show up here in a moment." />
        </div>
      )}
      {load.name === "failed" && (
        <div className="stack-left">
          <p className="problem" role="alert">
            {load.problem}
          </p>
          <button type="button" className="button secondary" onClick={retry}>
            Retry
          </button>
        </div>
      )}
      {load.name === "ready" && (
        <div
          ref={list}
          className="options"
          role="listbox"
          aria-label="Sources"
          aria-multiselectable="true"
          tabIndex={0}
          aria-activedescendant={shown[current] ? optionId(current) : undefined}
        >
          {section("Repositories", repos, "No repository matches.")}
          {section("Projects", projects, "No Project matches.")}
        </div>
      )}

      <footer className="bar actions">
        <span className="secondary" aria-live="polite">
          {count === 1 ? "1 chosen" : `${count} chosen`}
        </span>
        {mappingProblem && (
          <span className="problem" role="alert">
            {mappingProblem}
          </span>
        )}
        {saving?.problem && (
          <span className="problem" role="alert">
            {saving.problem}
          </span>
        )}
        <span className="spacer" />
        {onBack && (
          <button type="button" className="button secondary" onClick={onBack}>
            Back <kbd className="key">Esc</kbd>
          </button>
        )}
        <button type="button" className="button primary" onClick={() => void save()}>
          Save <kbd className="key">↵</kbd>
        </button>
      </footer>
    </main>
  );

  function mappingLine(item: SourceItem) {
    return mappingLineFor(projectById(store, item.value), picked.get(item.value), changeMapping, `${item.key}:mapping`);
  }

  function section(title: string, items: SourceItem[], empty: string) {
    return (
      <div role="group" aria-label={title} className="group">
        <div className="group-header" aria-hidden="true">
          {title}
        </div>
        {items.length === 0 && <div className="secondary row-note">{empty}</div>}
        {items.map((item) => {
          const checked = chosen.has(item.key);
          return [
            <div
              key={item.key}
              id={optionId(shown.indexOf(item))}
              role="option"
              aria-selected={checked}
              className={`option${item === shown[current] ? " active" : ""}`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                setActive(shown.indexOf(item));
                toggle(item);
                list.current?.focus();
              }}
            >
              <span className={`checkbox${checked ? " checked" : ""}`} aria-hidden="true" />
              <span className="option-label">{item.label}</span>
              {item.notes.map((note) => (
                <span key={note} className="note">
                  {note}
                </span>
              ))}
            </div>,
            item.kind === "project" && checked ? mappingLine(item) : null,
          ];
        })}
      </div>
    );
  }
}

/** The line under a chosen Project: its mapped fields once read, a quiet note until then. */
function mappingLineFor(
  project: Project | undefined,
  picked: Picked | undefined,
  onChange: (project: Project, mapping: ProjectMappingView_Serialize) => void,
  key: string,
) {
  if (project === undefined || !project.fields_loaded) {
    return (
      <div key={key} className="mapping">
        Fields detected on first read
      </div>
    );
  }
  const mapping = picked !== undefined && picked.base === project ? picked.mapping : project.mapping;
  return <ProjectMapping key={key} project={project} mapping={mapping} onChange={(m) => onChange(project, m)} />;
}

/** By position in the filtered list: keys may hold characters an id should not. */
function optionId(index: number): string {
  return `source-${index}`;
}
