import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc, pardProjectView } from "./tauri-mock.ts";

/** Review pictures only with `E2E_SCREENSHOTS=1`, kept in the test's own output folder. */
async function shot(page: Page, name: string, clip?: { x: number; y: number; width: number; height: number }) {
  if (process.env.E2E_SCREENSHOTS === "1") await page.screenshot({ path: test.info().outputPath(name), clip });
}

// The owner's half-screen window (950x1042): the pull request list takes the whole page while no
// pull request is open, and the All issues toolbar keeps its List/Board switch beside the
// repositories menu, the same switch the project pages draw (docs/design.md › Narrow windows).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const REPOS = ["acme/api", "acme/web"];

test.use({ viewport: { width: 950, height: 1042 } });

const inRepo = (number: number, repo: string, title: string) => ({ ...issueView(number, title), repo });

function pr(number: number) {
  return {
    node_id: `PR_${number}`,
    repo: "acme/api",
    repo_id: "R_api",
    number,
    title: `PR ${number}`,
    author: { login: "octo-agent[bot]", avatar_url: "", is_bot: true },
    labels: [],
    state: "open",
    is_draft: false,
    head_oid: `sha${number}0000000`,
    head_ref_name: `agent/pr-${number}`,
    head_ref_id: `REF_${number}`,
    head_repo: "acme/api",
    head_repo_id: "R_api",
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
    url: `https://github.com/acme/api/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: `2026-12-12T11:${String(number).padStart(2, "0")}:00Z`,
    merged_at: null,
    closed_at: null,
    body: "",
    write: null,
  };
}

async function start(page: Page) {
  const projects = [pardProjectView("pp_1", "Backend", ["acme/api", "acme/web"], "Rocket")];
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: REPOS },
    available_sources: { repos: [] },
    set_sources: null,
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [inRepo(1, "acme/api", "Fix the login"), inRepo(2, "acme/web", "Button color")],
      pull_requests: [pr(1), pr(2), pr(3)],
      pard_projects: projects,
    },
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: projects },
  });
  await page.goto("/");
  // The app opens on the first project; All issues is one click away.
  await page.locator(".sidebar").getByText("All issues", { exact: true }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("All issues");
}

const box = async (locator: ReturnType<Page["locator"]>) => {
  const b = await locator.boundingBox();
  if (!b) throw new Error("not visible");
  return b;
};

test("the pull request list takes the whole page while none is open", async ({ page }) => {
  await start(page);
  await page.locator(".sidebar").getByText("Pull requests", { exact: true }).click();
  const list = page.locator(".pr-list");
  await expect(list).toBeVisible();
  const screen = await box(page.locator(".pr-screen"));
  const rows = await box(list);
  expect(rows.width).toBeGreaterThan(screen.width - 2);
  await shot(page, "narrow-pull-requests.png");
});

test("the List/Board switch sits beside the repositories menu on one line", async ({ page }) => {
  await start(page);
  const repos = await box(page.getByRole("combobox", { name: "Filter by repository" }));
  const sw = await box(page.getByRole("group", { name: "View" }));
  await shot(page, "narrow-all-issues.png", { x: 0, y: 0, width: 950, height: 200 });
  expect(Math.abs(sw.y + sw.height / 2 - (repos.y + repos.height / 2))).toBeLessThan(4);
  expect(sw.x).toBeGreaterThan(repos.x + repos.width - 1);
  await shot(page, "narrow-all-issues.png", { x: 0, y: 0, width: 950, height: 200 });
});

test("All issues and a project page draw the same view switcher", async ({ page }) => {
  await start(page);
  const switcher = page.getByRole("group", { name: "View" });
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("All issues");
  const all = await switcher.evaluate((el) => el.outerHTML);
  await page.locator(".sidebar").getByRole("group", { name: "Backend" }).getByRole("button", { name: "Issues" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Backend");
  expect(await switcher.evaluate((el) => el.outerHTML)).toBe(all);
  await expect(switcher.getByRole("button")).toHaveText(["List", "Board", "Timeline", "Split"]);
  const sw = await box(switcher);
  const filters = await box(page.locator(".filters"));
  expect(sw.y).toBeLessThan(filters.y + filters.height);
  await shot(page, "narrow-project.png", { x: 0, y: 0, width: 950, height: 200 });
});

test("the view switch changes the view: Board then List, on All issues and on a project page", async ({ page }) => {
  await start(page);
  const switcher = page.getByRole("group", { name: "View" });
  const pressed = (name: string) => switcher.getByRole("button", { name, exact: true });
  const flip = async (title: string) => {
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(title);
    await expect(page.getByRole("listbox", { name: "Issues", exact: true })).toBeVisible();
    await expect(pressed("List")).toHaveAttribute("aria-pressed", "true");
    await pressed("Board").click();
    await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
    await expect(page.getByRole("listbox", { name: "Issues", exact: true })).toHaveCount(0);
    await expect(pressed("Board")).toHaveAttribute("aria-pressed", "true");
    await expect(pressed("List")).toHaveAttribute("aria-pressed", "false");
    await pressed("List").click();
    await expect(page.getByRole("listbox", { name: "Issues", exact: true })).toBeVisible();
    await expect(page.getByRole("listbox", { name: "Issues board" })).toHaveCount(0);
    await expect(pressed("List")).toHaveAttribute("aria-pressed", "true");
  };
  await flip("All issues");
  await page.locator(".sidebar").getByRole("group", { name: "Backend" }).getByRole("button", { name: "Issues" }).click();
  await flip("Backend");
});
