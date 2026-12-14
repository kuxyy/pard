import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { oneShell } from "./one-shell.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const MAIN = "const a = <main>Page</main>;";
const SCREEN = 'const b = <div className="screen sources" />;';

tester.run("one-shell", oneShell, {
  valid: [
    { code: 'const a = <div className="page" />;', filename: "src/screens/Inbox.tsx" },
    // `screen` is a whole class name, not a part of one.
    { code: 'const b = <section className="actions-screen" />;', filename: "src/screens/Actions.tsx" },
    ...["AppShell", "SignIn", "Sources"].map((name) => ({ code: MAIN, filename: `src/screens/${name}.tsx` })),
    { code: SCREEN, filename: "src/App.tsx" },
    { code: SCREEN, filename: "C:\\repo\\ui\\src\\screens\\SignIn.tsx" },
  ],
  invalid: [
    { code: MAIN, filename: "src/screens/Inbox.tsx", errors: 1 },
    { code: SCREEN, filename: "src/screens/Releases.tsx", errors: 1 },
    { code: "const c = <div className={`screen ${extra}`} />;", filename: "src/screens/Main.tsx", errors: 1 },
    { code: 'const d = <div className={"main screen"} />;', filename: "src/screens/Main.tsx", errors: 1 },
  ],
});
