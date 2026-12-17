import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  buildCommands,
  filterCommands,
  firstEnabledIndex,
  flattenGroups,
  formatShortcut,
  groupCommands,
  moveActiveIndex,
  type ActionTarget,
  type CommandPaletteActions,
  type PaletteContext,
  type PaletteNavigation,
} from "./command-palette.ts";

/** Nowhere to go: a page that can reach nothing says so for each place. */
const NOWHERE: PaletteNavigation = {
  onOpenScope: undefined,
  onGoToIssues: undefined,
  onGoToBoard: undefined,
  onGoToReleases: undefined,
  onGoToSources: undefined,
};

const build = (context: PaletteContext, actions: CommandPaletteActions, navigation: Partial<PaletteNavigation> = {}) =>
  buildCommands(context, actions, { ...NOWHERE, ...navigation });

const LIST_CONTEXT: PaletteContext = {
  screen: "list",
  activeIssueKey: "kuxyy/pard#42",
  activeIssueState: "OPEN",
  selectedCount: 0,
  visibleIssueCount: 12,
  hasActiveFilters: false,
  priorityIcons: "Lines",
  themeName: "Ayu Dark",
};

describe("buildCommands", () => {
  it("invokes typed callbacks directly for single-issue actions", () => {
    const calls: string[] = [];
    const actions: CommandPaletteActions = {
      onCreateIssue: () => calls.push("create"),
      onChangeStatus: (t: ActionTarget) => calls.push(`status:${t.kind === "issue" ? t.key : t.count}`),
      onChangePriority: (t: ActionTarget) => calls.push(`priority:${t.kind === "issue" ? t.key : t.count}`),
      onChangeEstimate: (t: ActionTarget) => calls.push(`estimate:${t.kind === "issue" ? t.key : t.count}`),
      onChangeMilestone: (t: ActionTarget) => calls.push(`milestone:${t.kind === "issue" ? t.key : t.count}`),
      onChangeLabels: (t: ActionTarget) => calls.push(`labels:${t.kind === "issue" ? t.key : t.count}`),
      onChangeAssignees: (t: ActionTarget) => calls.push(`assignees:${t.kind === "issue" ? t.key : t.count}`),
      onOpenIssue: (k) => calls.push(`open:${k}`),
      onEditIssue: (k) => calls.push(`edit:${k}`),
      onToggleIssueState: (k) => calls.push(`toggle:${k}`),
      onCommentIssue: (k) => calls.push(`comment:${k}`),
      onToggleSelectIssue: (k) => calls.push(`select:${k}`),
      onSelectAllIssues: () => calls.push("select-all"),
      onFocusSearch: () => calls.push("search"),
      onNextIssue: () => calls.push("next"),
      onPreviousIssue: () => calls.push("prev"),
      onSetPriorityIcons: (style) => calls.push(`icons:${style}`),
      onSignOut: () => calls.push("sign-out"),
    };

    const cmds = build(LIST_CONTEXT, actions, {
      onGoToIssues: () => calls.push("go-issues"),
      onGoToSources: () => calls.push("go-sources"),
    });
    const byId = new Map(cmds.map((c) => [c.id, c]));

    for (const id of [
      "issue-create",
      "issue-status",
      "issue-priority",
      "issue-estimate",
      "issue-milestone",
      "issue-labels",
      "issue-assignees",
      "issue-open",
      "issue-edit",
      "issue-toggle-state",
      "issue-comment",
      "issue-select",
      "issue-select-all",
      "nav-search",
      "nav-issues",
      "nav-sources",
      "nav-next",
      "nav-previous",
      "appearance-priority-icons",
      "account-sign-out",
    ]) {
      const cmd = byId.get(id);
      assert.ok(cmd, `expected command ${id}`);
      assert.equal(cmd.disabled, false, `expected ${id} to be enabled`);
      cmd.run();
    }

    assert.deepEqual(calls, [
      "create",
      "status:kuxyy/pard#42",
      "priority:kuxyy/pard#42",
      "estimate:kuxyy/pard#42",
      "milestone:kuxyy/pard#42",
      "labels:kuxyy/pard#42",
      "assignees:kuxyy/pard#42",
      "open:kuxyy/pard#42",
      "edit:kuxyy/pard#42",
      "toggle:kuxyy/pard#42",
      "comment:kuxyy/pard#42",
      "select:kuxyy/pard#42",
      "select-all",
      "search",
      "go-issues",
      "go-sources",
      "next",
      "prev",
      "icons:Bars",
      "sign-out",
    ]);
  });

  it("promotes bulk actions when issues are selected and avoids duplicate S/P/L/A entries", () => {
    const targets: ActionTarget[] = [];
    const actions: CommandPaletteActions = {
      onChangeStatus: (t) => targets.push(t),
      onChangePriority: (t) => targets.push(t),
      onChangeEstimate: (t) => targets.push(t),
      onChangeMilestone: (t) => targets.push(t),
      onChangeLabels: (t) => targets.push(t),
      onChangeAssignees: (t) => targets.push(t),
      onBulkCloseIssues: () => {},
      onBulkReopenIssues: () => {},
      onClearSelection: () => {},
    };

    const cmds = build({ ...LIST_CONTEXT, selectedCount: 3 }, actions);
    const groups = groupCommands(cmds);
    assert.equal(groups[0]?.id, "bulk");
    assert.equal(groups[0]?.label, "Bulk actions");

    // Single-issue S/P/L/A must not duplicate the bulk S/P/L/A rows.
    assert.equal(cmds.some((c) => c.id === "issue-status"), false);
    assert.equal(cmds.some((c) => c.id === "issue-priority"), false);
    assert.equal(cmds.some((c) => c.id === "issue-estimate"), false);
    assert.equal(cmds.some((c) => c.id === "issue-milestone"), false);
    assert.equal(cmds.some((c) => c.id === "issue-labels"), false);
    assert.equal(cmds.some((c) => c.id === "issue-assignees"), false);

    for (const id of ["bulk-status", "bulk-priority", "bulk-estimate", "bulk-milestone", "bulk-labels", "bulk-assignees"]) {
      const cmd = cmds.find((c) => c.id === id);
      assert.ok(cmd);
      assert.equal(cmd.disabled, false);
      assert.match(cmd.label, /3 issues/);
      cmd.run();
    }

    assert.deepEqual(targets, Array.from({ length: 6 }, () => ({ kind: "bulk", count: 3 })));
  });

  it("disables board, appearance, labels and assignees, with no badge, when callbacks are omitted", () => {
    const cmds = build(LIST_CONTEXT, { onCreateIssue: () => {} });
    const byId = new Map(cmds.map((c) => [c.id, c]));

    for (const id of ["nav-board", "appearance-theme", "appearance-settings", "issue-labels", "issue-assignees"]) {
      const cmd = byId.get(id);
      assert.ok(cmd, `expected ${id}`);
      assert.equal(cmd.disabled, true);
      assert.equal("badge" in cmd, false);
    }

    // Wiring a callback makes the command runnable.
    let boardOpened = false;
    let themeOpened = false;
    const wired = build(
      LIST_CONTEXT,
      {
        onChangeTheme: () => {
          themeOpened = true;
        },
      },
      {
        onGoToBoard: () => {
          boardOpened = true;
        },
      },
    );
    const board = wired.find((c) => c.id === "nav-board");
    const theme = wired.find((c) => c.id === "appearance-theme");
    assert.equal(board?.disabled, false);
    assert.equal(theme?.disabled, false);
    board?.run();
    theme?.run();
    assert.equal(boardOpened, true);
    assert.equal(themeOpened, true);
  });

  it("adapts detail screen commands, closed state label, refused issue actions and clear filters", () => {
    let retried: string | null = null;
    let discarded: string | null = null;
    let backed = false;

    const detailCmds = build(
      {
        screen: "detail",
        activeIssueKey: "kuxyy/pard#new",
        activeIssueState: "CLOSED",
        activeIssueRefused: true,
        selectedCount: 0,
        priorityIcons: "Bars",
      },
      {
        onBackToList: () => {
          backed = true;
        },
        onToggleIssueState: () => {},
        onReopenRefusedIssue: (k) => {
          retried = k;
        },
        onDiscardRefusedIssue: (k) => {
          discarded = k;
        },
        onSetPriorityIcons: () => {},
      },
    );

    assert.equal(detailCmds.find((c) => c.id === "issue-toggle-state")?.label, "Reopen issue");
    assert.equal(detailCmds.find((c) => c.id === "appearance-priority-icons")?.label, "Switch priority icons to lines");
    assert.equal(detailCmds.some((c) => c.id === "issue-open"), false);
    assert.equal(detailCmds.some((c) => c.id === "nav-search"), false);

    detailCmds.find((c) => c.id === "nav-back")?.run();
    detailCmds.find((c) => c.id === "issue-retry-refused")?.run();
    detailCmds.find((c) => c.id === "issue-discard-refused")?.run();
    assert.equal(backed, true);
    assert.equal(retried, "kuxyy/pard#new");
    assert.equal(discarded, "kuxyy/pard#new");

    const withFilters = build({ ...LIST_CONTEXT, hasActiveFilters: true }, { onClearFilters: () => {} });
    assert.equal(withFilters.find((c) => c.id === "nav-clear-filters")?.disabled, false);
  });

  it("disables issue-targeted actions when no issue is active", () => {
    const cmds = build(
      { screen: "list", activeIssueKey: null, selectedCount: 0, visibleIssueCount: 0 },
      {
        onCreateIssue: () => {},
        onChangeStatus: () => {},
        onEditIssue: () => {},
        onSelectAllIssues: () => {},
      },
    );
    assert.equal(cmds.find((c) => c.id === "issue-create")?.disabled, false);
    assert.equal(cmds.find((c) => c.id === "issue-status")?.disabled, true);
    assert.equal(cmds.find((c) => c.id === "issue-edit")?.disabled, true);
    assert.equal(cmds.find((c) => c.id === "issue-select-all")?.disabled, true);
  });
});

describe("filterCommands and groupCommands", () => {
  const actions: CommandPaletteActions = {
    onCreateIssue: () => {},
    onChangeStatus: () => {},
    onChangePriority: () => {},
    onEditIssue: () => {},
    onToggleIssueState: () => {},
    onFocusSearch: () => {},
    onSetPriorityIcons: () => {},
    onSignOut: () => {},
  };
  const all = build(LIST_CONTEXT, actions, { onGoToIssues: () => {}, onGoToSources: () => {} });

  it("preserves full order for empty or whitespace queries", () => {
    assert.deepEqual(
      filterCommands(all, "   ").map((c) => c.id),
      all.map((c) => c.id),
    );
  });

  it("matches by prefix, multi-word tokens, fuzzy subsequence and shortcuts", () => {
    const statusMatches = filterCommands(all, "status");
    assert.equal(statusMatches[0]?.id, "issue-status");

    const fuzzy = filterCommands(all, "cni");
    assert.ok(fuzzy.some((c) => c.id === "issue-create"));

    const board = filterCommands(all, "kanban");
    assert.equal(board[0]?.id, "nav-board");

    const shortcut = filterCommands(all, "shift+c");
    assert.equal(shortcut[0]?.id, "issue-toggle-state");

    const multi = filterCommands(all, "priority bars");
    assert.equal(multi[0]?.id, "appearance-priority-icons");

    assert.deepEqual(filterCommands(all, "zzzz-no-match"), []);
  });

  it("promotes the group of the best match first while searching", () => {
    const filtered = filterCommands(all, "sources");
    const groups = groupCommands(filtered, true);
    assert.equal(groups[0]?.id, "navigation");
    assert.equal(groups[0]?.commands[0]?.id, "nav-sources");
  });

  it("formats shortcuts cleanly", () => {
    assert.equal(formatShortcut(["G", "I"]), "G I");
    assert.equal(formatShortcut(undefined), "");
  });
});

describe("keyboard index navigation", () => {
  it("skips disabled commands and wraps around cleanly", () => {
    const cmds = build(LIST_CONTEXT, { onCreateIssue: () => {}, onChangeStatus: () => {} }, { onGoToSources: () => {} });
    const flat = flattenGroups(groupCommands(cmds));
    const enabledIndices = flat.map((c, i) => (c.disabled ? -1 : i)).filter((i) => i >= 0);
    assert.ok(enabledIndices.length >= 3);

    const first = firstEnabledIndex(flat);
    assert.equal(first, enabledIndices[0]);

    // Step forward through every enabled index and wrap back to the first.
    let cursor = first;
    for (let i = 1; i < enabledIndices.length; i++) {
      cursor = moveActiveIndex(flat, cursor, 1);
      assert.equal(cursor, enabledIndices[i]);
    }
    assert.equal(moveActiveIndex(flat, cursor, 1), enabledIndices[0]);

    // Step backward from the first wraps to the last enabled index.
    assert.equal(moveActiveIndex(flat, first, -1), enabledIndices[enabledIndices.length - 1]);
  });

  it("returns -1 when empty or every command is disabled", () => {
    assert.equal(firstEnabledIndex([]), -1);
    assert.equal(moveActiveIndex([], -1, 1), -1);

    const disabledOnly = build(LIST_CONTEXT, {});
    assert.equal(firstEnabledIndex(disabledOnly), -1);
    assert.equal(moveActiveIndex(disabledOnly, 0, 1), -1);
    assert.equal(moveActiveIndex(disabledOnly, 0, -1), -1);
  });

  it("uses singular grammar for 1 selected issue and keeps disabled-only search non-selectable", () => {
    const cmds = build(
      { ...LIST_CONTEXT, selectedCount: 1 },
      { onChangeStatus: () => {}, onBulkCloseIssues: () => {}, onClearSelection: () => {} },
    );
    assert.equal(cmds.find((c) => c.id === "bulk-status")?.label, "Change status for 1 issue");
    assert.equal(cmds.find((c) => c.id === "bulk-close")?.label, "Close 1 issue");
    assert.equal(cmds.find((c) => c.id === "bulk-clear")?.subtitle, "1 issue");

    const boardOnly = filterCommands(cmds, "kanban");
    assert.equal(boardOnly.length, 1);
    assert.equal(boardOnly[0]?.id, "nav-board");
    assert.equal(boardOnly[0]?.disabled, true);
    assert.equal(firstEnabledIndex(boardOnly), -1);
    assert.equal(moveActiveIndex(boardOnly, -1, 1), -1);
  });
});

describe("Sync now", () => {
  it("is a navigation command with Ctrl+R that runs the typed callback", () => {
    let synced = 0;
    const cmds = build(LIST_CONTEXT, { onSyncNow: () => (synced += 1) });
    const sync = cmds.find((c) => c.id === "nav-sync-now");
    assert.ok(sync);
    assert.equal(sync.label, "Sync now");
    assert.equal(sync.group, "navigation");
    assert.deepEqual(sync.shortcut, ["Ctrl", "R"]);
    assert.equal(sync.disabled, false);
    sync.run();
    assert.equal(synced, 1);
    assert.equal(filterCommands(cmds, "refresh")[0]?.id, "nav-sync-now");
  });

  it("is unavailable without a callback", () => {
    const sync = build(LIST_CONTEXT, {}).find((c) => c.id === "nav-sync-now");
    assert.equal(sync?.disabled, true);
  });
});

describe("navigation", () => {
  const PLACES = [
    ["nav-issues", "onGoToIssues"],
    ["nav-board", "onGoToBoard"],
    ["nav-releases", "onGoToReleases"],
    ["nav-sources", "onGoToSources"],
  ] as const;

  it("takes each place from the page and goes there, and a place the page cannot reach is disabled", () => {
    for (const [id, place] of PLACES) {
      const went: string[] = [];
      const commands = build(LIST_CONTEXT, {}, { [place]: () => went.push(place) });
      for (const [other] of PLACES) {
        const command = commands.find((c) => c.id === other);
        assert.equal(command?.disabled, other !== id, `${other} while only ${place} is given`);
      }
      commands.find((c) => c.id === id)?.run();
      assert.deepEqual(went, [place]);
    }
  });
});

describe("scope commands", () => {
  it("opens All issues, each pard project and, while some issue is unfiled, Not in a project", () => {
    const opened: unknown[] = [];
    const commands = build(
      { ...LIST_CONTEXT, projects: [{ id: "pp_app", title: "App" }], unfiled: true },
      {},
      { onOpenScope: (scope) => opened.push(scope) },
    );
    for (const label of ["Open All issues", "Go to App", "Go to Not in a project"]) commands.find((c) => c.label === label)?.run();
    assert.deepEqual(opened, [{ kind: "all" }, { kind: "project", id: "pp_app" }, { kind: "unfiled" }]);
  });

  it("offers Not in a project only while some issue is unfiled and a project exists", () => {
    const labels = (context: object) =>
      build({ ...LIST_CONTEXT, ...context }, {}, { onOpenScope: () => {} }).map((c) => c.label);
    assert.ok(!labels({ projects: [{ id: "pp_app", title: "App" }] }).includes("Go to Not in a project"));
    assert.ok(!labels({ projects: [], unfiled: true }).includes("Go to Not in a project"));
  });
});

describe("pard project commands", () => {
  const context = { ...LIST_CONTEXT, projects: [{ id: "pp_app", title: "App" }] };

  it("makes, edits and deletes a project, by name", () => {
    const done: string[] = [];
    const commands = build(context, {
      onNewProject: () => done.push("new"),
      onEditProject: (id) => done.push(`edit ${id}`),
      onDeleteProject: (id) => done.push(`delete ${id}`),
    });
    for (const label of ["New project", "Edit project: App", "Delete project: App"]) {
      commands.find((c) => c.label === label)?.run();
    }
    assert.deepEqual(done, ["new", "edit pp_app", "delete pp_app"]);
  });

  it("offers the copy from a GitHub Project, and only with its callback", () => {
    const done: string[] = [];
    const commands = build(context, { onCopyPlanning: () => done.push("copy") });
    commands.find((c) => c.label === "Copy from a GitHub Project")?.run();
    assert.deepEqual(done, ["copy"]);
    assert.ok(!build(context, {}).some((c) => c.id === "project-copy-planning"));
  });

  it("offers the sync of the projects, and only with its callback", () => {
    const done: string[] = [];
    const commands = build(context, { onSyncProjects: () => done.push("sync") });
    commands.find((c) => c.label === "Sync projects across computers")?.run();
    assert.deepEqual(done, ["sync"]);
    assert.ok(!build(context, {}).some((c) => c.id === "project-sync"));
  });

  it("offers none of them without their callbacks", () => {
    const labels = build(context, {}).map((c) => c.label);
    assert.ok(!labels.includes("New project"));
    assert.ok(!labels.includes("Edit project: App"));
    assert.ok(!labels.includes("Delete project: App"));
  });
});

describe("filter commands", () => {
  it("name label, priority and milestone, and the repository only when the scope has several", () => {
    const focused: string[] = [];
    const labels = (context: object) =>
      build({ ...LIST_CONTEXT, ...context }, { onFocusFilter: (field) => focused.push(field) })
        .filter((c) => c.label.startsWith("Filter by"))
        .map((c) => c.label);
    assert.deepEqual(labels({}), ["Filter by label", "Filter by priority", "Filter by milestone"]);
    assert.ok(labels({ hasRepositories: true }).includes("Filter by repository"));
    // There is no filter by project anymore: the sidebar is where projects are chosen.
    assert.ok(!labels({ hasRepositories: true }).includes("Filter by project"));
    build({ ...LIST_CONTEXT, hasRepositories: true }, { onFocusFilter: (f) => focused.push(f) })
      .find((c) => c.label === "Filter by repository")
      ?.run();
    assert.deepEqual(focused, ["repository"]);
  });
});
