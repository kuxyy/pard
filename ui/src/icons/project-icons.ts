// The drawing apart from every icon a project can wear (those are the whole Keyline catalogue,
// `catalogue.ts`).

import { KEYLINE, type Drawing } from "./keyline.ts";

/**
 * "Not in a project": Keyline `square-dashed`, a box with no walls, apart from the cube so it is
 * never taken for a project's own icon.
 */
export const UNFILED_DRAWING: Drawing = KEYLINE.squareDashed;
