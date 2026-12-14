import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import cssPlugin from "@eslint/css";
import { SCALE_MIGRATION } from "../eslint.config.js";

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

  it("enforces the scale tokens on a CSS file outside the migration list", async () => {
    const msgs = await lint(
      "src/screens/Example.css",
      "a { font-size: 13px; border-radius: 6px; transition: color 100ms ease; font-family: var(--font-mono); }\n",
    );
    const rules = new Set(msgs.map((m) => m.ruleId));
    for (const rule of Object.keys(SCALE_MIGRATION)) assert.ok(rules.has(rule), `${rule}: ${JSON.stringify(msgs)}`);
  });

  it("keeps the type utilities of base.css within the scale rules", async () => {
    const css = readFileSync(resolve(UI_ROOT, "src/base.css"), "utf8");
    const section = css.slice(css.indexOf(" * Type utilities."), css.indexOf("/* End of type utilities. */"));
    assert.match(section, /\.num/, "the Type utilities section of src/base.css was not found");
    // Linted as base.css, but with its migration entry out of the way.
    const clean = new ESLint({
      cwd: UI_ROOT,
      overrideConfigFile: true,
      overrideConfig: [
        {
          files: ["**/*.css"],
          language: "css/css",
          plugins: { css: cssPlugin, pard: (await eslint.calculateConfigForFile("src/screens/Tooltip.css")).plugins.pard },
          rules: {
            "pard/no-literal-type": ["error", { relativeSizes: true }],
            "pard/no-literal-shape": "error",
            "pard/no-literal-motion": "error",
          },
        },
      ],
    });
    const [result] = await clean.lintText(`/*${section}`, { filePath: resolve(UI_ROOT, "src/base.css") });
    assert.deepEqual(result.messages, []);
  });

  it("lists only existing files in the scale migration (remove the stale entry from eslint.config.js)", () => {
    const stale = Object.values(SCALE_MIGRATION)
      .flat()
      .filter((path) => !existsSync(resolve(UI_ROOT, path)));
    assert.deepEqual(stale, []);
  });
});
