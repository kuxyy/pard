import { useCallback, useEffect, useState } from "react";
import { commands, events, type AppInfo, type SourcesView } from "./ipc/bindings.ts";
import { problemText, useEvent } from "./ipc/use-event.ts";
import { SignIn } from "./screens/SignIn.tsx";
import { Sources } from "./screens/Sources.tsx";
import { Main, type SyncFeed } from "./screens/Main.tsx";
import { isEmpty } from "./screens/sources-list.ts";
import { useStore } from "./store/use-store.ts";

type Screen =
  | { name: "starting" }
  | { name: "signed-out"; problem: string | null }
  | { name: "sources"; current: SourcesView }
  | { name: "main"; current: SourcesView };

const EMPTY_FEED: SyncFeed = { last: null, changedIds: 0, initial: [] };

export function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [screen, setScreen] = useState<Screen>({ name: "starting" });
  // Bumped on every new sign-in problem so the sign-in screen starts over.
  const [attempt, setAttempt] = useState(0);
  // Kept here so it survives a visit to the sources screen.
  const [feed, setFeed] = useState<SyncFeed>(EMPTY_FEED);

  // Signed in: the first run goes to the picker, a later one straight to the main screen.
  const enter = useCallback(async () => {
    try {
      const current = await commands.sources();
      setScreen(isEmpty(current) ? { name: "sources", current } : { name: "main", current });
    } catch (e) {
      setScreen({ name: "signed-out", problem: problemText(e) });
    }
  }, []);

  useEffect(() => {
    commands.appInfo().then(setInfo, () => {});
    commands.authState().then(
      (signedIn) => (signedIn ? enter() : setScreen({ name: "signed-out", problem: null })),
      (e: unknown) => setScreen({ name: "signed-out", problem: problemText(e) }),
    );
  }, [enter]);

  // The store lives while signed in with sources, across visits to the sources screen; new
  // sources load it again.
  const chosen = screen.name === "main" || screen.name === "sources" ? screen.current : null;
  const store = useStore(chosen === null || isEmpty(chosen) ? null : JSON.stringify(chosen));

  useEvent(events.authChanged, (auth) => {
    if (auth.signed_in) {
      // Only the sign-in screen waits for this; elsewhere the user is already in.
      if (screen.name === "signed-out") void enter();
    } else {
      setAttempt((n) => n + 1);
      setScreen({ name: "signed-out", problem: auth.problem ?? null });
    }
  });
  useEvent(events.syncStatus, (last) => setFeed((f) => ({ ...f, last })));
  useEvent(events.initialReadProgress, (p) => setFeed((f) => ({ ...f, initial: p.reads })));
  useEvent(events.changed, (c) => setFeed((f) => ({ ...f, changedIds: f.changedIds + c.ids.length })));

  // The hook for the issue detail screen, which arrives in the next slice: opening does nothing yet.
  const openIssue = useCallback(() => {}, []);

  const signOut = async () => {
    await commands.signOut().catch(() => {});
    setAttempt((n) => n + 1);
    setFeed(EMPTY_FEED);
    setScreen({ name: "signed-out", problem: null });
  };

  switch (screen.name) {
    case "starting":
      return <main className="screen" aria-busy="true" />;
    case "signed-out":
      return <SignIn key={attempt} info={info} problem={screen.problem} />;
    case "sources":
      return (
        <Sources
          initial={screen.current}
          onSaved={(current) => setScreen({ name: "main", current })}
          onBack={isEmpty(screen.current) ? null : () => setScreen({ name: "main", current: screen.current })}
        />
      );
    case "main":
      return (
        <Main
          sources={screen.current}
          feed={feed}
          store={store}
          onOpenSources={() => setScreen({ name: "sources", current: screen.current })}
          onSignOut={signOut}
          onOpenIssue={openIssue}
        />
      );
  }
}
