import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import "./Sources.css";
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
  unsetFieldsText,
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
import { ChevronIcon, ProjectCubeIcon } from "../icons/GitHubIcons.tsx";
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
  /** The chosen Projects' fields and mapping, for each one's line and settings. */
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
 * The page holds one card per section, one line per source, with its controls beside the option
 * (never inside it). `Tab` reaches them from the list; `Esc` there gives the keys back to it.
 *
 * Every checked repository belongs to a chosen Project (ADR-0011 decision 2): on its line, the one
 * it is linked to, or a `<Select>` with a new Project of its own (the default, its title editable),
 * another repository's new one or a checked Project. A repository chosen before and linked to none
 * shows "Needs a Project" ("Checking its Project…" while a saved Project that may link it is not
 * read) and waits for the choice. Save creates and links them, and waits while one has no choice.
 *
 * A checked Project's settings (`<ProjectMapping>`) fold under its line, which says how many
 * fields are not set. They start open only when it was the one Project chosen.
 */
export function Sources({ initial, store, onSaved, onBack }: Props) {
  const [load, setLoad] = useState<Load>({ name: "loading" });
  const [checked, setChecked] = useState<ReadonlySet<string>>(() => chosenKeys(initial));
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [saving, setSaving] = useState<{ problem: string | null } | null>(null);
  const [picked, setPicked] = useState<ReadonlyMap<string, Picked>>(new Map());
  const [mappingProblem, setMappingProblem] = useState<string | null>(null);
  // The Projects whose settings are unfolded.
  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(
    () => new Set(initial.projects.length === 1 ? initial.projects.map((p) => p.id) : []),
  );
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

  const mappingShown = (project: Project) => {
    const pick = picked.get(project.id);
    return pick !== undefined && pick.base === project ? pick.mapping : project.mapping;
  };
  const initialStatusShown = (project: Project) => {
    const pick = initialStatus.get(project.id);
    return pick !== undefined && pick.base === project ? pick.optionId : (project.initial_status ?? null);
  };
  const toggleSettings = (id: string) =>
    setUnfolded((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const onKeyDown = (e: KeyboardEvent) => {
    const inSearch = e.target === search.current;
    // The controls of a source (its line's and its settings') keep their own keys; Esc gives the
    // keys back to the list and Enter still saves.
    if (e.target instanceof Element && e.target.closest(".source-controls") !== null) {
      if (pressed(e, "dialog.cancel")) {
        e.preventDefault();
        list.current?.focus();
        return;
      }
      if (!pressed(e, "sources.save")) return;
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
      <header className="sources-header">
        {/* Inside the app shell the title row names the page. */}
        {onBack === null && <h1 className="title2">Sources</h1>}
        <p className="secondary">Choose the repositories and Projects pard syncs.</p>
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
            {section("Repositories", shownRepos, query.trim() ? "No repository matches." : "No repositories to show.")}
            {section("Projects", projects, query.trim() ? "No Project matches." : "No Projects to show.")}
          </div>
        </div>
      )}

      <footer className="bar sources-footer">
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

  function section(title: string, items: SourceItem[], empty: string) {
    return (
      <div role="group" aria-label={title} className="source-section">
        <div className="source-heading" aria-hidden="true">
          {title}
        </div>
        <div className="source-card">
          {items.length === 0 && <div className="source-empty secondary">{empty}</div>}
          {items.map(source)}
        </div>
      </div>
    );
  }

  /** One source: its line and, for a checked Project, what folds or shows under it. */
  function source(item: SourceItem) {
    const index = shown.indexOf(item);
    const checked = chosen.has(item.key);
    const row = item.kind === "repo" && checked ? rows.find((r) => r.repo === item.value) : undefined;
    const isProject = item.kind === "project" && checked;
    const project = isProject ? projectById(store, item.value) : undefined;
    const read = project?.fields_loaded ? project : undefined;
    const open = unfolded.has(item.value);
    const settingsId = `source-settings-${index}`;
    return (
      <div key={item.key} className="source-item">
        <div className={`source-row hoverable${index === current ? " active" : ""}`}>
          <div
            id={optionId(index)}
            role="option"
            aria-selected={checked}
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
            <span className="source-name">{item.label}</span>
            {item.notes.map((note) => (
              <span key={note} className="source-note">
                {note}
              </span>
            ))}
          </div>
          {row && (
            <RepoControls
              row={row}
              rows={rows}
              projects={checkedProjects}
              onChoose={(choice) => choose(row.repo, choice)}
            />
          )}
          {read && (
            <ProjectControls
              title={read.title || "the Project"}
              unset={unsetFieldsText(read, mappingShown(read))}
              open={open}
              settingsId={settingsId}
              onToggle={() => toggleSettings(item.value)}
            />
          )}
          {isProject && !read && (
            <div className="row-controls source-controls">
              <span className="source-status secondary">Fields detected on first read</span>
            </div>
          )}
        </div>
        {project?.write?.state === "Rejected" && (
          <p className="source-refused problem" role="alert">
            GitHub refused the change: {project.write.reason}
          </p>
        )}
        {read && (
          <div id={settingsId} className="collapse" data-state={open ? "open" : "closed"}>
            {/* The padding sits one level down, so it folds away too. */}
            <div>
              <div className="source-settings">
                <ProjectMapping
                  project={read}
                  mapping={mappingShown(read)}
                  onChange={(m) => changeMapping(read, m)}
                  onAdd={(role) => addField(read, role)}
                  initialStatus={initialStatusShown(read)}
                  onInitialStatus={(id) => pickInitialStatus(read, id)}
                  onOpenWorkflows={(url) => openWorkflows(read, url)}
                  onRefreshWorkflows={() => refreshWorkflows(read)}
                />
              </div>
            </div>
          </div>
        )}
      </div>
    );
  }
}

/** Beside a chosen repository: the Project it belongs to, or the choice of one. */
function RepoControls({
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
    <div className="row-controls source-controls" role="group" aria-label={name}>
      {row.state === "linked" && (
        <span className="pill">
          <ProjectCubeIcon size={12} />
          <span className="source-pill-text">{row.projects.map((p) => p.title).join(", ")}</span>
        </span>
      )}
      {row.state === "choose" && (
        <>
          {row.checking && <span className="source-status secondary">Checking its Project…</span>}
          {!row.checking && row.older && <span className="needs-project">Needs a Project</span>}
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

/** Beside a read Project: what it lacks, and the button that unfolds its settings. */
function ProjectControls({
  title,
  unset,
  open,
  settingsId,
  onToggle,
}: {
  title: string;
  unset: string | null;
  open: boolean;
  settingsId: string;
  onToggle: () => void;
}) {
  return (
    <div className="row-controls source-controls">
      {unset && <span className="source-status secondary">{unset}</span>}
      <button
        type="button"
        className="button tertiary source-toggle"
        aria-label={`Settings of ${title}`}
        aria-expanded={open}
        aria-controls={settingsId}
        data-command={`Show or hide the settings of ${title}`}
        onClick={onToggle}
      >
        Settings
        <ChevronIcon direction={open ? "down" : "right"} size={12} />
      </button>
    </div>
  );
}

/** By position in the filtered list: keys may hold characters an id should not. */
function optionId(index: number): string {
  return `source-${index}`;
}
