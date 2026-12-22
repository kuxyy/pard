// The picker's groups (docs/design.md › Icons): every catalogue icon in exactly one, the groups and
// the icons inside each ordered by how likely a software project or a saved view of issues is to
// wear them. The data is `icon-groups.json`, curated by hand from the drawings.

import groups from "./icon-groups.json" with { type: "json" };

export interface IconGroup {
  readonly id: string;
  readonly label: string;
  readonly icons: readonly string[];
}

export const ICON_GROUPS: readonly IconGroup[] = groups;
