import { expect, test, type Locator, type Page } from "@playwright/test";
import { commentView, issueView, mockIpc, tokenRgb } from "./tauri-mock.ts";
import { rgb, THEMES } from "./themes.ts";

// Every GitHub body is rich text (`<RichText>`): the PR description, comments and reviews, the
// issue's comments, and release notes. The fixture is a real bot comment: HTML comments, a
// <details> with a linked <summary>, and Markdown inside an HTML block.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const ME = { login: "kuxyy", avatar_url: "", is_bot: false };

const BOT_BODY = `<!-- linear-linkback -->
<details>
<summary><a href="https://linear.app/example/issue/DEV-1/x">DEV-1 Example title</a></summary>
<p>

Request:

1. **Area › Review:** apply the fixes.
2. **Area:** remove the e-mail text.
3. **Calendar:** starts on Sunday.
4. **Schedule:** rename the notice.
5. **Schedule:** old files go to the trash.
</p>
</details>
<!-- linear-review-link -->
<p><a href="https://linear.app/example/review/x">Review in Linear</a></p>`;

const HOSTILE_BODY =
  'Careful. <img src="x" onerror="window.__ranRich = true"><script>window.__ranRich = true</script> [x](javascript:window.__ranRich=true)';

function prView(number: number) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: ME,
    labels: [] as { name: string; color: string }[],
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
    updated_at: "2026-12-12T11:01:00Z",
    merged_at: null,
    closed_at: null,
    body: "",
    write: null,
  };
}

function prComment(id: number, body: string) {
  return {
    node_id: `PRC_${id}`,
    author_login: "linear[bot]",
    body,
    created_at: "2026-12-12T11:00:00Z",
    write: null,
  };
}

function prReview(id: number, body: string) {
  return {
    node_id: `PRR_${id}`,
    pr_id: "PR_9",
    author: ME,
    state: "commented",
    body,
    commit_oid: "sha90000000",
    submitted_at: "2026-12-12T11:05:00Z",
    write: null,
  };
}

async function signedIn(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { issues: [], comments: [], ...snapshot },
    fetch: { issues: [], comments: [], pull_requests: [] },
    ...extra,
  });
}

/** What the reader sees of a bot body: rendered, with no source left over. */
async function expectRendered(body: Locator) {
  const details = body.locator("details");
  await expect(details).toHaveCount(1);
  await expect(details.locator("summary a")).toHaveText("DEV-1 Example title");
  await expect(body.locator("ol")).toHaveCount(1);
  await expect(body.locator("ol > li")).toHaveCount(5);
  await expect(body.locator("strong")).toHaveCount(5);
  await expect(body.getByRole("link", { name: "Review in Linear" })).toBeVisible();
  const shown = await body.innerText();
  expect(shown).not.toContain("<!--");
  expect(shown).not.toContain("<details>");
  expect(shown).not.toContain("<summary>");
  expect(shown).not.toContain("**");
  // `<details>` opens on a click of its summary.
  await expect(details).not.toHaveAttribute("open", "");
  await details.locator("summary").click();
  await expect(details).toHaveAttribute("open", "");
  await expect(body.getByText("apply the fixes.")).toBeVisible();
}

async function expectInert(page: Page, body: Locator) {
  await expect(body).toContainText("Careful.");
  await expect(body.locator("script")).toHaveCount(0);
  await expect(body.locator("[onerror]")).toHaveCount(0);
  await expect(body.locator('a[href^="javascript:"]')).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __ranRich?: boolean }).__ranRich)).toBeUndefined();
}

async function openPr(page: Page, number: number, detail: Record<string, unknown>) {
  const pr = prView(number);
  await signedIn(page, { pull_requests: [pr] }, {
    pr_detail: {
      summary: pr,
      body: "Adds the thing.",
      reviews: [],
      comments: [],
      timeline: [],
      files: [],
      checks: [],
      load_states: {},
      ...detail,
    },
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("p");
  await page.keyboard.press("Enter");
  const region = page.getByRole("region", { name: `Pull request kuxyy/pard#${number}` });
  await expect(region).toBeVisible();
  return region;
}

test("a pull request comment is rich text: details, a list and bold, with no source showing", async ({ page }) => {
  const region = await openPr(page, 9, { comments: [prComment(1, BOT_BODY), prComment(2, HOSTILE_BODY)] });
  const bodies = region.locator(".comment-list .markdown");
  await expect(bodies).toHaveCount(2);
  await expectRendered(bodies.nth(0));
  await expectInert(page, bodies.nth(1));
  await page.screenshot({ path: test.info().outputPath("pr-comment-rich.png") });
});

test("a pull request review body is rich text", async ({ page }) => {
  const region = await openPr(page, 9, { reviews: [prReview(1, BOT_BODY), prReview(2, HOSTILE_BODY)] });
  const bodies = region.locator(".review-item .markdown");
  await expect(bodies).toHaveCount(2);
  await expectRendered(bodies.nth(0));
  await expectInert(page, bodies.nth(1));
});

test("an issue comment is rich text", async ({ page }) => {
  await signedIn(page, {
    issues: [issueView(1)],
    comments: [commentView(1, 1, BOT_BODY, 30), commentView(2, 1, HOSTILE_BODY, 40)],
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" }).locator('[role="option"][aria-selected="true"]')).toBeVisible();
  await page.keyboard.press("Enter");
  const region = page.getByRole("region", { name: "Issue kuxyy/pard#1" });
  await expect(region).toBeVisible();
  const bodies = region.getByRole("region", { name: "Comments" }).locator(".markdown");
  await expect(bodies).toHaveCount(2);
  await expectRendered(bodies.nth(0));
  await expectInert(page, bodies.nth(1));
});

const LONG_LINE = `const reallyLongName = "${"x".repeat(300)}";`;
const DESCRIPTION = [
  "# Title one",
  "## Title two",
  "### Title three",
  "#### Title four",
  "",
  "A paragraph with `inline code` and a [link](https://example.com).",
  "",
  "> A quoted line.",
  "",
  "- [x] Read the issue",
  "- [ ] Write the fix",
  "",
  "| Limit | Target |",
  "|---|---|",
  "| REST | 1,500 |",
  "",
  "---",
  "",
  "![wide](https://example.com/wide.png)",
  "",
  "```ts",
  LONG_LINE,
  "function add(a: number): number { return a + 1; } // a comment",
  "```",
  "",
  "<details>",
  "<summary>Agent notes</summary>",
  "",
  "Notes with code:",
  "",
  "```rust",
  'fn main() { println!("hi"); }',
  "```",
  "",
  "</details>",
].join("\n");

test("the read view draws code, disclosures, tables, task lists, quotes, headings, rules and images", async ({ page }) => {
  await signedIn(page, { issues: [{ ...issueView(1), body: DESCRIPTION }] });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" }).locator('[role="option"][aria-selected="true"]')).toBeVisible();
  await page.keyboard.press("Enter");
  const body = page.getByRole("region", { name: "Issue kuxyy/pard#1" }).getByLabel("Description");
  await expect(body).toBeVisible();

  // Code: a real block in monospace, colored from the fence's language, scrolling inside itself.
  const block = body.locator("pre.code-block").first();
  await expect(block.locator('code span[class*="hljs-"]').first()).toBeVisible();
  await expect(block.locator(".hljs-keyword").first()).not.toHaveCSS("color", await block.evaluate((el) => getComputedStyle(el).color));
  await expect(block).toHaveCSS("overflow-x", "auto");
  const scrolls = await block.evaluate((el) => el.scrollWidth > el.clientWidth);
  expect(scrolls).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  expect(await block.evaluate((el) => (el.parentElement ? el.getBoundingClientRect().right <= el.parentElement.getBoundingClientRect().right + 1 : true))).toBe(true);
  await expect(body.locator("p code")).toHaveText("inline code");

  // A disclosure toggles, and its code is colored too.
  const details = body.locator("details");
  const notesBlock = details.locator("pre.code-block");
  await expect(details).not.toHaveAttribute("open", "");
  await expect(details.locator("summary .summary-closed")).toBeVisible();
  await expect(details.locator("summary .summary-open")).toBeHidden();
  await details.locator("summary").click();
  await expect(details).toHaveAttribute("open", "");
  await expect(details.locator("summary .summary-open")).toBeVisible();
  await expect(details.locator("summary .summary-closed")).toBeHidden();
  await expect(notesBlock.locator('span[class*="hljs-"]').first()).toBeVisible();
  await details.locator("summary").click();
  await expect(details).not.toHaveAttribute("open", "");

  // Task list: read-only checkboxes.
  const boxes = body.locator('input[type="checkbox"]');
  await expect(boxes).toHaveCount(2);
  await expect(boxes.first()).toBeChecked();
  await expect(boxes.nth(1)).not.toBeChecked();
  await expect(boxes.first()).toBeDisabled();

  await expect(body.locator("table th")).toHaveCount(2);
  await expect(body.locator("blockquote")).toHaveText("A quoted line.");
  await expect(body.locator("h1, h2, h3, h4")).toHaveCount(4);
  await expect(body.locator("hr")).toHaveCount(1);
  await expect(body.locator("img")).toHaveCSS("max-width", "100%");
  await page.screenshot({ path: test.info().outputPath("read-view.png") });
});

for (const theme of ["Pard Dark", "Pard Light"]) {
  test(`${theme}: code is a layer above the prose: the prose a step quieter, code in the brightest text on a fill`, async ({ page }) => {
    await signedIn(
      page,
      { issues: [{ ...issueView(1), body: "# Heading\n\nRun `cargo test` with **care**.\n\n```\nnpm test\n```" }] },
      { appearance: { theme, ui_font: null, mono_font: null, themes: [] } },
    );
    await page.goto("/");
    await expect(page.getByRole("listbox", { name: "Issues" }).locator('[role="option"][aria-selected="true"]')).toBeVisible();
    await page.keyboard.press("Enter");
    const body = page.getByRole("region", { name: "Issue kuxyy/pard#1" }).getByLabel("Description");
    const [prose, primary, fill] = [await tokenRgb(page, "--text-prose"), await tokenRgb(page, "--text-primary"), await tokenRgb(page, "--bg-active")];
    expect(prose).not.toBe(primary);
    // The theme really is the one asked for, not the default.
    expect(primary).toBe(rgb(THEMES.find((t) => t.name === theme)?.colors["text/primary"] ?? ""));
    await expect(body.locator("p").first()).toHaveCSS("color", prose);
    await expect(body.locator("h1")).toHaveCSS("color", primary);
    await expect(body.locator("strong")).toHaveCSS("color", primary);
    for (const code of [body.locator("p code"), body.locator("pre.code-block")]) {
      await expect(code).toHaveCSS("color", primary);
      await expect(code).toHaveCSS("background-color", fill);
    }
  });
}

const FLUSH_BODY = "Intro line before the disclosure.\n\n<details>\n<summary>Agent notes</summary>\n\nInside the disclosure.\n</details>";

/** A disclosure starts flush with the text around it: its chevron at the text start, its content one chevron and gap in. */
async function expectFlush(body: Locator) {
  const intro = (await body.locator("p").first().boundingBox())?.x ?? -1;
  const chevron = (await body.locator("details > summary .summary-closed").boundingBox())?.x ?? -2;
  expect(Math.abs(chevron - intro)).toBeLessThanOrEqual(1);
  const label = await body.locator("details > summary").evaluate((summary) => {
    const svg = summary.querySelector(".summary-closed")?.getBoundingClientRect();
    const range = document.createRange();
    const text = [...summary.childNodes].find((n) => n.nodeType === Node.TEXT_NODE);
    if (!text || !svg) return null;
    range.selectNodeContents(text);
    return { gap: range.getBoundingClientRect().left - svg.right };
  });
  expect(label?.gap).toBeGreaterThanOrEqual(4);
  expect(label?.gap).toBeLessThanOrEqual(8);
  await body.locator("details > summary").click();
  const inside = (await body.locator("details > p").boundingBox())?.x ?? -3;
  const text = await body.locator("details > summary").evaluate((summary) => {
    const range = document.createRange();
    const node = [...summary.childNodes].find((n) => n.nodeType === Node.TEXT_NODE) as Node;
    range.selectNodeContents(node);
    return range.getBoundingClientRect().left;
  });
  expect(Math.abs(inside - text)).toBeLessThanOrEqual(1);
}

test("a disclosure starts flush with the text around it, in a pull request comment and an issue description", async ({ page }) => {
  const region = await openPr(page, 9, { body: FLUSH_BODY, comments: [prComment(1, FLUSH_BODY)] });
  await expectFlush(region.locator(".comment-list .markdown").first());
  // With no avatar to line up under, the comment's text starts where its head does.
  const head = (await region.locator(".comment-list .comment-author").first().boundingBox())?.x ?? -1;
  const paragraph = (await region.locator(".comment-list .markdown p").first().boundingBox())?.x ?? -2;
  expect(Math.abs(paragraph - head)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: test.info().outputPath("details-flush-pr.png") });

  await signedIn(page, { issues: [{ ...issueView(1), body: FLUSH_BODY }] });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" }).locator('[role="option"][aria-selected="true"]')).toBeVisible();
  await page.keyboard.press("Enter");
  const description = page.getByRole("region", { name: "Issue kuxyy/pard#1" }).getByLabel("Description");
  await expectFlush(description.locator(".markdown"));
});
