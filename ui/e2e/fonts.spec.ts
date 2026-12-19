import { expect, test, type CDPSession, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, mockIpc } from "./tauri-mock.ts";
import { settled } from "./motion.ts";
import { openSelect } from "./select.ts";
import { MONO_PLACES, probeFonts } from "./font-probe.ts";
import { APP_INFO, AVAILABLE, REPO, SIGNED_IN, SNAPSHOT } from "./fonts-fixture.ts";

// No fallback fonts anywhere (docs/design.md › Typography). On every screen, each element that
// paints text is asked, through the Chrome DevTools Protocol, which font actually drew it. Only
// the two bundled faces may appear, and the monospace one only inside the code and git utilities.
// What a computed `font-family` says is not enough: a control that does not inherit, a name that
// matches no loaded face, or an element in a portal all end in a default face (Arial, DejaVu, ...)
// that a stylesheet audit never sees.

// Chromium reports a web font by the family name inside the file (`Inter`), not the CSS name
// fontsource registers (`Inter Variable`), and says whether it came from an @font-face.
const UI = "Inter";
const MONO = "Geist Mono";
interface Probe {
  selector: string;
  text: string;
  mono: boolean;
  emoji: number;
}

interface Leak {
  selector: string;
  text: string;
  font: string;
  why: string;
}

/**
 * Every visible element that paints text of its own, described and returned in the same
 * synchronous step, so the elements and their descriptions can never come from two different
 * renders of the page. The elements stay in the page as references (no attribute is written, so a
 * re-render cannot drop a tag); the description of element `i` is `info[i]`.
 */
function collect(monoPlaces: string): { els: Element[]; info: Probe[] } {
  const els: Element[] = [];
  const info: Probe[] = [];
  const describe = (el: Element) => {
    const parts: string[] = [];
    for (let cur: Element | null = el; cur && cur !== document.body && parts.length < 4; cur = cur.parentElement) {
      const cls = [...cur.classList].slice(0, 2).map((c) => `.${c}`).join("");
      const role = cur.getAttribute("role");
      parts.unshift(`${cur.tagName.toLowerCase()}${cls}${role ? `[role=${role}]` : ""}`);
    }
    return parts.join(" > ");
  };
  for (const el of document.body.querySelectorAll("*")) {
    if (["SCRIPT", "STYLE", "NOSCRIPT"].includes(el.tagName)) continue;
    const own = [...el.childNodes]
      .filter((n) => n.nodeType === Node.TEXT_NODE)
      .map((n) => n.textContent ?? "")
      .join("")
      .trim();
    const field = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;
    const fieldText = field ? (el.value || el.placeholder || "").trim() : "";
    const text = own || fieldText;
    if (text === "") continue;
    if (el.getClientRects().length === 0) continue;
    if (getComputedStyle(el).visibility === "hidden") continue;
    const emoji = [...text.matchAll(new RegExp("\\p{Extended_Pictographic}", "gu"))].length;
    els.push(el);
    info.push({ selector: describe(el), text: text.slice(0, 40), mono: el.closest(monoPlaces) !== null || el.querySelector(monoPlaces) !== null, emoji });
  }
  return { els, info };
}

/** Every text-painting element of the page, with the faces Chromium used for it. */
async function leaks(cdp: CDPSession): Promise<Leak[]> {
  // One evaluation yields the elements and their descriptions together.
  const { result } = await cdp.send("Runtime.evaluate", { expression: `(${collect})(${JSON.stringify(MONO_PLACES)})` });
  const props = async (objectId: string) => (await cdp.send("Runtime.getProperties", { objectId, ownProperties: true })).result;
  const top = await props(result.objectId as string);
  const idOf = (name: string) => top.find((p) => p.name === name)?.value?.objectId as string;
  const probes = (await cdp.send("Runtime.callFunctionOn", { objectId: idOf("info"), functionDeclaration: "function () { return this; }", returnByValue: true })).result.value as Probe[];
  const elements = (await props(idOf("els"))).filter((p) => /^\d+$/.test(p.name));
  expect(elements, "every described element is a reference").toHaveLength(probes.length);
  await cdp.send("DOM.getDocument", { depth: 0 });
  const found: Leak[] = [];
  await Promise.all(
    elements.map(async (el) => {
      const probe = probes[Number(el.name)] as Probe;
      // An element that left the page since the evaluation paints nothing.
      const gone = (e: Error) => (/Could not find node|No node|not found/i.test(e.message) ? undefined : Promise.reject(e));
      const node = await cdp.send("DOM.requestNode", { objectId: el.value?.objectId as string }).catch(gone);
      if (!node) return;
      const asked = await cdp.send("CSS.getPlatformFontsForNode", { nodeId: node.nodeId }).catch((e: Error) => gone(e) ?? { fonts: [] });
      for (const font of asked.fonts) {
        const name = font.familyName;
        const tag = { selector: probe.selector, text: probe.text, font: `${name}${font.isCustomFont ? " (web font)" : " (system font)"}, ${font.glyphCount} glyphs` };
        if (name === UI && font.isCustomFont) continue;
        if (name === MONO && font.isCustomFont) {
          if (!probe.mono) found.push({ ...tag, why: `${MONO} outside the code and git utilities` });
          continue;
        }
        // An emoji has no glyph in either face: the system's emoji font draws it, and only it.
        if (probe.emoji > 0 && font.glyphCount <= probe.emoji) continue;
        found.push({ ...tag, why: `a fallback face painted this text` });
      }
    }),
  );
  return found;
}

/** `E2E_SCREENSHOTS=1` keeps a picture of the screen in ui/test-results/. */
async function shot(page: Page, name: string) {
  if (!process.env.E2E_SCREENSHOTS) return;
  await page.screenshot({ path: test.info().outputPath(`${name}.png`), animations: "disabled" });
}

/**
 * Fails with one line per leak: where it is, what it says and which face painted it. The probe
 * that works in every engine runs everywhere; Chromium also answers through the DevTools Protocol,
 * which names the face that actually painted (WebKit, the engine of the Tauri window on Linux,
 * has no such API).
 */
async function expectOnlyOurFaces(page: Page) {
  await page.evaluate(() => document.fonts.ready);
  const report = (await probeFonts(page)).map((f) => `${f.selector}  "${f.text}"  ${f.why}`);
  if (page.context().browser()?.browserType().name() === "chromium") {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("DOM.enable");
    await cdp.send("CSS.enable");
    const found = await leaks(cdp);
    await cdp.detach();
    report.push(...found.map((l) => `${l.selector}  "${l.text}"  painted with ${l.font}: ${l.why}`));
  }
  expect(report, `\n${report.join("\n")}\n`).toEqual([]);
}

async function signedIn(page: Page) {
  await mockIpc(page, SIGNED_IN);
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
}

const go = async (page: Page, key: string) => {
  await page.keyboard.press("g");
  await page.keyboard.press(key);
};

test("sign-in", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: false,
    sign_in: { user_code: "WDJB-MJHT", verification_uri: "https://github.com/login/device", copied: true },
    sources: { repos: [] },
    available_sources: AVAILABLE,
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Sign in with GitHub" }).click();
  await expect(page.getByRole("region", { name: "Device code" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("inbox", async ({ page }) => {
  await signedIn(page);
  await go(page, "n");
  await expect(page.getByRole("listbox", { name: "Inbox" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("issue list and board", async ({ page }) => {
  await signedIn(page);
  await expectOnlyOurFaces(page);
  await go(page, "b");
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("issue detail with comments", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("Enter");
  const comments = page.getByRole("region", { name: "Comments" });
  await expect(comments).toBeVisible();
  await expect(comments.locator("pre code")).toContainText("cargo test");
  await expectOnlyOurFaces(page);
});

test("pull requests list, and the detail's Overview and Files tabs with the hint bar", async ({ page }) => {
  await signedIn(page);
  await go(page, "p");
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeFocused();
  await expectOnlyOurFaces(page);
  await page.keyboard.press("Enter");
  const detail = page.getByRole("region", { name: "Pull request kuxyy/pard#41" });
  await expect(detail).toBeVisible();
  await expect(page.locator(".hint-bar .hint")).toHaveText(["R comment", "E edit", "V review", "M merge", "Esc back"]);
  await expectOnlyOurFaces(page);
  await shot(page, "pr-overview-hint-bar");
  await detail.getByRole("tab", { name: /Files/ }).click();
  await expect(detail.getByRole("region", { name: "Files" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

async function openPr(page: Page) {
  await signedIn(page);
  await go(page, "p");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Pull request kuxyy/pard#41" })).toBeVisible();
}

test("a comment box with text in it", async ({ page }) => {
  await openPr(page);
  await page.keyboard.press("r");
  await page.getByRole("textbox", { name: "Comment" }).fill("Ship it");
  await expectOnlyOurFaces(page);
});

test("the review box", async ({ page }) => {
  await openPr(page);
  await page.keyboard.press("v");
  await expect(page.locator(".hint-bar .hint").first()).toContainText("approve");
  await expectOnlyOurFaces(page);
});

test("the issue editor", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("Enter");
  await page.keyboard.press("e");
  await expect(page.getByRole("textbox", { name: "Title" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("a project dialog", async ({ page }) => {
  await signedIn(page);
  await page.locator(".sidebar-quiet").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("releases", async ({ page }) => {
  await signedIn(page);
  await go(page, "r");
  await expect(page.getByRole("region", { name: "Releases" })).toBeVisible();
  await expectOnlyOurFaces(page);
  await shot(page, "releases");
  await page.keyboard.press("m");
  await expect(page.getByRole("heading", { name: "New release draft" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("actions", async ({ page }) => {
  await signedIn(page);
  await go(page, "a");
  await expect(page.getByRole("listbox", { name: "Runs" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("sources", async ({ page }) => {
  await signedIn(page);
  await go(page, "s");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("the Save tooltip of Sources, with its Enter key", async ({ page }) => {
  await signedIn(page);
  await go(page, "s");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeVisible();
  await page.getByRole("button", { name: "Save" }).hover();
  await expect(page.getByRole("tooltip")).toBeVisible();
  await settled(page.getByRole("tooltip"));
  await expectOnlyOurFaces(page);
  await shot(page, "sources-save-tooltip");
});

test("appearance, its font select and its theme list", async ({ page }) => {
  await signedIn(page);
  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: "Appearance" }).click();
  const modal = page.getByRole("dialog", { name: "Appearance", exact: true });
  await expect(modal).toBeVisible();
  await expectOnlyOurFaces(page);
  await openSelect(modal.getByLabel("UI font", { exact: true }));
  await expectOnlyOurFaces(page);
  await page.keyboard.press("Escape");
  await modal.locator(".appearance-theme-select").first().click();
  await expectOnlyOurFaces(page);
});

test("the command palette", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("combobox", { name: "Search commands" })).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("a dialog and an open select menu", async ({ page }) => {
  await signedIn(page);
  await page.keyboard.press("c");
  const form = page.getByRole("dialog", { name: "New issue" });
  await expect(form).toBeVisible();
  await expectOnlyOurFaces(page);
  await openSelect(form.getByRole("combobox", { name: "Repository" }));
  await expectOnlyOurFaces(page);
});

test("a tooltip", async ({ page }) => {
  await signedIn(page);
  await page.getByRole("button", { name: "Commands" }).hover();
  await expect(page.getByRole("tooltip")).toBeVisible();
  await settled(page.getByRole("tooltip"));
  await expectOnlyOurFaces(page);
});

test("a context menu", async ({ page }) => {
  await signedIn(page);
  await page.getByRole("listbox", { name: "Issues" }).locator('[role="option"]').first().click({ button: "right" });
  await expect(page.getByRole("menu")).toBeVisible();
  await expectOnlyOurFaces(page);
});

test("the probe fails on a chosen UI font that is not installed, which Save refuses (appearance.spec.ts)", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [REPO] },
    snapshot: SNAPSHOT,
    fetch: SNAPSHOT,
    appearance: { theme: "Pard Dark", ui_font: "Nowhere Sans", mono_font: null, themes: [] },
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  const findings = await probeFonts(page);
  expect(findings.map((f) => f.why)).toContain('the first family is "Nowhere Sans", not a bundled one');
});
