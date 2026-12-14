import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { shortcutsModule } from "./shortcuts-module.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

const screen = (code) => ({ code, filename: "src/screens/Inbox.tsx" });
const bad = (code, errors = 1) => ({ ...screen(code), errors });

tester.run("shortcuts-module", shortcutsModule, {
  valid: [
    screen('const f = (e: KeyboardEvent) => { if (pressed(e, "row.down")) e.preventDefault(); };'),
    screen("const a = <div onKeyDown={(e) => onKey(e)} />;"),
    // `key` of the app's own data, and a click's Shift, are not a keyboard shortcut.
    screen('const a = rows.find((r) => r.key === focused); const b = row.key.slice(1);'),
    screen("const a = <li key={row.key} onClick={(e) => toggle(e.shiftKey)} />;"),
    screen('const a = <input aria-keyshortcuts={ariaKeys("list.search")} />;'),
    screen('const a = { shortcut: chips("go.issues"), keys: [row.key] };'),
    screen('const a = <Tooltip label="Run" keys={chips("actions.dispatch")} />;'),
    screen("const a = `Press ${keyText('inbox.mute')} to unmute.`;"),
    { code: 'const a = <kbd className="key">J</kbd>; const f = (e: KeyboardEvent) => e.key;', filename: "src/shortcuts/Keys.tsx" },
    { code: "const f = (e: KeyboardEvent) => e.ctrlKey;", filename: "C:\\repo\\ui\\src\\shortcuts\\go.ts" },
  ],
  invalid: [
    bad('const f = (e: KeyboardEvent) => e.key === "j";', 2),
    bad("const f = (e: React.KeyboardEvent<HTMLDivElement>) => { if (e.ctrlKey) save(); };"),
    bad("function f({ key }: KeyboardEvent) { return key; }"),
    bad("const a = <div onKeyDown={(e) => use(e.key)} />;"),
    bad('window.addEventListener("keydown", (e) => use(e.metaKey));'),
    bad('const f = (x) => x.key === "Escape";'),
    bad('const f = (x) => x.key.toLowerCase() !== "z";'),
    bad('function f(x) { switch (x.key) { case "Enter": return 1; } }'),
    bad('const a = <kbd className="key">J</kbd>;'),
    bad('const a = <button type="button" aria-keyshortcuts="S">Status</button>;'),
    bad('const a = <div aria-keyshortcuts={on ? "L" : "A"} />;'),
    bad('const a = { shortcut: ["G", "I"] };'),
    bad('const a = <Tooltip label="Run" keys={["D"]} />;'),
    bad('const a = <Tooltip label="Change" keys={[on ? "L" : "A"]} />;'),
    bad('const a = [{ label: "Sync now", keys: [MODIFIER, "R"] }];'),
    bad('say("Muted. Press M to unmute.");'),
    bad("const a = <p>Try another keyword or press Esc to close.</p>;"),
    bad('const a = <span title="Press D to run" />;'),
    bad("function f(e: { ctrlKey: boolean }) { return e; }"),
  ],
});
