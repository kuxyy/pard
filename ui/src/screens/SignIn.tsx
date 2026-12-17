import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { commands, type AppInfo, type DeviceCodeView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { pressed } from "../shortcuts/registry.ts";

type Phase = { name: "idle" } | { name: "starting" } | { name: "waiting"; code: DeviceCodeView };

interface Props {
  info: AppInfo | null;
  /** Why the last sign-in stopped, from `authChanged`. */
  problem: string | null;
}

/**
 * Signed out: one button starts GitHub's device flow (PRD › Settings). The engine copies the code
 * and opens the page; this screen shows the code and waits for `authChanged`, which App handles.
 */
export function SignIn({ info, problem }: Props) {
  const [phase, setPhase] = useState<Phase>({ name: "idle" });
  const [error, setError] = useState<string | null>(problem);
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (phase.name === "idle") button.current?.focus();
  }, [phase.name]);

  const signIn = async () => {
    setError(null);
    setPhase({ name: "starting" });
    try {
      setPhase({ name: "waiting", code: await commands.signIn() });
    } catch (e) {
      setError(problemText(e));
      setPhase({ name: "idle" });
    }
  };

  // Enter signs in from anywhere on the screen, not only with the button focused.
  useLayoutEffect(() => {
    if (phase.name !== "idle") return;
    const onKey = (e: KeyboardEvent) => {
      if (pressed(e, "signIn.submit") && !e.repeat && document.activeElement !== button.current) {
        e.preventDefault();
        void signIn();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <main className="screen center">
      <div className="stack">
        <h1 className="title2">{info?.name ?? "pard"}</h1>
        <p className="header">{info?.header ?? "less noise. more progress."}</p>
        {phase.name === "waiting" ? (
          <DeviceCode code={phase.code} />
        ) : (
          <>
            {error && (
              <p className="problem" role="alert">
                {error}
              </p>
            )}
            <button
              ref={button}
              type="button"
              className="button primary"
              disabled={phase.name === "starting"}
              onClick={() => void signIn()}
            >
              {error ? "Try again" : "Sign in with GitHub"}
            </button>
          </>
        )}
      </div>
    </main>
  );
}

export function DeviceCode({ code }: { code: DeviceCodeView }) {
  return (
    <section className="device" aria-label="Device code">
      <p className="user-code" aria-label="Your code">
        {code.user_code}
      </p>
      <p className="secondary">
        {code.copied ? "Copied to the clipboard. " : "Copy it: the clipboard refused it. "}
        {`${hostAndPath(code.verification_uri)} opened in your browser; paste it there and approve.`}
      </p>
      <p className="link">{code.verification_uri}</p>
      {/* eslint-disable-next-line pard/empty-state -- the last step of the centered sign-in, not a screen */}
      <p className="secondary">Waiting for GitHub…</p>
    </section>
  );
}

/** `https://github.com/login/device` reads as `github.com/login/device`. */
function hostAndPath(uri: string): string {
  return uri.replace(/^https?:\/\//, "");
}
