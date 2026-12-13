import { useCallback, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands, type InboxVisibilityView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { InboxItem } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { EmptyState } from "./EmptyState.tsx";
import { FieldNote, type Anchor } from "./FieldMenu.tsx";
import {
  focusAfter,
  openTarget,
  reasonLabel,
  rowsOfStateKey,
  shownRows,
  snoozeChoices,
  unreadCount,
  visibilityText,
  withRead,
  withVisibility,
  writeText,
  type SnoozeChoice,
} from "./inbox.ts";
import { shortDate } from "./issue-list.ts";
import { Tooltip } from "./Tooltip.tsx";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { chips, keyText, pressed } from "../shortcuts/registry.ts";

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
 * GitHub notifications and the app's own alerts, newest first (docs/roadmap/08-inbox.md).
 * `J`/`K` move, `Enter` opens, `U` marks read, `H` snoozes, `M` mutes, `Z` undoes the last
 * snooze or mute and `Shift+H` shows what is hidden, where `H` and `M` take a snooze or a mute back.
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
  const [lastRows, setLastRows] = useState(rows);
  if (lastRows !== rows) {
    setLastRows(rows);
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
    let handled = true;
    if (pressed(e, "row.down")) move(index + 1);
    else if (pressed(e, "row.up")) move(index - 1);
    else if (pressed(e, "row.first")) move(0);
    else if (pressed(e, "row.last")) move(rows.length - 1);
    else if (pressed(e, "inbox.hidden")) setHidden((h) => !h);
    else if (pressed(e, "inbox.undo")) takeBack();
    else if (pressed(e, "row.back")) {
      // The first Esc only closes a note (it closes on any key).
      if (note === null) onBack();
    }
    else if (item === undefined) handled = false;
    else if (pressed(e, "row.open")) open(item);
    else if (pressed(e, "inbox.read")) markRead(item);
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
    hint("read", "inbox.read"),
    hint("snooze", "inbox.snooze"),
    hint("mute", "inbox.mute"),
    hint("open", "row.open"),
  ]);
  const now = new Date();
  return (
    <div className="page main inbox-screen">
      <header className="bar">
        <h1 className="title2">Inbox</h1>
        <span className="secondary">{unread === 1 ? "1 unread" : `${unread} unread`}</span>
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
              date={shortDate(row.event_time, now)}
              hiddenText={visibilityText(row.visibility, now)}
              onFocus={() => {
                setFocused(row.key);
                list.current?.focus();
              }}
              onOpen={() => open(row)}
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
  date,
  hiddenText,
  onFocus,
  onOpen,
}: {
  item: InboxItem;
  active: boolean;
  date: string;
  hiddenText: string | null;
  onFocus: () => void;
  onOpen: () => void;
}) {
  const write = writeText(item);
  const reason = reasonLabel(item.reason);
  const secondLine = [reason, item.repo, item.detail, hiddenText, write].filter((part) => part != null).join(" · ");
  return (
    <div
      id={rowId(item.key)}
      className={`inbox-row${active ? " active" : ""}${item.unread ? " unread" : ""}`}
      role="option"
      aria-selected={active}
      aria-label={`${item.unread ? "Unread. " : ""}${item.title}`}
      aria-description={secondLine}
      data-key={item.key}
      onClick={onFocus}
      onDoubleClick={onOpen}
    >
      <span className="inbox-dot" aria-hidden="true" />
      <span className="inbox-text">
        <Tooltip label={item.title} truncated>
          {(trigger) => (
            <span className="inbox-title" {...trigger}>
              {item.title}
            </span>
          )}
        </Tooltip>
        <span className={`inbox-detail secondary${item.write?.state === "Rejected" ? " problem" : ""}`}>
          {secondLine}
        </span>
      </span>
      <span className="inbox-date secondary mono">{date}</span>
    </div>
  );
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
      className="menu inbox-snooze options"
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
