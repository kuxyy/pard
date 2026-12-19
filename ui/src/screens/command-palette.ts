// Command palette (Ctrl+K) action definitions, search/ranking, grouping and navigation helpers.
// Pure logic with no DOM or Tauri dependencies; wired to the app via typed callbacks.

import type { PriorityIconsView } from "../ipc/bindings.ts";
import { chips, keyText } from "../shortcuts/registry.ts";
import { ALL_ISSUES, ALL_ISSUES_TITLE, UNFILED, UNFILED_TITLE, type Scope } from "./scope.ts";

/** Which screen is currently visible behind the palette. */
export type PaletteScreen = "list" | "detail" | "sources" | "board" | "overview";

/** Whether a property action applies to one issue or the current bulk selection. */
export type ActionTarget =
  | { kind: "bulk"; count: number }
  | { kind: "issue"; key: string };

/** Current UI context used to build context-aware commands and labels. */
export interface PaletteContext {
  screen: PaletteScreen;
  /** Focused issue key in the list, or open issue key in the detail (`owner/name#12`). */
  activeIssueKey: string | null;
  /** Open or closed state of `activeIssueKey`, used to label Close vs Reopen. */
  activeIssueState?: "OPEN" | "CLOSED" | null;
  /** Whether `activeIssueKey` is a local new issue refused by GitHub. */
  activeIssueRefused?: boolean;
  /** Number of issues currently selected for bulk actions (`0` when none). */
  selectedCount: number;
  /** Total issues currently visible in the list (for Select all). */
  visibleIssueCount?: number;
  /** Whether any list filter (text, label, priority, milestone) is active. */
  hasActiveFilters?: boolean;
  /** Whether the list offers a repository filter (a Project of several repositories). */
  hasRepositories?: boolean;
  /** The pard projects, to open, edit or delete one; left out when there is nothing to open. */
  projects?: readonly { id: string; title: string }[];
  /** Saved views, to jump straight to one from the palette. */
  views?: readonly { id: string; title: string }[];
  /** Some open issue is in no project: "Not in a project" can be opened. */
  unfiled?: boolean;
  /** Current priority icon style preference (`"Lines"` or `"Bars"`). */
  priorityIcons?: PriorityIconsView;
  /** Current theme display name (e.g. `"Ayu Dark"`). */
  themeName?: string;
}

/**
 * Typed callbacks the host (`Main` / `App`) passes to `CommandPalette`.
 * Actions invoke these callbacks directly — never simulated keystrokes.
 * Omitting a callback marks its command unavailable.
 */
export interface CommandPaletteActions {
  // Issues
  onCreateIssue?: () => void;
  onOpenIssue?: (key: string) => void;
  onEditIssue?: (key: string) => void;
  onToggleIssueState?: (key: string) => void;
  onCommentIssue?: (key: string) => void;
  onReopenRefusedIssue?: (key: string) => void;
  onDiscardRefusedIssue?: (key: string) => void;

  // Properties (single issue or bulk selection)
  onChangeStatus?: (target: ActionTarget) => void;
  onChangePriority?: (target: ActionTarget) => void;
  onChangeEstimate?: (target: ActionTarget) => void;
  onChangeMilestone?: (target: ActionTarget) => void;
  onChangeLabels?: (target: ActionTarget) => void;
  onChangeAssignees?: (target: ActionTarget) => void;

  // Selection & bulk
  onToggleSelectIssue?: (key: string) => void;
  onSelectAllIssues?: () => void;
  onClearSelection?: () => void;
  onBulkCloseIssues?: () => void;
  onBulkReopenIssues?: () => void;

  // Search & filters
  onMoveCard?: (step: -1 | 1) => void;
  onFocusFilter?: (field: "label" | "priority" | "milestone" | "repository") => void;
  onFocusSearch?: () => void;
  onClearFilters?: () => void;

  // Pard projects & views
  onNewProject?: () => void;
  onEditProject?: (id: string) => void;
  onDeleteProject?: (id: string) => void;
  onSyncProjects?: () => void;
  onGoToViews?: () => void;
  onOpenView?: (id: string) => void;
  onNewView?: () => void;
  onSaveView?: () => void;
  onCopyPlanning?: () => void;
  onSyncNow?: () => void;
  onBackToList?: () => void;
  onNextIssue?: () => void;
  onPreviousIssue?: () => void;

  // Appearance & display
  onSetPriorityIcons?: (style: PriorityIconsView) => void;
  onChangeTheme?: () => void;
  onOpenAppearance?: () => void;

  // Account
  onSignOut?: () => void;
}

/**
 * Where the palette can go. Every key is required, `undefined` when the page cannot go there, so a
 * page that forgets one does not compile: the palette would show the command disabled for good.
 */
export interface PaletteNavigation {
  onOpenScope: ((scope: Scope) => void) | undefined;
  onGoToIssues: (() => void) | undefined;
  onGoToBoard: (() => void) | undefined;
  onGoToReleases: (() => void) | undefined;
  onGoToSources: (() => void) | undefined;
}

export type PaletteGroupId = "bulk" | "issue" | "navigation" | "appearance" | "account";

export type PaletteIconName =
  | "plus"
  | "cloud"
  | "status"
  | "priority"
  | "estimate"
  | "milestone"
  | "label"
  | "assignee"
  | "open"
  | "edit"
  | "close-issue"
  | "reopen-issue"
  | "comment"
  | "select"
  | "clear-selection"
  | "retry"
  | "discard"
  | "issues"
  | "board"
  | "sources"
  | "back"
  | "arrow-down"
  | "arrow-up"
  | "search"
  | "filter-clear"
  | "appearance"
  | "theme"
  | "sign-out";

export interface PaletteCommand {
  id: string;
  group: PaletteGroupId;
  label: string;
  /** Optional short detail shown quietly beside the label (e.g. target issue or count). */
  subtitle?: string;
  /** Key chips rendered on the right (e.g. `["G", "I"]` or `["Shift", "C"]`). */
  shortcut?: readonly string[];
  /** Extra search terms matched in addition to `label` and `shortcut`. */
  keywords: readonly string[];
  icon: PaletteIconName;
  /** True when the command cannot run in the current context or milestone. */
  disabled: boolean;
  /** Runs the typed callback. Never called when `disabled` is true. */
  run: () => void;
}

export interface PaletteGroup {
  id: PaletteGroupId;
  label: string;
  commands: readonly PaletteCommand[];
}

const GROUP_LABELS: Readonly<Record<PaletteGroupId, string>> = {
  bulk: "Bulk actions",
  issue: "Issues",
  navigation: "Navigation",
  appearance: "Appearance",
  account: "Account",
};

const DEFAULT_GROUP_ORDER: readonly PaletteGroupId[] = [
  "bulk",
  "issue",
  "navigation",
  "appearance",
  "account",
];

const NOOP = () => {};

function pluralIssues(n: number): string {
  return `${n} ${n === 1 ? "issue" : "issues"}`;
}

/** Formats shortcut key chips for search matching and screen-reader announcements. */
export function formatShortcut(keys: readonly string[] | undefined): string {
  if (!keys || keys.length === 0) return "";
  return keys.join(" ");
}

/**
 * Builds the full, context-aware list of commands for the current screen, selection and callbacks.
 * Every PRD keyboard action is represented, including bulk, labels (`L`), assignees (`A`),
 * board (`G B`) and appearance.
 */
export function buildCommands(
  context: PaletteContext,
  actions: CommandPaletteActions,
  navigation: PaletteNavigation,
): PaletteCommand[] {
  const cmds: PaletteCommand[] = [];
  const {
    screen,
    activeIssueKey,
    activeIssueState = null,
    activeIssueRefused = false,
    selectedCount,
    visibleIssueCount = 0,
    hasActiveFilters = false,
    priorityIcons = "Lines",
    themeName,
  } = context;

  const browsing = screen === "list" || screen === "board";
  const isBulk = selectedCount > 0;
  const hasIssue = activeIssueKey !== null;
  const bulkTarget: ActionTarget = { kind: "bulk", count: selectedCount };
  const issueTarget: ActionTarget | null = hasIssue ? { kind: "issue", key: activeIssueKey } : null;

  // --- Bulk actions (promoted to the top while issues are selected) ---
  if (isBulk) {
    const scope = pluralIssues(selectedCount);
    cmds.push(
      {
        id: "bulk-status",
        group: "bulk",
        label: `Change status for ${scope}`,
        shortcut: chips("list.status"),
        keywords: ["bulk", "status", "state", "workflow", "set", "column"],
        icon: "status",
        disabled: actions.onChangeStatus === undefined,
        run: () => actions.onChangeStatus?.(bulkTarget),
      },
      {
        id: "bulk-priority",
        group: "bulk",
        label: `Change priority for ${scope}`,
        shortcut: chips("list.priority"),
        keywords: ["bulk", "priority", "urgent", "high", "medium", "low"],
        icon: "priority",
        disabled: actions.onChangePriority === undefined,
        run: () => actions.onChangePriority?.(bulkTarget),
      },
      {
        id: "bulk-estimate",
        group: "bulk",
        label: `Change estimate for ${scope}`,
        shortcut: chips("list.estimate"),
        keywords: ["bulk", "estimate", "effort", "size"],
        icon: "estimate",
        disabled: actions.onChangeEstimate === undefined,
        run: () => actions.onChangeEstimate?.(bulkTarget),
      },
      {
        id: "bulk-milestone",
        group: "bulk",
        label: `Change milestone for ${scope}`,
        shortcut: chips("list.milestone"),
        keywords: ["bulk", "milestone", "cycle", "release", "due"],
        icon: "milestone",
        disabled: actions.onChangeMilestone === undefined,
        run: () => actions.onChangeMilestone?.(bulkTarget),
      },
      {
        id: "bulk-labels",
        group: "bulk",
        label: `Change labels for ${scope}`,
        shortcut: chips("list.labels"),
        keywords: ["bulk", "label", "labels", "tag", "tags"],
        icon: "label",
        disabled: actions.onChangeLabels === undefined,
        run: () => actions.onChangeLabels?.(bulkTarget),
      },
      {
        id: "bulk-assignees",
        group: "bulk",
        label: `Assign ${scope}`,
        shortcut: chips("list.assignees"),
        keywords: ["bulk", "assign", "assignee", "assignees", "owner"],
        icon: "assignee",
        disabled: actions.onChangeAssignees === undefined,
        run: () => actions.onChangeAssignees?.(bulkTarget),
      },
      {
        id: "bulk-close",
        group: "bulk",
        label: `Close ${scope}`,
        shortcut: chips("list.toggleState"),
        keywords: ["bulk", "close", "done", "complete"],
        icon: "close-issue",
        disabled: actions.onBulkCloseIssues === undefined,
        run: () => actions.onBulkCloseIssues?.(),
      },
      {
        id: "bulk-reopen",
        group: "bulk",
        label: `Reopen ${scope}`,
        keywords: ["bulk", "reopen", "open"],
        icon: "reopen-issue",
        disabled: actions.onBulkReopenIssues === undefined,
        run: () => actions.onBulkReopenIssues?.(),
      },
      {
        id: "bulk-clear",
        group: "bulk",
        label: "Clear selection",
        subtitle: scope,
        shortcut: chips("list.clearSelection"),
        keywords: ["bulk", "clear", "deselect", "unselect", "selection"],
        icon: "clear-selection",
        disabled: actions.onClearSelection === undefined,
        run: () => actions.onClearSelection?.(),
      },
    );
  }

  // --- Issues ---
  cmds.push({
    id: "issue-create",
    group: "issue",
    label: "Create new issue",
    shortcut: chips("list.create"),
    keywords: ["new", "add", "issue", "create", "task"],
    icon: "plus",
    disabled: actions.onCreateIssue === undefined,
    run: () => actions.onCreateIssue?.(),
  });

  // Single-issue property actions (shown here when not in bulk mode to avoid duplicate S/P/L/A).
  if (!isBulk) {
    cmds.push(
      {
        id: "issue-status",
        group: "issue",
        label: "Change status",
        shortcut: chips("list.status"),
        keywords: ["status", "workflow", "backlog", "todo", "progress", "done"],
        icon: "status",
        disabled: issueTarget === null || actions.onChangeStatus === undefined,
        run: () => {
          if (issueTarget !== null) actions.onChangeStatus?.(issueTarget);
        },
      },
      {
        id: "issue-priority",
        group: "issue",
        label: "Change priority",
        shortcut: chips("list.priority"),
        keywords: ["priority", "urgent", "high", "medium", "low"],
        icon: "priority",
        disabled: issueTarget === null || actions.onChangePriority === undefined,
        run: () => {
          if (issueTarget !== null) actions.onChangePriority?.(issueTarget);
        },
      },
      {
        id: "issue-estimate",
        group: "issue",
        label: "Change estimate",
        shortcut: chips("list.estimate"),
        keywords: ["estimate", "effort", "size"],
        icon: "estimate",
        disabled: issueTarget === null || actions.onChangeEstimate === undefined,
        run: () => {
          if (issueTarget !== null) actions.onChangeEstimate?.(issueTarget);
        },
      },
      {
        id: "issue-milestone",
        group: "issue",
        label: "Change milestone",
        shortcut: chips("list.milestone"),
        keywords: ["milestone", "cycle", "release", "due"],
        icon: "milestone",
        disabled: issueTarget === null || actions.onChangeMilestone === undefined,
        run: () => {
          if (issueTarget !== null) actions.onChangeMilestone?.(issueTarget);
        },
      },
      {
        id: "issue-labels",
        group: "issue",
        label: "Change labels",
        shortcut: chips("list.labels"),
        keywords: ["label", "labels", "tag", "tags"],
        icon: "label",
        disabled: issueTarget === null || actions.onChangeLabels === undefined,
        run: () => {
          if (issueTarget !== null) actions.onChangeLabels?.(issueTarget);
        },
      },
      {
        id: "issue-assignees",
        group: "issue",
        label: "Assign issue",
        shortcut: chips("list.assignees"),
        keywords: ["assign", "assignee", "assignees", "person", "owner"],
        icon: "assignee",
        disabled: issueTarget === null || actions.onChangeAssignees === undefined,
        run: () => {
          if (issueTarget !== null) actions.onChangeAssignees?.(issueTarget);
        },
      },
    );
  }

  if (browsing) {
    cmds.push({
      id: "issue-open",
      group: "issue",
      label: "Open issue",
      shortcut: chips("list.open"),
      keywords: ["open", "view", "detail", "inspect"],
      icon: "open",
      disabled: !hasIssue || actions.onOpenIssue === undefined,
      run: () => {
        if (activeIssueKey !== null) actions.onOpenIssue?.(activeIssueKey);
      },
    });
  }

  cmds.push(
    {
      id: "issue-edit",
      group: "issue",
      label: "Edit issue",
      shortcut: chips("list.edit"),
      keywords: ["edit", "title", "description", "markdown", "rename"],
      icon: "edit",
      disabled: !hasIssue || actions.onEditIssue === undefined,
      run: () => {
        if (activeIssueKey !== null) actions.onEditIssue?.(activeIssueKey);
      },
    },
    {
      id: "issue-toggle-state",
      group: "issue",
      label: activeIssueState === "CLOSED" ? "Reopen issue" : "Close issue",
      shortcut: chips("list.toggleState"),
      keywords: activeIssueState === "CLOSED" ? ["reopen", "open", "state"] : ["close", "done", "state"],
      icon: activeIssueState === "CLOSED" ? "reopen-issue" : "close-issue",
      disabled: !hasIssue || actions.onToggleIssueState === undefined,
      run: () => {
        if (activeIssueKey !== null) actions.onToggleIssueState?.(activeIssueKey);
      },
    },
    {
      id: "issue-comment",
      group: "issue",
      label: "Add comment",
      shortcut: chips("detail.comment"),
      keywords: ["comment", "reply", "note", "write"],
      icon: "comment",
      disabled: !hasIssue || actions.onCommentIssue === undefined,
      run: () => {
        if (activeIssueKey !== null) actions.onCommentIssue?.(activeIssueKey);
      },
    },
  );

  if (browsing) {
    cmds.push(
      {
        id: "issue-select",
        group: "issue",
        label: "Toggle issue selection",
        shortcut: chips("list.toggleSelect"),
        keywords: ["select", "check", "bulk", "toggle", "mark"],
        icon: "select",
        disabled: !hasIssue || actions.onToggleSelectIssue === undefined,
        run: () => {
          if (activeIssueKey !== null) actions.onToggleSelectIssue?.(activeIssueKey);
        },
      },
      {
        id: "issue-select-all",
        group: "issue",
        label: "Select all visible issues",
        subtitle: visibleIssueCount > 0 ? pluralIssues(visibleIssueCount) : undefined,
        shortcut: chips("list.selectAll"),
        keywords: ["select all", "bulk", "all", "check"],
        icon: "select",
        disabled: visibleIssueCount === 0 || actions.onSelectAllIssues === undefined,
        run: () => actions.onSelectAllIssues?.(),
      },
    );
  }

  if (activeIssueRefused && activeIssueKey !== null) {
    cmds.push(
      {
        id: "issue-retry-refused",
        group: "issue",
        label: "Retry refused issue",
        subtitle: activeIssueKey,
        shortcut: chips("detail.reopen"),
        keywords: ["refused", "retry", "reopen", "form", "fix"],
        icon: "retry",
        disabled: actions.onReopenRefusedIssue === undefined,
        run: () => actions.onReopenRefusedIssue?.(activeIssueKey),
      },
      {
        id: "issue-discard-refused",
        group: "issue",
        label: "Discard refused issue",
        subtitle: activeIssueKey,
        shortcut: chips("list.discard"),
        keywords: ["refused", "discard", "delete", "remove", "drop"],
        icon: "discard",
        disabled: actions.onDiscardRefusedIssue === undefined,
        run: () => actions.onDiscardRefusedIssue?.(activeIssueKey),
      },
    );
  }

  // --- Navigation ---
  if (screen === "detail") {
    cmds.push({
      id: "nav-back",
      group: "navigation",
      label: "Back to issue list",
      shortcut: chips("detail.back"),
      keywords: ["back", "list", "close detail", "return"],
      icon: "back",
      disabled: actions.onBackToList === undefined,
      run: () => actions.onBackToList?.(),
    });
  }

  cmds.push(
    {
      id: "nav-issues",
      group: "navigation",
      label: "Go to issues",
      shortcut: chips("go.issues"),
      keywords: ["issues", "list", "home", "go", chips("go.list").join(" ").toLowerCase()],
      icon: "issues",
      disabled: navigation.onGoToIssues === undefined,
      run: () => navigation.onGoToIssues?.(),
    },
    {
      id: "nav-board",
      group: "navigation",
      label: "Go to board",
      shortcut: chips("go.board"),
      keywords: ["board", "kanban", "columns", "view", "go"],
      icon: "board",
      disabled: navigation.onGoToBoard === undefined,
      run: () => navigation.onGoToBoard?.(),
    },
    {
      id: "nav-releases",
      group: "navigation",
      label: "Go to releases",
      shortcut: chips("go.releases"),
      keywords: ["releases", "tags", "changelog", "draft", "publish", "version", "go"],
      icon: "sources",
      disabled: navigation.onGoToReleases === undefined,
      run: () => navigation.onGoToReleases?.(),
    },
    {
      id: "nav-sources",
      group: "navigation",
      label: "Go to sources",
      shortcut: chips("go.sources"),
      keywords: ["sources", "repositories", "projects", "settings", "sync", keyText("app.sources").toLowerCase()],
      icon: "sources",
      disabled: navigation.onGoToSources === undefined,
      run: () => navigation.onGoToSources?.(),
    },
    ...(actions.onGoToViews === undefined
      ? []
      : [
          {
            id: "nav-views",
            group: "navigation" as const,
            label: "Go to views",
            shortcut: chips("go.views"),
            keywords: ["views", "saved", "filters", "go"],
            icon: "issues" as const,
            disabled: false,
            run: actions.onGoToViews,
          },
        ]),
    {
      id: "nav-sync-now",
      group: "navigation",
      label: "Sync now",
      shortcut: chips("app.sync"),
      keywords: ["sync", "refresh", "reload", "fetch", "update", "github", keyText("app.sync").toLowerCase()],
      icon: "retry",
      disabled: actions.onSyncNow === undefined,
      run: () => actions.onSyncNow?.(),
    },
  );

  if (context.projects !== undefined && navigation.onOpenScope !== undefined) {
    const open = navigation.onOpenScope;
    cmds.push({
      id: "nav-all-issues",
      group: "navigation",
      label: `Open ${ALL_ISSUES_TITLE}`,
      keywords: ["all", "issues", "scope", "every", "project"],
      icon: "issues",
      disabled: false,
      run: () => open(ALL_ISSUES),
    });
    for (const project of context.projects) {
      cmds.push({
        id: `nav-project-${project.id}`,
        group: "navigation",
        label: `Go to ${project.title}`,
        keywords: ["project", "scope", "switch", "open"],
        icon: "board",
        disabled: false,
        run: () => open({ kind: "project", id: project.id }),
      });
    }
    if (context.unfiled === true && context.projects.length > 0) {
      cmds.push({
        id: "nav-unfiled",
        group: "navigation",
        label: `Go to ${UNFILED_TITLE}`,
        keywords: ["project", "scope", "unfiled", "none", "no project"],
        icon: "board",
        disabled: false,
        run: () => open(UNFILED),
      });
    }
  }

  if (actions.onNewProject !== undefined) {
    const make = actions.onNewProject;
    cmds.push({
      id: "project-new",
      group: "navigation",
      label: "New project",
      keywords: ["project", "create", "group", "add"],
      icon: "plus",
      disabled: false,
      run: make,
    });
  }
  if (actions.onSaveView !== undefined && browsing) {
    cmds.push({
      id: "view-save",
      group: "navigation",
      label: "Save current filters as view",
      keywords: ["view", "save", "filter", "pin"],
      icon: "plus",
      disabled: false,
      run: actions.onSaveView,
    });
  }
  if (actions.onNewView !== undefined) {
    cmds.push({
      id: "view-new",
      group: "navigation",
      label: "New view",
      keywords: ["view", "create", "filter", "saved"],
      icon: "plus",
      disabled: false,
      run: actions.onNewView,
    });
  }
  if (actions.onOpenView !== undefined) {
    const openView = actions.onOpenView;
    for (const view of context.views ?? []) {
      cmds.push({
        id: `nav-view-${view.id}`,
        group: "navigation",
        label: `Open view: ${view.title}`,
        keywords: ["view", "saved", "filter", "open"],
        icon: "issues",
        disabled: false,
        run: () => openView(view.id),
      });
    }
  }
  if (actions.onSyncProjects !== undefined) {
    const sync = actions.onSyncProjects;
    cmds.push({
      id: "project-sync",
      group: "navigation",
      label: "Sync projects across computers",
      keywords: ["project", "sync", "computers", "share", "team", "github", "repository", "cloud", "backup"],
      icon: "cloud",
      disabled: false,
      run: sync,
    });
  }
  if (actions.onCopyPlanning !== undefined) {
    cmds.push({
      id: "project-copy-planning",
      group: "navigation",
      label: "Copy from a GitHub Project",
      keywords: ["github", "project", "copy", "import", "status", "priority", "milestone", "estimate", "planning"],
      icon: "cloud",
      disabled: false,
      run: actions.onCopyPlanning,
    });
  }
  for (const project of context.projects ?? []) {
    const { onEditProject, onDeleteProject } = actions;
    if (onEditProject !== undefined) {
      cmds.push({
        id: `project-edit-${project.id}`,
        group: "navigation",
        label: `Edit project: ${project.title}`,
        keywords: ["project", "rename", "icon", "sources", "change"],
        icon: "edit",
        disabled: false,
        run: () => onEditProject(project.id),
      });
    }
    if (onDeleteProject !== undefined) {
      cmds.push({
        id: `project-delete-${project.id}`,
        group: "navigation",
        label: `Delete project: ${project.title}`,
        keywords: ["project", "remove", "delete"],
        icon: "discard",
        disabled: false,
        run: () => onDeleteProject(project.id),
      });
    }
  }

  if (browsing || screen === "detail") {
    cmds.push(
      {
        id: "nav-next",
        group: "navigation",
        label: "Next issue",
        shortcut: chips("list.down"),
        keywords: ["next", "down", "move", "navigate"],
        icon: "arrow-down",
        disabled: actions.onNextIssue === undefined,
        run: () => actions.onNextIssue?.(),
      },
      {
        id: "nav-previous",
        group: "navigation",
        label: "Previous issue",
        shortcut: chips("list.up"),
        keywords: ["previous", "prev", "up", "move", "navigate"],
        icon: "arrow-up",
        disabled: actions.onPreviousIssue === undefined,
        run: () => actions.onPreviousIssue?.(),
      },
    );
  }

  if (browsing) {
    cmds.push({
      id: "nav-search",
      group: "navigation",
      label: "Search issues",
      shortcut: chips("list.search"),
      keywords: ["search", "find", "filter", "text", "query"],
      icon: "search",
      disabled: actions.onFocusSearch === undefined,
      run: () => actions.onFocusSearch?.(),
    });
    if (actions.onFocusFilter) {
      for (const field of ["label", "priority", "milestone", "repository"] as const) {
        if (field === "repository" && !context.hasRepositories) continue;
        cmds.push({
          id: `filter-${field}`, group: "navigation", icon: "search",
          label: `Filter by ${field}`, keywords: ["filter", field],
          disabled: false, run: () => actions.onFocusFilter?.(field),
        });
      }
    }
    if (screen === "board" && actions.onMoveCard) {
      for (const step of [-1, 1] as const) {
        const side = step === 1 ? "right" : "left";
        cmds.push({
          id: `board-move-${side}`, group: isBulk ? "bulk" : "issue", icon: "board",
          label: `Move ${isBulk ? pluralIssues(selectedCount) : "card"} ${side}`,
          keywords: ["move", side, "column"], shortcut: chips(step === 1 ? "list.moveRight" : "list.moveLeft"),
          disabled: !hasIssue, run: () => actions.onMoveCard?.(step),
        });
      }
    }
    if (hasActiveFilters) {
      cmds.push({
        id: "nav-clear-filters",
        group: "navigation",
        label: "Clear filters",
        keywords: ["filter", "filters", "reset", "clear", "search"],
        icon: "filter-clear",
        disabled: actions.onClearFilters === undefined,
        run: () => actions.onClearFilters?.(),
      });
    }
  }

  // --- Appearance ---
  const nextPriorityStyle: PriorityIconsView = priorityIcons === "Lines" ? "Bars" : "Lines";
  cmds.push(
    {
      id: "appearance-priority-icons",
      group: "appearance",
      label: `Switch priority icons to ${nextPriorityStyle.toLowerCase()}`,
      subtitle: `Currently ${priorityIcons.toLowerCase()}`,
      keywords: ["display", "priority", "icons", "lines", "bars", "appearance", "style"],
      icon: "priority",
      disabled: actions.onSetPriorityIcons === undefined,
      run: () => actions.onSetPriorityIcons?.(nextPriorityStyle),
    },
    {
      id: "appearance-theme",
      group: "appearance",
      label: "Change theme",
      subtitle: themeName,
      keywords: ["theme", "color", "ayu", "gruvbox", "dark", "light", "appearance"],
      icon: "theme",
      disabled: actions.onChangeTheme === undefined,
      run: () => actions.onChangeTheme?.(),
    },
    {
      id: "appearance-settings",
      group: "appearance",
      label: "Appearance & fonts",
      keywords: ["appearance", "font", "fonts", "geist", "typography", "display", "settings"],
      icon: "appearance",
      disabled: actions.onOpenAppearance === undefined,
      run: () => actions.onOpenAppearance?.(),
    },
  );

  // --- Account ---
  cmds.push({
    id: "account-sign-out",
    group: "account",
    label: "Sign out",
    keywords: ["sign out", "logout", "account", "github", "token"],
    icon: "sign-out",
    disabled: actions.onSignOut === undefined,
    run: actions.onSignOut ?? NOOP,
  });

  return screen === "sources" ? cmds.filter((cmd) => !cmd.disabled) : cmds;
}

/**
 * Scores how well `token` matches `text` (both already lowercased).
 * Returns `0` when there is no match; higher scores rank earlier.
 */
function matchScore(text: string, token: string): number {
  if (text.startsWith(token)) return 100;
  const idx = text.indexOf(token);
  if (idx > 0) {
    const prev = text[idx - 1];
    if (prev === " " || prev === "/" || prev === "-" || prev === "#") return 80;
    return 60;
  }
  // Fuzzy subsequence match (e.g. "cst" -> "change status").
  let pos = 0;
  let boundaries = 0;
  for (const ch of token) {
    const found = text.indexOf(ch, pos);
    if (found === -1) return 0;
    if (found === 0 || text[found - 1] === " ") boundaries++;
    pos = found + 1;
  }
  return 30 + Math.min(boundaries * 5, 15);
}

/**
 * Scores a single command against a whitespace-tokenized query.
 * Every token must match at least one field; returns `0` if any token fails.
 */
function commandScore(cmd: PaletteCommand, tokens: readonly string[]): number {
  const label = cmd.label.toLowerCase();
  const group = GROUP_LABELS[cmd.group].toLowerCase();
  const subtitle = (cmd.subtitle ?? "").toLowerCase();
  const shortcut = formatShortcut(cmd.shortcut).toLowerCase();
  const compactShortcut = (cmd.shortcut ?? []).join("+").toLowerCase();

  let total = 0;
  for (const token of tokens) {
    let best = matchScore(label, token);
    if (best < 100 && subtitle.length > 0) {
      best = Math.max(best, Math.floor(matchScore(subtitle, token) * 0.6));
    }
    if (best < 100) {
      for (const kw of cmd.keywords) {
        const kwScore = matchScore(kw.toLowerCase(), token);
        if (kwScore > 0) best = Math.max(best, Math.floor(kwScore * 0.7));
      }
    }
    if (best < 100) {
      const grpScore = matchScore(group, token);
      if (grpScore > 0) best = Math.max(best, Math.floor(grpScore * 0.5));
    }
    if (best < 100 && shortcut.length > 0) {
      if (shortcut.includes(token) || compactShortcut.includes(token)) {
        best = Math.max(best, 35);
      }
    }
    if (best === 0) return 0;
    total += best;
  }
  // Slightly prefer enabled commands over disabled ones on equal match quality.
  return total + (cmd.disabled ? 0 : 10);
}

/**
 * Filters and ranks commands for `query`.
 * Empty queries preserve the natural order; non-empty queries rank by match quality,
 * breaking ties by original order.
 */
export function filterCommands(
  commands: readonly PaletteCommand[],
  query: string,
): PaletteCommand[] {
  const trimmed = query.trim().toLowerCase();
  if (trimmed.length === 0) return [...commands];
  const tokens = trimmed.split(/\s+/);

  const scored: { cmd: PaletteCommand; score: number; index: number }[] = [];
  for (let i = 0; i < commands.length; i++) {
    const cmd = commands[i];
    if (cmd === undefined) continue;
    const score = commandScore(cmd, tokens);
    if (score > 0) scored.push({ cmd, score, index: i });
  }
  scored.sort((a, b) => b.score - a.score || a.index - b.index);
  return scored.map((entry) => entry.cmd);
}

/**
 * Groups commands by `PaletteGroupId`.
 * When `searching` is false, groups follow the canonical order (`bulk`, `issue`, `navigation`,
 * `appearance`, `account`). When `searching` is true, groups appear in the order their
 * highest-ranked match appeared so the best match is always first in the list.
 */
export function groupCommands(
  commands: readonly PaletteCommand[],
  searching = false,
): PaletteGroup[] {
  const byGroup = new Map<PaletteGroupId, PaletteCommand[]>();
  const seenOrder: PaletteGroupId[] = [];
  for (const cmd of commands) {
    let bucket = byGroup.get(cmd.group);
    if (!bucket) {
      bucket = [];
      byGroup.set(cmd.group, bucket);
      seenOrder.push(cmd.group);
    }
    bucket.push(cmd);
  }
  const order = searching ? seenOrder : DEFAULT_GROUP_ORDER;
  const groups: PaletteGroup[] = [];
  for (const id of order) {
    const items = byGroup.get(id);
    if (items && items.length > 0) {
      groups.push({ id, label: GROUP_LABELS[id], commands: items });
    }
  }
  return groups;
}

/** Flattens grouped commands into visual display order (matching keyboard navigation). */
export function flattenGroups(groups: readonly PaletteGroup[]): PaletteCommand[] {
  const flat: PaletteCommand[] = [];
  for (const g of groups) {
    for (const cmd of g.commands) flat.push(cmd);
  }
  return flat;
}

/** Returns the index of the first enabled command in `flat`, or `-1` when none can run. */
export function firstEnabledIndex(flat: readonly PaletteCommand[]): number {
  return flat.findIndex((cmd) => !cmd.disabled);
}

/**
 * Moves the active index by `step` (`+1` for ArrowDown, `-1` for ArrowUp), skipping disabled
 * commands and wrapping around. Returns `-1` when no command is enabled.
 */
export function moveActiveIndex(
  flat: readonly PaletteCommand[],
  current: number,
  step: 1 | -1,
): number {
  const len = flat.length;
  if (len === 0) return -1;
  const start = current < 0 || current >= len ? (step === 1 ? -1 : len) : current;
  for (let offset = 1; offset <= len; offset++) {
    const candidate = (start + step * offset + len * 2) % len;
    const cmd = flat[candidate];
    if (cmd !== undefined && !cmd.disabled) return candidate;
  }
  return -1;
}
