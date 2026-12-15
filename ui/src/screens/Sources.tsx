import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  commands,
  type AvailableView,
  type InitialReadView,
  type ProjectMappingView_Serialize,
  type SourcesView,
} from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { projectById, type Project, type Store } from "../store/store.ts";
import {
  ADDED_FIELD,
  chosenKeys,
  filterItems,
  projectTitles,
  sourceItems,
  toSourcesView,
  type AddableRole,
  type SourceItem,
} from "./sources-list.ts";
import {
  addIssuesLabel,
  checkedRepos,
  createByDefault,
  defaultProjectTitle,
  newProjectId,
  openIssueCount,
  withNewProject,
  workflowsUrl,
  type CreatedProject,
} from "./new-project.ts";
import { ProjectMapping } from "./ProjectMapping.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { HintBar, useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";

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
  /** Each source's first read, to know whether the open issues can be counted yet. */
  reads: readonly InitialReadView[];
  /** Saved; with the Project created for the chosen repositories, if one was. */
  onSaved: (sources: SourcesView, created: CreatedProject | null) => void;
  /** Null on the first run, when there is nothing to go back to. */
  onBack: (() => void) | null;
}

/**
 * Picks the repositories and Projects to sync. Nothing is checked by default, so the views are
 * not flooded; what is already chosen starts checked. Up/Down move, Space toggles, Enter saves,
 * `/` searches and Esc goes back (or leaves the search).
 *
 * With a repository checked, the same step offers to create a Project for the chosen
 * repositories (ADR-0011 decision 2): checked only on the first setup and while no Project is
 * checked, unchecked for good once repositories were saved without a Project, never required,
 * with an editable title and, checked too, the open issues of those repositories. `Tab` reaches
 * it from the list; `Esc` in it gives the keys back to the list.
 *
 * Under each chosen Project, its mapping line ends with pard's auto-add for it (ADR-0011
 * decision 6), on or off, and a note under it tells pard's auto-add from GitHub's, with a link to
 * the Project's Workflows page (decision 8 as the owner narrowed it on 2026-12-11).
 */
export function Sources({ initial, store, reads, onSaved, onBack }: Props) {
  const [load, setLoad] = useState<Load>({ name: "loading" });
  const [chosen, setChosen] = useState<Set<string>>(() => chosenKeys(initial));
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [saving, setSaving] = useState<{ problem: string | null } | null>(null);
  const [picked, setPicked] = useState<ReadonlyMap<string, Picked>>(new Map());
  const [mappingProblem, setMappingProblem] = useState<string | null>(null);
  // The new Project: `null` until the user touches it, then what they chose or typed.
  const [createChoice, setCreateChoice] = useState<boolean | null>(null);
  const [titleChoice, setTitleChoice] = useState<string | null>(null);
  const [addIssues, setAddIssues] = useState(true);
  // What the engine remembers about creating a Project; `null` until it answers.
  const [createChecked, setCreateChecked] = useState<boolean | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const fetchAvailable = useCallback(() => {
    commands.availableSources().then(
      (available) => setLoad({ name: "ready", items: sourceItems(available, initial), available }),
      (e: unknown) => setLoad({ name: "failed", problem: problemText(e) }),
    );
  }, [initial]);

  useEffect(fetchAvailable, [fetchAvailable]);

  useEffect(() => {
    // Unknown, the first-setup rule alone decides.
    commands.createProjectChecked().then(setCreateChecked, () => undefined);
  }, []);

  // GitHub's workflows move no ETag (Issue #35): read them once when Sources opens, so "Initial
  // status" says what GitHub does today. Best effort: the periodic read catches up anyway. Once
  // per opening, even when an effect runs twice, since each read spends a GraphQL point.
  const workflowsAsked = useRef(false);
  useEffect(() => {
    if (workflowsAsked.current || initial.projects.length === 0) return;
    workflowsAsked.current = true;
    commands.refreshProjectWorkflows(null).catch(() => undefined);
  }, [initial]);

  const retry = () => {
    setLoad({ name: "loading" });
    fetchAvailable();
  };

  const shown = useMemo(() => (load.name === "ready" ? filterItems(load.items, query) : []), [load, query]);
  const current = Math.min(active, Math.max(shown.length - 1, 0));
  const shownRepos = shown.filter((i) => i.kind === "repo");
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

  const repos = checkedRepos(chosen);
  const offerCreate = repos.length > 0;
  const create = offerCreate && (createChoice ?? createByDefault(initial, chosen, createChecked));
  const title = titleChoice ?? defaultProjectTitle(repos);
  const issueCount = openIssueCount(store, repos, initial, reads);

  const save = async () => {
    if (saving && saving.problem === null) return;
    if (create && title.trim() === "") {
      setSaving({ problem: "Give the new Project a title, or uncheck it." });
      return;
    }
    const sources = toSourcesView(chosen, projectTitles(initial, load.name === "ready" ? load.available : null));
    setSaving({ problem: null });
    try {
      await commands.setSources(sources);
    } catch (e) {
      setSaving({ problem: problemText(e) });
      return;
    }
    if (!create) {
      // From now on the step comes unchecked. Losing this only checks it once more.
      if (repos.length > 0) await commands.declineProject().catch(() => undefined);
      onSaved(sources, null);
      return;
    }
    const id = newProjectId();
    const name = title.trim();
    try {
      await commands.createProject(id, name, repos, addIssues);
    } catch (e) {
      setSaving({ problem: `Sources saved; the Project was not created: ${problemText(e)}` });
      return;
    }
    onSaved(withNewProject(sources, id, name), { id, title: name, url: null });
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

  const addField = (project: Project, role: AddableRole) => {
    setMappingProblem(null);
    commands.addProjectField(project.id, ADDED_FIELD[role]).catch((e: unknown) => setMappingProblem(problemText(e)));
  };

  // Turned on or off at once on screen, until the engine's `changed` brings the Project back.
  const [autoAdd, setAutoAdd] = useState<ReadonlyMap<string, { base: Project; on: boolean }>>(new Map());
  const toggleAutoAdd = (project: Project, on: boolean) => {
    setMappingProblem(null);
    setAutoAdd((prev) => new Map(prev).set(project.id, { base: project, on }));
    commands.setAutoAdd(project.id, on).catch((e: unknown) => {
      setAutoAdd((prev) => {
        const next = new Map(prev);
        next.delete(project.id);
        return next;
      });
      setMappingProblem(problemText(e));
    });
  };

  // Picked at once on screen, until the engine's `changed` brings the Project back.
  const [initialStatus, setInitialStatus] = useState<ReadonlyMap<string, { base: Project; optionId: string | null }>>(
    new Map(),
  );
  const pickInitialStatus = (project: Project, optionId: string | null) => {
    setMappingProblem(null);
    // A refusal goes back to what was shown before, not to the engine's last word.
    const before = initialStatus.get(project.id);
    setInitialStatus((prev) => new Map(prev).set(project.id, { base: project, optionId }));
    commands.setInitialStatus(project.id, optionId).catch((e: unknown) => {
      setInitialStatus((prev) => {
        const next = new Map(prev);
        if (before === undefined) next.delete(project.id);
        else next.set(project.id, before);
        return next;
      });
      setMappingProblem(problemText(e));
    });
  };

  const openWorkflows = (project: Project, url: string) => {
    setMappingProblem(null);
    commands.openWorkflows(project.id, workflowsUrl(url)).catch((e: unknown) => setMappingProblem(problemText(e)));
  };

  const refreshWorkflows = (project: Project) => {
    setMappingProblem(null);
    commands.refreshProjectWorkflows(project.id).catch((e: unknown) => setMappingProblem(problemText(e)));
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const inSearch = e.target === search.current;
    // The new Project's fields keep their own keys; Esc gives the keys back to the list and
    // Enter still saves.
    if (e.target instanceof Element && e.target.closest(".create-project") !== null) {
      if (pressed(e, "dialog.cancel")) {
        e.preventDefault();
        list.current?.focus();
        return;
      }
      if (!pressed(e, "sources.save")) return;
    }
    // Esc on a field of the mapping line gives the keys back to the list.
    if (pressed(e, "dialog.cancel") && e.target instanceof Element && e.target.closest(".mapping") !== null) {
      e.preventDefault();
      list.current?.focus();
      return;
    }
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
      <header className="bar">
        {/* Inside the app shell the title row names the page. */}
        {onBack === null && <h1 className="title2">Sources</h1>}
        <p className="secondary">Choose what to sync. Nothing is chosen until you check it.</p>
      </header>

      <span className="search">
        <input
          ref={search}
          className="field"
          type="search"
          placeholder="Search repositories and Projects"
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
          <EmptyState title="Loading what you can sync" text="Your repositories and Projects show up here in a moment." />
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
        <div
          ref={list}
          className="options"
          role="listbox"
          aria-label="Sources"
          aria-multiselectable="true"
          tabIndex={0}
          aria-activedescendant={shown[current] ? optionId(current) : undefined}
        >
          {section("Repositories", shownRepos, "No repository matches.")}
          {section("Projects", projects, "No Project matches.")}
        </div>
      )}

      {load.name === "ready" && offerCreate && (
        <section className="create-project" aria-label="New Project">
          <label className="check-row">
            <input
              type="checkbox"
              className="checkbox"
              checked={create} data-command="Toggle create a Project"
              onChange={(e) => setCreateChoice(e.target.checked)}
            />
            <span>Create a Project for {repos.length === 1 ? "this repository" : "these repositories"}</span>
          </label>
          {create && (
            <div className="create-fields">
              <label className="create-title">
                <span className="secondary">Title</span>
                <input
                  className="field"
                  value={title}
                  aria-label="Project title" data-command="Edit project title"
                  onChange={(e) => setTitleChoice(e.target.value)}
                />
              </label>
              <label className="check-row">
                <input
                  type="checkbox"
                  className="checkbox"
                  checked={addIssues} data-command="Toggle adding open issues"
                  onChange={(e) => setAddIssues(e.target.checked)}
                />
                <span>{addIssuesLabel(issueCount, repos.length)}</span>
              </label>
              <p className="secondary create-note">
                With Status, Priority, Cycle and Estimate set up, linked to{" "}
                {repos.length === 1 ? repos[0] : `${repos.length} repositories`}. Created on GitHub in the background.
              </p>
            </div>
          )}
        </section>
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
            <button type="button" className="button primary" onClick={() => void save()} data-command="Save sources" {...trigger}>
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

  function mappingLine(item: SourceItem) {
    const project = projectById(store, item.value);
    const shown = autoAdd.get(item.value);
    const initialPick = initialStatus.get(item.value);
    return mappingLineFor(
      project,
      picked.get(item.value),
      changeMapping,
      addField,
      shown !== undefined && shown.base === project ? shown.on : (project?.auto_add ?? true),
      toggleAutoAdd,
      repos,
      initialPick !== undefined && initialPick.base === project ? initialPick.optionId : (project?.initial_status ?? null),
      pickInitialStatus,
      openWorkflows,
      refreshWorkflows,
      `${item.key}:mapping`,
    );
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
              data-command={`${checked ? "Remove" : "Choose"} ${item.label}`}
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
  onAdd: (project: Project, role: AddableRole) => void,
  autoAdd: boolean,
  onAutoAdd: (project: Project, on: boolean) => void,
  chosenRepos: readonly string[],
  initialStatus: string | null,
  onInitialStatus: (project: Project, optionId: string | null) => void,
  onOpenWorkflows: (project: Project, url: string) => void,
  onRefreshWorkflows: (project: Project) => void,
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
  return (
    <ProjectMapping
      key={key}
      project={project}
      mapping={mapping}
      onChange={(m) => onChange(project, m)}
      onAdd={(role) => onAdd(project, role)}
      autoAdd={autoAdd}
      onAutoAdd={(on) => onAutoAdd(project, on)}
      chosenRepos={chosenRepos}
      initialStatus={initialStatus}
      onInitialStatus={(optionId) => onInitialStatus(project, optionId)}
      onOpenWorkflows={(url) => onOpenWorkflows(project, url)}
      onRefreshWorkflows={() => onRefreshWorkflows(project)}
    />
  );
}

/** By position in the filtered list: keys may hold characters an id should not. */
function optionId(index: number): string {
  return `source-${index}`;
}
