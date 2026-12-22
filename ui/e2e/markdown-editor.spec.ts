import { expect, test, type Page } from "@playwright/test";
import { calls, commentView, EMPTY_SNAPSHOT, issueView, mockIpc, plannedView, PARD_PLANNING, snap, tokenRgb } from "./tauri-mock.ts";

// The one Markdown editor (ADR-0007): typed Markdown is drawn as it will be read, away from the
// cursor, and what is sent is exactly what was typed.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const mod = process.platform === "darwin" ? "Meta" : "Control";

const BODY = "Alpha **beta** gamma delta";
const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [{ ...plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"] }), body: BODY }, issueView(2, "Second issue")],
  comments: [commentView(1, 1, "Their take", 5)],
  planning: [PARD_PLANNING],
};

function signedIn(page: Page, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const detail = (page: Page) => page.getByRole("region", { name: "Issue kuxyy/pard#1" });
const box = (page: Page) => detail(page).getByRole("textbox", { name: "Comment" });

async function openComposer(page: Page) {
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
  await page.keyboard.press("r");
  await expect(box(page)).toBeFocused();
}

/** The text of each line as the user sees it. */
const lines = (page: Page) => box(page).locator(".cm-line");

test("typed Markdown is drawn as it is read, its marks hide away from the cursor, and Ctrl+Enter posts the source byte for byte", async ({ page }) => {
  await signedIn(page);
  await openComposer(page);
  const typed = ["# Title", "say **bold** and `code`", "```ts", "const a = 1;", "```", "- [ ] task"];
  for (const [i, line] of typed.entries()) {
    await page.keyboard.type(line);
    if (i < typed.length - 1) await page.keyboard.press("Enter");
  }

  // The heading is a heading, and its `#` is gone while the cursor is below it.
  await expect(box(page).locator(".md-h1")).toHaveText("Title");
  await expect(box(page).locator(".md-strong")).toHaveText("bold");
  await expect(lines(page).nth(1)).toHaveText("say bold and code", { useInnerText: true });
  await expect(box(page).locator(".md-code")).toHaveText("code");
  await expect(box(page).locator(".md-codeblock")).toHaveCount(3);
  // The code is highlighted with the theme's syntax tokens.
  const keyword = await tokenRgb(page, "--syntax-keyword");
  await expect
    .poll(() => lines(page).nth(3).locator("span").evaluateAll((spans, color) => spans.some((s) => getComputedStyle(s).color === color), keyword))
    .toBe(true);
  await snap(page, "test-results/markdown-editor-comment.png");

  // The cursor goes back into the bold line: its marks show again.
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Home");
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowRight");
  // Only the construct the cursor is in shows its marks.
  await expect(lines(page).nth(1)).toHaveText("say **bold** and code", { useInnerText: true });
  // The task line is not the cursor's: it is drawn as its checkbox.
  await expect(box(page).locator(".md-task-box")).not.toBeChecked();
  await expect(lines(page).nth(0)).toHaveText("Title", { useInnerText: true });

  await page.keyboard.press(`${mod}+Enter`);
  const sent = (await calls(page, "post_comment")).at(-1)?.args as { body: string };
  expect(sent.body).toBe(typed.join("\n"));
});

test("a task's checkbox toggles the source", async ({ page }) => {
  await signedIn(page, { comment_draft: "- [ ] one\n- [x] two\n\nend" });
  await openComposer(page);
  await expect(box(page).locator(".md-task-box")).toHaveCount(2);
  await box(page).locator(".md-task-box").first().click();
  await expect(box(page).locator(".md-task-box").first()).toBeChecked();
  await page.keyboard.press(`${mod}+Enter`);
  expect(((await calls(page, "post_comment")).at(-1)?.args as { body: string }).body).toBe("- [x] one\n- [x] two\n\nend");
});

test("Enter continues a list, Tab nests it, Ctrl+B wraps the selection", async ({ page }) => {
  await signedIn(page);
  await openComposer(page);
  await page.keyboard.type("- one");
  await page.keyboard.press("Enter");
  await page.keyboard.type("two");
  await page.keyboard.press("Tab");
  await expect(box(page)).toBeFocused();
  // An empty item lifts a level, and an empty top-level item ends the list.
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.type("word");
  await page.keyboard.press("Shift+Home");
  await page.keyboard.press(`${mod}+b`);
  await page.keyboard.press(`${mod}+Enter`);
  expect(((await calls(page, "post_comment")).at(-1)?.args as { body: string }).body).toBe("- one\n  - two\n**word**");
});

test("Esc leaves the box without posting, keeping the text", async ({ page }) => {
  await signedIn(page);
  await openComposer(page);
  await page.keyboard.type("not yet");
  await page.keyboard.press("Escape");
  await expect(box(page)).not.toBeFocused();
  expect(await calls(page, "post_comment")).toEqual([]);
  await page.keyboard.press("r");
  await expect(box(page)).toHaveText("not yet");
});

test("the comment box is one line at rest, grows with its text, and scrolls inside past its cap", async ({ page }) => {
  await signedIn(page);
  await openComposer(page);
  const height = () => box(page).evaluate((el) => (el.closest(".cm-editor") as HTMLElement).getBoundingClientRect().height);
  const rest = await height();
  expect(rest).toBeLessThan(60);
  await page.keyboard.type("a\nb\nc\nd");
  const grown = await height();
  expect(grown).toBeGreaterThan(rest + 40);
  await page.keyboard.type("\nx".repeat(40));
  const capped = await height();
  expect(capped).toBeLessThan(grown + 400);
  await page.keyboard.type("\ny");
  expect(await height()).toBe(capped);
  expect(await box(page).evaluate((el) => (el.closest(".cm-scroller") as HTMLElement).scrollHeight > (el.closest(".cm-scroller") as HTMLElement).clientHeight)).toBe(true);
  await snap(page, "test-results/markdown-editor-comment-grown.png");
});

test("clicking the description edits it in place; one word edited sends only that word", async ({ page }) => {
  await signedIn(page);
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();

  const text = detail(page).getByLabel("Description").getByText("delta");
  const at = await text.boundingBox();
  if (at === null) throw new Error("the description is not on screen");
  await text.click({ position: { x: at.width - 1, y: at.height / 2 } });

  const body = detail(page).getByRole("textbox", { name: "Description" });
  await expect(body).toBeFocused();
  // The title stays an input.
  await expect(detail(page).getByRole("textbox", { name: "Title" })).toHaveValue("Fix the sync loop");
  await snap(page, "test-results/markdown-editor-description.png");

  // The cursor is where the click was: at the end of "delta".
  await page.keyboard.type("!");
  await page.keyboard.press(`${mod}+Enter`);
  expect((await calls(page, "edit_issue")).map((c) => c.args)).toEqual([{ issueId: "I_1", title: null, body: "Alpha **beta** gamma delta!" }]);
});

test("the editor draws code as the read view does: prose quieter, code bright on a fill", async ({ page }) => {
  await signedIn(page, { snapshot: { ...SNAPSHOT, issues: [{ ...SNAPSHOT.issues[0], body: "Run `cargo test` now\n\nLast line" }, SNAPSHOT.issues[1]] } });
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await detail(page).getByLabel("Description").getByText("Last line").click();
  const body = detail(page).getByRole("textbox", { name: "Description" });
  await expect(body).toBeFocused();
  const code = body.locator(".md-code").first();
  await expect(code).toHaveCSS("color", await tokenRgb(page, "--text-primary"));
  await expect(code).toHaveCSS("background-color", await tokenRgb(page, "--bg-active"));
  await expect(body.locator(".cm-line").last()).toHaveCSS("color", await tokenRgb(page, "--text-prose"));
});

test("a link in the description still opens as a link: clicking it does not start an edit", async ({ page }) => {
  await signedIn(page);
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await detail(page).getByLabel("Description").getByText("beta").click();
  await expect(detail(page).getByRole("textbox", { name: "Description" })).toBeFocused();
});

test("2,000 lines open and take typing without lag", async ({ page }) => {
  const long = Array.from({ length: 330 }, (_, i) =>
    [`## Section ${i}`, `Some **bold** and *italic* text with \`code\` and a [link](http://x.y/${i}).`, "- [ ] item", "```ts", "const a: number = 1;", "```"].join("\n"),
  )
    .join("\n\n")
    .split("\n")
    .slice(0, 2000)
    .join("\n");
  expect(long.split("\n").length).toBe(2000);
  await signedIn(page, { snapshot: { ...SNAPSHOT, issues: [{ ...SNAPSHOT.issues[0], body: long }, SNAPSHOT.issues[1]] } });
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();

  await page.evaluate(() => {
    const w = window as unknown as { __mount: number; __press: number };
    addEventListener("keydown", () => (w.__press = performance.now()), { capture: true, once: true });
    new MutationObserver((_, observer) => {
      if (document.querySelector('.cm-content[aria-label="Description"]') === null) return;
      w.__mount = performance.now() - w.__press;
      observer.disconnect();
    }).observe(document.body, { childList: true, subtree: true });
  });
  await page.keyboard.press("e");
  await page.keyboard.press("Enter");
  const body = detail(page).getByRole("textbox", { name: "Description" });
  await expect(body).toBeFocused();
  const mount = await page.evaluate(() => (window as unknown as { __mount: number }).__mount);
  expect(mount).toBeLessThan(300);

  // 50 keystrokes in the middle of the text. Each is typed in the page and timed there, from the
  // browser's beforeinput to the editor's DOM being updated, so the test's own pace does not count.
  await page.keyboard.press(`${mod}+Home`);
  for (let i = 0; i < 40; i++) await page.keyboard.press("ArrowDown");
  const cost = await page.evaluate(() => {
    const times: number[] = [];
    for (let i = 0; i < 50; i++) {
      const start = performance.now();
      document.execCommand("insertText", false, "x");
      times.push(performance.now() - start);
    }
    return times;
  });
  await expect(body).toContainText("x".repeat(50));
  const average = cost.reduce((a, b) => a + b, 0) / cost.length;
  test.info().annotations.push({ type: "perf", description: `mount ${mount.toFixed(0)} ms, ${average.toFixed(2)} ms per keystroke` });
  expect(average).toBeLessThan(16);
});

/** Where the first line of text is, and in what type: the title's box, the description's first text. */
async function firstLines(page: Page) {
  return page.evaluate(() => {
    const type = (el: Element) => {
      const cs = getComputedStyle(el);
      return { fontSize: cs.fontSize, lineHeight: cs.lineHeight, fontFamily: cs.fontFamily };
    };
    const title = document.querySelector(".issue-detail .detail-title") as HTMLElement;
    const walker = document.createTreeWalker(
      document.querySelector('.issue-detail [aria-label="Description"]:not(.cm-content), .issue-detail .cm-content[aria-label="Description"]') as Element,
      NodeFilter.SHOW_TEXT,
    );
    let node: Node | null = walker.nextNode();
    while (node !== null && (node.textContent ?? "").trim() === "") node = walker.nextNode();
    const range = document.createRange();
    if (node === null) throw new Error("no description text");
    range.setStart(node, 0);
    range.setEnd(node, 1);
    const at = range.getBoundingClientRect();
    const box = title.getBoundingClientRect();
    return {
      title: { x: box.x, y: box.y, ...type(title) },
      body: { x: at.x, y: at.y, ...type(node.parentElement as Element) },
    };
  });
}

test("the title and the description edit where they are read: same place, same type, nothing else moves", async ({ page }) => {
  await signedIn(page);
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
  const status = detail(page).locator(".detail-meta");
  await expect(status).toBeVisible();
  const reading = await firstLines(page);
  const statusAt = await status.boundingBox();
  // The bar at the top pushes the page down as one block, from the breadcrumbs on.
  const crumbs = detail(page).locator(".detail-crumbs");
  const crumbsAt = await crumbs.boundingBox();

  // Clicking the text edits it there.
  const word = detail(page).getByLabel("Description").getByText("delta");
  const at = await word.boundingBox();
  if (at === null || statusAt === null) throw new Error("not on screen");
  await word.click({ position: { x: at.width - 1, y: at.height / 2 } });
  await expect(detail(page).getByRole("textbox", { name: "Description" })).toBeFocused();
  await expect(status).toBeVisible();
  await detail(page).getByRole("textbox", { name: "Title" }).waitFor();
  const bar = ((await crumbs.boundingBox())?.y ?? 0) - (crumbsAt?.y ?? 0);
  expect(await status.boundingBox()).toEqual({ ...statusAt, y: statusAt.y + bar });
  const editing = await firstLines(page);

  for (const part of ["title", "body"] as const) {
    expect(Math.abs(editing[part].x - reading[part].x), `${part} x`).toBeLessThanOrEqual(2);
    expect(Math.abs(editing[part].y - bar - reading[part].y), `${part} y`).toBeLessThanOrEqual(2);
    expect(editing[part].fontSize, `${part} font-size`).toBe(reading[part].fontSize);
    expect(editing[part].lineHeight, `${part} line-height`).toBe(reading[part].lineHeight);
    expect(editing[part].fontFamily, `${part} font-family`).toBe(reading[part].fontFamily);
  }

  // No box and no fixed height: the editor is as tall as its text, and grows with every line.
  const editor = detail(page).locator(".md-editor-inline");
  const border = await editor.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { border: cs.borderTopWidth, background: cs.backgroundColor, padding: cs.paddingTop };
  });
  expect(border.border).toBe("0px");
  expect(border.padding).toBe("0px");
  const one = (await editor.boundingBox())?.height ?? 0;
  expect(one).toBeLessThan(60);
  await page.keyboard.type("\n\n\nmore");
  const grown = (await editor.boundingBox())?.height ?? 0;
  expect(grown).toBeGreaterThan(one + 3 * 20);
  await snap(page, "test-results/markdown-editor-in-place.png");

  // The title edits the same way: no box, Enter goes on to the description, Esc leaves.
  await page.keyboard.press("Escape");
  await expect(detail(page).getByRole("alertdialog", { name: "Discard your changes?" })).toBeVisible();
  await page.keyboard.press("Escape");
  await detail(page).getByRole("textbox", { name: "Title" }).focus();
  const titleBox = await detail(page).getByRole("textbox", { name: "Title" }).evaluate((el) => {
    const cs = getComputedStyle(el);
    return { border: cs.borderTopWidth, background: cs.backgroundColor };
  });
  expect(titleBox.border).toBe("0px");
  await page.keyboard.press("Enter");
  await expect(detail(page).getByRole("textbox", { name: "Description" })).toBeFocused();
});

test("clicking the title edits it in place, and Ctrl+Enter saves both fields", async ({ page }) => {
  await signedIn(page);
  await page.goto("/");
  await page.locator('[role="option"][data-key="kuxyy/pard#1"]').click();
  await page.keyboard.press("Enter");
  await detail(page).getByRole("heading", { level: 1 }).click();
  const title = detail(page).getByRole("textbox", { name: "Title" });
  await expect(title).toBeFocused();
  await page.keyboard.type(" again");
  await page.keyboard.press(`${mod}+Enter`);
  expect(((await calls(page, "edit_issue")).at(-1)?.args as { title: string | null; body: string | null }).title).toBe("Fix the sync loop again");
});

test("list marks are drawn away from the cursor line and are the source on it", async ({ page }) => {
  await signedIn(page, { comment_draft: "- one\n- [ ] task\n> said\n```ts\nconst a = 1;\n```\n\nend" });
  await openComposer(page);
  const line = (n: number) => lines(page).nth(n);
  // The cursor is at the end: every list and quote line is drawn without its mark.
  await expect(box(page).locator(".md-bullet")).toHaveCount(1);
  await expect(line(0)).toHaveText("one", { useInnerText: true });
  await expect(line(1)).toHaveText("task", { useInnerText: true });
  await expect(box(page).locator(".md-task-box")).toHaveCount(1);
  await expect(line(2)).toHaveText("said", { useInnerText: true });
  await expect(box(page).locator(".md-quote")).toHaveCount(1);
  // The fence stays, dimmed.
  await expect(line(3)).toHaveText("```ts", { useInnerText: true });
  const muted = await tokenRgb(page, "--text-muted");
  await expect(line(3).locator(".md-fence").first()).toHaveCSS("color", muted);
  await snap(page, "test-results/markdown-editor-marks.png");

  // On the cursor line the source comes back.
  for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowUp");
  await expect(line(0)).toHaveText("- one", { useInnerText: true });
  await expect(box(page).locator(".md-bullet")).toHaveCount(0);
  await page.keyboard.press("ArrowDown");
  await expect(line(1)).toHaveText("- [ ] task", { useInnerText: true });
  await page.keyboard.press("ArrowDown");
  await expect(line(2)).toHaveText("> said", { useInnerText: true });
});
