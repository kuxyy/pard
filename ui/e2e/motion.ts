import type { Locator } from "@playwright/test";

/**
 * Waits for the element's own transitions to end. A surface grows as it enters (src/base.css ›
 * Surfaces and motion), so measure it only after this.
 */
export async function settled(target: Locator) {
  await target.evaluate((element) => Promise.all(element.getAnimations().map((motion) => motion.finished)));
}
