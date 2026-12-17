import { expect, test, type Locator, type Page } from "@playwright/test";
import {
  answer,
  calls,
  deferred,
  emit,
  EMPTY_SNAPSHOT,
  issueView,
  mockIpc,
  pardProjectView,
  refused,
  settle,
  snap,
  waiting,
} from "./tauri-mock.ts";
import { openSelect, pickOption } from "./select.ts";

// The screen that turns the pard projects' sync on (ADR-0013): the sidebar button, its dialog,
// and the editor of a project a sync removed.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const REPO = (full_name: string, isPrivate = true, archived = false) => ({ full_name, private: isPrivate, archived });
const AVAILABLE = {
  repos: [
    REPO("acme/api"),
    REPO("kuxyy/notes"),
    REPO("kuxyy/Zeta-private"),
    REPO("acme/open-source", false),
    REPO("acme/old-private", true, true),
  ],
};
const BACKEND = pardProjectView("pp_1", "Backend", ["acme/api"], "Rocket");

type Sync = { repo: string | null; status: Record<string, unknown> };
const OFF: Sync = { repo: null, status: { state: "off" } };
const WAITING: Sync = { repo: "kuxyy/pard-data", status: { state: "waiting" } };
const stepAt = (at: number | null): Sync => ({ repo: "kuxyy/pard-data", status: { state: "in_step", at } });
const FAILED: Sync = {
  repo: "kuxyy/pard-data",
  status: { state: "failed", reason: "GitHub refused to save your projects in kuxyy/pard-data: Changes must be made through a pull request." },
};

async function start(page: Page, sync: Sync, projects = [BACKEND], extra: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    viewer: "kuxyy",
    sources: { repos: ["acme/api"] },
    available_sources: AVAILABLE,
    set_sources: null,
    snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1)], pard_projects: projects, project_sync: sync },
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: projects, project_sync: sync },
    enable_project_sync: null,
    disable_project_sync: null,
    refresh_now: null,
    ...extra,
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
}

const button = (page: Page) => page.getByRole("button", { name: "Sync projects" });
const dialog = (page: Page) => page.getByRole("dialog", { name: "Projects on every computer" });
const turnOn = (page: Page) => dialog(page).getByRole("button", { name: /^Turn(ing)? on/ });
const enableCalls = async (page: Page) => (await calls(page, "enable_project_sync")).map((c) => c.args);
async function rect(where: Locator) {
  const box = await where.boundingBox();
  if (box === null) throw new Error("not on screen");
  return box;
}

/** The engine says the sync now stands as `sync`, as a `changed` for it does. */
async function engineSays(page: Page, sync: Sync, projects = [BACKEND]) {
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: projects, project_sync: sync });
  await emit(page, "changed", { entity: "ProjectSync", ids: ["project_sync"] });
}

test("the button is absent with no project and the sync off, and shows once there is a project or the sync is on", async ({ page }) => {
  await start(page, OFF, []);
  await expect(button(page)).toHaveCount(0);
});

test("the button shows with a project, and with the sync on and no project", async ({ page }) => {
  await start(page, OFF);
  await expect(button(page)).toBeVisible();
  await expect(button(page)).toHaveAttribute("data-mood", "off");
});

test("the button shows with the sync on and no project", async ({ page }) => {
  await start(page, WAITING, []);
  await expect(button(page)).toBeVisible();
});

test("its icon and tooltip say how the sync stands, in every state", async ({ page }) => {
  await start(page, OFF);
  const tip = async () => {
    await button(page).hover();
    return page.getByRole("tooltip");
  };
  await expect(await tip()).toHaveText("Projects stay on this computer");
  await engineSays(page, WAITING);
  await expect(button(page)).toHaveAttribute("data-mood", "on");
  await expect(await tip()).toHaveText("Waiting for the first read of kuxyy/pard-data");
  await engineSays(page, stepAt(Date.now()));
  await expect(await tip()).toHaveText("Projects saved in kuxyy/pard-data");
  await engineSays(page, FAILED);
  await expect(button(page)).toHaveAttribute("data-mood", "problem");
  await expect(button(page)).toHaveClass(/failed/);
  await expect(await tip()).toContainText("GitHub refused to save your projects");
  // The 20 px of the "+" beside it.
  const box = await rect(button(page));
  expect(box.width).toBe(20);
  expect(box.height).toBe(20);
});

test("it opens by mouse, by keyboard and from the palette, and Esc gives the focus back", async ({ page }) => {
  await start(page, OFF);
  await button(page).click();
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(button(page)).toBeFocused();

  await button(page).focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(button(page)).toBeFocused();

  await page.keyboard.press("Control+k");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox").fill("sync projects");
  await expect(palette.getByRole("option", { name: /Sync projects across computers/ })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  // Focus goes somewhere the keys work again.
  await page.keyboard.press("Control+k");
  await expect(palette).toBeVisible();
});

test("off, it explains itself and offers two choices, the new repository first", async ({ page }) => {
  await start(page, OFF);
  await button(page).click();
  const d = dialog(page);
  await expect(d.getByText("pard saves them in a private repository on your GitHub.")).toBeVisible();
  await expect(d.getByText("invite people to that repository")).toBeVisible();
  const create = d.getByRole("radio", { name: "Create a private repository" });
  await expect(create).toBeChecked();
  await expect(create).toBeFocused();
  await expect(d.getByText("kuxyy/pard-data")).toBeVisible();
  await expect(d.getByRole("radio", { name: "Use one of mine" })).not.toBeChecked();
  await expect(turnOn(page)).toBeEnabled();
});

test("Turn on creates the repository, shows busy once, and the dialog shows the on state at once", async ({ page }) => {
  await start(page, OFF, [BACKEND], { enable_project_sync: deferred("enable") });
  await button(page).click();
  await turnOn(page).click();
  await expect(dialog(page).getByRole("button", { name: "Turning on…" })).toHaveAttribute("aria-busy", "true");
  expect(await enableCalls(page)).toEqual([{ target: { kind: "create" } }]);
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND], project_sync: WAITING });
  await settle(page, "enable", null);
  const d = dialog(page);
  await expect(d.getByRole("link", { name: "kuxyy/pard-data" })).toBeVisible();
  await expect(d.getByText("Waiting for the first read")).toBeVisible();
  await expect(d.getByRole("button", { name: "Turn off" })).toBeVisible();
  await expect(d.getByRole("button", { name: "Close" })).toBeFocused();
  await expect(d).toBeVisible();
  await expect(button(page)).toHaveAttribute("data-mood", "on");
});

test("double Enter sends one command", async ({ page }) => {
  await start(page, OFF, [BACKEND], { enable_project_sync: deferred("enable") });
  await button(page).click();
  await expect(dialog(page).getByRole("radio", { name: "Create a private repository" })).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("button", { name: "Turning on…" })).toBeVisible();
  expect(await waiting(page, "enable")).toBe(1);
  expect(await enableCalls(page)).toHaveLength(1);
  await dialog(page).getByRole("button", { name: "Turning on…" }).click({ force: true });
  expect(await enableCalls(page)).toHaveLength(1);
});

test("Use one of mine offers only private repositories that are not archived, and sends the pick", async ({ page }) => {
  await start(page, OFF);
  await button(page).click();
  const d = dialog(page);
  await d.getByRole("radio", { name: "Use one of mine" }).check();
  const select = d.getByRole("combobox", { name: "Private repository" });
  await expect(turnOn(page)).toBeDisabled();
  const list = await openSelect(select);
  await expect(list.getByRole("option")).toHaveText(["Choose a repository", "acme/api", "kuxyy/notes", "kuxyy/Zeta-private"]);
  await list.getByRole("option", { name: "kuxyy/notes", exact: true }).click();
  await expect(select).toHaveAttribute("data-value", "kuxyy/notes");
  await turnOn(page).click();
  expect(await enableCalls(page)).toEqual([{ target: { kind: "existing", repo: "kuxyy/notes" } }]);
});

test("a long list gets a search that ignores case", async ({ page }) => {
  const many = { repos: Array.from({ length: 12 }, (_, i) => REPO(`kuxyy/Repo-${i}`)) };
  await start(page, OFF, [BACKEND], { available_sources: many });
  await button(page).click();
  await dialog(page).getByRole("radio", { name: "Use one of mine" }).check();
  await dialog(page).getByRole("searchbox", { name: "Search repositories" }).fill("REPO-7");
  const list = await openSelect(dialog(page).getByRole("combobox", { name: "Private repository" }));
  await expect(list.getByRole("option")).toHaveText(["Choose a repository", "kuxyy/Repo-7"]);
});

test("every refusal shows in its place, and what was picked stays", async ({ page }) => {
  await start(page, OFF);
  await button(page).click();
  const d = dialog(page);
  await d.getByRole("radio", { name: "Use one of mine" }).check();
  const select = d.getByRole("combobox", { name: "Private repository" });
  await pickOption(select, "kuxyy/notes");
  const cases: [string, string, "pick" | "foot"][] = [
    ["public-repository", "pard keeps projects only in a private repository.", "pick"],
    ["not-writable", "You cannot write to kuxyy/notes.", "pick"],
    ["not-found", "kuxyy/notes was not found.", "pick"],
    ["github", "GitHub did not answer.", "foot"],
    ["storage", "The projects could not be read.", "foot"],
  ];
  for (const [code, message, place] of cases) {
    await answer(page, "enable_project_sync", refused(code, message));
    await turnOn(page).click();
    const shown = d.getByRole("alert").filter({ hasText: message });
    await expect(shown).toBeVisible();
    // Under the Select for the three about the repository; below the choices for the others.
    const box = await rect(shown);
    const selectBox = await rect(select);
    const foot = await rect(d.locator(".editor-actions"));
    if (place === "pick") {
      expect(box.y).toBeGreaterThan(selectBox.y);
      expect(box.y).toBeLessThan(foot.y);
      await expect(d.locator(".project-sync-choice").nth(1).getByText(message)).toBeVisible();
    } else {
      await expect(d.locator(".project-sync-choice").getByText(message)).toHaveCount(0);
      expect(box.y).toBeLessThan(foot.y);
    }
    await expect(d).toBeVisible();
    await expect(d.getByRole("radio", { name: "Use one of mine" })).toBeChecked();
    await expect(select).toHaveAttribute("data-value", "kuxyy/notes");
    await expect(turnOn(page)).toBeEnabled();
  }
  expect((await enableCalls(page)).length).toBe(cases.length);
});

test("a refusal of the new repository shows under that choice, and changing the pick clears it", async ({ page }) => {
  await start(page, OFF, [BACKEND], {
    enable_project_sync: refused("public-repository", "pard keeps projects only in a private repository."),
  });
  await button(page).click();
  await turnOn(page).click();
  const first = dialog(page).locator(".project-sync-choice").first();
  await expect(first.getByText("pard keeps projects only in a private repository.")).toBeVisible();
  await dialog(page).getByRole("radio", { name: "Use one of mine" }).check();
  await expect(dialog(page).getByText("pard keeps projects only in a private repository.")).toHaveCount(0);
});

test("on, the age is of the last check, read again when it opens and each minute after", async ({ page }) => {
  await page.clock.install();
  const now = await page.evaluate(() => Date.now());
  // What the store holds is three hours old: the engine announces no check that changed nothing.
  await start(page, stepAt(now - 3 * 3_600_000), [BACKEND], {
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND], project_sync: stepAt(now - 120_000) },
  });
  await button(page).click();
  await expect(dialog(page).getByText("Up to date, checked 2 minutes ago")).toBeVisible();
  await page.clock.runFor(61_000);
  await expect(dialog(page).getByText("Up to date, checked 3 minutes ago")).toBeVisible();
});

test("on, Tab reaches the repository's link and comes round to it", async ({ page }) => {
  await start(page, stepAt(Date.now()));
  await button(page).click();
  await expect(dialog(page).getByRole("button", { name: "Close" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("link", { name: "kuxyy/pard-data" })).toBeFocused();
});

test("on, it names the repository as a link, says when it last checked and offers Turn off", async ({ page }) => {
  await start(page, stepAt(Date.now() - 2 * 60_000));
  await button(page).click();
  const d = dialog(page);
  await expect(d.getByText(/^Saved in/)).toBeVisible();
  // The theme's link color, not the browser's own blue.
  const colors = await d.getByRole("link", { name: "kuxyy/pard-data" }).evaluate((el) => {
    const swatch = document.createElement("i");
    swatch.style.color = "var(--text-link)";
    el.after(swatch);
    const theme = getComputedStyle(swatch).color;
    swatch.remove();
    return [getComputedStyle(el).color, theme];
  });
  expect(colors[0]).toBe(colors[1]);
  await expect(d.getByText(/Up to date, checked 2 minutes ago/)).toBeVisible();
  await expect(d.getByText("Turning it off keeps the projects here and the file on GitHub.")).toBeVisible();
  await d.getByRole("link", { name: "kuxyy/pard-data" }).click();
  expect((await calls(page, "open_on_github")).map((c) => c.args)).toEqual([{ url: "https://github.com/kuxyy/pard-data" }]);
});

test("a problem shows in danger with Try again, which does what Sync now does", async ({ page }) => {
  await start(page, FAILED);
  await button(page).click();
  const d = dialog(page);
  const line = d.getByText("GitHub refused to save your projects in kuxyy/pard-data");
  await expect(line).toBeVisible();
  await expect(line).toHaveClass(/problem/);
  await d.getByRole("button", { name: "Try again" }).click();
  await expect.poll(async () => (await calls(page, "refresh_now")).length).toBeGreaterThan(0);
});

test("the dialog follows the engine live while it is open", async ({ page }) => {
  await start(page, WAITING);
  await button(page).click();
  const d = dialog(page);
  await expect(d.getByText("Waiting for the first read")).toBeVisible();
  await engineSays(page, stepAt(Date.now()));
  await expect(d.getByText(/Up to date, checked/)).toBeVisible();
  await engineSays(page, FAILED);
  await expect(d.getByRole("button", { name: "Try again" })).toBeVisible();
  await expect(button(page)).toHaveAttribute("data-mood", "problem");
});

test("Turn off asks nothing and the dialog goes back to the off state", async ({ page }) => {
  await start(page, stepAt(Date.now()));
  await button(page).click();
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND], project_sync: OFF });
  await dialog(page).getByRole("button", { name: "Turn off" }).click();
  expect(await calls(page, "disable_project_sync")).toHaveLength(1);
  await expect(dialog(page).getByRole("button", { name: /^Turn on/ })).toBeVisible();
  await expect(button(page)).toHaveAttribute("data-mood", "off");
});

test("a sync turned off elsewhere changes the open dialog and never locks the app", async ({ page }) => {
  await start(page, stepAt(Date.now()));
  await button(page).click();
  await engineSays(page, OFF);
  await expect(dialog(page).getByRole("button", { name: /^Turn on/ })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.locator(".sidebar").getByRole("button", { name: "Sources", exact: true })).toBeEnabled();
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("dialog", { name: "Command palette" })).toBeVisible();
});

test("Tab stays inside the dialog and the sidebar is held while it is open", async ({ page }) => {
  await start(page, OFF);
  await button(page).click();
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press("Tab");
    expect(await page.evaluate(() => document.activeElement?.closest("[role=dialog]") !== null)).toBe(true);
  }
  await expect(page.locator(".sidebar").getByRole("button", { name: "Sources", exact: true })).toBeDisabled();
});

test("nothing overlaps at the narrowest window", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 600 });
  await start(page, FAILED);
  await button(page).click();
  const box = await rect(dialog(page));
  expect(box.x >= 0 && box.x + box.width <= 800 && box.y >= 0 && box.y + box.height <= 600).toBe(true);
  const retry = await rect(dialog(page).getByRole("button", { name: "Try again" }));
  const line = await rect(dialog(page).locator(".project-sync-state > p"));
  expect(retry.x).toBeGreaterThanOrEqual(line.x + line.width - 1);
  await expect(dialog(page).getByRole("button", { name: "Turn off" })).toBeInViewport();
  const heading = await rect(page.locator(".sidebar-heading-row"));
  const sync = await rect(button(page));
  const plus = await rect(page.getByRole("button", { name: "New project" }).first());
  expect(sync.x + sync.width).toBeLessThanOrEqual(plus.x);
  expect(plus.x + plus.width).toBeLessThanOrEqual(heading.x + heading.width);
});

// ---- the editor of a project a sync removed ----

test("a project removed by a sync under an open editor says so, and Save as a new project keeps what was typed", async ({ page }) => {
  await start(page, OFF, [BACKEND], { save_pard_project: refused("not-found", "No project pp_1.") });
  await page.locator(".sidebar").getByRole("button", { name: "Backend" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit" }).click();
  const editor = page.getByRole("dialog", { name: "Edit project" });
  await editor.getByRole("textbox", { name: "Name" }).fill("Backend, kept");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor.getByText("This project was deleted on another computer.")).toBeVisible();
  await expect(editor.getByText("No project pp_1.")).toHaveCount(0);
  await expect(editor.getByRole("textbox", { name: "Name" })).toHaveValue("Backend, kept");
  // Saved as a new project: the same draft, without the id.
  await answer(page, "save_pard_project", "pp_new");
  await editor.getByRole("button", { name: "Save as a new project" }).click();
  await expect(editor).toHaveCount(0);
  const sent = (await calls(page, "save_pard_project")).map((c) => c.args as { draft: { id: string | null; name: string } });
  expect(sent[0]?.draft.id).toBe("pp_1");
  expect(sent[1]?.draft.id).toBeNull();
  expect(sent[1]?.draft.name).toBe("Backend, kept");
});

test("the other way: leaving the editor of a removed project loses nothing that was not asked", async ({ page }) => {
  await start(page, OFF, [BACKEND], { save_pard_project: refused("not-found", "No project pp_1.") });
  await page.locator(".sidebar").getByRole("button", { name: "Backend" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit" }).click();
  const editor = page.getByRole("dialog", { name: "Edit project" });
  await editor.getByRole("textbox", { name: "Name" }).fill("Renamed");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor.getByRole("button", { name: "Save as a new project" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor.getByText("Discard your changes?")).toBeVisible();
  await editor.getByRole("button", { name: "Discard" }).click();
  await expect(editor).toHaveCount(0);
  expect((await calls(page, "save_pard_project")).length).toBe(1);
});

test("a new project never offers Save as a new project, and another refusal keeps the engine's words", async ({ page }) => {
  await start(page, OFF, [BACKEND], { save_pard_project: refused("storage", "Disk full.") });
  await page.locator(".sidebar").getByRole("button", { name: "Backend" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit" }).click();
  const editor = page.getByRole("dialog", { name: "Edit project" });
  await editor.getByRole("textbox", { name: "Name" }).fill("Renamed");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor.getByText("Disk full.")).toBeVisible();
  await expect(editor.getByRole("button", { name: "Save as a new project" })).toHaveCount(0);
});

// ---- review screenshots ----

async function settledShot(page: Page, path: string) {
  await page.mouse.move(1190, 790);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.evaluate(() => Promise.all(document.getAnimations().map((a) => a.finished.catch(() => undefined))).then(() => undefined));
  await snap(page, path);
}

test.describe("review screenshots", () => {
  test.use({ deviceScaleFactor: 2 });
  for (const theme of ["Pard Dark", "Pard Light"]) {
    const slug = theme === "Pard Dark" ? "dark" : "light";
    const appearance = { appearance: { theme, ui_font: null, mono_font: null, themes: [] } };
    test(`the sidebar heading in its three states, and the dialog, in ${theme}`, async ({ page }) => {
      const many = [BACKEND, pardProjectView("pp_2", "Web", ["acme/api"], "Globe")];
      await start(page, OFF, many, appearance);
      const heading = page.locator(".sidebar-projects");
      await settledShot(page, `test-results/sync-sidebar-off-${slug}.png`);
      await engineSays(page, stepAt(Date.now() - 120_000), many);
      await expect(button(page)).toHaveAttribute("data-mood", "on");
      await settledShot(page, `test-results/sync-sidebar-on-${slug}.png`);
      await engineSays(page, FAILED, many);
      await expect(button(page)).toHaveAttribute("data-mood", "problem");
      await settledShot(page, `test-results/sync-sidebar-problem-${slug}.png`);
      await expect(heading).toBeVisible();

      await engineSays(page, OFF, many);
      await button(page).click();
      await expect(dialog(page).getByRole("radio", { name: "Create a private repository" })).toBeFocused();
      await settledShot(page, `test-results/sync-dialog-off-${slug}.png`);
      await page.keyboard.press("Escape");
      await engineSays(page, stepAt(Date.now() - 120_000), many);
      await button(page).click();
      await expect(dialog(page).getByText(/Up to date/)).toBeVisible();
      await settledShot(page, `test-results/sync-dialog-on-${slug}.png`);
      await page.keyboard.press("Escape");
      await engineSays(page, FAILED, many);
      await button(page).click();
      await expect(dialog(page).getByRole("button", { name: "Try again" })).toBeVisible();
      await settledShot(page, `test-results/sync-dialog-problem-${slug}.png`);
    });
  }
});
