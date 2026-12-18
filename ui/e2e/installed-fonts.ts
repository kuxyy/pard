import type { Page } from "@playwright/test";

// The mocked engine lists system fonts the test machine does not have, and Appearance refuses a
// font that would not paint. A font "installed" for a test is a web font registered under that
// name, drawn from the bundled files, so it paints on every machine.

const FILES = {
  ui: "/node_modules/@fontsource-variable/inter/files/inter-latin-opsz-normal.woff2",
  mono: "/node_modules/@fontsource-variable/geist-mono/files/geist-mono-latin-wght-normal.woff2",
};

/** Makes each named family paint, as if installed. */
export async function installFonts(page: Page, fonts: Record<string, keyof typeof FILES>) {
  await page.addInitScript(
    ({ fonts, files }) => {
      for (const [name, kind] of Object.entries(fonts)) {
        const face = new FontFace(name, `url(${files[kind as "ui" | "mono"]})`);
        document.fonts.add(face);
        void face.load();
      }
    },
    { fonts, files: FILES },
  );
}
