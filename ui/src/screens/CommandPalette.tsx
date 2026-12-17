import { useCallback, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import {
  buildCommands,
  filterCommands,
  firstEnabledIndex,
  flattenGroups,
  formatShortcut,
  groupCommands,
  moveActiveIndex,
  type CommandPaletteActions,
  type PaletteCommand,
  type PaletteContext,
  type PaletteIconName,
  type PaletteNavigation,
} from "./command-palette.ts";
import { Icon } from "../icons/Icon.tsx";
import { KEYLINE } from "../icons/keyline.ts";
import { useDialogPresence } from "./use-dialog-presence.ts";
import { Tooltip } from "./Tooltip.tsx";
import "./CommandPalette.css";
import { KeyChips } from "../shortcuts/KeyChips.tsx";
import { KeyHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { keyText, pressed } from "../shortcuts/registry.ts";

export interface CommandPaletteProps {
  /** Whether the palette is currently open. Closed, it leaves with motion and is then gone. */
  open: boolean;
  /** Current screen, active issue, selection count and preferences. */
  context: PaletteContext;
  /** Typed callbacks invoked directly when a command runs (no simulated keystrokes). */
  actions: CommandPaletteActions;
  /** Where it can go: every page names each place, or says it cannot go there. */
  navigation: PaletteNavigation;
  /** Called when the palette closes (Escape, outside click, Ctrl+K, or after running a command). */
  onClose: () => void;
  /**
   * Optional element to restore focus to when closing. When omitted, the palette captures
   * `document.activeElement` at the moment it opens.
   */
  returnFocusTo?: HTMLElement | null;
}

/**
 * Searchable, grouped command palette (`Ctrl+K` / `Cmd+K`; docs/design.md › Command palette).
 * Traps Tab focus while open, restores focus on close, navigates enabled commands with
 * `ArrowUp`/`ArrowDown` and `Enter`, and invokes typed callbacks directly.
 */
export function CommandPalette({ open, ...props }: CommandPaletteProps) {
  const dialogRef = useRef<HTMLElement>(null);
  const { present, opening } = useDialogPresence(open, dialogRef);
  if (!present) return null;
  return <OpenCommandPalette key={opening} open={open} dialogRef={dialogRef} {...props} />;
}

/** Reuse the actual source and comment controls so permissions and confirmations stay in
 * one place. Only app-owned buttons and inputs opt in. Never scan rendered Markdown. */
function contextualCommands(screen: PaletteContext["screen"]): PaletteCommand[] {
  const scope = screen === "sources" ? ".sources" : screen === "detail" ? ".comment-actions" : null;
  if (!scope) return [];
  // A folded region's controls cannot take the focus: what unfolds it is offered instead.
  const controls = Array.from(document.querySelectorAll<HTMLElement>(`${scope} [data-command]`)).filter(
    (control) => control.closest('.collapse:not([data-state="open"])') === null,
  );
  return controls.map((control, index) => {
    const name = control.dataset.command ?? "";
    return {
      id: `control-${index}`,
      label: name,
      group: screen === "sources" ? "navigation" : "issue",
      icon: screen === "sources" ? "sources" : "comment",
      subtitle: control.dataset.preview,
      keywords: [name],
      disabled: control.matches(":disabled"),
      run: () => {
        if (!control.isConnected || control.matches(":disabled")) return;
        control.focus();
        if (!(control instanceof HTMLInputElement) || control.type === "checkbox") control.click();
      },
    };
  });
}

function OpenCommandPalette({
  open,
  dialogRef,
  context,
  actions,
  navigation,
  onClose,
  returnFocusTo,
}: CommandPaletteProps & { dialogRef: RefObject<HTMLElement | null> }) {
  const [query, setQuery] = useState("");
  const [activeId, setActiveId] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const capturedFocusRef = useRef<HTMLElement | null>(null);
  const baseId = useId();
  const listId = `${baseId}-list`;

  // Capture the element that held focus before the palette opened, then focus the search input.
  // Guard against overwriting with our own input on React StrictMode effect replays.
  useLayoutEffect(() => {
    if (returnFocusTo !== undefined) {
      capturedFocusRef.current = returnFocusTo;
    } else if (
      capturedFocusRef.current === null &&
      document.activeElement instanceof HTMLElement &&
      !dialogRef.current?.contains(document.activeElement)
    ) {
      capturedFocusRef.current = document.activeElement;
    }
    inputRef.current?.focus();
  }, [dialogRef, returnFocusTo]);

  const restoreFocus = useCallback(() => {
    const target = returnFocusTo !== undefined ? returnFocusTo : capturedFocusRef.current;
    if (target && target.isConnected) {
      target.focus();
    }
  }, [returnFocusTo]);

  const closeAndRestore = useCallback(() => {
    onClose();
    restoreFocus();
  }, [onClose, restoreFocus]);

  // Close when clicking outside the dialog.
  useLayoutEffect(() => {
    if (!open) return;
    const onMouseDown = (e: MouseEvent) => {
      if (e.target instanceof Node && !dialogRef.current?.contains(e.target)) {
        closeAndRestore();
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => window.removeEventListener("mousedown", onMouseDown);
  }, [closeAndRestore, dialogRef, open]);

  // The underlying screen is mounted before the shortcut opens this dialog.
  const [controls] = useState(() => contextualCommands(context.screen));
  const allCommands = useMemo(() => [...buildCommands(context, actions, navigation), ...controls], [context, actions, navigation, controls]);
  const searching = query.trim().length > 0;
  const filtered = useMemo(() => filterCommands(allCommands, query), [allCommands, query]);
  const groups = useMemo(() => groupCommands(filtered, searching), [filtered, searching]);
  const flat = useMemo(() => flattenGroups(groups), [groups]);

  // Resolve the active index: keep the user's chosen command if it is still visible and enabled,
  // otherwise fall back to the first enabled command.
  const activeIndex = useMemo(() => {
    if (activeId !== null) {
      const idx = flat.findIndex((c) => c.id === activeId && !c.disabled);
      if (idx >= 0) return idx;
    }
    return firstEnabledIndex(flat);
  }, [flat, activeId]);

  const activeCommand: PaletteCommand | undefined = activeIndex >= 0 ? flat[activeIndex] : undefined;
  const activeOptionId = activeCommand ? `${baseId}-opt-${activeCommand.id}` : undefined;

  // Keep the highlighted option scrolled into view during keyboard navigation.
  useLayoutEffect(() => {
    if (!activeCommand) return;
    const node = listRef.current?.querySelector<HTMLElement>(`[data-cmd-id="${CSS.escape(activeCommand.id)}"]`);
    node?.scrollIntoView({ block: "nearest" });
  }, [activeCommand]);

  // Restore focus *before* running the action callback so that:
  // 1) actions that do not move focus (e.g. toggling priority icons) leave focus on the underlying screen, and
  // 2) actions that open another dialog/menu (e.g. FieldMenu, NewIssue) capture the real underlying element
  //    as their return-focus target and then claim focus cleanly.
  const executeCommand = useCallback(
    (cmd: PaletteCommand) => {
      if (cmd.disabled) return;
      onClose();
      restoreFocus();
      cmd.run();
    },
    [onClose, restoreFocus],
  );

  const onKeyDown = (e: KeyboardEvent) => {
    // Stop propagation so underlying screen shortcuts (J/K/C/S/P/G) never fire while open.
    e.stopPropagation();

    if (pressed(e, "app.commands", "dialog.cancel")) {
      e.preventDefault();
      closeAndRestore();
    } else if (pressed(e, "dialog.next", "dialog.previous")) {
      // Focus trap: keep focus inside the palette dialog while modal.
      e.preventDefault();
      inputRef.current?.focus();
    } else if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const at = moveActiveIndex(flat, activeIndex, pressed(e, "menu.down") ? 1 : -1);
      const cmd = at >= 0 ? flat[at] : undefined;
      if (cmd) setActiveId(cmd.id);
    } else if (pressed(e, "menu.choose")) {
      e.preventDefault();
      if (activeCommand) executeCommand(activeCommand);
    }
  };

  const enabledCount = useMemo(() => flat.filter((c) => !c.disabled).length, [flat]);
  const statusText =
    flat.length === 0
      ? `No commands match ${query.trim()}`
      : `${enabledCount} ${enabledCount === 1 ? "command" : "commands"} available`;

  const contextLabel =
    context.selectedCount > 0
      ? `${context.selectedCount} selected`
      : context.activeIssueKey;

  return (
    <div className="palette-backdrop" data-state={open ? "open" : "closed"}>
      <section
        ref={dialogRef}
        className="palette-dialog surface palette"
        data-state={open ? "open" : "closed"}
        inert={!open}
        aria-hidden={!open || undefined}
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        onKeyDown={onKeyDown}
        // Keep focus on the search input when clicking inside the palette chrome or options.
        onMouseDown={(e) => {
          if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
        }}
      >
        <div className="palette-search-row">
          <PaletteIcon name="search" className="palette-search-icon" />
          <input
            ref={inputRef}
            type="text"
            className="palette-search-input"
            role="combobox"
            aria-label="Search commands"
            aria-expanded="true"
            aria-autocomplete="list"
            aria-controls={listId}
            aria-activedescendant={activeOptionId}
            placeholder="Type a command or search…"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActiveId(null);
            }}
          />
          {contextLabel && (
            <Tooltip label={contextLabel} truncated>
              {(trigger) => (
                <span
                  className={context.selectedCount > 0 ? "palette-context-pill bulk" : "palette-context-pill"}
                  {...trigger}
                >
                  {contextLabel}
                </span>
              )}
            </Tooltip>
          )}
        </div>

        <div ref={listRef} id={listId} className="palette-results" role="listbox" aria-label="Commands">
          {groups.length === 0 ? (
            <div className="palette-empty">
              {/* eslint-disable-next-line pard/empty-state -- compact inline no-results message inside the 640 px palette dialog */}
              <p className="palette-empty-title">No commands match “{query.trim()}”</p>
              <p className="palette-empty-hint">Try another keyword or press {keyText("dialog.cancel")} to close.</p>
            </div>
          ) : (
            groups.map((group) => {
              const headerId = `${baseId}-grp-${group.id}`;
              return (
                <div key={group.id} className="palette-group" role="group" aria-labelledby={headerId}>
                  <div id={headerId} className="palette-group-header" role="presentation">
                    {group.label}
                  </div>
                  {group.commands.map((cmd) => {
                    const isActive = activeCommand?.id === cmd.id;
                    const optionId = `${baseId}-opt-${cmd.id}`;
                    const shortcutLabel = formatShortcut(cmd.shortcut);
                    const classes = cmd.disabled
                      ? "palette-option disabled"
                      : isActive
                        ? "palette-option active"
                        : "palette-option";
                    return (
                      <div
                        key={cmd.id}
                        id={optionId}
                        data-cmd-id={cmd.id}
                        role="option"
                        aria-selected={isActive}
                        aria-disabled={cmd.disabled || undefined}
                        aria-keyshortcuts={shortcutLabel || undefined}
                        className={classes}
                        onMouseEnter={() => {
                          if (!cmd.disabled) setActiveId(cmd.id);
                        }}
                        onClick={() => executeCommand(cmd)}
                      >
                        <PaletteIcon name={cmd.icon} className="palette-option-icon" />
                        <span className="palette-option-text">
                          <span className="palette-option-label">{cmd.label}</span>
                          {cmd.subtitle && <span className="palette-option-subtitle">{cmd.subtitle}</span>}
                        </span>
                        <span className="palette-option-meta">
                          {cmd.shortcut && cmd.shortcut.length > 0 && (
                            <span className="palette-keys" aria-hidden="true">
                              <KeyChips keys={cmd.shortcut} />
                            </span>
                          )}
                        </span>
                      </div>
                    );
                  })}
                </div>
              );
            })
          )}
        </div>

        <footer className="palette-footer" aria-hidden="true">
          <div className="palette-footer-hints">
            <KeyHints
              hints={[hint("move", "menu.up", "menu.down"), hint("run", "menu.choose"), hint("close", "menu.close")]}
              className="palette-footer-hint"
              chipClassName="key"
            />
          </div>
          <span className="palette-footer-count num">
            {enabledCount} {enabledCount === 1 ? "command" : "commands"}
          </span>
        </footer>

        <div className="palette-sr-only" role="status" aria-live="polite" aria-atomic="true">
          {statusText}
        </div>
      </section>
    </div>
  );
}

/** 16 px grid icons with 1.5 px stroke and rounded joins (docs/design.md › Icons). */
function PaletteIcon({ name, className }: { name: PaletteIconName; className?: string }) {
  // The sync icon is the sidebar's: one drawing for one meaning.
  if (name === "cloud") return <Icon drawing={KEYLINE.cloud} {...(className === undefined ? {} : { className })} />;
  return (
    <svg
      className={className}
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <IconPaths name={name} />
    </svg>
  );
}

function IconPaths({ name }: { name: PaletteIconName }) {
  switch (name) {
    case "plus":
      return <path d="M8 3.25v9.5M3.25 8h9.5" />;
    case "status":
      return (
        <>
          <circle cx="8" cy="8" r="5.75" />
          <path d="M8 8V4.75a3.25 3.25 0 0 1 0 6.5Z" fill="currentColor" stroke="none" />
        </>
      );
    case "priority":
      return <path d="M3 12V9.5M8 12V6.5M13 12V3.5" />;
    case "estimate":
      return (
        <>
          <path d="M3 13V3M3 8h8M3 13h5" />
          <path d="M11 6.5v3" />
        </>
      );
    case "milestone":
      return (
        <>
          <path d="M3.5 13.5V2.75" />
          <path d="M3.5 3.5h8.5l-2 2.75 2 2.75H3.5" />
        </>
      );
    case "label":
      return (
        <>
          <path d="M2.75 7.5V3.5a.75.75 0 0 1 .75-.75h4l5.5 5.5-4.75 4.75-5.5-5.5Z" />
          <circle cx="5.5" cy="5.5" r="0.75" fill="currentColor" stroke="none" />
        </>
      );
    case "assignee":
      return (
        <>
          <circle cx="8" cy="5.5" r="2.5" />
          <path d="M3.25 13.25c.6-2.2 2.4-3.5 4.75-3.5s4.15 1.3 4.75 3.5" />
        </>
      );
    case "open":
      return (
        <>
          <path d="M9.5 3.25h3.25V6.5" />
          <path d="M7.5 8.5 12.75 3.25" />
          <path d="M12.25 9.25v3a.75.75 0 0 1-.75.75h-7.5a.75.75 0 0 1-.75-.75v-7.5a.75.75 0 0 1 .75-.75h3" />
        </>
      );
    case "edit":
      return <path d="M11.25 2.75 13.25 4.75 5.75 12.25 3 13l.75-2.75 7.5-7.5Z" />;
    case "close-issue":
      return (
        <>
          <circle cx="8" cy="8" r="5.75" />
          <path d="M5.75 8.25 7.25 9.75 10.5 6.5" />
        </>
      );
    case "reopen-issue":
      return (
        <>
          <circle cx="8" cy="8" r="5.75" />
          <circle cx="8" cy="8" r="1.5" fill="currentColor" stroke="none" />
        </>
      );
    case "comment":
      return <path d="M3 4.25a1 1 0 0 1 1-1h8a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H6.5L3.5 13.5v-2.25H4a1 1 0 0 1-1-1v-6Z" />;
    case "select":
      return (
        <>
          <rect x="2.75" y="2.75" width="10.5" height="10.5" rx="2" />
          <path d="M5.5 8.25 7.25 10 10.75 6.25" />
        </>
      );
    case "clear-selection":
      return (
        <>
          <rect x="2.75" y="2.75" width="10.5" height="10.5" rx="2" />
          <path d="M5.5 8h5" />
        </>
      );
    case "retry":
      return (
        <>
          <path d="M3.25 8a4.75 4.75 0 1 1 1.4 3.35" />
          <path d="M3.25 4.75V8H6.5" />
        </>
      );
    case "discard":
      return <path d="M3.5 4.5h9M6 4.5V3.25h4V4.5M5 4.5l.5 8.25h5L11 4.5" />;
    case "issues":
      return <path d="M3.25 4.5h9.5M3.25 8h9.5M3.25 11.5h6.5" />;
    case "board":
      return (
        <>
          <rect x="2.5" y="3" width="3" height="9.5" rx="0.75" />
          <rect x="6.5" y="3" width="3" height="6.5" rx="0.75" />
          <rect x="10.5" y="3" width="3" height="8" rx="0.75" />
        </>
      );
    case "sources":
      return (
        <>
          <path d="M2.75 5.25 8 2.75l5.25 2.5L8 7.75 2.75 5.25Z" />
          <path d="M2.75 8.25 8 10.75l5.25-2.5" />
          <path d="M2.75 11.25 8 13.75l5.25-2.5" />
        </>
      );
    case "back":
      return <path d="M12.5 8H3.75M7.25 4.5 3.75 8l3.5 3.5" />;
    case "arrow-down":
      return <path d="M8 3.5v9M4.75 9.25 8 12.5l3.25-3.25" />;
    case "arrow-up":
      return <path d="M8 12.5v-9M4.75 6.75 8 3.5l3.25 3.25" />;
    case "search":
      return (
        <>
          <circle cx="7.25" cy="7.25" r="4.25" />
          <path d="m10.5 10.5 2.75 2.75" />
        </>
      );
    case "filter-clear":
      return <path d="M3 4h10l-3.75 4.5v4l-2.5-1.25V8.5L3 4Z" />;
    case "appearance":
      return (
        <>
          <path d="M3.25 5.25h9.5M3.25 10.75h9.5" />
          <circle cx="6" cy="5.25" r="1.5" fill="var(--bg-elevated)" />
          <circle cx="10" cy="10.75" r="1.5" fill="var(--bg-elevated)" />
        </>
      );
    case "theme":
      return (
        <>
          <circle cx="8" cy="8" r="5.5" />
          <path d="M8 2.5a5.5 5.5 0 0 1 0 11Z" fill="currentColor" stroke="none" />
        </>
      );
    case "sign-out":
      return (
        <>
          <path d="M6.5 3.25H4a1 1 0 0 0-1 1v7.5a1 1 0 0 0 1 1h2.5" />
          <path d="M10 5.5 12.75 8 10 10.5M6.25 8h6.5" />
        </>
      );
  }
}
