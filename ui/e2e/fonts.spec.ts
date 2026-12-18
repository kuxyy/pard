import { expect, test, type CDPSession, type Page } from "@playwright/test";
import {
  AGENT_COMMENT,
  AVATAR,
  commentView,
  EMPTY_SNAPSHOT,
  inboxView,
  mockIpc,
  milestoneView,
  PARD_PLANNING,
  plannedView,
} from "./tauri-mock.ts";
import { settled } from "./motion.ts";
import { openSelect } from "./select.ts";
import { MONO_PLACES, probeFonts } from "./font-probe.ts";

// No fallback fonts anywhere (docs/design.md › Typography). On every screen, each element that
// paints text is asked, through the Chrome DevTools Protocol, which font actually drew it. Only
// the two bundled faces may appear, and the monospace one only inside the code and git utilities.
// What a computed `font-family` says is not enough: a control that does not inherit, a name that
// matches no loaded face, or an element in a portal all end in a default face (Arial, DejaVu, ...)
// that a stylesheet audit never sees.

// Chromium reports a web font by the family name inside the file (`Inter`), not the CSS name
// fontsource registers (`Inter Variable`), and says whether it came from an @font-face.
const UI = "Inter";
const MONO = "Geist Mono";
interface Probe {
  selector: string;
  text: string;
  mono: boolean;
  emoji: number;
}

interface Leak {
  selector: string;
  text: string;
  font: string;
  why: string;
}

/** Marks every visible element that paints text of its own and describes it. */
async function mark(page: Page): Promise<Probe[]> {
  return page.evaluate((monoPlaces) => {
    const out: Probe[] = [];
    const describe = (el: Element) => {
      const parts: string[] = [];
      for (let cur: Element | null = el; cur && cur !== document.body && parts.length < 4; cur = cur.parentElement) {
        const cls = [...cur.classList].slice(0, 2).map((c) => `.${c}`).join("");
        const role = cur.getAttribute("role");
        parts.unshift(`${cur.tagName.toLowerCase()}${cls}${role ? `[role=${role}]` : ""}`);
      }
      return parts.join(" > ");
    };
    for (const el of document.body.querySelectorAll("*")) {
      if (["SCRIPT", "STYLE", "NOSCRIPT"].includes(el.tagName)) continue;
      const own = [...el.childNodes]
        .filter((n) => n.nodeType === Node.TEXT_NODE)
        .map((n) => n.textContent ?? "")
        .join("")
        .trim();
      const field = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;
      const fieldText = field ? (el.value || el.placeholder || "").trim() : "";
      const text = own || fieldText;
      if (text === "") continue;
      if (el.getClientRects().length === 0) continue;
      const style = getComputedStyle(el);
      if (style.visibility === "hidden") continue;
      const index = out.length;
      el.setAttribute("data-font-audit", String(index));
      const emoji = [...text.matchAll(new RegExp("\\p{Extended_Pictographic}", "gu"))].length;
      out.push({ selector: describe(el), text: text.slice(0, 40), mono: el.closest(monoPlaces) !== null || el.querySelector(monoPlaces) !== null, emoji });
    }
    return out;
  }, MONO_PLACES);
}

/** Every text-painting element of the page, with the faces Chromium used for it. */
async function leaks(page: Page, cdp: CDPSession): Promise<Leak[]> {
  const probes = await mark(page);
  const { root } = await cdp.send("DOM.getDocument", { depth: 0 });
  const { nodeIds } = await cdp.send("DOM.querySelectorAll", { nodeId: root.nodeId, selector: "[data-font-audit]" });
  expect(nodeIds).toHaveLength(probes.length);
  const found: Leak[] = [];
  await Promise.all(
    nodeIds.map(async (nodeId, i) => {
      const probe = probes[i] as Probe;
      // An element that left the page while the others were asked about paints nothing.
      const asked = await cdp.send("CSS.getPlatformFontsForNode", { nodeId }).catch((e: Error) =>
        /Could not find node/.test(e.message) ? { fonts: [] } : Promise.reject(e),
      );
      const { fonts } = asked;
      for (const font of fonts) {
        const name = font.familyName;
        const tag = { selector: probe.selector, text: probe.text, font: `${name}${font.isCustomFont ? " (web font)" : " (system font)"}, ${font.glyphCount} glyphs` };
        if (name === UI && font.isCustomFont) continue;
        if (name === MONO && font.isCustomFont) {
          if (!probe.mono) found.push({ ...tag, why: `${MONO} outside the code and git utilities` });
          continue;
        }
        // An emoji has no glyph in either face: the system's emoji font draws it, and only it.
        if (probe.emoji > 0 && font.glyphCount <= probe.emoji) continue;
        found.push({ ...tag, why: `a fallback face painted this text` });
      }
    }),
  );
  await page.evaluate(() => document.querySelectorAll("[data-font-audit]").forEach((e) => e.removeAttribute("data-font-audit")));
  return found;
}

/** `E2E_SCREENSHOTS=1` keeps a picture of the screen in ui/test-results/. */
async function shot(page: Page, name: string) {
  if (!process.env.E2E_SCREENSHOTS) return;
  await page.screenshot({ path: test.info().outputPath(`${name}.png`), animations: "disabled" });
}

/**
 * Fails with one line per leak: where it is, what it says and which face painted it. The probe
 * that works in every engine runs everywhere; Chromium also answers through the DevTools Protocol,
 * which names the face that actually painted (WebKit, the engine of the Tauri window on Linux,
 * has no such API).
 */
async function expectOnlyOurFaces(page: Page) {
  await page.evaluate(() => document.fonts.ready);
  const report = (await probeFonts(page)).map((f) => `${f.selector}  "${f.text}"  ${f.why}`);
  if (page.context().browser()?.browserType().name() === "chromium") {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("DOM.enable");
    await cdp.send("CSS.enable");
    const found = await leaks(page, cdp);
    await cdp.detach();
    report.push(...found.map((l) => `${l.selector}  "${l.text}"  painted with ${l.font}: ${l.why}`));
  }
  expect(report, `\n${report.join("\n")}\n`).toEqual([]);
}

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const AGENT = { login: "octo-agent[bot]", avatar_url: AVATAR, is_bot: true };

function prView(number: number, extra: Record<string, unknown> = {}) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: AGENT,
    labels: [{ name: "bug", color: "d73a4a" }],
    state: "open",
    is_draft: false,
    head_oid: `sha${number}0000000`,
    head_ref_name: `agent/pr-${number}`,
    head_ref_id: `REF_${number}`,
    head_repo: "kuxyy/pard",
    head_repo_id: "R_pard",
    base_ref_name: "main",
    is_head_default_branch: false,
    head_branch_deleted: false,
    default_merge_method: "Squash",
    review_decision: "review_required",
    requested_reviewers: [],
    check_rollup: "success",
    merge_eligibility: "mergeable",
    group: "NeedsReview",
    closing_issue_ids: [] as string[],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: "2026-12-12T11:00:00Z",
    merged_at: null,
    closed_at: null,
    write: null,
    ...extra,
  };
}

const PR = prView(41);
const PR_DETAIL = {
  summary: PR,
  body: "## What\n\n- **Adds** the `thing`\n\n```text\ncargo test -p engine\n```",
  reviews: [],
  comments: [],
  timeline: [],
  files: [{ path: "src/lib.rs", additions: 12, deletions: 3, status: "modified" }],
  checks: [],
  load_states: {},
};

const REPO = "kuxyy/pard";
const WORKFLOW = {
  id: "10",
  node_id: "W_10",
  repo: REPO,
  name: "CI",
  path: ".github/workflows/ci.yml",
  state: "active",
  dispatchable: false,
  html_url: "",
  updated_at: "2026-12-12T00:00:00Z",
};
const RUN = {
  id: "101",
  node_id: "WFR_101",
  repo: REPO,
  workflow_id: "10",
  workflow_name: "CI",
  name: "CI",
  run_number: 101,
  attempt: 1,
  status: "completed",
  conclusion: "success",
  head_sha: "abcdef1234567",
  head_branch: "main",
  event: "push",
  actor_login: "kuxyy",
  actor_avatar_url: "",
  html_url: "",
  created_at: "2026-12-12T10:01:00Z",
  started_at: "2026-12-12T10:01:00Z",
  updated_at: "2026-12-12T10:01:30Z",
  completed_at: "2026-12-12T10:01:30Z",
  last_transition_at: null,
  last_active_observed_at: null,
};

const RELEASE = {
  node_id: "RE_1",
  database_id: "1",
  repo: REPO,
  tag_name: "v1.0.0",
  target_commitish: "main",
  name: "Release v1.0.0",
  body: "First stable release",
  draft: false,
  prerelease: false,
  author_login: "kuxyy",
  author_avatar_url: "",
  created_at: "2026-12-01T00:00:00Z",
  published_at: "2026-12-01T00:00:00Z",
  updated_at: "2026-12-01T00:00:00Z",
  html_url: "https://github.com/kuxyy/pard/releases/tag/v1.0.0",
  write: null,
};

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-08T12:00:00Z", body: "The `RateLimited` read **stalls**." }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }, { updated_at: "2026-12-07T00:00:00Z" }),
  ],
  comments: [commentView(1, 1, AGENT_COMMENT), commentView(2, 1, "Looks good <kbd>Ctrl</kbd>")],
  pull_requests: [PR, prView(42, { title: "Draft the inbox", is_draft: true, group: "Draft" })],
  inbox: [inboxView("n1", "Review requested on kuxyy/pard#41", "2026-12-12T09:00:00Z")],
  releases: [RELEASE],
  tags: [{ key: "kuxyy/pard:v1.0.0", repo: REPO, name: "v1.0.0", commit_oid: "aaa1111" }],
  milestones: [milestoneView(REPO, 1, "v1.1.0", "2999-01-01")],
  planning: [PARD_PLANNING],
  actions_workflows: [WORKFLOW],
  actions_runs: [RUN],
};

const AVAILABLE = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/notes", private: true, archived: false },
  ],
  projects: [],
};

async function signedIn(page: Page) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [REPO] },
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot: SNAPSHOT,
    fetch: SNAPSHOT,
    pr_detail: PR_DETAIL,
    actions_request_run_detail: 1,
    actions_run_detail: null,
    system_fonts: [],
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
}

const go = async (page: Page, key: string) => {
  await page.keyboard.press("g");
  await page.keyboard.press(key);
};

test("sign-in", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: false,
    sign_in: { user_code: "WDJB-MJHT", verification_uri: "https://github.com/login/device", copied: true },
    sources: { repos: [] },
    available_sources: AVAILABLE,
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Sign in with GitHub" }).click();
  await expect(page.getByRole("region", { name: "Device code" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("inbox", async ({ page }) => {
  await signedIn(page);
  await go(page, "n");
  await expect(page.getByRole("listbox", { name: "Inbox" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("issue list and board", async ({ page }) => {
  await signedIn(page);
  await expectOnlyOurFaces(page);
  await go(page, "b");
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("issue detail with comments", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("Enter");
  const comments = page.getByRole("region", { name: "Comments" });
  await expect(comments).toBeVisible();
  await expect(comments.locator("pre code")).toContainText("cargo test");
  await expectOnlyOurFaces(page);
});

test("pull requests list, and the detail's Overview and Files tabs with the hint bar", async ({ page }) => {
  await signedIn(page);
  await go(page, "p");
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeFocused();
  await expectOnlyOurFaces(page);
  await page.keyboard.press("Enter");
  const detail = page.getByRole("region", { name: "Pull request kuxyy/pard#41" });
  await expect(detail).toBeVisible();
  await expect(page.locator(".hint-bar .hint")).toHaveText(["R comment", "V review", "M merge", "Esc back"]);
  await expectOnlyOurFaces(page);
  await shot(page, "pr-overview-hint-bar");
  await detail.getByRole("tab", { name: /Files/ }).click();
  await expect(detail.getByRole("region", { name: "Files" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

async function openPr(page: Page) {
  await signedIn(page);
  await go(page, "p");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Pull request kuxyy/pard#41" })).toBeVisible();
}

test("a comment box with text in it", async ({ page }) => {
  await openPr(page);
  await page.keyboard.press("r");
  await page.getByRole("textbox", { name: "Comment" }).fill("Ship it");
  await expectOnlyOurFaces(page);
});

test("the review box", async ({ page }) => {
  await openPr(page);
  await page.keyboard.press("v");
  await expect(page.locator(".hint-bar .hint").first()).toContainText("approve");
  await expectOnlyOurFaces(page);
});

test("the issue editor", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("Enter");
  await page.keyboard.press("e");
  await expect(page.getByRole("textbox", { name: "Title" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("a project dialog", async ({ page }) => {
  await signedIn(page);
  await page.locator(".sidebar-quiet").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("releases", async ({ page }) => {
  await signedIn(page);
  await go(page, "r");
  await expect(page.getByRole("region", { name: "Releases" })).toBeVisible();
  await expectOnlyOurFaces(page);
  await shot(page, "releases");
  await page.keyboard.press("m");
  await expect(page.getByRole("heading", { name: "New release draft" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("actions", async ({ page }) => {
  await signedIn(page);
  await go(page, "a");
  await expect(page.getByRole("listbox", { name: "Runs" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("sources", async ({ page }) => {
  await signedIn(page);
  await go(page, "s");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("the Save tooltip of Sources, with its Enter key", async ({ page }) => {
  await signedIn(page);
  await go(page, "s");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeVisible();
  await page.getByRole("button", { name: "Save" }).hover();
  await expect(page.getByRole("tooltip")).toBeVisible();
  await settled(page.getByRole("tooltip"));
  await expectOnlyOurFaces(page);
  await shot(page, "sources-save-tooltip");
});

test("appearance, its font select and its theme list", async ({ page }) => {
  await signedIn(page);
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const modal = page.getByRole("dialog", { name: "Appearance", exact: true });
  await expect(modal).toBeVisible();
  await expectOnlyOurFaces(page);
  await openSelect(modal.getByLabel("UI font", { exact: true }));
  await expectOnlyOurFaces(page);
  await page.keyboard.press("Escape");
  await modal.locator(".appearance-theme-select").first().click();
  await expectOnlyOurFaces(page);
});

test("the command palette", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("combobox", { name: "Search commands" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("a dialog and an open select menu", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("c");
  const form = page.getByRole("dialog", { name: "New issue" });
  await expect(form).toBeVisible();
  await expectOnlyOurFaces(page);
  await openSelect(form.getByRole("combobox", { name: "Repository" }));
  await expectOnlyOurFaces(page);
});

test("a tooltip", async ({ page }) => {
  await signedIn(page);
  await page.getByRole("button", { name: "Commands" }).hover();
  await expect(page.getByRole("tooltip")).toBeVisible();
  await settled(page.getByRole("tooltip"));
  await expectOnlyOurFaces(page);
});

test("a context menu", async ({ page }) => {
  await signedIn(page);
  await page.getByRole("listbox", { name: "Issues" }).locator('[role="option"]').first().click({ button: "right" });
  await expect(page.getByRole("menu")).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("the probe fails on a chosen UI font that is not installed, which Save refuses (appearance.spec.ts)", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [REPO] },
    snapshot: SNAPSHOT,
    fetch: SNAPSHOT,
    appearance: { theme: "Pard Dark", ui_font: "Nowhere Sans", mono_font: null, themes: [] },
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  const findings = await probeFonts(page);
  expect(findings.map((f) => f.why)).toContain('the first family is "Nowhere Sans", not a bundled one');
});
