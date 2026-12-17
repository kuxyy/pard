// The twelve drawings a pard project can wear, each a Keyline icon of the same meaning
// (@iconify-json/keyline-icons 1.2.30, MIT License; the path data is in keyline.ts): `box`,
// `rocket`, `zap`, `bug`, `book-open`, `globe`, `terminal`, `palette`, `wrench`, `flask-conical`,
// `star` and `heart`.

import type { ProjectIconView } from "../ipc/bindings.ts";
import { KEYLINE, type Drawing } from "./keyline.ts";

/** Keyed by every icon the engine knows: one missing does not compile. */
export const PROJECT_ICON_DRAWINGS: Record<ProjectIconView, Drawing> = {
  Cube: KEYLINE.box,
  Rocket: KEYLINE.rocket,
  Bolt: KEYLINE.zap,
  Bug: KEYLINE.bug,
  Book: KEYLINE.bookOpen,
  Globe: KEYLINE.globe,
  Terminal: KEYLINE.terminal,
  Palette: KEYLINE.palette,
  Wrench: KEYLINE.wrench,
  Flask: KEYLINE.flaskConical,
  Star: KEYLINE.star,
  Heart: KEYLINE.heart,
};

/** Every icon, in the order the editor's grid shows them. */
export const PROJECT_ICONS = Object.keys(PROJECT_ICON_DRAWINGS) as ProjectIconView[];

/**
 * "Not in a project": Keyline `square-dashed`, a box with no walls, apart from the twelve so it is
 * never taken for a project's own icon.
 */
export const UNFILED_DRAWING: Drawing = KEYLINE.squareDashed;
