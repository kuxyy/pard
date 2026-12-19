import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, inboxView, mockIpc, pardProjectView, PARD_PLANNING, todoView } from "./tauri-mock.ts";

// The sidebar's hover (docs/design.md › Sidebar item, Motion; 2026-12-17, owner): whatever the
// pointer is on paints exactly what the current page paints, eased in and out, and everything at
// rest sits in one quiet tone.

async function start(page: Page, theme: string) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    appearance: { theme, ui_font: null, mono_font: null, themes: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [todoView(1, "First issue"), todoView(2, "Second issue")],
      planning: [PARD_PLANNING],
      pard_projects: [pardProjectView("pp_roadmap", "Roadmap", ["kuxyy/pard"])],
      inbox: [inboxView("201", "Review the sidebar", "2026-12-09T10:00:00Z")],
    },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await expect(page.locator('.sidebar [aria-current="page"]')).toBeVisible();
  await page.mouse.move(700, 300);
}

/** What the browser computes for `property: var(token)`, e.g. the duration a token stands for. */
const computedToken = (page: Page, property: string, token: string) =>
  page.evaluate(
    ([prop, name]) => {
      const probe = document.createElement("span");
      probe.style.setProperty(prop as string, `var(${name})`);
      document.body.append(probe);
      const value = getComputedStyle(probe).getPropertyValue(prop as string);
      probe.remove();
      return value;
    },
    [property, token],
  );

const paint = (target: ReturnType<Page["locator"]>) =>
  target.evaluate((el) => {
    const style = getComputedStyle(el);
    return { background: style.backgroundColor, color: style.color };
  });

const interactive = (page: Page) => page.locator(".sidebar button:not(:disabled):not(.soon)");

for (const theme of ["Pard Dark", "Pard Light", "Pard Ember", "Pard Tide", "Ayu Dark", "Gruvbox Light"]) {
  test(`${theme}: every interactive thing in the sidebar hovers like the current page`, async ({ page }) => {
    await start(page, theme);
    const current = await paint(page.locator('.sidebar [aria-current="page"]'));
    const buttons = interactive(page);
    const count = await buttons.count();
    // Header actions, primary, Workspace, Projects, heading actions and sync info.
    expect(count).toBeGreaterThanOrEqual(10);
    for (let at = 0; at < count; at++) {
      const target = buttons.nth(at);
      await target.hover();
      await target.evaluate((el) => Promise.all(el.getAnimations().map((motion) => motion.finished)));
      expect.soft(await paint(target), `${await target.getAttribute("aria-label") ?? await target.innerText()} hovered`).toEqual(current);
    }
  });
}

for (const theme of ["Pard Dark", "Pard Light"]) {
  test(`${theme}: hover eases over the motion tokens, and not at all with reduced motion`, async ({ page }) => {
    await start(page, theme);
    const inbox = page.locator(".sidebar").getByRole("button", { name: "Inbox" });
    const nav = (target: typeof inbox) =>
      target.evaluate((el) => ({ duration: getComputedStyle(el).transitionDuration, property: getComputedStyle(el).transitionProperty }));
    const out = await nav(inbox);
    expect(out.property).toBe("background-color, color");
    const [slow, quick] = [await computedToken(page, "transition-duration", "--duration-nav-out"), await computedToken(page, "transition-duration", "--duration-nav-in")];
    expect(parseFloat(slow)).toBeGreaterThan(parseFloat(quick));
    expect(parseFloat(quick)).toBeGreaterThan(0);
    const durations = async (target: typeof inbox) => [...new Set((await nav(target)).duration.split(", "))];
    expect(await durations(inbox)).toEqual([slow]);
    await inbox.hover();
    expect(await durations(inbox)).toEqual([quick]);

    // Halfway through the transition the color is neither the resting nor the hovered one.
    await page.mouse.move(700, 300);
    await inbox.evaluate((el) => Promise.all(el.getAnimations().map((motion) => motion.finished)));
    const resting = (await paint(inbox)).background;
    await inbox.hover();
    const midway = await inbox.evaluate((el) => {
      const motion = el.getAnimations().find((m) => (m as CSSTransition).transitionProperty === "background-color");
      if (motion === undefined) throw new Error("no background transition started");
      motion.pause();
      motion.currentTime = 70;
      return getComputedStyle(el).backgroundColor;
    });
    await inbox.evaluate((el) => el.getAnimations().forEach((motion) => motion.finish()));
    const end = (await paint(inbox)).background;
    expect(midway).not.toBe(resting);
    expect(midway).not.toBe(end);

    await page.emulateMedia({ reducedMotion: "reduce" });
    for (const target of [inbox, page.locator(".sidebar .icon-button").first()]) {
      expect(await durations(target)).toEqual(["0s"]);
      await page.mouse.move(700, 300);
      await target.hover();
      expect(await durations(target)).toEqual(["0s"]);
    }
  });

  test(`${theme}: everything at rest in the sidebar shares one quiet tone`, async ({ page }) => {
    await start(page, theme);
    await page.locator('.sidebar [data-entry="workspace-more"]').click();
    await page.mouse.move(700, 300);
    await page.evaluate(() => Promise.all(document.getAnimations().map((motion) => motion.finished)));
    const rest = await page.evaluate(() => {
      const colorOf = (el: Element) => getComputedStyle(el).color;
      const items = [...document.querySelectorAll(".sidebar .sidebar-item:not([aria-current])")]
        .filter((el) => !el.matches(":disabled, .soon"))
        .map((el) => ({ what: el.textContent ?? "", color: colorOf(el) }));
      const others = [...document.querySelectorAll(".sidebar .sidebar-heading, .sidebar .sidebar-count, .sidebar .icon-button:not(.failed)")].map((el) => ({
        what: el.getAttribute("aria-label") ?? el.textContent ?? "",
        color: colorOf(el),
      }));
      const soon = [...document.querySelectorAll(".sidebar .sidebar-item.soon > :not(.sidebar-soon)")].map((el) => getComputedStyle(el).opacity);
      return { items, others, soon, nav: (() => { const p = document.createElement("span"); p.style.color = "var(--text-nav)"; document.body.append(p); const c = colorOf(p); p.remove(); return c; })() };
    });
    expect(rest.items.length).toBeGreaterThanOrEqual(8);
    for (const entry of [...rest.items, ...rest.others]) expect.soft(entry.color, entry.what).toBe(rest.nav);
    // A "Soon" item stays dimmer than the rest.
    expect(rest.soon.length).toBeGreaterThan(0);
    for (const opacity of rest.soon) expect(Number(opacity)).toBeLessThan(1);
  });
}
