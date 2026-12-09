# ADR-0009: Our own visual identity, with themes, user-chosen fonts and the Geist typeface

- **Date:** 2026-12-09
- **Status:** Accepted

## Context

The app uses as a quality reference the components of a Figma Community kit that reproduces a well-known issue tracker. Copying the kit's colors, icons and typography would make the app look like a clone and create brand risk, all the more as open source. The owner wants Ayu Dark and Gruvbox, the Geist typeface, custom themes, and user-chosen fonts.

## Decision

- From the kit, the app keeps only component structure, states and measurements. Colors, icons, typography and name are our own.
- Every color and font comes from a semantic token (`bg/app`, `text/primary`, `accent`, `font/ui`, `font/mono`). In the UI each token is a CSS variable; a theme is a set of values for the color tokens.
- Default theme: Ayu Dark. Ayu Mirage, Ayu Light, Gruvbox Dark and Gruvbox Light also ship built in. Users can create, duplicate and import themes, stored in `state.db`.
- Typography: Geist and Geist Mono (SIL Open Font License 1.1) by default. Users choose the UI font and the mono font independently, from the bundled fonts and the ones installed on the system.
- Icons: the system (grid, stroke, color by meaning, a status circle that fills with progress) follows the reference product's approach, but the drawings are our own for status, priority and checks; the rest comes from Lucide and Octicons. No vector is copied from the kit.

Details, values and the Figma map are in [design.md](../design.md).

## Alternatives considered

- **A fixed theme, without tokens:** simpler at first, but switching themes later means hunting colors across every screen. Tokens cost almost nothing from day one. Rejected.
- **Importing VS Code themes:** attractive, since many people already have a favorite theme, but VS Code keys don't map one to one onto the app's tokens. Deferred until after milestone 11.
- **Inter, as in the kit:** a good typeface, but it is exactly the reference product's. Kept only as an option users can pick.

## Consequences

- ESLint forbids literal colors (`#...`, `rgb(`) outside the tokens file. A test checks that every theme has every token and passes AA contrast.
- The Ayu and Gruvbox values must be checked against their sources in milestone 0b.
- The Figma file must be converted (see "What to change in Figma" in [design.md](../design.md)).
