// Pure logic for sidebar preferences: collapsible Workspace, optional modules tucked into More,
// and collapsible project groups. Persisted in state.db via SidebarPreferencesView.

export type OptionalModuleId = "all" | "prs" | "actions" | "releases" | "documents";

export interface SidebarPreferences {
  workspace_collapsed: boolean;
  more_expanded: boolean;
  hidden_modules: string[];
  collapsed_projects: string[];
}

export const OPTIONAL_MODULE_ORDER: readonly OptionalModuleId[] = [
  "all",
  "prs",
  "actions",
  "releases",
  "documents",
];

export const OPTIONAL_MODULE_LABELS: Readonly<Record<OptionalModuleId, string>> = {
  all: "All issues",
  prs: "Pull requests",
  actions: "Actions",
  releases: "Releases",
  documents: "Documents",
};

export const DEFAULT_SIDEBAR_PREFS: SidebarPreferences = {
  workspace_collapsed: false,
  more_expanded: false,
  hidden_modules: ["actions", "releases", "documents"],
  collapsed_projects: [],
};

/** Whether an optional workspace module is currently tucked into the collapsible More drawer. */
export function isModuleHidden(prefs: SidebarPreferences, module: OptionalModuleId): boolean {
  return prefs.hidden_modules.includes(module);
}

/** Visible modules in Workspace, in their stable order. */
export function visibleWorkspaceModules(prefs: SidebarPreferences): OptionalModuleId[] {
  return OPTIONAL_MODULE_ORDER.filter((m) => !prefs.hidden_modules.includes(m));
}

/** Modules tucked into the More drawer, in their stable order. */
export function moreWorkspaceModules(prefs: SidebarPreferences): OptionalModuleId[] {
  return OPTIONAL_MODULE_ORDER.filter((m) => prefs.hidden_modules.includes(m));
}

/** Moves an optional module between the main Workspace section and the More drawer. */
export function toggleModuleHidden(prefs: SidebarPreferences, module: OptionalModuleId): SidebarPreferences {
  const hidden = new Set(prefs.hidden_modules);
  if (hidden.has(module)) hidden.delete(module);
  else hidden.add(module);
  return {
    ...prefs,
    hidden_modules: OPTIONAL_MODULE_ORDER.filter((m) => hidden.has(m)),
  };
}

export function toggleWorkspaceCollapsed(prefs: SidebarPreferences): SidebarPreferences {
  return { ...prefs, workspace_collapsed: !prefs.workspace_collapsed };
}

export function toggleMoreExpanded(prefs: SidebarPreferences): SidebarPreferences {
  return { ...prefs, more_expanded: !prefs.more_expanded };
}

/** Whether a project group is currently expanded in the sidebar. Projects start expanded. */
export function isProjectExpanded(prefs: SidebarPreferences, projectId: string): boolean {
  return !prefs.collapsed_projects.includes(projectId);
}

export function toggleProjectExpanded(prefs: SidebarPreferences, projectId: string): SidebarPreferences {
  const collapsed = new Set(prefs.collapsed_projects);
  if (collapsed.has(projectId)) collapsed.delete(projectId);
  else collapsed.add(projectId);
  return { ...prefs, collapsed_projects: [...collapsed] };
}

/** Ensures a project is expanded (e.g., when pinning a view inside it or jumping to one of its views). */
export function expandProject(prefs: SidebarPreferences, projectId: string): SidebarPreferences {
  if (!prefs.collapsed_projects.includes(projectId)) return prefs;
  return { ...prefs, collapsed_projects: prefs.collapsed_projects.filter((id) => id !== projectId) };
}
