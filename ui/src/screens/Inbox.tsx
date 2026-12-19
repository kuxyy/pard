import { useCallback, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import {
  CheckMarkIcon,
  ClockIcon,
  CrossMarkIcon,
  IssueStateIcon,
  PrStateIcon,
  ReleaseTagIcon,
} from "../icons/GitHubIcons.tsx";
import { commands, type InboxVisibilityView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { InboxItem } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { Avatar } from "./Avatar.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { FieldNote, type Anchor } from "./FieldMenu.tsx";
import {
  actedOn,
  focusAfter,
  keptSelection,
  openTarget,
  participants,
  reasonLabel,
  rowsOfStateKey,
  shownRows,
  snoozeChoices,
  subjectIcon,
  subjectLine,
  unreadCount,
  visibilityText,
  withDone,
  withRead,
  withVisibility,
  writeText,
  type Participant,
  type SnoozeChoice,
  type SubjectIcon,
} from "./inbox.ts";
import { verboseRelativeTime } from "./relative-time.ts";
import { clearSelection, extendSelectionOver, NO_SELECTION, selectAll, toggleSelection, type SelectionState } from "./selection.ts";
import { Tooltip } from "./Tooltip.tsx";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, keyText, pressed, type ShortcutId } from "../shortcuts/registry.ts";
import "./Inbox.css";

interface Props {
  store: StoreHandle;
  /** Opens an issue in the detail, by key `owner/name#12`. */
  onOpenIssue: (key: string) => void;
  /** Opens a release on the Releases screen, by repository `owner/name` and release `node_id`. */
  onOpenRelease: (repo: string, releaseId: string) => void;
  /** Opens a pull request by key `owner/name#12`; `checks` lands on its checks (a check alert). */
  onOpenPr: (key: string, checks: boolean) => void;
  /** Opens a run on the Actions screen at the attempt the alert names (`runKey` is `owner/name:id`). */
  onOpenRun: (repo: string, runKey: string, attempt: number) => void;
  /** Back to the issue list. */
  onBack: () => void;
  /** Another layer (Appearance) holds the keyboard. */
  keysOff: boolean;
}

/** The last snooze or mute, so `Z` can take it back. */
interface Undo {
  stateKey: string;
  key: string;
  title: string;
  kind: "snooze" | "mute";
}

/**
 * GitHub notifications and the app's own alerts, newest first, in GitHub Notifications' columns
 * (docs/roadmap/08-inbox.md). `J`/`K` move, `Enter` opens, `X` checks a row, `E` marks the
 * checked rows (or the focused one) done, `U` marks them read, `H` snoozes, `M` mutes, `Z` undoes
 * the last snooze or mute and `Shift+H` shows what is hidden, where `H` and `M` take a snooze or a
 * mute back.
 */
export function Inbox({ store, onOpenIssue, onOpenRelease, onOpenPr, onOpenRun, onBack, keysOff }: Props) {
  const { store: current, edit, refresh, loaded } = store;
  const [hidden, setHidden] = useState(false);
  const rows = useMemo(() => shownRows(current, hidden), [current, hidden]);
  const unread = useMemo(() => unreadCount(current), [current]);
  const list = useRef<HTMLDivElement | null>(null);

  // The focused row; when it leaves without an action of ours (a fetch dropped it), the next
  // row takes the focus, then the previous one.
  const [focused, setFocused] = useState<string | null>(null);
  // The checked rows, for bulk Done and Mark read; a row that leaves the list is unchecked.
  // Its Shift anchor and range base are the issue list's (`selection.ts`).
  const [selection, setSelection] = useState<SelectionState>(NO_SELECTION);
  const selected = selection.keys;
  const [lastRows, setLastRows] = useState(rows);
  if (lastRows !== rows) {
    setLastRows(rows);
    const kept = keptSelection(selected, rows);
    if (kept !== selected) {
      setSelection({ keys: kept, anchor: selection.anchor, rangeBase: keptSelection(selection.rangeBase, rows) });
    }
    if (focused !== null && !rows.some((r) => r.key === focused)) {
      const kept = new Set(rows.map((r) => r.key));
      const leaving = new Set(lastRows.filter((r) => !kept.has(r.key)).map((r) => r.key));
      setFocused(focusAfter(lastRows, focused, leaving));
    }
  }
  const active = rows.findIndex((r) => r.key === focused);
  const index = active >= 0 ? active : rows.length > 0 ? 0 : -1;
  const item = index >= 0 ? rows[index] : undefined;

  const [note, setNote] = useState<{ text: string; anchor: Anchor } | null>(null);
  const [snoozing, setSnoozing] = useState<{ item: InboxItem; anchor: Anchor; choices: SnoozeChoice[] } | null>(
    null,
  );
  const [undo, setUndo] = useState<Undo | null>(null);
  const dismissNote = useCallback(() => setNote(null), []);

  useLayoutEffect(() => {
    if (!keysOff && snoozing === null) list.current?.focus();
  }, [keysOff, snoozing]);

  const anchorOfRow = (key: string): Anchor => {
    const element = list.current?.querySelector(`[data-key="${CSS.escape(key)}"]`) ?? list.current;
    const box = element?.getBoundingClientRect();
    return box === undefined ? { left: 0, top: 0, bottom: 0 } : { left: box.left + 12, top: box.top, bottom: box.bottom };
  };
  const say = (text: string, key: string | null) =>
    setNote({ text, anchor: key === null ? anchorOfList(list.current) : anchorOfRow(key) });

  const markRead = (row: InboxItem) => {
    if (!row.unread) return;
    const engineHasIt = edit((s) => withRead(s, row.key));
    commands.markInboxRead(row.key, row.revision).then(
      (changed) => {
        engineHasIt();
        if (!changed) refresh("Inbox", [row.key]);
      },
      (e: unknown) => {
        engineHasIt();
        refresh("Inbox", [row.key]);
        say(problemText(e), row.key);
      },
    );
  };

  // Done: the rows leave at once (GitHub threads are sent as `DELETE`, local alerts stay done in
  // pard); the focus goes to the next row that stays, then the previous one.
  const markDone = (done: readonly InboxItem[]) => {
    if (done.length === 0) return;
    const keys = done.map((row) => row.key);
    const leaving = new Set(keys);
    const engineHasIt = edit((s) => withDone(s, keys));
    const current = item?.key ?? null;
    if (current !== null) setFocused(leaving.has(current) ? focusAfter(rows, current, leaving) : current);
    setSelection(clearSelection());
    void Promise.allSettled(done.map((row) => commands.markInboxDone(row.key, row.revision))).then((answers) => {
      engineHasIt();
      const again = keys.filter((_, i) => answers[i]?.status !== "fulfilled" || answers[i].value === false);
      if (again.length > 0) refresh("Inbox", again);
      const refused = answers.find((a): a is PromiseRejectedResult => a.status === "rejected");
      if (refused !== undefined) say(problemText(refused.reason), null);
    });
  };
  const toggleChecked = (key: string) => setSelection((current) => toggleSelection(current, key));
  // Shift+click or Shift+J/K: the range from the anchor (else the focused row) to `key`.
  const extendTo = (key: string, from: string | null) =>
    setSelection((current) => extendSelectionOver(current, rows.map((row) => row.key), from, key));
  const checkAll = () => setSelection(selectAll(rows.map((row) => row.key), item?.key ?? null));
  const allChecked = rows.length > 0 && rows.every((row) => selected.has(row.key));

  // Snooze, mute and their undo change every row of the state key; the rows that leave the
  // list hand the focus to the next row, then the previous one.
  const setVisibility = (
    row: InboxItem,
    visibility: InboxVisibilityView,
    send: () => Promise<boolean>,
    focusAfterwards: string | null,
  ) => {
    const affected = [...rowsOfStateKey(current, row.state_key)];
    const engineHasIt = edit((s) => withVisibility(s, row.state_key, visibility));
    setFocused(focusAfterwards);
    send().then(
      (changed) => {
        engineHasIt();
        if (!changed) refresh("Inbox", affected);
      },
      (e: unknown) => {
        engineHasIt();
        refresh("Inbox", affected);
        say(problemText(e), null);
      },
    );
  };
  const leavingFocus = (row: InboxItem) => focusAfter(rows, row.key, rowsOfStateKey(current, row.state_key));

  const snooze = (row: InboxItem, choice: SnoozeChoice) => {
    setSnoozing(null);
    setUndo({ stateKey: row.state_key, key: row.key, title: row.title, kind: "snooze" });
    setVisibility(
      row,
      { kind: "Snoozed", until: new Date(choice.untilMs).toISOString() },
      () => commands.snoozeInbox(row.state_key, choice.untilMs),
      leavingFocus(row),
    );
  };
  const mute = (row: InboxItem) => {
    setUndo({ stateKey: row.state_key, key: row.key, title: row.title, kind: "mute" });
    setVisibility(row, { kind: "Muted" }, () => commands.muteInbox(row.state_key), leavingFocus(row));
  };
  const reveal = (row: InboxItem, kind: "snooze" | "mute", focusAfterwards: string | null) => {
    if (undo?.stateKey === row.state_key) setUndo(null);
    setVisibility(
      row,
      { kind: "Visible" },
      () => (kind === "snooze" ? commands.unsnoozeInbox(row.state_key) : commands.unmuteInbox(row.state_key)),
      focusAfterwards,
    );
  };
  const takeBack = () => {
    if (undo === null) return;
    const row = current.inbox.get(undo.key);
    setUndo(null);
    if (row === undefined) return;
    setHidden(false);
    reveal(row, undo.kind, row.key);
  };

  const open = (row: InboxItem) => {
    const opening = openTarget(current, row);
    if (opening.kind === "issue") onOpenIssue(opening.key);
    else if (opening.kind === "release") onOpenRelease(opening.repo, opening.releaseId);
    else if (opening.kind === "pr") onOpenPr(opening.key, opening.checks);
    else if (opening.kind === "run") onOpenRun(opening.repo, opening.runKey, opening.attempt);
    else say(opening.text, row.key);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (keysOff) return;
    const move = (to: number) => {
      const row = rows[Math.max(0, Math.min(rows.length - 1, to))];
      if (row !== undefined) setFocused(row.key);
    };
    const extend = (to: number) => {
      const row = rows[Math.max(0, Math.min(rows.length - 1, to))];
      if (row === undefined) return;
      setFocused(row.key);
      extendTo(row.key, item?.key ?? null);
    };
    let handled = true;
    if (pressed(e, "list.selectDown")) extend(index + 1);
    else if (pressed(e, "list.selectUp")) extend(index - 1);
    else if (pressed(e, "inbox.selectAll")) checkAll();
    else if (pressed(e, "row.down")) move(index + 1);
    else if (pressed(e, "row.up")) move(index - 1);
    else if (pressed(e, "row.first")) move(0);
    else if (pressed(e, "row.last")) move(rows.length - 1);
    else if (pressed(e, "inbox.hidden")) setHidden((h) => !h);
    else if (pressed(e, "inbox.undo")) takeBack();
    else if (pressed(e, "row.back")) {
      // The first Esc only closes a note (it closes on any key), then it clears the checks.
      if (note !== null) return;
      if (selected.size > 0) setSelection(clearSelection());
      else onBack();
    }
    else if (pressed(e, "inbox.done")) markDone(actedOn(rows, selected, item));
    else if (item === undefined) handled = false;
    else if (pressed(e, "row.open")) open(item);
    else if (pressed(e, "inbox.toggleSelect")) toggleChecked(item.key);
    else if (pressed(e, "inbox.read")) actedOn(rows, selected, item).forEach(markRead);
    else if (pressed(e, "inbox.snooze")) {
      if (item.visibility.kind === "Snoozed") reveal(item, "snooze", leavingFocus(item));
      else if (item.visibility.kind === "Muted") say(`Muted. Press ${keyText("inbox.mute")} to unmute.`, item.key);
      else setSnoozing({ item, anchor: anchorOfRow(item.key), choices: snoozeChoices() });
    } else if (pressed(e, "inbox.mute")) {
      if (item.visibility.kind === "Muted") reveal(item, "mute", leavingFocus(item));
      else mute(item);
    } else handled = false;
    if (handled) e.preventDefault();
  };

  useHints("page", [
    hint("select", "inbox.toggleSelect", "list.selectDown", "list.selectUp"),
    hint("select all", "inbox.selectAll"),
    hint("done", "inbox.done"),
    hint("read", "inbox.read"),
    hint("snooze", "inbox.snooze"),
    hint("mute", "inbox.mute"),
    hint("open", "row.open"),
  ]);
  const now = new Date();
  return (
    <div className="page main inbox-screen">
      <header className="bar inbox-bar">
        <Tooltip label="Select all" keys={chips("inbox.selectAll")}>
          {(trigger) => (
            <label className="inbox-select-all" {...trigger}>
              <input
                type="checkbox"
                className="checkbox"
                checked={allChecked}
                disabled={rows.length === 0}
                aria-keyshortcuts={ariaKeys("inbox.selectAll")}
                ref={(box) => {
                  if (box !== null) box.indeterminate = selected.size > 0 && !allChecked;
                }}
                onChange={() => (allChecked ? setSelection(clearSelection()) : checkAll())}
              />
              <span>Select all</span>
            </label>
          )}
        </Tooltip>
        <span className="secondary">{unread === 1 ? "1 unread" : `${unread} unread`}</span>
        {selected.size > 0 && (
          <div className="inbox-selection" role="toolbar" aria-label="Checked rows">
            <span className="secondary">{selected.size} selected</span>
            <Tooltip label="Done" keys={chips("inbox.done")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => markDone(actedOn(rows, selected, undefined))}
                  {...trigger}
                >
                  Done
                </button>
              )}
            </Tooltip>
            <Tooltip label="Mark read" keys={chips("inbox.read")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => actedOn(rows, selected, undefined).forEach(markRead)}
                  {...trigger}
                >
                  Mark read
                </button>
              )}
            </Tooltip>
            <Tooltip label="Clear" keys={chips("row.back")}>
              {(trigger) => (
                <button type="button" className="button tertiary" onClick={() => setSelection(clearSelection())} {...trigger}>
                  Clear
                </button>
              )}
            </Tooltip>
          </div>
        )}
        <span className="spacer" />
        <Tooltip label={hidden ? "Show Inbox" : "Show hidden"} keys={chips("inbox.hidden")}>
          {(trigger) => (
            <button type="button" className="button secondary" onClick={() => setHidden((h) => !h)} {...trigger}>
              {hidden ? "Show Inbox" : "Show hidden"}
            </button>
          )}
        </Tooltip>
      </header>
      <div className="workspace">
        <div
          ref={list}
          className="inbox-list"
          role="listbox"
          aria-label={hidden ? "Hidden Inbox items" : "Inbox"}
          tabIndex={0}
          aria-activedescendant={item === undefined ? undefined : rowId(item.key)}
          onKeyDown={onKeyDown}
        >
          {rows.length === 0 &&
            (!loaded ? (
              <EmptyState title="Loading the Inbox" text="Reading the local copy of your notifications." />
            ) : hidden ? (
              <EmptyState title="Nothing hidden" text="Snoozed and muted items show up here, to bring them back." />
            ) : (
              <EmptyState title="Nothing needs you" text="New notifications and alerts show up here." />
            ))}
          {rows.map((row) => (
            <InboxRow
              key={row.key}
              item={row}
              active={row === item}
              checked={selected.has(row.key)}
              icon={subjectIcon(current, row)}
              subject={subjectLine(current, row)}
              people={participants(current, row)}
              age={verboseRelativeTime(row.event_time, now)}
              hiddenText={visibilityText(row.visibility, now)}
              onFocus={() => {
                setFocused(row.key);
                list.current?.focus();
              }}
              onOpen={() => open(row)}
              onCheck={(shift) => {
                if (shift) {
                  setFocused(row.key);
                  extendTo(row.key, item?.key ?? null);
                } else toggleChecked(row.key);
                list.current?.focus();
              }}
              onRange={() => {
                setFocused(row.key);
                extendTo(row.key, item?.key ?? null);
                list.current?.focus();
              }}
              onDone={() => markDone([row])}
              onRead={() => markRead(row)}
              onSnooze={() => {
                setFocused(row.key);
                setSnoozing({ item: row, anchor: anchorOfRow(row.key), choices: snoozeChoices() });
              }}
              onMute={() => {
                setFocused(row.key);
                if (row.visibility.kind === "Muted") reveal(row, "mute", leavingFocus(row));
                else mute(row);
              }}
            />
          ))}
        </div>
      </div>
      {snoozing !== null && (
        <SnoozeMenu
          anchor={snoozing.anchor}
          choices={snoozing.choices}
          onPick={(choice) => snooze(snoozing.item, choice)}
          onClose={() => setSnoozing(null)}
        />
      )}
      {note !== null && <FieldNote text={note.text} anchor={note.anchor} onClose={dismissNote} />}
      <section className="status" aria-label="Inbox status">
        {undo !== null && (
          <p>
            {undo.kind === "snooze" ? "Snoozed" : "Muted"} “{undo.title}”.{" "}
            <Tooltip label="Undo" keys={chips("inbox.undo")}>
              {(trigger) => (
                <button type="button" className="button tertiary" onClick={takeBack} {...trigger}>
                  Undo
                </button>
              )}
            </Tooltip>
          </p>
        )}
      </section>
    </div>
  );
}

function rowId(key: string): string {
  return `inbox-row-${key.replace(/[^A-Za-z0-9_-]/g, "_")}`;
}

function anchorOfList(element: HTMLElement | null): Anchor {
  const box = element?.getBoundingClientRect();
  if (box === undefined) return { left: 0, top: 0, bottom: 0 };
  return { left: box.left + 12, top: box.top, bottom: box.top + 8 };
}

function InboxRow({
  item,
  active,
  checked,
  icon,
  subject,
  people,
  age,
  hiddenText,
  onFocus,
  onOpen,
  onCheck,
  onRange,
  onDone,
  onRead,
  onSnooze,
  onMute,
}: {
  item: InboxItem;
  active: boolean;
  checked: boolean;
  icon: SubjectIcon;
  subject: string;
  people: Participant[];
  age: string;
  hiddenText: string | null;
  onFocus: () => void;
  onOpen: () => void;
  onCheck: (shift: boolean) => void;
  onRange: () => void;
  onDone: () => void;
  onRead: () => void;
  onSnooze: () => void;
  onMute: () => void;
}) {
  const write = writeText(item);
  const reason = reasonLabel(item.reason);
  const secondLine = [reason, item.repo, item.detail, hiddenText, write].filter((part) => part != null).join(" · ");
  const note = [hiddenText, write].filter((part) => part != null).join(" · ");
  const refused = item.write?.state === "Rejected" || item.write?.state === "DoneRejected";
  return (
    <div
      id={rowId(item.key)}
      className={`inbox-row${active ? " active" : ""}${item.unread ? " unread" : ""}${checked ? " checked" : ""}`}
      role="option"
      aria-selected={active}
      aria-label={`${item.unread ? "Unread. " : ""}${item.title}`}
      aria-description={secondLine}
      data-key={item.key}
      onMouseDown={(e) => {
        if (e.shiftKey) e.preventDefault();
      }}
      onClick={(e) => {
        if (e.shiftKey) onRange();
        else onFocus();
      }}
      onDoubleClick={onOpen}
    >
      <span className="inbox-dot" aria-hidden="true" />
      <input
        type="checkbox"
        className="checkbox inbox-check"
        tabIndex={-1}
        aria-label={`Select “${item.title}”`}
        checked={checked}
        onMouseDown={(e) => e.preventDefault()}
        onClick={(e) => {
          e.stopPropagation();
          onCheck(e.shiftKey);
        }}
        onChange={() => {}}
      />
      <span className={`inbox-icon inbox-icon-${icon.kind}`} aria-hidden="true">
        <SubjectGlyph icon={icon} />
      </span>
      <span className="inbox-text">
        <span className="inbox-subject">
          <span className="inbox-repo">{item.repo}</span>
          {subject !== "" && <span className="inbox-number id"> {subject}</span>}
        </span>
        <span className="inbox-title-line">
          <Tooltip label={item.title} truncated>
            {(trigger) => (
              <span className="inbox-title" {...trigger}>
                {item.title}
              </span>
            )}
          </Tooltip>
          {note !== "" && <span className={`inbox-note${refused ? " problem" : ""}`}>{note}</span>}
        </span>
      </span>
      <span className="inbox-reason">{reason}</span>
      <Tooltip label={people.map((p) => p.login).join(", ")}>
        {(trigger) => (
          <span className="inbox-people" {...trigger}>
            {people.map((person) => (
              <Avatar key={person.login} assignee={person} size={18} />
            ))}
          </span>
        )}
      </Tooltip>
      <span className="inbox-when">
        <Tooltip label={fullTime(item.event_time)}>
          {(trigger) => (
            <span className="inbox-age num" {...trigger}>
              {age}
            </span>
          )}
        </Tooltip>
        <span className="inbox-actions">
          <RowAction label="Done" shortcut="inbox.done" onClick={onDone}>
            <CheckMarkIcon />
          </RowAction>
          {item.unread && (
            <RowAction label="Mark read" shortcut="inbox.read" onClick={onRead}>
              <span className="inbox-read-glyph" />
            </RowAction>
          )}
          <RowAction
            label={item.visibility.kind === "Snoozed" ? "Unsnooze" : "Snooze"}
            shortcut="inbox.snooze"
            onClick={onSnooze}
          >
            <ClockIcon />
          </RowAction>
          <RowAction label={item.visibility.kind === "Muted" ? "Unmute" : "Mute"} shortcut="inbox.mute" onClick={onMute}>
            <CheckIcon tone="skipped" />
          </RowAction>
        </span>
      </span>
    </div>
  );
}

/** One of a row's quick actions, shown on hover or focus; the list keeps the keyboard. */
function RowAction({
  label,
  shortcut,
  onClick,
  children,
}: {
  label: string;
  shortcut: ShortcutId;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Tooltip label={label} keys={chips(shortcut)}>
      {(trigger) => (
        <button
          type="button"
          className="inbox-action hoverable"
          tabIndex={-1}
          aria-label={label}
          onMouseDown={(e) => e.preventDefault()}
          onClick={(e) => {
            e.stopPropagation();
            onClick();
          }}
          {...trigger}
        >
          {children}
        </button>
      )}
    </Tooltip>
  );
}

/** A row's 16 px subject icon, colored by its state in Inbox.css. */
function SubjectGlyph({ icon }: { icon: SubjectIcon }) {
  switch (icon.kind) {
    case "pr":
      return <PrStateIcon state={icon.state} />;
    case "issue":
      return <IssueStateIcon state={icon.state} className={`issue-state-${icon.state}`} />;
    case "check":
      return icon.tone === "failure" ? <CrossMarkIcon className="check-failed" /> : <CheckIcon tone={icon.tone} />;
    case "release":
      return <ReleaseTagIcon />;
    case "other":
      return null;
  }
}

/** The full local time behind a row's age, for its tooltip. */
function fullTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
}

/** The snooze choice the menu's `aria-activedescendant` names; one menu is open at a time. */
function snoozeOptionId(index: number): string {
  return `inbox-snooze-${index}`;
}

/** `H`: in 1 hour, tomorrow or next Monday. `J`/`K` or arrows move, `Enter` picks, `Esc` leaves. */
function SnoozeMenu({
  anchor,
  choices,
  onPick,
  onClose,
}: {
  anchor: Anchor;
  choices: SnoozeChoice[];
  onPick: (choice: SnoozeChoice) => void;
  onClose: () => void;
}) {
  const [active, setActive] = useState(0);
  const menu = useRef<HTMLDivElement | null>(null);
  useLayoutEffect(() => menu.current?.focus(), []);
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    let handled = true;
    if (pressed(e, "row.down")) setActive((a) => Math.min(choices.length - 1, a + 1));
    else if (pressed(e, "row.up")) setActive((a) => Math.max(0, a - 1));
    else if (pressed(e, "row.open")) {
      const choice = choices[active];
      if (choice !== undefined) onPick(choice);
    } else if (pressed(e, "row.back")) onClose();
    else handled = false;
    if (handled) {
      e.preventDefault();
      e.stopPropagation();
    }
  };
  return (
    <div
      ref={menu}
      className="menu inbox-snooze options surface"
      role="menu"
      aria-label="Snooze until"
      tabIndex={-1}
      aria-activedescendant={snoozeOptionId(active)}
      style={{ position: "fixed", top: anchor.bottom + 4, left: anchor.left, right: "auto" }}
      onKeyDown={onKeyDown}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) onClose();
      }}
    >
      <p className="menu-heading">Snooze until</p>
      {choices.map((choice, i) => (
        <div
          key={choice.label}
          id={snoozeOptionId(i)}
          className={`option${i === active ? " active" : ""}`}
          role="menuitem"
          onMouseEnter={() => setActive(i)}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => onPick(choice)}
        >
          <span className="option-label">{choice.label}</span>
        </div>
      ))}
    </div>
  );
}
