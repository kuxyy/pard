import { expect, test, type Locator, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, inboxView, issueView, mockIpc, pardProjectView } from "./tauri-mock.ts";

// A dialog over a page holds the keys: with the project editor, the project sync or the copy
// dialog open, a key of the page under it does nothing, and it works again once the dialog is
// gone. Every page is tried, because each one listens in its own way.

const REPO = "kuxyy/pard";
const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const AVATAR = { login: "kuxyy", avatar_url: "", is_bot: false };

const pr = (number: number) => ({
  node_id: `PR_${number}`,
  repo: REPO,
  repo_id: "R_pard",
  number,
  title: `PR ${number}`,
  author: AVATAR,
  labels: [],
  state: "open",
  is_draft: false,
  head_oid: `sha${number}0000000`,
  head_ref_name: `kuxyy/pr-${number}`,
  head_ref_id: `REF_${number}`,
  head_repo: REPO,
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
  closing_issue_ids: [],
  url: "",
  created_at: "2026-12-12T10:00:00Z",
  updated_at: `2026-12-12T11:0${number}:00Z`,
  merged_at: null,
  closed_at: null,
  body: "",
  write: null,
});

const run = (id: string) => ({
  id,
  node_id: `WFR_${id}`,
  repo: REPO,
  workflow_id: "10",
  workflow_name: "CI",
  name: "CI",
  run_number: Number(id),
  attempt: 1,
  status: "completed",
  conclusion: "success",
  head_sha: "abcdef1234567",
  head_branch: "main",
  event: "push",
  actor_login: "kuxyy",
  actor_avatar_url: "",
  html_url: "",
  created_at: `2026-12-12T10:0${id.slice(-1)}:00Z`,
  started_at: `2026-12-12T10:0${id.slice(-1)}:00Z`,
  updated_at: `2026-12-12T10:0${id.slice(-1)}:30Z`,
  completed_at: `2026-12-12T10:0${id.slice(-1)}:30Z`,
  last_transition_at: null,
  last_active_observed_at: null,
});

const issueTarget = (number: number) => ({ kind: "Issue", repo: REPO, repo_id: null, issue_id: null, number });

async function start(page: Page, chosen: string[] = [REPO]) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    viewer: "kuxyy",
    sources: { repos: chosen },
    available_sources: { repos: [{ full_name: REPO, private: true, archived: false }] },
    set_sources: null,
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1, "First issue"), issueView(2, "Second issue")],
      pull_requests: [pr(1), pr(2)],
      actions_workflows: [
        { id: "10", node_id: "W_10", repo: REPO, name: "CI", path: ".github/workflows/ci.yml", state: "active", dispatchable: false, html_url: "", updated_at: "2026-12-12T00:00:00Z" },
      ],
      actions_runs: [run("101"), run("102")],
      inbox: [
        inboxView("201", "Fix the sync loop", "2026-12-09T10:00:00Z", { target: issueTarget(1) }),
        inboxView("202", "Review the Inbox", "2026-12-09T12:00:00Z", { target: issueTarget(2) }),
      ],
      releases: [],
      tags: [],
      milestones: [],
      pard_projects: [pardProjectView("pp_1", "Backend", [REPO], "Rocket")],
    },
    fetch: EMPTY_SNAPSHOT,
    copyable_projects: { needs_permission: false, projects: [] },
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
}

interface PageUnderTest {
  name: string;
  /** The keys that bring the page up from the issue list. */
  go: string[];
  /** Waits until the page is up with the keys. */
  ready: (page: Page) => Promise<void>;
  /** The key of the page. */
  key: string;
  /** What the key changes, as text: the same before it is pressed and while a dialog holds it. */
  seen: (page: Page) => Promise<string>;
  /**
   * Set when the page listens on its own element: the key is sent to it directly, as when the
   * focus is there, since a dialog keeps the focus away from it.
   */
  surface?: (page: Page) => Locator;
}

const text = async (locator: Locator) => (await locator.count()) === 0 ? "none" : ((await locator.first().textContent()) ?? "");

/** The page's key, pressed where the page would hear it. */
async function press(page: Page, under: PageUnderTest) {
  if (under.surface === undefined) await page.keyboard.press(under.key);
  else await under.surface(page).dispatchEvent("keydown", { key: under.key });
}

const PAGES: PageUnderTest[] = [
  {
    name: "Issues",
    go: [],
    ready: (page) => expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused(),
    key: "c",
    seen: async (page) => String(await page.getByRole("dialog", { name: "New issue" }).count()),
  },
  {
    name: "Inbox",
    go: ["g", "n"],
    ready: (page) => expect(page.getByRole("listbox", { name: "Inbox" })).toBeFocused(),
    key: "j",
    seen: (page) => page.locator(".inbox-row.active").getAttribute("data-key").then((key) => key ?? "none"),
    surface: (page) => page.getByRole("listbox", { name: "Inbox" }),
  },
  {
    name: "Pull requests",
    go: ["g", "p"],
    ready: (page) => expect(page.getByRole("listbox", { name: "Pull requests" })).toBeFocused(),
    key: "j",
    seen: (page) => text(page.getByRole("listbox", { name: "Pull requests" }).locator('[role="option"][aria-selected="true"]')),
    surface: (page) => page.getByRole("listbox", { name: "Pull requests" }),
  },
  {
    name: "Actions",
    go: ["g", "a"],
    ready: (page) => expect(page.getByRole("listbox", { name: "Runs" })).toBeFocused(),
    key: "j",
    seen: (page) => page.getByRole("listbox", { name: "Runs" }).getAttribute("aria-activedescendant").then((id) => id ?? "none"),
    surface: (page) => page.getByRole("listbox", { name: "Runs" }),
  },
  {
    name: "Releases",
    go: ["g", "r"],
    ready: (page) => expect(page.locator(".app-title h1")).toHaveText("Releases"),
    key: "m",
    seen: async (page) => String(await page.getByRole("heading", { name: "New release draft" }).count()),
  },
];

const DIALOGS = [
  {
    name: "the project editor",
    open: (page: Page) => page.getByRole("button", { name: "New project" }).first().click(),
    dialog: (page: Page) => page.getByRole("dialog", { name: /project$/ }),
  },
  {
    name: "the project sync",
    open: (page: Page) => page.getByRole("button", { name: "Sync projects" }).click(),
    dialog: (page: Page) => page.getByRole("dialog", { name: /Projects on every computer/ }),
  },
];

for (const under of PAGES) {
  for (const over of DIALOGS) {
    test(`${over.name} holds the keys of ${under.name} and gives them back`, async ({ page }) => {
      await start(page);
      for (const key of under.go) await page.keyboard.press(key);
      await under.ready(page);
      const before = await under.seen(page);

      await over.open(page);
      const dialog = over.dialog(page);
      await expect(dialog).toBeVisible();
      // Focus on a button of the dialog, where the dialog's own keys are not the key pressed.
      await dialog.getByRole("button").first().focus();
      await press(page, under);
      expect(await under.seen(page)).toBe(before);
      // And with the focus nowhere in particular, as after a click on the backdrop.
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await press(page, under);
      expect(await under.seen(page)).toBe(before);
      await expect(dialog).toBeVisible();

      await dialog.getByRole("button").first().focus();
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      await press(page, under);
      await expect.poll(() => under.seen(page)).not.toBe(before);
    });
  }
}

test("Sources keeps its keys under a dialog and has them again after it", async ({ page }) => {
  await start(page);
  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: /Sources/ }).click();
  const sources = page.getByRole("listbox", { name: "Sources" });
  await expect(sources).toBeFocused();
  await page.getByRole("button", { name: "New project" }).first().click();
  const dialog = page.getByRole("dialog", { name: /project$/ });
  await expect(dialog).toBeVisible();
  const search = page.getByRole("searchbox", { name: "Search sources" });
  await sources.dispatchEvent("keydown", { key: "/" });
  await expect(search).not.toBeFocused();
  // Ctrl+K belongs to the dialog's page too: the palette stays shut.
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("combobox", { name: "Search commands" })).toHaveCount(0);
  await dialog.getByRole("button").first().focus();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await sources.dispatchEvent("keydown", { key: "/" });
  await expect(search).toBeFocused();
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("combobox", { name: "Search commands" })).toBeFocused();
});

for (const from of ["Inbox", "Actions"]) {
  test(`Ctrl+, does not leave ${from} while a dialog is open`, async ({ page }) => {
    await start(page);
    if (from === "Inbox") {
      await page.keyboard.press("g");
      await page.keyboard.press("n");
      await expect(page.getByRole("listbox", { name: "Inbox" })).toBeFocused();
    } else {
      await page.keyboard.press("g");
      await page.keyboard.press("a");
      await expect(page.getByRole("listbox", { name: "Runs" })).toBeFocused();
    }
    await page.getByRole("button", { name: "New project" }).first().click();
    const dialog = page.getByRole("dialog", { name: /project$/ });
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Control+,");
    await expect(page.locator(".app-title h1")).toHaveText(from);
    await expect(dialog).toBeVisible();
  });
}

test("the copy dialog holds the keys too", async ({ page }) => {
  await start(page);
  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: /Sources/ }).click();
  const link = page.getByRole("button", { name: "Copy from a GitHub Project" });
  await link.click();
  const dialog = page.getByRole("dialog", { name: "Copy from a GitHub Project" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Control+,");
  await expect(page.locator(".app-title h1")).toHaveText("Sources");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  // The focus goes back to what had it.
  await expect(link).toBeFocused();
});
