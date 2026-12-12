import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { noUiNetwork } from "./no-ui-network.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({
  languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
});

tester.run("no-ui-network", noUiNetwork, {
  valid: [
    'const data = commands.fetch("Issues", ["I_1"]);',
    'const data = source.fetch("Issues", ids);',
    'function load(fetch: (id: string) => void) { fetch("1"); }',
    'import { test } from "node:test";',
    'import assert from "node:assert/strict";',
  ],
  invalid: [
    { code: 'fetch("https://api.github.com/issues");', errors: 1 },
    { code: 'window.fetch("https://api.github.com/issues");', errors: 1 },
    { code: 'globalThis.fetch("/api");', errors: 1 },
    { code: 'new WebSocket("wss://example.com");', errors: 1 },
    { code: "new window.XMLHttpRequest();", errors: 1 },
    { code: 'new EventSource("/events");', errors: 1 },
    { code: 'navigator.sendBeacon("/log", "hi");', errors: 1 },
    { code: 'import { readFileSync } from "node:fs";', errors: 1 },
    { code: 'import https from "node:https";', errors: 1 },
    { code: 'import { exec } from "child_process";', errors: 1 },
  ],
});
