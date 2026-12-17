import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import mark from "../../../assets/brand/mark.svg";
import { GitHubMarkIcon } from "../icons/GitHubIcons.tsx";
import { commands, type AppInfo, type DeviceCodeView } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { pressed } from "../shortcuts/registry.ts";
import { themeToCssVars } from "../themes/appearance.ts";
import { DEFAULT_THEME } from "../themes/tokens.ts";
import landscape from "./moonlit-valley.webp";
import "./SignIn.css";

// Keep light text on the night scene without changing the workspace theme or fonts.
const nightColors = themeToCssVars(DEFAULT_THEME) as CSSProperties;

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
    if (phase.name === "idle") button.current?.focus({ focusVisible: false });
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
    <main className="sign-in" style={nightColors}>
      <img className="sign-in-landscape" src={landscape} alt="" />
      <div className="sign-in-vignette" aria-hidden="true" />
      <div className="sign-in-content">
        <h1 className="sign-in-name">
          <img src={mark} alt="" />
          {info?.name ?? "pard"}
        </h1>
        <p className="sign-in-header">{info?.header ?? "less noise. more progress."}</p>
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
              className="button sign-in-button"
              disabled={phase.name === "starting"}
              onClick={() => void signIn()}
            >
              <GitHubMarkIcon size={20} />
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
      <p className="secondary">{code.copied ? "Copied to the clipboard." : "Copy this code manually."}</p>
      <p>Paste it in the tab that opened in your browser and approve access.</p>
      <p className="device-url">{code.verification_uri}</p>
      {/* eslint-disable-next-line pard/empty-state -- the last step of the centered sign-in, not a screen */}
      <p className="secondary">Waiting for GitHub…</p>
    </section>
  );
}
