# Design

Visual identity, themes, typography, icons and component measurements. The reasoning is in [ADR-0009](adr/0009-visual-identity-and-themes.md).

## Identity

- **Colors only through semantic tokens.** No component uses a literal color: it uses `bg/app`, `text/primary`, `accent` and so on. A theme is a set of values for those tokens.
- **Default theme: Ayu Dark.** Ayu and Gruvbox themes ship built in, and users can create their own (see "Themes").
- **Typography: Geist** for the UI and **Geist Mono** for issue numbers, keys, durations, SHAs and code. Users can change both, independently (see "Typography").
- **Icons in a system of our own:** our own drawings for status, priority and checks; Lucide and Octicons for the rest (see "Icons").
- Quality reference: the component measurements and states below come from a Figma Community kit, a good example of a keyboard-driven issue tracker. The kit is a reference for structure and measurements only, never for color, icons or brand.

## Figma file

- File: "Design System 00", fileKey `vKPLF40LZGyzQ6eGagLoXt`. Access is restricted to the owner. Agents only need the fileKey and an authenticated Figma MCP.
- Pages: "Design System (Dark Mode)" `8:2` (components), "App Screens" `84:3815` (full screens), "Thumbnail" `115:7668` and "To Do" `84:3796`.
- Never paste a Figma link with the `t=` parameter into the repository: it identifies who shared it.

### How to look things up

Stop at the first step that answers:

1. This document: tokens, typography and per-component measurements.
2. The node map below, to find the right component.
3. The Figma MCP, always on the component node:
   - Start with `create_session` (fileKey above and a short task description) and pass the `sessionId` to every call.
   - `get_screenshot` with the `nodeId` and `maxDimension: 512` to see the drawing.
   - `get_variable_defs` on the same node for colors and typography.
   - `get_design_context` only for measurements missing here; load the `figma-design-to-code` skill first and use `excludeScreenshot: true` on large sets.
   - Never call `get_metadata` on page `8:2` or on a whole section: the response exceeds 100,000 characters.
   - Limit: 3 calls per task. If a value is still missing, write "needs a Figma lookup: node X" and move on.
4. Without the Figma MCP (for example, a worker without access), ask the main agent for the value, with the node.

When you find a new, useful value, add it here with the date.

### Node map

| Family | Component | Set node | Useful variants |
|---|---|---|---|
| Tokens | Color palette | `11:23` | — |
| Tokens | Typography | `11:24` | — |
| Tokens | Shadows | `14:136` | — |
| Buttons | Buttons | `16:114` | Primary M `20:764`, Secondary M `26:288`, Tertiary S `94:3333`, destructive M `34:487`, disabled XS `96:6124`, focus Secondary `26:298` |
| Buttons | Icon button 28 × 28 | `28:989`, `34:421`, `60:1794`, `66:2680`, `65:2533` | Default and Hover |
| Fields and menus | Text field | `11:130` | Default `11:129`, Placeholder `20:747`, Hover `11:128`, Focus `11:127` |
| Fields and menus | Select | `14:344` | Default `14:335`, Hover `14:334`, Open `14:333` |
| Fields and menus | Menu option | `14:100` | Default `14:94`, Hover `14:95`, selected `14:96` and `14:97` |
| Fields and menus | Simple menu | `14:139` | open example `14:270` |
| Fields and menus | Menu with search | `40:1597` | Default `40:1570`, Searching `40:1569`, No Results `40:1568` |
| Fields and menus | Property menus (status, priority, assignee, label, date, more) | `75:2342`, `77:2802`, `77:2914`, `81:2213`, `81:2606`, `81:2640` | with checkbox `78:3010` |
| Fields and menus | Toggle | `22:1232` | off `22:1231`, on `22:1229` |
| Fields and menus | Checkbox | `62:1964` | unchecked `62:1963`, checked `62:1962` |
| Fields and menus | Text and link editor | `84:3557` | Text Editor `84:3694`, Link Editor `84:3794` |
| Command palette | Palette | `19:739` | Default `19:731`, Search `19:730` |
| Command palette | Palette rows | `19:361` | option `19:359`, hover `19:360`, subsection `19:404`, divider `19:401` |
| Tooltip and keys | Tooltip | `22:2058` | plain `22:2056`, with keys `22:2057`, sequence `26:311` |
| Tooltip and keys | Key | `19:534` | 16, 17 and 20 px: `40:1111`, `22:2031`, `19:341` |
| Lists and rows | Issue row | `62:2105` | Default `62:2104`, Hover `62:2102`, checked `62:2103` |
| Lists and rows | Group header | `60:1809` | — |
| Lists and rows | Sub-issue and activity | `109:5913`, `82:2841`, `109:6354`, `113:6259` | — |
| Navigation | Sidebar | `34:686` | item `28:329`, submenu `28:362` |
| Navigation | Top bar | `60:1625` | — |
| Navigation | Filters and view | `38:741`, `22:2011`, `26:308`, `86:2947` | — |
| Detail | Issue page | `88:3086` | right panel `88:3989`, header `88:3184` |
| Detail | Property chips (24 px) | `68:2782`, `68:2908`, `68:3080`, `68:3115`, `69:1852` | — |
| Full screens | page `84:3815` | list `84:3817`, palette `84:3840`, open filter `84:3852`, new issue `96:4315`, issue page `96:6792` | — |

## Semantic tokens

| Token | Use | Ayu Dark | Gruvbox Dark |
|---|---|---|---|
| `bg/app` | Window background | `#0B0E14` | `#282828` |
| `bg/panel` | Sidebar, panels | `#0D1017` | `#1D2021` |
| `bg/elevated` | Menus, palette, tooltip | `#131721` | `#32302F` |
| `bg/hover` | Row or item under the cursor | `#1A1F29` | `#3C3836` |
| `bg/selected` | Selected row or item | `#232937` | `#504945` |
| `text/primary` | Main text | `#BFBDB6` | `#EBDBB2` |
| `text/secondary` | Supporting text, metadata | `#8A8F98` | `#A89984` |
| `text/muted` | Placeholder, disabled | `#565B66` | `#7C6F64` |
| `border/default` | Dividers, outlines | `#1F2430` | `#3C3836` |
| `border/strong` | Field outline | `#2D3340` | `#504945` |
| `accent` | Primary action, focus, selection | `#E6B450` | `#FABD2F` |
| `accent/text` | Text on the accent | `#0B0E14` | `#282828` |
| `danger` | Destructive action, error | `#D95757` | `#FB4934` |
| `status/backlog`, `todo`, `in-progress`, `done`, `canceled` | Status icons | `#565B66`, `#BFBDB6`, `#FFB454`, `#7FD962`, `#565B66` | `#7C6F64`, `#EBDBB2`, `#FABD2F`, `#B8BB26`, `#7C6F64` |
| `priority/urgent`, `high`, `medium`, `low` | Priority icons | `#F26D78`, `#FF8F40`, `#E6B450`, `#73B8FF` | `#FB4934`, `#FE8019`, `#FABD2F`, `#83A598` |
| `check/success`, `failure`, `running` | Checks and runs | `#7FD962`, `#F26D78`, `#73B8FF` | `#B8BB26`, `#FB4934`, `#83A598` |

The Ayu Dark values come from the `ayu-colors` package (MIT) and the Gruvbox Dark values from the original Gruvbox palette (MIT). Both must be checked against their source in milestone 0b. Intermediate background shades and contrast (WCAG AA, 4.5:1 for text) are checked by a test.

## Themes

- A theme is a JSON file with a value for every color token, plus a name and a kind (light or dark).
- Built in: Ayu Dark (default), Ayu Mirage, Ayu Light, Gruvbox Dark and Gruvbox Light.
- Users can duplicate a theme, edit its values in Settings or import a JSON file. The app rejects a theme with a missing token or contrast below AA, naming the token that failed.
- User themes live in `state.db`.
- In Figma, the color collection has one mode per built-in theme, so every screen can be previewed in every theme.

## Typography

Default: Geist and Geist Mono (SIL Open Font License 1.1), bundled with the app.

Users pick, independently, the **UI font** and the **mono font** (issue numbers, keys, durations, SHAs, code):

- Bundled, so they look the same on all three OSes: Geist, Inter and IBM Plex Sans; Geist Mono, JetBrains Mono and IBM Plex Mono. All under the OFL.
- Any font installed on the system, listed by the engine.
- Base size adjustable by ±1 px.
- Row, button and field heights don't change with the font; only the text inside them does, so no screen breaks.
- In the UI the fonts are two tokens (`font/ui` and `font/mono`), swapped like the color tokens.

The scale below is tuned for Geist.

| Style | Size | Line height | Use |
|---|---|---|---|
| title1 | 36 | 1.1 | Empty states |
| title2 | 24 | 1.2 | Page title |
| issue-title | 22 | 1.3 | Title in issue detail |
| title3 | 20 | 1.3 | Sections |
| large | 18 | 1.6 | Long descriptions |
| normal | 15 | 22 px | Body, fields |
| small | 13 | 1.4 | List rows, menus, M buttons |
| mini | 12 | 1.4 | Metadata, S buttons |
| micro | 11 | 1.3 | Keys, tooltip |

Weights 400 and 500; 600 only for titles. The kit's 100% line heights clip accents in Portuguese and other languages with Geist: check in milestone 2 and adjust.

## Icons

What makes the icons of the reference product stand out is the **system**, not any single drawing: status as a circle that fills as the issue moves forward, priority as signal bars, urgent as a square with an exclamation mark, all at 16 px with the same stroke and color by meaning. Each drawing is protected work; the idea is not. So we rebuild the same process with our own look:

- **Reuse the system:** 16 px grid, 1.5 px stroke, rounded joins, color always from tokens (`status/*`, `priority/*`, `check/*`).
- **Our own drawings** for the concepts at the heart of the app: status (backlog, todo, in progress with a fill per fraction, done, canceled, duplicate), priority (none, low, medium, high, urgent) and checks (success, failure, running, skipped, queued).
- **Lucide** (ISC license) for actions and navigation; **Octicons** (MIT, by GitHub) for GitHub things: open, draft, merged and closed PR, branch, commit, tag, release, workflow, run. GitHub users recognize these at once.
- **No vector copied from the kit.** The kit is only used to list which concepts exist.

### Curation (milestone 2)

1. Inventory the kit's icons by family: status, priority, navigation, actions, properties and activity.
2. For each one decide: **keep the concept with our own drawing**, **replace with Lucide or Octicons**, or **drop**. Concepts outside the scope are dropped (for example teams, triage and SLA).
3. Add what the new scope needs: PR, check, workflow, run, job, release, tag, branch, commit, document, notification, snooze and mute.
4. Build an "Icons" page in Figma, everything on the same grid, and export SVGs to `ui/src/icons/`.

The curation table (kit icon → decision → source) goes here once step 2 is done.

## Component measurements

Taken from the reference kit on 2026-12-05. Colors always come from the tokens above.

- **Button** (`16:114`): 4 px corners; 14 px side padding; `small` text (M) or `mini` (S and XS). Heights: 48, 32, 28 and 24. Focus: 1 px ring in `accent`. Disabled: opacity 0.6.
- **Icon button:** 28 × 28 px.
- **Text field** (`11:130`): `small` label above, 4 px gap; 6 px corners; 13 px padding; `normal` text. Select (`14:344`): 58 px with label.
- **Menu option** (`14:100`): 32 px tall; 8 px vertical and 6 px left padding; 6 px corners; 16 px check on the right when selected.
- **Menu with search** (`40:1597`): 210 px wide; 36 px search; 32 px options.
- **Command palette** (`19:739`): 640 px wide; 62 px search; 42 px rows with 11 × 14 px padding, 6 px corners and a 16 px icon with a 16 px gap; 30 px subsections; 0.5 px divider.
- **Key** (`19:534`): 3 px corners, `micro` text in the mono font, square at 16, 17 or 20 px.
- **Tooltip** (`22:2058`): 27 px tall, 0.5 px outline, 4 px corners, 8 px side padding; 17 px keys with 3 px between them.
- **Sidebar item** (`28:329`): 27 px tall, 4 px corners, 5.5 px vertical and 7 px left padding, 16 px icon with a 10 px gap; submenu indented 24 px; 220 px sidebar.
- **List row** (`62:2104`): 44 px tall, 11 px vertical and 12 px left padding, 0.5 px bottom divider. 16 px priority, issue number in the mono font, title, date and a 14 px avatar, 9 px apart. Group header (`60:1809`): 36 px.
- **Checkbox** (`62:1963`): 14 × 14 px, 3 px corners. **Toggle** (`22:1232`): 30 × 20 px. **Filter button:** 24 px.

## What to change in Figma

The file is still a copy of the reference kit. To turn it into the app's design system:

1. **Colors.** Today there are 34 variables named after their own hex value (`grey/858699`, `primary/5E6AD2`), in a single mode. Create the semantic collection from the table above, with one mode per built-in theme (Ayu and Gruvbox), and rebind the components to it. Then delete the old variables.
2. **Typography.** Today there are 18 text styles in Inter. Switch the family to Geist and add Geist Mono for issue numbers, keys and code. Revisit the 100% line heights.
3. **Icons.** The status, priority and navigation icons are the kit's. Follow the curation in "Icons".
4. **Radii and spacing.** Today they are loose values. Create number variables (radius 3, 4, 6; spacing 4, 6, 8, 12, 16) and bind the components.
5. **Shadows.** Keep the four (button, tooltip, menu, palette), without the glow on the destructive button.
6. **Sample text.** Replace "My Workspace" and the `MY-4` numbers with the app's format (`repository#123`).
7. **Pages.** Delete "Thumbnail" and "To Do", or reuse one as "Themes" (one screen in each mode).
