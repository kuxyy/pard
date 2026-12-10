import { useEffect, useState } from "react";
import { commands, type AppInfo } from "./ipc/bindings.ts";

// The empty shell of milestone 0b: proves the typed IPC end to end.
export function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    commands.appInfo().then(setInfo);
  }, []);

  return (
    <main className="shell">
      <h1>{info?.name ?? "pard"}</h1>
      <p>{info?.header}</p>
    </main>
  );
}
