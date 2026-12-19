import { useCallback, useEffect, useState } from "react";
import { commands } from "../ipc/bindings.ts";
import {
  DEFAULT_SIDEBAR_PREFS,
  expandProject,
  toggleModuleHidden,
  toggleMoreExpanded,
  toggleProjectExpanded,
  toggleWorkspaceCollapsed,
  type OptionalModuleId,
  type SidebarPreferences,
} from "./sidebar-prefs.ts";

/**
 * Loads and persists the sidebar layout preferences (Workspace collapse, More drawer,
 * visible/hidden optional modules, and collapsed project groups) in `state.db`.
 */
export function useSidebarPrefs() {
  const [prefs, setPrefs] = useState<SidebarPreferences>(DEFAULT_SIDEBAR_PREFS);

  useEffect(() => {
    let active = true;
    commands.sidebarPreferences().then(
      (saved) => {
        if (active) setPrefs(saved);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, []);

  const update = useCallback((transform: (current: SidebarPreferences) => SidebarPreferences) => {
    setPrefs((current) => {
      const next = transform(current);
      if (next !== current) {
        commands.setSidebarPreferences(next).catch(() => {});
      }
      return next;
    });
  }, []);

  return {
    prefs,
    toggleWorkspace: useCallback(() => update(toggleWorkspaceCollapsed), [update]),
    toggleMore: useCallback(() => update(toggleMoreExpanded), [update]),
    toggleModule: useCallback((module: OptionalModuleId) => update((p) => toggleModuleHidden(p, module)), [update]),
    toggleProject: useCallback((projectId: string) => update((p) => toggleProjectExpanded(p, projectId)), [update]),
    ensureProjectExpanded: useCallback((projectId: string) => update((p) => expandProject(p, projectId)), [update]),
  };
}
