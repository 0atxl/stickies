# Current milestone

Active work: Linux and Windows release hardening on `main`. [SPEC.md](SPEC.md) describes current behavior. [implementation.md](implementation.md) tracks remaining roadmap items.

## Branch state
- `main`: Linux and Windows Phases 1 to 5 locked plus Pass 1 (P0) and Pass 2 (P1) shared UI polish.

## Current pass: Pass 1 (P0) and Pass 2 (P1) UI polish
- **Shared UI & Pass 1 (P0):** centered filter pills, consistent list separators, fixed-width Sort button, Playful Wavy `26 px` bottom padding, `12 / 14 / 17 px` body typography, scaled `12 / 14 / 16 px` checkboxes, fixed `240 px` All Notes list with `53 px` rows and overlay scroll, right-pinned `More`/`×` + `250 ms` subpage guard, dynamic S/M/L checklist indent (`17 / 20 / 22 px`), Ruled/Grid `20 / 24 / 28 px` scroll-synced line pitch, crisp `14 px` edge icons, Playful Clean `12%` outline, convex `14 px` `Tag` marker, dismissible Delete Undo toast with hover pause, and tracked horizontal tab width.
- **Pass 2 (P1 + crisp Quick Search circles):** Plain/Dots font wrap spacing (`+3/+2/0 px`), `baseline - 0.58 * x-height` pixel-snapped strikethrough, `"Start writing…"` `45%` placeholder, hanging bullet/numbered list indents, theme text selection colors, full left-gutter `>= 22 px` checkbox hit targets, `900 ms` Copy `✓` feedback, open padlock docked Always open icon (standard + Notebook SVGs), dedicated Archived footer page (`Restore` + `Copy`), stronger muted contrast (`#6f665c` / `#66686b` / `#5f6873`), `#0b6bd6` Minimal Light filter pill, unified Today/Yesterday dates, single-line preview footer, transparent hairline Sort button, `#cfd6de` Minimal Light off switches, uniform `13 px` Settings labels (`Note edges`, `Screen edge`), `140×160` scaled theme previews, `22%` ink rings for lost White/Black colors, keyboard focus rings across all six themes, and antialiased Cairo Quick Search result dots.

## Open checks and next steps
- Confirm GitHub Actions CI plus Arch and Windows packages on `main`.
- Windows 11 VM check (100% and 150% DPI, Bottom `NorthWest` resize, capture exclusion).
