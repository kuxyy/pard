import type { Locator, Page } from "@playwright/test";

/**
 * Waits for the element's own transitions to end. A surface grows as it enters (src/base.css ›
 * Surfaces and motion), so measure it only after this.
 */
export async function settled(target: Locator) {
  await target.evaluate((element) => Promise.all(element.getAnimations().map((motion) => motion.finished)));
}

/**
 * Records the transitions each element matching `selector` starts, one frame after it appears and
 * one frame after its `data-state` changes: read from the page, so nothing races the 140–270 ms
 * motion.
 */
export async function recordMotion(page: Page, selector: string) {
  await page.evaluate((matching) => {
    const log: string[] = [];
    Object.assign(window, { recordedMotion: log });
    const record = (element: Element) => {
      const state = element.getAttribute("data-state");
      requestAnimationFrame(() => {
        for (const motion of element.getAnimations()) {
          const property = (motion as CSSTransition).transitionProperty;
          const frames = (motion.effect as KeyframeEffect).getKeyframes();
          log.push(`${state} ${property} ${String(frames[0]?.[property])} to ${String(frames.at(-1)?.[property])}`);
        }
      });
    };
    new MutationObserver((changes) => {
      for (const change of changes) {
        const nodes = change.type === "childList" ? change.addedNodes : [change.target];
        for (const node of nodes) if (node instanceof Element && node.matches(matching)) record(node);
      }
    }).observe(document.body, { subtree: true, childList: true, attributeFilter: ["data-state"] });
  }, selector);
}

/** What `recordMotion` saw so far, sorted: `"<data-state> <property> <from> to <to>"`. */
export const recordedMotion = (page: Page) =>
  page.evaluate(() => (window as unknown as { recordedMotion: string[] }).recordedMotion.sort());

/** The exits `recordMotion` saw, without where each started (wherever the element was). */
export const recordedExits = async (page: Page) =>
  (await recordedMotion(page)).filter((m) => m.startsWith("closed")).map((m) => m.replace(/ \S+ to /, " to "));
