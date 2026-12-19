// Everything the app does with pard projects beyond showing them (ADR-0013): the editor, the
// question before a delete, the order, and the note a refused reorder leaves. App only wires what
// this returns to the shell, the palette and the dialogs.
//
// A dialog keeps what it needs from the moment it opened: a sync that removes the project under
// an open editor leaves the editor, with everything typed, and Save then shows the engine's
// refusal; the delete question, which has nothing left to ask, closes by itself.

import { useState } from "react";
import { commands } from "../ipc/bindings.ts";
import { parseRefusal } from "../ipc/use-event.ts";
import type { Store } from "../store/store.ts";
import { useProjectSync } from "./use-project-sync.ts";
import type { PardProject } from "./project-sources.ts";
import { ALL_ISSUES, type Scope } from "./scope.ts";
import { focusAfterDelete, movedProject, withOrder, withoutProject, withProject } from "./sidebar-projects.ts";

/** What the hook uses of the store hook. */
export interface ProjectStore {
  store: Pick<Store, "pardProjects" | "projectSync">;
  edit: (change: (store: Store) => Store) => () => void;
  refresh: (entity: "PardProjects" | "ProjectSync", ids: string[]) => void;
}

export interface UseProjects {
  store: ProjectStore;
  /** The scope on screen, and the way to pick another (a deleted project's scope goes to All issues). */
  scope: Scope;
  pickScope: (scope: Scope) => void;
  /** Shows a project's issues (a saved new project opens). */
  openProject: (id: string) => void;
  /** Leaves the editor for Sources. */
  openSources: () => void;
}

/** The editor on screen: a new project (`project` null) or the project as it was when it opened. */
export interface EditorState {
  project: PardProject | null;
}

/** The delete question on screen, with the name it asks about. */
export interface DeleteState {
  id: string;
  name: string;
}

export function useProjects({ store, scope, pickScope, openProject, openSources }: UseProjects) {
  const projects = store.store.pardProjects;
  const [editor, setEditor] = useState<EditorState | null>(null);
  const [deleting, setDeleting] = useState<DeleteState | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const ids = projects.map((p) => p.id);
  const sync = useProjectSync({ sync: store.store.projectSync, refresh: store.refresh });

  // The question has nothing to ask once its project is gone: it ends, and the app is free again.
  if (deleting !== null && !ids.includes(deleting.id)) setDeleting(null);

  const newProject = () => {
    setNote(null);
    setEditor({ project: null });
  };
  const editProject = (id: string) => {
    const project = projects.find((p) => p.id === id);
    if (project === undefined) return;
    setNote(null);
    setEditor({ project });
  };
  const askDelete = (id: string) => {
    const project = projects.find((p) => p.id === id);
    if (project === undefined) return;
    setNote(null);
    setDeleting({ id, name: project.name });
  };

  const saved = (project: PardProject, created: boolean) => {
    setEditor(null);
    store.edit((s) => ({ ...s, pardProjects: withProject(s.pardProjects, project) }))();
    if (created) openProject(project.id);
  };

  const reorder = (order: string[]) => {
    setNote(null);
    const engineHasIt = store.edit((s) => ({ ...s, pardProjects: withOrder(s.pardProjects, order) }));
    commands.reorderPardProjects(order).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        store.refresh("PardProjects", order);
        setNote(parseRefusal(e).message);
      },
    );
  };
  const move = (id: string, by: "up" | "down") => {
    const order = movedProject(ids, id, by);
    if (order !== null) reorder(order);
  };

  const remove = (id: string) => {
    setDeleting(null);
    // The open scope vanishes with its project: All issues, even when it was only the default one.
    if (scope.kind === "project" && scope.id === id) pickScope(ALL_ISSUES);
    const neighbour = focusAfterDelete(ids, id);
    const engineHasIt = store.edit((s) => ({ ...s, pardProjects: withoutProject(s.pardProjects, id) }));
    commands.deletePardProject(id).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        store.refresh("PardProjects", [id]);
        setNote(parseRefusal(e).message);
      },
    );
    const selector = neighbour === null ? '.sidebar [data-entry="all"]' : `.sidebar [data-project="${neighbour}"]`;
    requestAnimationFrame(() => document.querySelector<HTMLElement>(selector)?.focus());
  };

  return {
    /** A dialog holds the keys and the sidebar. */
    modal: editor !== null || deleting !== null || sync.open,
    editor,
    /** The sync dialog (ADR-0013): where the projects are kept. */
    sync,
    deleting,
    /** Why the last reorder or delete was refused, for the sidebar. */
    note,
    /** What the palette offers. */
    commands: { onNewProject: newProject, onEditProject: editProject, onDeleteProject: askDelete, onSyncProjects: sync.show },
    newProject,
    editProject,
    askDelete,
    move,
    reorder,
    saved,
    closeEditor: () => setEditor(null),
    editorToSources: () => {
      setEditor(null);
      openSources();
    },
    /** Deletes the project the question is about. */
    confirmDelete: () => {
      if (deleting !== null) remove(deleting.id);
    },
    cancelDelete: () => setDeleting(null),
  };
}
