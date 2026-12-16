import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  commands,
  events,
  type AvailableView,
  type ProjectMappingView_Serialize,
  type SourcesView,
} from "../ipc/bindings.ts";
import { problemText, useEvent } from "../ipc/use-event.ts";
import { projectById, type Project, type Store } from "../store/store.ts";
import {
  ADDED_FIELD,
  chosenKeys,
  filterItems,
  projectKey,
  projectTitles,
  sourceItems,
  toSourcesView,
  type AddableRole,
  type SourceItem,
} from "./sources-list.ts";
import {
  checkedRepos,
  newProjectId,
  renamePicked,
  withCreatedProject,
  withNewProject,
  workflowsUrl,
  type CreatedProject,
} from "./new-project.ts";
import {
  chosenProjects,
  NEW_PROJECT,
  projectPlan,
  repoProjects,
  targetOptions,
  type ChosenProject,
  type RepoChoice,
  type RepoProject,
} from "./repo-projects.ts";
import { ProjectMapping } from "./ProjectMapping.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { Select } from "./Select.tsx";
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
  /** Saved; with the Projects created for chosen repositories. */
  onSaved: (sources: SourcesView, created: CreatedProject[]) => void;
  /** Null on the first run, when there is nothing to go back to. */
  onBack: (() => void) | null;
}

/**
 * Picks the repositories and Projects to sync. Nothing is checked by default, so the views are
 * not flooded; what is already chosen starts checked. Up/Down move, Space toggles, Enter saves,
 * `/` searches and Esc goes back (or leaves the search).
 *
 * Every checked repository belongs to a chosen Project (ADR-0011 decision 2): under its row, the
 * one it is linked to, or a `<Select>` with a new Project of its own (the default, its title
 * editable), another repository's new one or a checked Project. A repository chosen before and
 * linked to none shows "Needs a Project" ("Checking its Project…" while a saved Project that may
 * link it is not read) and waits for the choice. Save creates and links them,
 * and waits while one has no choice. `Tab` reaches these from the list; `Esc` there gives the
 * keys back to the list.
 *
 * Under each chosen Project, its mapping line and a note that tells pard's auto-add, always on
 * (ADR-0011 decision 6), from GitHub's, with a link to the Project's Workflows page (decision 8
 * as the owner narrowed it on 2026-12-11).
 */
export function Sources({ initial, store, onSaved, onBack }: Props) {
  const [load, setLoad] = useState<Load>({ name: "loading" });
  const [checked, setChecked] = useState<ReadonlySet<string>>(() => chosenKeys(initial));
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [saving, setSaving] = useState<{ problem: string | null } | null>(null);
  const [picked, setPicked] = useState<ReadonlyMap<string, Picked>>(new Map());
  const [mappingProblem, setMappingProblem] = useState<string | null>(null);
  // What the user picked for each repository's Project.
  const [pickedChoices, setChoices] = useState<ReadonlyMap<string, RepoChoice>>(new Map());
  // Titles of the Projects a failed Save already created, chosen from then on.
  const [madeTitles, setMade] = useState<ReadonlyMap<string, string>>(new Map());
  // GitHub's answer for the Projects created here, by temporary id. The ref is for a Save that
  // is still running when the answer arrives.
  const confirmed = useRef(new Map<string, { id: string; url: string }>());
  const [renames, setRenames] = useState<ReadonlyMap<string, string>>(new Map());
  useEvent(events.projectCreated, (c) => {
    confirmed.current.set(c.temporary_id, { id: c.node_id, url: c.url });
    setRenames((prev) => new Map(prev).set(c.temporary_id, c.node_id));
  });
  const { chosen, made, choices } = useMemo(
    () => renamePicked({ chosen: checked, made: madeTitles, choices: pickedChoices }, renames),
    [checked, madeTitles, pickedChoices, renames],
  );
  // Save was asked for while it could not run: its reason shows until it can.
  const [asked, setAsked] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const fetchAvailable = useCallback(() => {
    commands.availableSources().then(
      (available) => setLoad({ name: "ready", items: sourceItems(available, initial), available }),
      (e: unknown) => setLoad({ name: "failed", problem: problemText(e) }),
    );
  }, [initial]);

  useEffect(fetchAvailable, [fetchAvailable]);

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
    setChecked(() => {
      const next = new Set(chosen);
      if (next.has(item.key)) next.delete(item.key);
      else next.add(item.key);
      return next;
    });
  };

  const titles = new Map([...projectTitles(initial, load.name === "ready" ? load.available : null), ...made]);
  // What the picker's list says each Project links, so a Project checked now is not doubled.
  const offered = new Map(load.name === "ready" ? load.available.projects.map((p) => [p.id, p.repositories]) : []);
  const checkedProjects = chosenProjects(toSourcesView(chosen, titles).projects, store.projects, { offered });
  const rows = repoProjects(checkedRepos(chosen), initial, checkedProjects, choices);
  const plan = projectPlan(rows);

  const choose = (repo: string, choice: RepoChoice) =>
    setChoices((prev) => new Map(prev).set(repo, { ...prev.get(repo), ...choice }));

  const save = async () => {
    if (saving && saving.problem === null) return;
    setAsked(plan.blocked !== null);
    if (plan.blocked !== null) return;
    let sources = toSourcesView(chosen, titles);
    setSaving({ problem: null });
    // The sources go first: the engine links a repository to a chosen Project only.
    try {
      await commands.setSources(sources);
    } catch (e) {
      setSaving({ problem: problemText(e) });
      return;
    }
    const created: CreatedProject[] = [];
    let step = "a Project was not created";
    try {
      for (const { title, repos } of plan.create) {
        const id = newProjectId();
        await commands.createProject(id, title, repos);
        sources = withNewProject(sources, id, title);
        created.push({ id, title, url: null });
        // Should a later step fail, saving again keeps this Project and only links to it.
        setChecked((prev) => new Set(prev).add(projectKey(id)));
        setMade((prev) => new Map(prev).set(id, title));
        for (const repo of repos) choose(repo, { target: id });
      }
      step = "a repository was not linked";
      for (const { projectId, repo } of plan.link) await commands.linkRepository(projectId, repo);
    } catch (e) {
      setSaving({ problem: `Sources saved; ${step}: ${problemText(e)}` });
      return;
    }
    // GitHub may have confirmed a Project while Save ran.
    for (const [temporaryId, { id }] of confirmed.current) sources = withCreatedProject(sources, temporaryId, id);
    onSaved(
      sources,
      created.map((p) => {
        const answer = confirmed.current.get(p.id);
        return answer === undefined ? p : { ...p, ...answer };
      }),
    );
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
    // The controls beside a source (a repository's Project, a Project's settings) keep their own
    // keys; Esc gives the keys back to the list and Enter still saves.
    if (e.target instanceof Element && e.target.closest(".source-controls") !== null) {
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
        {asked && plan.blocked !== null && (
          <span className="problem" role="alert">
            {plan.blocked}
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
        <Tooltip label={plan.blocked ?? "Save"} keys={plan.blocked === null ? chips("sources.save") : undefined}>
          {(trigger) => (
            // `aria-disabled`, not `disabled`: the button still takes the focus and the pointer
            // that show why.
            <button
              type="button"
              className="button primary"
              aria-disabled={plan.blocked !== null || undefined}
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

  function mappingLine(item: SourceItem) {
    const project = projectById(store, item.value);
    const initialPick = initialStatus.get(item.value);
    return mappingLineFor(
      project,
      picked.get(item.value),
      changeMapping,
      addField,
      initialPick !== undefined && initialPick.base === project ? initialPick.optionId : (project?.initial_status ?? null),
      pickInitialStatus,
      openWorkflows,
      refreshWorkflows,
      `${item.key}:mapping`,
    );
  }

  function repoLine(item: SourceItem) {
    const row = rows.find((r) => r.repo === item.value);
    if (row === undefined) return null;
    return (
      <RepoProjectLine
        key={`${item.key}:project`}
        row={row}
        rows={rows}
        projects={checkedProjects}
        onChoose={(choice) => choose(row.repo, choice)}
      />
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
            item.kind === "repo" && checked ? repoLine(item) : null,
          ];
        })}
      </div>
    );
  }
}

/** The line under a chosen repository: the Project it belongs to, or the choice of one. */
function RepoProjectLine({
  row,
  rows,
  projects,
  onChoose,
}: {
  row: RepoProject;
  rows: readonly RepoProject[];
  projects: readonly ChosenProject[];
  onChoose: (choice: RepoChoice) => void;
}) {
  const name = `Project of ${row.repo}`;
  return (
    <div className="repo-project source-controls" role="group" aria-label={name}>
      {row.state === "linked" && <span>Project: {row.projects.map((p) => p.title).join(", ")}</span>}
      {row.state === "choose" && (
        <>
          {row.checking ? (
            <span>Checking its Project…</span>
          ) : (
            <span className={row.older ? "needs-project" : undefined}>{row.older ? "Needs a Project" : "Project"}</span>
          )}
          <Select
            aria-label={name}
            data-input={name}
            value={row.target ?? ""}
            options={[
              ...(row.target === null ? [{ value: "", label: "Choose a Project" }] : []),
              ...targetOptions(row.repo, rows, projects),
            ]}
            onChange={(target) => {
              if (target !== "") onChoose({ target });
            }}
          />
          {row.target === NEW_PROJECT && (
            <input
              className="field"
              value={row.title}
              aria-label={`Title of the new Project of ${row.repo}`}
              data-command={`Edit the new Project title of ${row.repo}`}
              onChange={(e) => onChoose({ title: e.target.value })}
            />
          )}
        </>
      )}
    </div>
  );
}

/** The line under a chosen Project: its mapped fields once read, a quiet note until then. */
function mappingLineFor(
  project: Project | undefined,
  picked: Picked | undefined,
  onChange: (project: Project, mapping: ProjectMappingView_Serialize) => void,
  onAdd: (project: Project, role: AddableRole) => void,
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
