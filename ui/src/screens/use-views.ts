// Everything the app does with saved views beyond showing them: opening the editor (blank,
// seeded from current filters, or editing an existing view), pinning/unpinning, updating, and
// deleting. Mirrors `use-projects.ts`.

import { useState } from "react";
import { VIEW_DEFAULT_ICON } from "../icons/catalogue.ts";
import { commands } from "../ipc/bindings.ts";
import { parseRefusal } from "../ipc/use-event.ts";
import type { Store } from "../store/store.ts";
import {
  EMPTY_VIEW_FILTERS,
  withoutSavedView,
  withSavedView,
  withSavedViewPinned,
  type SavedView,
  type ViewFilters,
  type ViewLayout,
} from "./saved-views.ts";

export interface ViewStore {
  store: Pick<Store, "savedViews">;
  edit: (change: (store: Store) => Store) => () => void;
  refresh: (entity: "SavedViews", ids: string[]) => void;
}

export interface ViewEditorSeed {
  view: SavedView | null;
  icon: string;
  color: string | null;
  projectId: string | null;
  pinned: boolean;
  layout: ViewLayout;
  filters: ViewFilters;
}

export interface UseViews {
  store: ViewStore;
  activeViewId: string | null;
  onOpenView: (view: SavedView) => void;
  onCloseDeletedView: (id: string) => void;
  onEnsureProjectExpanded: (projectId: string) => void;
}

export function useViews({
  store,
  activeViewId,
  onOpenView,
  onCloseDeletedView,
  onEnsureProjectExpanded,
}: UseViews) {
  const views = store.store.savedViews;
  const [editor, setEditor] = useState<ViewEditorSeed | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const newView = (seed?: Partial<Omit<ViewEditorSeed, "view">>) => {
    setNote(null);
    setEditor({
      view: null,
      icon: seed?.icon ?? VIEW_DEFAULT_ICON,
      color: seed?.color ?? null,
      projectId: seed?.projectId ?? null,
      pinned: seed?.pinned ?? (seed?.projectId != null),
      layout: seed?.layout ?? "List",
      filters: seed?.filters ?? { ...EMPTY_VIEW_FILTERS },
    });
  };

  const editView = (id: string) => {
    const view = views.find((v) => v.id === id);
    if (view === undefined) return;
    setNote(null);
    setEditor({
      view,
      icon: view.icon,
      color: view.color,
      projectId: view.project_id,
      pinned: view.pinned,
      layout: view.layout,
      filters: { ...view.filters },
    });
  };

  const saved = (view: SavedView, created: boolean) => {
    setEditor(null);
    setNote(null);
    store.edit((s) => ({ ...s, savedViews: withSavedView(s.savedViews, view) }))();
    if (view.pinned && view.project_id !== null) {
      onEnsureProjectExpanded(view.project_id);
    }
    if (created || activeViewId === view.id) {
      onOpenView(view);
    }
  };

  const togglePin = (id: string) => {
    const view = views.find((v) => v.id === id);
    if (view === undefined) return;
    const nextPinned = !view.pinned;
    setNote(null);
    if (nextPinned && view.project_id !== null) {
      onEnsureProjectExpanded(view.project_id);
    }
    const engineHasIt = store.edit((s) => ({
      ...s,
      savedViews: withSavedViewPinned(s.savedViews, id, nextPinned),
    }));
    commands.setSavedViewPinned(id, nextPinned).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        store.refresh("SavedViews", [id]);
        setNote(parseRefusal(e).message);
      },
    );
  };

  const updateViewDirect = (view: SavedView, layout: ViewLayout, filters: ViewFilters) => {
    setNote(null);
    const updated: SavedView = { ...view, layout, filters };
    const engineHasIt = store.edit((s) => ({
      ...s,
      savedViews: withSavedView(s.savedViews, updated),
    }));
    commands
      .saveSavedView({
        id: view.id,
        name: view.name,
        icon: view.icon,
        color: view.color,
        project_id: view.project_id,
        pinned: view.pinned,
        layout,
        filters,
      })
      .then(
        () => engineHasIt(),
        (e: unknown) => {
          engineHasIt();
          store.refresh("SavedViews", [view.id]);
          setNote(parseRefusal(e).message);
        },
      );
  };

  const remove = (id: string) => {
    setNote(null);
    if (activeViewId === id) onCloseDeletedView(id);
    const engineHasIt = store.edit((s) => ({
      ...s,
      savedViews: withoutSavedView(s.savedViews, id),
    }));
    commands.deleteSavedView(id).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        store.refresh("SavedViews", [id]);
        setNote(parseRefusal(e).message);
      },
    );
  };

  return {
    modal: editor !== null,
    editor,
    note,
    newView,
    editView,
    saved,
    togglePin,
    updateViewDirect,
    remove,
    closeEditor: () => setEditor(null),
  };
}
