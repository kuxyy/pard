import { useEffect, useState } from "react";
import { commands } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { Tooltip } from "./Tooltip.tsx";
import { UPDATE_CHECK_MS, updateText, type UpdateState } from "./update.ts";

/**
 * At the bottom of the sidebar when a newer pard is out: asks at start and every few
 * hours; a click installs it and restarts, or opens its release page. Offline, it stays hidden.
 */
export function UpdateButton() {
  const [state, setState] = useState<UpdateState>({ kind: "none" });

  useEffect(() => {
    let live = true;
    const check = () => {
      commands.checkUpdate().then(
        (update) => {
          if (live) setState((now) => (now.kind === "installing" ? now : update === null ? { kind: "none" } : { kind: "found", update }));
        },
        // Offline or GitHub away: nothing to say; the next check tries again.
        () => {},
      );
    };
    check();
    const timer = window.setInterval(check, UPDATE_CHECK_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, []);

  const text = updateText(state);
  if (text === null || state.kind === "none") return null;
  const { update } = state;
  const apply = () => {
    if (update.how.kind === "Restart") setState({ kind: "installing", update });
    commands.applyUpdate().then(
      () => {
        if (update.how.kind === "Download") setState({ kind: "found", update });
      },
      (e: unknown) => setState({ kind: "failed", update, problem: problemText(e) }),
    );
  };
  return (
    <Tooltip label={text.tooltip} side="top">
      {(trigger) => (
        <button
          type="button"
          className={`button secondary update-button${state.kind === "failed" ? " failed" : ""}`}
          disabled={state.kind === "installing"}
          onClick={apply}
          {...trigger}
        >
          {text.label}
        </button>
      )}
    </Tooltip>
  );
}
