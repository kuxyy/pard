import { expect, test, type Page } from "@playwright/test";
import { answer, emit, EMPTY_SNAPSHOT, issueView, mockIpc } from "./tauri-mock.ts";

// Every detail page holds up at any window width from the minimum (720 px) up: one vertical scroll
// container in the card, no horizontal one, a body column that uses the room it has up to the
// reading width, and a header that wraps and truncates instead of squeezing or overlapping. The
// 1025 px window of the owner's report was the one where the pull request detail sat in a 280 px
// sliver, because its grid kept a track for a list that was hidden.

const WIDTHS = [1440, 1200, 1025, 900, 720];
const HEIGHTS = [800, 480];
/** The reading measure of a detail's body (docs/design.md › Issue detail column). */
const READING = 760;
/** The least a body column is given while the card has the room. */
const MIN_COLUMN = 320;

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const REPO = "kuxyy/pard";
const LONG_TITLE = "fix(app): a very long title that goes on and on and on past any reasonable width of a header bar";
const LONG_BRANCH = "dev-428-ajustes-with-a-really-long-branch-name-that-keeps-going/and-going-and-going";
const PARAGRAPHS = Array.from({ length: 30 }, (_, i) => `Paragraph ${i}: the body of the page is long enough to scroll.`).join("\n\n");

const AGENT = { login: "octo-agent[bot]", avatar_url: "", is_bot: true };

const PR = {
  node_id: "PR_73",
  repo: REPO,
  repo_id: "R_pard",
  number: 73,
  title: LONG_TITLE,
  author: AGENT,
  labels: [] as { name: string; color: string }[],
  state: "open",
  is_draft: false,
  head_oid: "sha730000000",
  head_ref_name: LONG_BRANCH,
  head_ref_id: "REF_73",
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
  closing_issue_ids: [] as string[],
  url: "",
  created_at: "2026-12-12T10:00:00Z",
  updated_at: "2026-12-12T11:00:00Z",
  merged_at: null as string | null,
  closed_at: null,
  body: "",
  write: null,
};

const CHECKS = Array.from({ length: 24 }, (_, i) => ({
  repo: REPO,
  head_oid: PR.head_oid,
  context_key: `check_run:${i}`,
  kind: "check_run",
  name: `CI / a rather long check name for the job number ${i} of the matrix`,
  status: "completed",
  conclusion: "success",
  details_url: "",
  provider: "GitHub Actions",
  actions_job: null,
  step_info: { kind: "NotApplicableExternal" },
  retry_capability: { kind: "Unsupported" },
  updated_at: "2026-12-12T11:30:00Z",
}));

function prDetail(pr: Record<string, unknown>) {
  return {
    summary: pr,
    body: PARAGRAPHS,
    reviews: [],
    comments: [],
    timeline: [],
    files: [{ path: "src/lib.rs", additions: 1810, deletions: 376, status: "modified" }],
    checks: CHECKS,
    load_states: {},
  };
}

function signedIn(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [REPO] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { ...EMPTY_SNAPSHOT, ...snapshot },
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

async function listReady(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
}

/** What a case says about its page: where its parts are, for the measurements below. */
interface Page_ {
  name: string;
  /** Opens the detail; the page is on a fresh load. */
  open: (page: Page) => Promise<void>;
  /** The detail's whole pane. */
  pane: string;
  /** The element that scrolls the body. */
  scroller: string;
  /** The body column: the scroller's first child, or the element inside it. */
  column: string;
  /** The fixed header above the body, when it has one. */
  header: string[];
  /** Titles in the header that stay on one line. */
  oneLine: string[];
}

async function openPr(page: Page) {
  await signedIn(
    page,
    { issues: [issueView(1)], pull_requests: [PR] },
    { fetch: { ...EMPTY_SNAPSHOT, pull_requests: [PR] }, pr_detail: prDetail(PR) },
  );
  await listReady(page);
  await page.keyboard.press("g");
  await page.keyboard.press("p");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: `Pull request ${REPO}#73` })).toBeVisible();
}

const PAGES: Page_[] = [
  {
    name: "pull request",
    open: openPr,
    pane: ".pr-detail",
    scroller: ".pr-detail .detail-main",
    column: ".pr-detail .detail-main > .pr-overview",
    header: [".pr-topbar", ".pr-subbar"],
    oneLine: [".pr-crumb-title"],
  },
  {
    name: "merged pull request",
    open: async (page) => {
      await openPr(page);
      const merged = { ...PR, state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z" };
      await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pull_requests: [merged] });
      await answer(page, "pr_detail", prDetail(merged));
      await emit(page, "changed", { entity: "PullRequests", ids: ["PR_73"] });
      await expect(page.getByRole("button", { name: `Delete branch ${LONG_BRANCH}` })).toBeVisible();
    },
    pane: ".pr-detail",
    scroller: ".pr-detail .detail-main",
    column: ".pr-detail .detail-main > .pr-overview",
    header: [".pr-topbar", ".pr-subbar"],
    oneLine: [".pr-crumb-title"],
  },
  {
    name: "issue",
    open: async (page) => {
      await signedIn(page, {
        issues: [{ ...issueView(1, LONG_TITLE), body: PARAGRAPHS, labels: [{ name: "a-long-label-name-for-the-side", color: "7C5CFF" }] }],
      });
      await listReady(page);
      await expect(page.locator(".issue-row.active")).toBeVisible();
      await page.keyboard.press("Enter");
      await expect(page.locator(".issue-detail")).toBeVisible();
    },
    pane: ".issue-detail",
    scroller: ".issue-detail .detail-main",
    column: ".issue-detail .detail-main .detail-title",
    header: [],
    oneLine: [],
  },
  {
    name: "release",
    open: async (page) => {
      const release = {
        node_id: "RE_1",
        database_id: "1",
        repo: REPO,
        tag_name: "v1.0.0-with-a-very-long-tag-name-that-keeps-going-and-going",
        target_commitish: "main",
        name: LONG_TITLE,
        body: PARAGRAPHS,
        draft: false,
        prerelease: false,
        author_login: "kuxyy",
        author_avatar_url: "",
        created_at: "2026-12-01T00:00:00Z",
        published_at: "2026-12-01T00:00:00Z",
        updated_at: "2026-12-01T00:00:00Z",
        html_url: "",
        write: null,
      };
      await signedIn(page, { issues: [issueView(1)], releases: [release] });
      await listReady(page);
      await page.keyboard.press("g");
      await page.keyboard.press("r");
      await expect(page.getByRole("region", { name: "Releases" })).toBeVisible();
      await page.getByRole("option", { name: /Release|fix\(app\)/ }).first().click();
      await expect(page.locator(".release-detail-pane .release-title").first()).toBeVisible();
    },
    pane: ".release-detail-pane",
    scroller: ".release-detail-pane",
    column: ".release-detail-pane > *",
    header: [],
    oneLine: [],
  },
];

/** The Actions run detail: its own case, since it needs the run mocks. */
function actionsCase(): Page_ {
  const run = (id: string, fields: Record<string, unknown> = {}) => ({
    id,
    node_id: `WFR_${id}`,
    repo: REPO,
    workflow_id: "10",
    workflow_name: "CI",
    name: LONG_TITLE,
    run_number: Number(id),
    attempt: 1,
    status: "completed",
    conclusion: "failure",
    head_sha: "abcdef1234567",
    head_branch: LONG_BRANCH,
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
    ...fields,
  });
  const steps = Array.from({ length: 40 }, (_, i) => ({
    number: i + 1,
    name: `Step ${i + 1}: a rather long step name that goes on and on`,
    status: "completed",
    conclusion: "success",
    started_at: "2026-12-12T10:02:00Z",
    completed_at: "2026-12-12T10:02:10Z",
  }));
  const job = (id: string, name: string) => ({
    id,
    run_id: "102",
    run_attempt: 1,
    repo: REPO,
    name,
    status: "completed",
    conclusion: "failure",
    started_at: "2026-12-12T10:02:00Z",
    completed_at: "2026-12-12T10:02:40Z",
    html_url: "",
    steps,
  });
  return {
    name: "Actions run",
    open: async (page) => {
      await mockIpc(page, {
        app_info: APP_INFO,
        auth_state: true,
        sources: { repos: [REPO] },
        snapshot: {
          ...EMPTY_SNAPSHOT,
          issues: [issueView(1)],
          actions_workflows: [
            { id: "10", node_id: "W_10", repo: REPO, name: "CI", path: ".github/workflows/ci.yml", state: "active", dispatchable: false, html_url: "", updated_at: "2026-12-12T00:00:00Z" },
          ],
          actions_runs: [run("102")],
        },
        fetch: EMPTY_SNAPSHOT,
        actions_request_run_detail: 1,
        actions_request_log_tail: 1,
        actions_run_detail: {
          repo: REPO,
          run_id: "102",
          attempt: 1,
          run: null,
          jobs: [job("899", "lint-with-a-long-job-name-that-goes-on"), job("900", "test")],
          jobs_read: { state: "complete" },
          log_job_id: null,
          log_tail: null,
        },
      });
      await listReady(page);
      await page.keyboard.press("g");
      await page.keyboard.press("a");
      await expect(page.getByRole("listbox", { name: "Runs" })).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(page.getByRole("region", { name: "Run detail" })).toBeFocused();
      await expect(page.getByRole("region", { name: "Job steps" })).toBeVisible();
    },
    pane: ".actions-detail",
    scroller: ".actions-steps-pane",
    column: ".actions-steps-pane",
    header: [],
    oneLine: [".actions-detail-title"],
  };
}
PAGES.push(actionsCase());

interface Measured {
  horizontal: string[];
  vertical: string[];
  columnWidth: number;
  available: number;
  paneGap: number;
  cardInner: number;
  outside: string[];
  overlap: string[];
  covered: string[];
  wrapped: string[];
}

async function measure(page: Page, p: Page_): Promise<Measured> {
  const { pane, scroller, column, header, oneLine } = p;
  return page.evaluate(
    ({ p, READING }) => {
      const describe = (el: Element) => `${el.tagName.toLowerCase()}.${String(el.className).trim().split(/\s+/).join(".")}`;
      const visible = (el: Element) => el.getClientRects().length > 0;
      // Code and diff blocks may scroll on their own.
      const isCode = (el: Element) => el.closest('pre, code, [class*="diff"], [class*="log"]') !== null;
      const card = document.querySelector(".app-main");
      if (card === null) throw new Error("no .app-main");
      const cardBox = card.getBoundingClientRect();
      const all = [card, ...Array.from(card.querySelectorAll("*"))].filter((el) => visible(el) && !isCode(el));

      const horizontal = all
        .filter((el) => /auto|scroll/.test(getComputedStyle(el).overflowX) && el.scrollWidth > el.clientWidth + 1)
        .map(describe);
      const vertical = all
        .filter((el) => /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1)
        .map(describe);

      const pane = document.querySelector(p.pane);
      const scroller = document.querySelector(p.scroller);
      const column = document.querySelector(p.column);
      if (pane === null || scroller === null || column === null) {
        throw new Error(`missing: ${[p.pane, p.scroller, p.column].filter((s) => document.querySelector(s) === null).join(", ")}`);
      }
      scroller.scrollTop = 0;
      const paneBox = pane.getBoundingClientRect();
      const style = getComputedStyle(scroller);
      const available = scroller.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);

      const headers = p.header.map((s) => document.querySelector(s)).filter((el): el is Element => el !== null);
      const headerBottom = Math.max(0, ...headers.map((el) => el.getBoundingClientRect().bottom));
      const body = Array.from(scroller.children).find((el) => el.getBoundingClientRect().height > 0);
      const covered: string[] = [];
      if (headers.length > 0) {
        if (body !== undefined && body.getBoundingClientRect().top < headerBottom - 0.5) covered.push(`body ${describe(body)}`);
        if (scroller.getBoundingClientRect().top < headerBottom - 0.5) covered.push("scroller under the header");
      }

      const controls = (headers.length > 0 ? headers : [pane]).flatMap((root) =>
        Array.from(root.querySelectorAll('button, a, [role="tab"]')).filter(visible),
      );
      const outside = controls
        .filter((el) => {
          const b = el.getBoundingClientRect();
          return (
            b.left < cardBox.left - 0.5 || b.right > cardBox.right + 0.5 || b.left < paneBox.left - 6 || b.right > paneBox.right + 0.5
          );
        })
        .map(describe);
      const overlap: string[] = [];
      // Only the header's controls can crowd each other: the page's own are laid out by its body.
      const crowded = headers.length > 0 ? controls : [];
      for (const [i, a] of crowded.entries()) {
        for (const b of crowded.slice(i + 1)) {
          const x = a.getBoundingClientRect();
          const y = b.getBoundingClientRect();
          if (x.left < y.right - 0.5 && y.left < x.right - 0.5 && x.top < y.bottom - 0.5 && y.top < x.bottom - 0.5) {
            overlap.push(`${describe(a)} / ${describe(b)}`);
          }
        }
      }
      const wrapped = p.oneLine
        .map((s) => document.querySelector(s))
        .filter((el): el is Element => el !== null)
        .filter((el) => el.getBoundingClientRect().height > parseFloat(getComputedStyle(el).lineHeight) * 1.5)
        .map(describe);

      return {
        horizontal,
        vertical,
        columnWidth: column.getBoundingClientRect().width,
        available: Math.min(available, READING),
        paneGap: cardBox.right - paneBox.right,
        cardInner: card.clientWidth,
        outside,
        overlap,
        covered,
        wrapped,
      };
    },
    { p: { pane, scroller, column, header, oneLine }, READING },
  );
}

for (const p of PAGES) {
  for (const height of HEIGHTS) {
    for (const width of WIDTHS) {
      test(`${p.name} detail at ${width}x${height}`, async ({ page }) => {
        await page.setViewportSize({ width, height });
        await p.open(page);
        const m = await measure(page, p);
        if (height === 800 && (width === 720 || width === 1025)) {
          await page.screenshot({ path: `../previews/narrow-window/${p.name.replace(/ /g, "-")}-${width}.png` });
        }
        // 1. No horizontal scroll inside the card (code and diff blocks aside).
        expect(m.horizontal, "elements scrolling sideways").toEqual([]);
        // 2. One scroll container on the vertical axis.
        expect(m.vertical, "elements scrolling vertically").toHaveLength(1);
        // 3. The body column uses the room its pane gives it, and the pane reaches the card's edge
        //    (the page's 32 px padding and the card's border aside).
        expect(m.columnWidth).toBeGreaterThanOrEqual(m.available - 2);
        // Never a sliver: a column beside a side pane keeps a usable measure while the card has it.
        expect(m.columnWidth, "a sliver of a column").toBeGreaterThanOrEqual(Math.min(m.cardInner - 64, MIN_COLUMN) - 2);
        expect(m.paneGap, "empty space right of the pane").toBeLessThanOrEqual(34);
        // 4. The header sits above the body, wraps without overlapping and stays in the card.
        expect(m.covered, "header over the body").toEqual([]);
        expect(m.outside, "controls outside the card").toEqual([]);
        expect(m.overlap, "controls over each other").toEqual([]);
        expect(m.wrapped, "titles on more than one line").toEqual([]);
      });
    }
  }
}

// The compose boxes' buttons (Comment, Request changes, Approve) never wrap their words.
test("the compose box buttons stay on one line at 720 px", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 800 });
  await openPr(page);
  // `R` opens the comment box and `V` the review box; one is open at a time.
  for (const [key, names] of [["r", ["Comment"]], ["v", ["Request changes", "Approve"]]] as const) {
    await page.keyboard.press(key);
    const buttons = page.locator(".pr-compose-box .button");
    await expect(buttons).toHaveText(names);
    for (const button of await buttons.all()) {
      await expect(button).toHaveCSS("white-space", "nowrap");
      const { height, line } = await button.evaluate((el) => ({
        height: el.getBoundingClientRect().height,
        line: parseFloat(getComputedStyle(el).lineHeight),
      }));
      expect(height, "one line plus the button's frame").toBeLessThan(line * 2);
    }
    // Back to the page, whose keys open the next box.
    await page.keyboard.press("Escape");
    await expect(page.locator(".pr-compose-box")).toHaveCount(0);
  }
});

test("issue text keeps the same pixels across native scroll steps", async ({ page }) => {
  const issue = PAGES.find((p) => p.name === "issue");
  if (!issue) throw new Error("Missing issue fixture");
  await page.setViewportSize({ width: 1200, height: 720 });
  await issue.open(page);
  const pane = page.locator(issue.scroller);
  const paragraph = pane.locator(".markdown p").nth(5);
  await expect(paragraph).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  expect(await paragraph.evaluate((el) => el.dispatchEvent(
    new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: 120 }),
  ))).toBe(true);
  await pane.evaluate((el) => { el.scrollTop = 80; });
  await expect(paragraph).toBeInViewport({ ratio: 1 });
  const before = await paragraph.screenshot();
  for (const top of [87, 101, 120]) {
    await pane.evaluate((el, y) => { el.scrollTop = y; }, top);
    expect((await paragraph.screenshot()).equals(before)).toBe(true);
    expect(await pane.evaluate((el) => el.scrollTop)).toBe(top);
  }
});

test.describe("Linux WebKit wheel motion", () => {
  test.use({ userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 Version/60.5 Safari/605.1.15" });

  test("wheel steps overlap without jumps and fine input stays native", async ({ page }) => {
    const issue = PAGES.find((p) => p.name === "issue");
    if (!issue) throw new Error("Missing issue fixture");
    const time = new Date("2026-12-18T12:00:00Z");
    await page.clock.install({ time });
    await issue.open(page);
    const pane = page.locator(issue.scroller);
    await page.evaluate(() => document.fonts.ready);
    await expect(pane.locator(".markdown p").first()).toBeVisible();
    await page.clock.pauseAt(new Date(time.getTime() + 60000));
    const wheel = (deltaY: number) => pane.evaluate((el, deltaY) => {
      const event = new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY });
      Object.defineProperty(event, "wheelDeltaY", { value: Math.round(-deltaY * 120 / 102) });
      return el.dispatchEvent(event);
    }, deltaY);
    const top = () => pane.evaluate((el) => el.scrollTop);
    await pane.evaluate((el) => { el.scrollTop = 0; });
    expect(await wheel(-45.9)).toBe(true);
    expect(await wheel(45.9)).toBe(false);
    await page.clock.runFor(64);
    expect(await top()).toBeGreaterThan(0);
    expect(await top()).toBeLessThan(13);
    expect(await wheel(45.9)).toBe(false);
    await page.clock.runFor(80);
    expect(await top()).toBeGreaterThan(36);
    expect(await top()).toBeLessThan(54);
    await page.clock.runFor(160);
    expect(await top()).toBe(72);
    expect(await wheel(3)).toBe(true);
    await page.emulateMedia({ reducedMotion: "reduce" });
    expect(await wheel(45.9)).toBe(true);
  });

  async function openIssue(page: Page) {
    const issue = PAGES.find((p) => p.name === "issue");
    if (!issue) throw new Error("Missing issue fixture");
    const time = new Date("2026-12-18T12:00:00Z");
    await page.clock.install({ time });
    await issue.open(page);
    const pane = page.locator(issue.scroller);
    await page.evaluate(() => document.fonts.ready);
    await expect(pane.locator(".markdown p").first()).toBeVisible();
    await page.clock.pauseAt(new Date(time.getTime() + 60000));
    return {
      pane,
      wheel: (deltaY: number) => pane.evaluate((el, deltaY) => {
        const event = new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY });
        Object.defineProperty(event, "wheelDeltaY", { value: Math.round(-deltaY * 120 / 102) });
        return el.dispatchEvent(event);
      }, deltaY),
      top: () => pane.evaluate((el) => el.scrollTop),
    };
  }

  test("a negative delta scrolls up by the same distance", async ({ page }) => {
    const { pane, wheel, top } = await openIssue(page);
    await pane.evaluate((el) => { el.scrollTop = 200; });
    expect(await wheel(-45.9)).toBe(false);
    await page.clock.runFor(400);
    expect(await top()).toBe(164);
  });

  test("a pointer press stops the animation where it is", async ({ page }) => {
    const { pane, wheel, top } = await openIssue(page);
    await pane.evaluate((el) => { el.scrollTop = 0; });
    expect(await wheel(45.9)).toBe(false);
    await page.clock.runFor(80);
    const stopped = await top();
    expect(stopped).toBeGreaterThan(0);
    await pane.evaluate((el) => el.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })));
    await page.clock.runFor(400);
    expect(await top()).toBe(stopped);
  });

  test("a key press stops the animation where it is", async ({ page }) => {
    const { pane, wheel, top } = await openIssue(page);
    await pane.evaluate((el) => { el.scrollTop = 0; });
    expect(await wheel(45.9)).toBe(false);
    await page.clock.runFor(80);
    const stopped = await top();
    expect(stopped).toBeGreaterThan(0);
    await pane.evaluate((el) => el.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true })));
    await page.clock.runFor(400);
    expect(await top()).toBe(stopped);
  });

  test("at the scroll edge the wheel stays native so an outer scroller can take it", async ({ page }) => {
    const { pane, wheel } = await openIssue(page);
    const max = () => pane.evaluate((el) => el.scrollHeight - el.clientHeight);
    // At the very bottom, and one pixel short of it (what a fractional height leaves).
    for (const short of [0, 1]) {
      await pane.evaluate((el, short) => { el.scrollTop = el.scrollHeight - el.clientHeight - short; }, short);
      expect(await max()).toBeGreaterThan(0);
      expect(await wheel(45.9)).toBe(true);
    }
    // Further from the edge it is still ours.
    await pane.evaluate((el) => { el.scrollTop = el.scrollHeight - el.clientHeight - 10; });
    expect(await wheel(45.9)).toBe(false);
    await pane.evaluate((el) => { el.scrollTop = 1; });
    expect(await wheel(-45.9)).toBe(true);
  });
});

test.describe("wheel gating by user agent", () => {
  const AGENTS = {
    "Chrome on Linux": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36",
    "Safari on macOS": "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15",
  };
  for (const [name, userAgent] of Object.entries(AGENTS)) {
    test.describe(name, () => {
      test.use({ userAgent });
      test("leaves the wheel native", async ({ page }) => {
        const issue = PAGES.find((p) => p.name === "issue");
        if (!issue) throw new Error("Missing issue fixture");
        await issue.open(page);
        const pane = page.locator(issue.scroller);
        await expect(pane.locator(".markdown p").first()).toBeVisible();
        await pane.evaluate((el) => { el.scrollTop = 0; });
        expect(await pane.evaluate((el) => {
          const event = new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: 45.9 });
          Object.defineProperty(event, "wheelDeltaY", { value: -54 });
          return el.dispatchEvent(event);
        })).toBe(true);
      });
    });
  }
});
