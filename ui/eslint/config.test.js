import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";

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
});
