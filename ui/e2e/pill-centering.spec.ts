import { expect, test, type Page } from "@playwright/test";
import { APP_INFO, prView, signedIn, stateSnapshot } from "./pr-state-mock.ts";
import { EMPTY_SNAPSHOT, issueView, mockIpc, pardProjectView } from "./tauri-mock.ts";

// The text inside a pill is centered like its icon (owner, 2026-12-16). Measured on the real ink,
// not on the line box: the baseline of the text from a Range, and the cap height of "H" from a
// canvas in the pill's own computed font, once `document.fonts.ready` has resolved. The middle of
// the cap height must sit within HALF_PIXEL of the pill's middle and of its icon's.

const HALF_PIXEL = 0.5;

interface Reading {
  what: string;
  capMiddle: number;
  pillMiddle: number;
  iconMiddle: number | null;
}

/** The pills named by `selector`, each with where its capitals sit. */
async function readPills(page: Page, selector: string): Promise<Reading[]> {
  return page.evaluate(async (selector) => {
    await document.fonts.ready;
    const ctx = document.createElement("canvas").getContext("2d");
    if (ctx === null) throw new Error("no canvas");
    const out: Reading[] = [];
    for (const pill of document.querySelectorAll<HTMLElement>(selector)) {
      const box = pill.getBoundingClientRect();
      if (box.height === 0) continue;
      // The first text of the pill that is not an icon.
      const walker = document.createTreeWalker(pill, NodeFilter.SHOW_TEXT);
      let text: Text | null = null;
      for (let n = walker.nextNode(); n !== null; n = walker.nextNode()) {
        if ((n.textContent ?? "").trim() !== "" && !(n.parentElement?.closest(".sr-only, .actions-sr"))) {
          text = n as Text;
          break;
        }
      }
      if (text === null) continue;
      const style = getComputedStyle(text.parentElement as Element);
      ctx.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
      const m = ctx.measureText("H");
      const range = document.createRange();
      range.selectNodeContents(text);
      const line = range.getBoundingClientRect();
      // The inline box starts one font ascent above the baseline.
      const baseline = line.top + m.fontBoundingBoxAscent;
      const capMiddle = baseline - m.actualBoundingBoxAscent / 2;
      const icon = pill.querySelector<Element>("svg, .label-dot");
      const iconBox = icon?.getBoundingClientRect();
      out.push({
        what: `${selector}: ${(text.textContent ?? "").trim()}`,
        capMiddle,
        pillMiddle: (box.top + box.bottom) / 2,
        iconMiddle: iconBox === undefined ? null : (iconBox.top + iconBox.bottom) / 2,
      });
    }
    return out;
  }, selector);
}

// The bundled font, a system UI font whose ascent and descent are not balanced around its capitals,
// and a serif.
const FONTS = [
  { name: "the bundled font", family: null },
  { name: "Segoe UI", family: "'Segoe UI', Arial, sans-serif" },
  { name: "Georgia", family: "Georgia, 'Times New Roman', serif" },
] as const;

const numbers = (r: Reading) =>
  `${r.what}: cap ${r.capMiddle.toFixed(2)}, pill ${r.pillMiddle.toFixed(2)}, ` +
  `icon ${r.iconMiddle === null ? "-" : r.iconMiddle.toFixed(2)}`;

async function expectCentered(page: Page, selector: string, minimum = 1) {
  const readings = await readPills(page, selector);
  expect(readings.length, `no pill matches ${selector}`).toBeGreaterThanOrEqual(minimum);
  for (const r of readings) {
    test.info().annotations.push({ type: "centering", description: numbers(r) });
    expect(Math.abs(r.capMiddle - r.pillMiddle), numbers(r)).toBeLessThan(HALF_PIXEL);
    if (r.iconMiddle !== null) expect(Math.abs(r.capMiddle - r.iconMiddle), numbers(r)).toBeLessThan(HALF_PIXEL);
  }
}

async function useFont(page: Page, family: string | null) {
  if (family !== null) await page.evaluate((f) => document.documentElement.style.setProperty("--font-ui", f), family);
  await page.evaluate(() => document.fonts.ready);
}

function withIssues() {
  const base = stateSnapshot();
  return {
    ...base,
    issues: [
      ...base.issues,
      {
        ...issueView(20, "An issue with a merged pull request"),
        labels: [{ name: "Improvement", color: "3b82f6" }, { name: "docs", color: "0075ca" }],
      },
    ],
    pull_requests: [
      ...base.pull_requests,
      prView(20, { state: "merged", group: null, closing_issue_ids: ["I_20"] }),
    ],
  };
}

const DPRS = [1, 1.5] as const;

for (const dpr of DPRS) {
  test.describe(`at a pixel ratio of ${dpr}`, () => {
    test.use({ deviceScaleFactor: dpr });

    for (const font of FONTS) {
      test(`list: label, project, state chip and PR badge pills, in ${font.name}`, async ({ page }) => {
        await signedIn(page, withIssues());
        await page.goto("/");
        await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
        await useFont(page, font.family);
        await expectCentered(page, ".issue-row .row-label");
        await expectCentered(page, ".issue-row .row-project");
        await expectCentered(page, ".issue-row .pr-state-chip");
        await expectCentered(page, ".issue-row .row-pr");
      });

      test(`board: label and state chip pills, in ${font.name}`, async ({ page }) => {
        await signedIn(page, withIssues());
        await page.goto("/");
        await page.getByRole("button", { name: "Board", exact: true }).click();
        await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
        await useFont(page, font.family);
        await expectCentered(page, ".board-card .board-card-label");
        await expectCentered(page, ".board-card .pr-state-chip");
      });

      test(`Pull requests page: the state badge, in ${font.name}`, async ({ page }) => {
        const pr = prView(3, { review_decision: "review_required", group: "NeedsReview" });
        await signedIn(page, { issues: [issueView(1)], pull_requests: [pr] }, { pr_detail: prDetailView(pr) });
        await page.goto("/");
        await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
        await page.keyboard.press("g");
        await page.keyboard.press("p");
        await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeFocused();
        await page.keyboard.press("Enter");
        await expect(page.locator(".pr-state-badge").first()).toBeVisible();
        await useFont(page, font.family);
        await expectCentered(page, ".pr-state-badge");
      });

      test(`project editor: the label pill and its remove icon, in ${font.name}`, async ({ page }) => {
        const project = pardProjectView("pp_1", "Web", [["kuxyy/pard", "ui"]]);
        await mockIpc(page, {
          app_info: APP_INFO,
          auth_state: true,
          sources: { repos: ["kuxyy/pard"], projects: [] },
          available_sources: { repos: [], projects: [] },
          snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1)], pard_projects: [project] },
          fetch: { ...EMPTY_SNAPSHOT, pard_projects: [project] },
          repo_issue_options: [],
        });
        await page.goto("/");
        await page.getByRole("button", { name: "Web", exact: true }).click({ button: "right" });
        await page.getByRole("menuitem", { name: "Edit" }).click();
        await expect(page.locator(".project-editor-pill")).toBeVisible();
        await useFont(page, font.family);
        await expectCentered(page, ".project-editor-pill");
        // The remove icon is a drawing, centered in the pill like the dot and the words.
        const [icon, pill] = await page.evaluate(() => {
          const box = document.querySelector(".project-editor-pill")?.getBoundingClientRect();
          const svg = document.querySelector(".project-editor-pill .project-editor-remove svg")?.getBoundingClientRect();
          return [svg ? (svg.top + svg.bottom) / 2 : null, box ? (box.top + box.bottom) / 2 : null];
        });
        expect(icon, "the remove button draws no icon").not.toBeNull();
        expect(Math.abs((icon as number) - (pill as number))).toBeLessThan(HALF_PIXEL);
      });

      test(`Actions page: the branch pill, in ${font.name}`, async ({ page }) => {
        await signedIn(
          page,
          {
            issues: [issueView(1, "First issue")],
            actions_workflows: [WORKFLOW],
            actions_runs: [RUN],
          },
        );
        await page.goto("/");
        await expect(page.locator(".issue-row.active")).toBeVisible();
        await page.keyboard.press("g");
        await page.keyboard.press("a");
        await expect(page.locator(".actions-branch-pill").first()).toBeVisible();
        await useFont(page, font.family);
        await expectCentered(page, ".actions-branch-pill");
      });
    }
  });
}

const WORKFLOW = {
  id: "10",
  node_id: "W_10",
  repo: "kuxyy/pard",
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
  repo: "kuxyy/pard",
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

/** What `pr_detail` answers for `pr`. */
function prDetailView(pr: Record<string, unknown>) {
  return {
    ...pr,
    summary: pr,
    body: "Adds the thing.",
    reviews: [],
    comments: [],
    timeline: [],
    files: [],
    checks: [],
    load_states: {},
  };
}

test("a label's dot is a round 8 x 8 px, in a list row and on a card", async ({ page }) => {
  await signedIn(page, withIssues());
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  const size = (selector: string) =>
    page.locator(selector).first().evaluate((dot) => {
      const box = dot.getBoundingClientRect();
      return [box.width, box.height];
    });
  expect(await size(".issue-row .row-label .label-dot")).toEqual([8, 8]);
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  // The card of the issue whose merged pull request leaves it with room for its labels.
  expect(await size('.board-card[data-key="kuxyy/pard#20"] .board-card-label .label-dot')).toEqual([8, 8]);
});
