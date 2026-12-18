import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import { SCALE_RULES } from "../eslint.config.js";

const UI_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const eslint = new ESLint({ cwd: UI_ROOT });

async function lint(relativePath, code) {
  const [result] = await eslint.lintText(code, { filePath: resolve(UI_ROOT, relativePath) });
  return result.messages;
}

describe("eslint.config.js integration", () => {
  it("blocks direct @tauri-apps/api/event imports outside src/ipc/", async () => {
    const msgs = await lint("src/screens/Example.tsx", 'import { listen } from "@tauri-apps/api/event";\nvoid listen;\n');
    assert.ok(msgs.some((m) => m.ruleId === "no-restricted-imports"), JSON.stringify(msgs));
  });

  it("allows @tauri-apps/api/event imports inside src/ipc/", async () => {
    const msgs = await lint("src/ipc/example.ts", 'import type { UnlistenFn } from "@tauri-apps/api/event";\nexport type U = UnlistenFn;\n');
    assert.equal(msgs.filter((m) => m.ruleId === "no-restricted-imports").length, 0, JSON.stringify(msgs));
  });

  it("blocks member invoke and __TAURI_INTERNALS__ in src/", async () => {
    const msgs = await lint(
      "src/screens/Example.tsx",
      'const w = window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string) => void } };\nw.__TAURI_INTERNALS__.invoke("snapshot");\n',
    );
    assert.ok(msgs.some((m) => m.ruleId === "no-restricted-syntax"), JSON.stringify(msgs));
  });

  it("blocks direct fetch in UI source and unit tests while allowing commands.fetch", async () => {
    const bad = await lint("src/store/example.test.ts", 'void fetch("https://api.github.com");\n');
    assert.ok(bad.some((m) => m.ruleId === "pard/no-ui-network"), JSON.stringify(bad));

    const ok = await lint(
      "src/store/example.test.ts",
      'const commands = { fetch: (_e: string, _ids: string[]) => Promise.resolve([]) };\nvoid commands.fetch("Issues", []);\n',
    );
    assert.equal(ok.filter((m) => m.ruleId === "pard/no-ui-network").length, 0, JSON.stringify(ok));
  });

  it("blocks waitForTimeout in E2E specs", async () => {
    const msgs = await lint(
      "e2e/example.spec.ts",
      'export async function run(page: { waitForTimeout: (ms: number) => Promise<void> }) { await page.waitForTimeout(500); }\n',
    );
    assert.ok(msgs.some((m) => m.ruleId === "no-restricted-syntax"), JSON.stringify(msgs));
  });

  it("enforces keyboard-accessible on TSX screens", async () => {
    const msgs = await lint(
      "src/screens/Example.tsx",
      "export function Example() { return <div onClick={() => undefined}>Click</div>; }\n",
    );
    assert.ok(msgs.some((m) => m.ruleId === "pard/keyboard-accessible"), JSON.stringify(msgs));
  });

  it("rejects unknown semantic tokens in CSS", async () => {
    const msgs = await lint("src/example.css", ".card { background: var(--bg-surface); }\n");
    assert.ok(msgs.some((m) => m.ruleId === "pard/no-literal-colors-css"), JSON.stringify(msgs));
  });

  it("enforces placeholder-keys on TSX screens, interpolated modifiers included", async () => {
    const bad = await lint(
      "src/screens/Example.tsx",
      'const MODIFIER = "Ctrl";\nexport function Example() { return <textarea placeholder={`Comment, ${MODIFIER}+Enter to send`} />; }\n',
    );
    assert.ok(bad.some((m) => m.ruleId === "pard/placeholder-keys"), JSON.stringify(bad));

    const ok = await lint(
      "src/screens/Example.tsx",
      'export function Example() { return <textarea placeholder="Leave a comment..." />; }\n',
    );
    assert.equal(ok.filter((m) => m.ruleId === "pard/placeholder-keys").length, 0, JSON.stringify(ok));
  });

  it("blocks a native <select> on TSX screens", async () => {
    const bad = await lint("src/screens/Example.tsx", "export function Example() { return <select />; }\n");
    assert.ok(bad.some((m) => m.ruleId === "pard/no-native-select"), JSON.stringify(bad));
  });

  it("blocks a screen that asks for a detail itself, and allows src/detail/request.ts", async () => {
    const code = "export function ask() { return commands.requestPrDetailAll('PR_1', false); }\n";
    const bad = await lint("src/screens/Example.tsx", code);
    assert.ok(bad.some((m) => m.ruleId === "pard/detail-requests"), JSON.stringify(bad));
    const ok = await lint("src/detail/request.ts", code);
    assert.equal(ok.filter((m) => m.ruleId === "pard/detail-requests").length, 0, JSON.stringify(ok));
  });

  it("blocks a GitHub body written as text and a Markdown import outside RichText on TSX screens", async () => {
    const bad = await lint("src/screens/Example.tsx", 'import Markdown from "react-markdown";\nexport function Example({ c }) { return <p>{c.body}</p>; }\n');
    assert.equal(bad.filter((m) => m.ruleId === "pard/rich-text").length, 2, JSON.stringify(bad));
  });

  it("blocks words written straight into a pill on TSX screens", async () => {
    const bad = await lint("src/screens/Example.tsx", 'export function Example() { return <span className="pill">Tag only</span>; }\n');
    assert.ok(bad.some((m) => m.ruleId === "pard/pill-text"), JSON.stringify(bad));
  });

  it("enforces key-chip on TSX screens", async () => {
    const bad = await lint(
      "src/screens/Example.tsx",
      'export function Example() { return <p><kbd>Esc</kbd> back <span className="key">D</span> run</p>; }\n',
    );
    assert.equal(bad.filter((m) => m.ruleId === "pard/key-chip").length, 2, JSON.stringify(bad));

    const ok = await lint(
      "src/screens/Example.tsx",
      'export function Example() { return <p><kbd className="key">Esc</kbd> back <kbd className="palette-key">D</kbd> run</p>; }\n',
    );
    assert.equal(ok.filter((m) => m.ruleId === "pard/key-chip").length, 0, JSON.stringify(ok));
  });

  it("keeps glyphs no bundled font holds out of screens, but not out of the shortcut registry", async () => {
    const code = 'export const arrow = "main → head";\n';
    const screen = await lint("src/screens/Example.tsx", code);
    assert.ok(screen.some((m) => m.ruleId === "pard/no-unbundled-glyph"), JSON.stringify(screen));
    const registry = await lint("src/shortcuts/example.ts", code);
    assert.equal(registry.filter((m) => m.ruleId === "pard/no-unbundled-glyph").length, 0, JSON.stringify(registry));
  });

  it("enforces the scale tokens on any screen CSS file", async () => {
    const msgs = await lint(
      "src/screens/Example.css",
      "a { font-size: 13px; height: 44px; border-radius: 6px; transition: color 100ms ease; font-family: var(--font-mono); }\n",
    );
    const rules = new Set(msgs.map((m) => m.ruleId));
    for (const rule of SCALE_RULES) assert.ok(rules.has(rule), `${rule}: ${JSON.stringify(msgs)}`);
  });

  it("enforces the scale tokens on the inline styles of TSX", async () => {
    const msgs = await lint(
      "src/screens/Example.tsx",
      'export function Example() { return <div style={{ fontSize: 13, height: 44, borderRadius: 6, transition: "color 100ms ease", fontFamily: "var(--font-mono)" }} />; }\n',
    );
    const rules = new Set(msgs.map((m) => m.ruleId));
    for (const rule of SCALE_RULES) assert.ok(rules.has(rule), `${rule}: ${JSON.stringify(msgs)}`);
  });

  it("lints base.css like any other file for monospace and relative sizes", async () => {
    const msgs = await lint("src/base.css", "a { font-family: var(--font-mono); font-size: 0.9em; }\n");
    const rules = msgs.map((m) => m.ruleId);
    assert.ok(rules.includes("pard/mono-only-for-code"), JSON.stringify(msgs));
    assert.ok(rules.includes("pard/no-literal-type"), JSON.stringify(msgs));
  });

  it("keeps <textarea> to src/editor/, where users write Markdown", async () => {
    const code = "export const A = () => <textarea />;\n";
    const outside = await lint("src/screens/Example.tsx", code);
    assert.ok(outside.some((m) => m.ruleId === "pard/markdown-editor"), JSON.stringify(outside));
    const inside = await lint("src/editor/Example.tsx", code);
    assert.equal(inside.filter((m) => m.ruleId === "pard/markdown-editor").length, 0, JSON.stringify(inside));
  });
});
