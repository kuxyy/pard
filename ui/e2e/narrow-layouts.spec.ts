import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc, pardProjectView } from "./tauri-mock.ts";
import { chooseView, viewButton } from "./select.ts";
import { settled } from "./motion.ts";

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

test("in a narrow window the filter bar is one line, with the view button at its right", async ({ page }) => {
  await start(page);
  const filter = await box(page.getByRole("button", { name: "Filter", exact: true }));
  const view = await box(viewButton(page));
  const bar = page.locator(".issue-list .filters");
  const barBox = await box(bar);
  await shot(page, "narrow-all-issues.png", { x: 0, y: 0, width: 950, height: 200 });
  // One line: the view button sits level with the filter icon, to its right, and there is no
  // Display button any more (its choice is in the view menu).
  expect(Math.abs(view.y + view.height / 2 - (filter.y + filter.height / 2))).toBeLessThan(2);
  expect(view.x).toBeGreaterThan(filter.x);
  await expect(page.getByRole("button", { name: "Display" })).toHaveCount(0);
  // Pushed to the right edge, with only the count after it.
  expect(barBox.x + barBox.width - (view.x + view.width)).toBeLessThan(60);
  expect(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
});

test("All issues and a project page draw the same view button", async ({ page }) => {
  await start(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("All issues");
  const all = await viewButton(page).evaluate((el) => el.outerHTML);
  await viewButton(page).click();
  await expect(page.getByRole("menu", { name: "View" }).getByRole("group", { name: "Layout" }).getByRole("menuitemradio")).toHaveText(["List", "Board", "Timeline", "Split"]);
  await settled(page.getByRole("menu", { name: "View" }));
  await shot(page, "view-menu.png", { x: 450, y: 40, width: 500, height: 340 });
  await page.keyboard.press("Escape");
  await page.locator(".sidebar").getByRole("group", { name: "Backend" }).getByRole("button", { name: "Issues" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Backend");
  expect(await viewButton(page).evaluate((el) => el.outerHTML)).toBe(all);
  await shot(page, "narrow-project.png", { x: 0, y: 0, width: 950, height: 200 });
});

test("the view menu changes the view: Board then List, on All issues and on a project page, and the keys work in it", async ({ page }) => {
  await start(page);
  const flip = async (title: string) => {
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(title);
    await expect(page.getByRole("listbox", { name: "Issues", exact: true })).toBeVisible();
    await expect(viewButton(page)).toHaveAccessibleName("View: List");
    await chooseView(page, "Board");
    await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
    await expect(page.getByRole("listbox", { name: "Issues", exact: true })).toHaveCount(0);
    // By keyboard: open with Enter, down once from Board is Timeline, up twice is List.
    await viewButton(page).focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("menuitemradio", { name: "Board" })).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Enter");
    await expect(viewButton(page)).toHaveAccessibleName("View: List");
    await expect(page.getByRole("listbox", { name: "Issues", exact: true })).toBeVisible();
    await expect(page.getByRole("listbox", { name: "Issues board" })).toHaveCount(0);
  };
  await flip("All issues");
  await page.locator(".sidebar").getByRole("group", { name: "Backend" }).getByRole("button", { name: "Issues" }).click();
  await flip("Backend");
});
