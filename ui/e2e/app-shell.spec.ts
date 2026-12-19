import { expect, test, type Locator, type Page } from "@playwright/test";
import { answer, calls, EMPTY_SNAPSHOT, emit, inboxView, mockIpc, pardProjectView, snap, tokenRgb, todoView, PARD_PLANNING } from "./tauri-mock.ts";
import { settled } from "./motion.ts";
import { THEMES } from "./themes.ts";

// The app shell (docs/design.md › App shell): one sidebar for every signed-in page, with the
// shortcuts in tooltips and the sync status at its foot.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

async function start(page: Page, given: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [todoView(1, "First issue"), todoView(2, "Second issue")],
      planning: [PARD_PLANNING],
      pard_projects: [pardProjectView("pp_roadmap", "Roadmap", ["kuxyy/pard"])],
      inbox: [inboxView("201", "Review the sidebar", "2026-12-09T10:00:00Z")],
    },
    fetch: EMPTY_SNAPSHOT,
    ...given,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

async function boxOf(locator: Locator) {
  const box = await locator.boundingBox();
  if (box === null) throw new Error("not on screen");
  return box;
}

function viewportOf(page: Page) {
  const size = page.viewportSize();
  if (size === null) throw new Error("no viewport");
  return size;
}

const sidebar = (page: Page) => page.locator(".sidebar");
const item = (page: Page, name: string) => sidebar(page).getByRole("button", { name });
const projectIssues = (page: Page, name: string) =>
  sidebar(page).getByRole("group", { name }).getByRole("button", { name: "Issues" });
const current = (page: Page) => sidebar(page).locator('[aria-current="page"]');

async function openBrandMenu(page: Page) {
  await item(page, "pard menu").click();
  const menu = sidebar(page).getByRole("menu", { name: "App menu" });
  await expect(menu).toBeVisible();
  return menu;
}

async function expandMore(page: Page) {
  const more = sidebar(page).locator('[data-entry="workspace-more"]');
  if ((await more.getAttribute("aria-expanded")) !== "true") await more.click();
}

/** Focuses a sidebar control the way a keyboard user does: with Tab. */
async function tabTo(page: Page, target: Locator) {
  for (let i = 0; i < 30; i++) {
    await page.keyboard.press("Shift+Tab");
    if (await target.evaluate((el) => el === document.activeElement)) return;
  }
  throw new Error("Tab never reached target");
}

test("every page opens from the sidebar, which marks it as current", async ({ page }) => {
  await start(page);
  await expect(projectIssues(page, "Roadmap")).toHaveAttribute("aria-current", "page");

  await item(page, "Inbox").click();
  await expect(page.getByRole("listbox", { name: "Inbox" })).toBeFocused();
  await expect(current(page)).toHaveText("Inbox1");

  await item(page, "Views").click();
  await expect(page.getByRole("region", { name: "Views", exact: true })).toBeVisible();
  await expect(current(page)).toHaveText("Views");

  await item(page, "Pull requests").click();
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeVisible();
  await expect(current(page)).toHaveText("Pull requests");

  await expandMore(page);
  await item(page, "Releases").click();
  await expect(page.getByRole("region", { name: "Releases", exact: true })).toBeVisible();
  await expect(current(page)).toHaveText("Releases");

  await item(page, "Actions").click();
  await expect(page.getByRole("region", { name: "Actions", exact: true })).toBeVisible();
  await expect(current(page)).toHaveText("Actions");

  await (await openBrandMenu(page)).getByRole("menuitem", { name: /Sources/ }).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toHaveCount(1);
  await expect(page.getByText("Choose the repositories pard syncs.")).toBeVisible();

  await item(page, "All issues").click();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
  await expect(current(page)).toHaveText("All issues");
  // One frame: the pages bring no <main> of their own.
  await expect(page.locator("main")).toHaveCount(1);
});

test("the board and the detail are still the Project's issues, and G L goes back to the list", async ({ page }) => {
  await start(page);
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  await expect(projectIssues(page, "Roadmap")).toHaveAttribute("aria-current", "page");
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await expect(projectIssues(page, "Roadmap")).toHaveAttribute("aria-current", "page");
});

/** What the browser computes for `property: var(token)`, so a test names the token, not a value. */
async function computedFor(page: Page, property: string, token: string): Promise<string> {
  return page.evaluate(
    ([property, token]) => {
      const probe = document.createElement("div");
      probe.style.setProperty(property as string, `var(${token})`);
      document.body.append(probe);
      const value = getComputedStyle(probe).getPropertyValue(property as string);
      probe.remove();
      return value;
    },
    [property, token],
  );
}

test("the content is a card inset in the window, and the sidebar has no divider", async ({ page }) => {
  await start(page);
  const card = page.locator(".app-main");
  // The frame: the inset token on the right, the title and footer rows above and below.
  const inset = await computedFor(page, "margin-right", "--layout-panel-inset");
  expect(inset).toBe("12px");
  await expect(card).toHaveCSS("margin-right", inset);
  for (const side of ["top", "bottom", "left"]) await expect(card).toHaveCSS(`margin-${side}`, "0px");
  const box = await boxOf(card);
  expect(viewportOf(page).width - (box.x + box.width)).toBe(parseFloat(inset));
  expect(box.x).toBe((await boxOf(sidebar(page))).width);
  await expect(card).toHaveCSS("border-radius", await computedFor(page, "border-radius", "--radius-surface"));
  await expect(card).toHaveCSS("border-top-width", "1px");
  await expect(card).toHaveCSS("border-top-color", await tokenRgb(page, "--border-subtle"));
  await expect(card).toHaveCSS("background-color", await tokenRgb(page, "--bg-panel"));
  await expect(card).toHaveCSS("box-shadow", await computedFor(page, "box-shadow", "--shadow-raised"));
  // The token is not itself empty: the card is a raised layer.
  await expect(card).not.toHaveCSS("box-shadow", "none");
  // Buttons are layers too: the primary and secondary buttons each take their own shadow.
  for (const [kind, token] of [["primary", "--shadow-primary"], ["secondary", "--shadow-control"]] as const) {
    const shadow = await page.evaluate((kind) => {
      const button = document.createElement("button");
      button.className = `button ${kind}`;
      document.body.append(button);
      const value = getComputedStyle(button).boxShadow;
      button.remove();
      return value;
    }, kind);
    expect(shadow).toBe(await computedFor(page, "box-shadow", token));
    expect(shadow).not.toBe("none");
    expect(shadow).toContain("inset");
  }
  // The window shows behind the sidebar, with nothing between them.
  await expect(sidebar(page)).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await expect(sidebar(page)).toHaveCSS("border-right-width", "0px");
});

test("the page's title sits above the card, level with the brand", async ({ page }) => {
  await start(page);
  const row = page.locator(".app-title");
  const title = page.getByRole("heading", { level: 1 });
  const brand = sidebar(page).locator(".brand");
  const rowBox = await boxOf(row);
  const brandBox = await boxOf(brand);
  expect(rowBox.y).toBe(brandBox.y);
  expect(rowBox.height).toBe(brandBox.height);
  const card = await boxOf(page.locator(".app-main"));
  expect(card.y).toBe(rowBox.y + rowBox.height);
  const middle = async (locator: Locator) => {
    const box = await boxOf(locator);
    return box.y + box.height / 2;
  };
  expect(await middle(title)).toBe(await middle(brand.getByText("pard")));
  for (const property of ["font-size", "line-height", "font-weight"]) {
    const expected = await brand.evaluate((el, name) => getComputedStyle(el).getPropertyValue(name), property);
    await expect(title).toHaveCSS(property, expected);
  }

  await expandMore(page);
  for (const name of ["Inbox", "Views", "Pull requests", "Releases", "Actions", "All issues"]) {
    await item(page, name).click();
    // One h1: the page brings no title of its own.
    await expect(title).toHaveText([name]);
    await snap(page, `test-results/shell-${name.toLowerCase().replace(" ", "-")}.png`);
  }
  await (await openBrandMenu(page)).getByRole("menuitem", { name: /Sources/ }).click();
  await expect(title).toHaveText(["Sources"]);
  await snap(page, "test-results/shell-sources.png");
});

test("the hint bar is below the card, outside it, on the window", async ({ page }) => {
  await start(page);
  const bar = page.locator(".hint-bar");
  await expect(bar).toBeVisible();
  await expect(page.locator(".app-main .hint-bar")).toHaveCount(0);
  const card = await boxOf(page.locator(".app-main"));
  const box = await boxOf(bar);
  expect(box.y).toBe(card.y + card.height);
  expect(box.y + box.height).toBe(viewportOf(page).height);
  await expect(bar).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await expect(bar).toHaveCSS("border-top-width", "0px");
});

test("sidebar items are muted, the current one and a hovered one share one look", async ({ page }) => {
  await start(page);
  const inbox = item(page, "Inbox");
  const issues = projectIssues(page, "Roadmap");
  await expect(inbox).toHaveCSS("height", await computedFor(page, "height", "--size-sidebar-item"));
  await expect(inbox).toHaveCSS("border-radius", await computedFor(page, "border-radius", "--radius-row"));
  await expect(inbox).toHaveCSS("font-weight", await computedFor(page, "font-weight", "--type-ui-strong-weight"));
  // At rest the sidebar's own level, text/nav; hovered or current, text/primary on bg/active.
  await expect(inbox).toHaveCSS("color", await tokenRgb(page, "--text-nav"));
  await expect(issues).toHaveCSS("color", await tokenRgb(page, "--text-primary"));
  const active = await tokenRgb(page, "--bg-active");
  await expect(issues).toHaveCSS("background-color", active);

  await inbox.hover();
  await expect(inbox).toHaveCSS("background-color", active);
  await expect(inbox).toHaveCSS("color", await tokenRgb(page, "--text-primary"));
  await issues.hover();
  await expect(issues).toHaveCSS("color", await tokenRgb(page, "--text-primary"));
  await expect(issues).toHaveCSS("background-color", active);
});

test("a shortcut shows in the tooltip on focus, never inside a sidebar button", async ({ page }) => {
  await start(page);
  await expect(sidebar(page).locator("button kbd")).toHaveCount(0);

  await tabTo(page, item(page, "Inbox"));
  const tooltip = page.getByRole("tooltip");
  await expect(tooltip.locator("kbd.key")).toHaveText(["G", "N"]);
  await expect(item(page, "Inbox")).toHaveAccessibleDescription("Inbox G N");
  await page.keyboard.press("Escape");
  await expect(tooltip).toHaveCount(0);

  await tabTo(page, projectIssues(page, "Roadmap"));
  await expect(tooltip.locator("kbd.key")).toHaveText(["G", "I", "G", "L", "G", "B", "G", "T", "G", "D"]);
  // Inside the window, beside the sidebar.
  await settled(tooltip);
  const box = await tooltip.boundingBox();
  expect(box?.x).toBeGreaterThanOrEqual(200);

  await tabTo(page, item(page, "Commands"));
  await expect(tooltip.locator("kbd.key")).toHaveText([/^(Ctrl|⌘)$/, "K"]);
});

test("Commands opens the palette here, or on Issues from a page without one", async ({ page }) => {
  await start(page);
  await item(page, "Commands").click();
  const search = page.getByRole("combobox", { name: "Search commands" });
  await expect(search).toBeFocused();
  await page.keyboard.press("Escape");

  await expandMore(page);
  await item(page, "Releases").click();
  await item(page, "Commands").click();
  await expect(search).toBeFocused();
  await expect(projectIssues(page, "Roadmap")).toHaveAttribute("aria-current", "page");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

test("Ctrl+, opens the sources from any page", async ({ page }) => {
  await start(page);
  await expandMore(page);
  await item(page, "Actions").click();
  await page.keyboard.press("Control+Comma");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("Appearance is opened from the brand menu, and the keys go back to the list", async ({ page }) => {
  await start(page);
  await (await openBrandMenu(page)).getByRole("menuitem", { name: "Appearance" }).click();
  await expect(page.getByRole("dialog", { name: "Appearance" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

test("Documents is inside More, disabled, and says when it arrives", async ({ page }) => {
  await start(page);
  await expandMore(page);
  const documents = item(page, "Documents");
  await expect(documents).toHaveAttribute("aria-disabled", "true");
  await expect(documents).toContainText("Soon");
  await documents.click({ force: true });
  await expect(projectIssues(page, "Roadmap")).toHaveAttribute("aria-current", "page");
  await page.mouse.move(700, 300);
  await documents.hover();
  await expect(page.getByRole("tooltip")).toHaveText("Documents arrive in milestone 11");
});

test("the i says what is synced, turns danger on a failed read, and the card can be dismissed", async ({ page }) => {
  await start(page);
  const info = item(page, "Sync status");
  await expect(info).not.toHaveClass(/failed/);
  await info.hover();
  const popover = page.getByRole("tooltip");
  await expect(popover).toContainText("Syncing 1 repository and 1 project.");
  await expect(popover).toContainText("2 issues loaded.");
  await expect(popover).toContainText("Waiting for the first read.");
  await expect(popover).toContainText("0 ids changed since start.");
  await expect(page.locator(".notice-card")).toHaveCount(0);

  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: ["issues of kuxyy/pard: timeout"] });
  await expect(popover).toContainText("Last read: 1 REST request, 0 GraphQL points.");
  await expect(info).toHaveClass(/failed/);
  const card = page.locator(".notice-card");
  await expect(card).toContainText("1 read failed");
  await card.getByRole("button", { name: "Close failed reads" }).click();
  await expect(card).toHaveCount(0);

  // The same failure again stays quiet; a new one brings the card back.
  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: ["issues of kuxyy/pard: timeout"] });
  await expect(card).toHaveCount(0);
  await emit(page, "sync-status", {
    rest_requests: 2,
    graphql_points: 0,
    failures: ["issues of kuxyy/pard: timeout", "links of kuxyy/pard: not found"],
  });
  await expect(card).toContainText("2 reads failed");
});

test("the first read opens over the page without moving it, pins on click and closes on Esc", async ({ page }) => {
  await start(page);
  await expect(item(page, "Initial read")).toHaveCount(0);
  // With the detail open, to see that the popover's Esc leaves it alone.
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await emit(page, "initial-read-progress", {
    reads: [
      { what: "issues of kuxyy/pard", phase: "Done", pages: 2, pages_total: 2, items: 150 },
      { what: "links of kuxyy/pard", phase: "Reading", pages: 1, pages_total: 4, items: 100 },
    ],
  });
  const ring = item(page, "Initial read: 63%");
  const content = page.locator(".app-content");
  const before = await content.boundingBox();

  await ring.click();
  const popover = page.getByRole("dialog", { name: "Reading progress" });
  await expect(popover.getByRole("listitem")).toHaveCount(2);
  await expect(ring).toHaveAttribute("aria-expanded", "true");
  expect(await content.boundingBox()).toEqual(before);
  // Pinned: the pointer leaving does not close it.
  await page.mouse.move(700, 300);
  await expect(popover).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(popover).toHaveCount(0);
  await expect(ring).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator(".issue-detail")).toBeVisible();

  await ring.click();
  await page.locator(".issue-detail .detail-title").click();
  await expect(popover).toHaveCount(0);

  await emit(page, "initial-read-progress", { reads: [] });
  await expect(ring).toHaveCount(0);
});

test("a dialog of the page holds the sidebar; sign out stays reachable through the brand menu", async ({ page }) => {
  await start(page);
  await page.keyboard.press("c");
  await expect(page.locator(".new-issue")).toBeVisible();
  for (const name of ["Inbox", "Views", "All issues", "Commands"]) {
    await expect(item(page, name)).toBeDisabled();
  }
  await expect(item(page, "pard menu")).toBeEnabled();
});

test("the brand menu's Sync now asks the engine once", async ({ page }) => {
  await start(page);
  await (await openBrandMenu(page)).getByRole("menuitem", { name: /Sync now/ }).click();
  await expect.poll(async () => (await calls(page, "refresh_now")).length).toBe(1);
});

test("the first setup of the sources has the whole window, without the sidebar", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [] },
    available_sources: { repos: [] },
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await expect(sidebar(page)).toHaveCount(0);
  await answer(page, "available_sources", { repos: [] });
});

/** The edge a dark layer catches on top: an inset white line. A light theme has none on its floating layers. */
const LIGHT_EDGE = /rgba\(255, 255, 255, [\d.]+\) 0px 1px 0px 0px inset/;

for (const name of ["Pard Dark", "Pard Light"]) {
  const kind = THEMES.find((t) => t.name === name)?.kind;
  test(`${name}: the card, buttons, a menu and a tooltip are raised layers with their theme's edge`, async ({ page }) => {
    await start(page, { appearance: { theme: name, ui_font: null, mono_font: null, themes: [] } });
    const shadowOf = (locator: Locator) => locator.evaluate((el) => getComputedStyle(el).boxShadow);
    const layers: Record<string, string> = { card: await shadowOf(page.locator(".app-main")) };

    for (const kindOfButton of ["primary", "secondary"]) {
      layers[kindOfButton] = await page.evaluate((cls) => {
        const button = document.createElement("button");
        button.className = `button ${cls}`;
        document.body.append(button);
        const value = getComputedStyle(button).boxShadow;
        button.remove();
        return value;
      }, kindOfButton);
    }

    await item(page, "Inbox").hover();
    const tooltip = page.getByRole("tooltip");
    await settled(tooltip);
    layers.tooltip = await shadowOf(tooltip);
    await page.mouse.move(600, 400);
    await expect(tooltip).toHaveCount(0);

    await page.locator(".issue-row").first().click({ button: "right" });
    const menu = page.locator(".context-menu-list");
    await settled(menu);
    layers.menu = await shadowOf(menu);

    for (const [layer, value] of Object.entries(layers)) {
      expect(value, `${name} ${layer}`).not.toBe("none");
      if (kind === "dark") expect(value, `${name} ${layer} catches the light on top`).toMatch(LIGHT_EDGE);
      // Light floating layers are drop shadows only; their buttons keep an inset edge.
      else if (["card", "tooltip", "menu"].includes(layer)) expect(value, `${name} ${layer}`).not.toContain("inset");
      else expect(value, `${name} ${layer}`).toContain("inset");
    }
  });
}
