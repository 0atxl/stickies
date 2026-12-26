# Current milestone

Active work: Linux and Windows release hardening on `main`. [SPEC.md](SPEC.md) describes current behavior. [implementation.md](implementation.md) tracks remaining roadmap items.

## Branch state
- `main`: Linux and Windows Phases 1 to 5 locked plus Pass 1 (P0) and Pass 2 (P1) shared UI polish, animation smoothness fixes, paper surface caching, and release bundle-size trims.

## Current pass: performance, animation smoothness, and Linux/Windows bundle size
- **Edge strip smoothness:** single shared `FollowSlot`/`FollowDriver` tick callback for tab hover, `TabPaintState` transform/opacity dedupe, single-tick `EaseOutCubic` `Motion::animate` without frame-0 stall, `1×1` `hit_area`, bounded `marker_bg`, duplicate `set_input()` removal, and cached `WinSurfaceState` input regions on Windows.
- **Paper caching and keystroke fix:** `notebook::TOOTH` cached as repeating Cairo `SurfacePattern`s, per-`DrawingArea` device-scaled `PaperCache` (base + full `ImageSurface`, zero-alloc Ruled/Grid scroll redraws), batched `Paper::Dots`, `FontCss` dedupe, `EditorVisualKey`/`ManagerVisualKey` gating, single dirty-gated `note_dates()` query, and throttled `Editor::activity()` timer reuse.
- **Docked switch and Settings overlay:** docked crossfade cleanup synced to `GtkStack` `transition-running`, always-overlay `adw::OverlaySplitView` (`collapsed = true`, breakpoint removed), scrim allocate idle gated to animations off, and unchanged preview/preset-label guards in `settings.rs`.
- **Bundle trims (Linux and Windows):** `[profile.release]` (`lto = true`, `codegen-units = 1`, `opt-level = "s"`, `panic = "abort"`, `strip = "symbols"`), `compressed="true"` on fonts/SVGs/licenses in `assets/stickies.gresource.xml`, dedicated `3.6 KB` `data/tray-icon-64.png` for `tray_windows.rs`, and `scripts/package-windows.ps1` trims (unstripped symbols build override, SVG/PNG pixbuf loaders with regenerated `loaders.cache`, Adwaita `symbolic/` SVGs only, `org.gtk.*` schemas only).

## Open checks and next steps
- Confirm GitHub Actions CI plus Arch and Windows packages on `main`.
- Windows 11 VM check (100% and 150% DPI, Bottom `NorthWest` resize, capture exclusion, trimmed loaders/schemas/icons).
