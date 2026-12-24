# Current milestone

The active milestone is reliability, Wayland verification, and release finishing for Stickies. The phase 5 design baseline supersedes the earlier layout notes below.

[SPEC.md](SPEC.md) describes current behavior. [implementation.md](implementation.md) tracks remaining roadmap work. Further test execution requires separate authorization under [AGENTS.md](../AGENTS.md).

## Phase 6D startup, Spaces, and relocatable macOS packaging

Promoted the macOS target from `examples/macos-prototype/` into `src/bin/stickies-macos.rs` and `src/macos/panel.m`, set `default-run = "stickies"` in `Cargo.toml`, and updated `build.rs` to compile `panel.m` with `-mmacosx-version-min` (defaulting to `14.0`), `-O2` in release builds, and `cargo:rustc-link-arg-bin=stickies-macos`. Switched identity to `Stickies.app`, `dev.stickies.Stickies`, and `~/Library/Application Support/Stickies` without prototype migration.

Matched mainline startup behavior: `Config::default()` (`Playful Clean`, `4` notes, `Bar`, `Classic`), no `"Scratch"` seed, invalid-config fallback that refuses overwriting in Settings, transactional legacy `font`/`paper` migration, non-short-circuiting quit flush across docked/detached/All Notes, single-instance lock handoff via `NSDistributedNotificationCenter` (opening All Notes on the running instance), and native `NSAlert` startup error dialogs. Added `configure_bundle_env()` for relocatable `XDG_DATA_DIRS`, `GTK_DATA_PREFIX`, `GTK_EXE_PREFIX`, `GSK_RENDERER`, and rewritten `loaders.cache`.

Updated `src/macos/panel.m` for nil-screen guards, notch top safe-area clamping, live `collectionBehavior` updates driven by `hide_in_fullscreen`, `NSApplicationDidChangeScreenParametersNotification` re-clamping, and GCD `DISPATCH_SOURCE_TYPE_SIGNAL` handlers for `SIGTERM`, `SIGINT`, and `SIGHUP`. Added `packaging/macos/Info.plist.in`, `packaging/macos/entitlements.plist`, `packaging/macos.md`, `scripts/prepare-macos-notices.py`, and `scripts/package-macos.sh` (Mach-O `@rpath` bundling, zero external path checks, LGPL/Rust/font notices, inside-out signing with optional Developer ID/notarization and ad-hoc fallback). Renamed the `packages.yml` input and job from `macos_prototype` to `macos`. Interactive Apple Silicon verification (6E) remains pending.

## Phase 6C strip motion and lifecycle

Updated `examples/macos-prototype/panel.m`, `examples/macos-prototype/main.rs`, and `src/editor.rs` to match mainline strip timing and interaction lifecycle: `140 ms` hover reveal delay, `350 ms` leave grace (deferred if leaving mid-reveal, reversed on re-enter mid-collapse), `160 ms` reveal and `110 ms` collapse `EaseOutCubic` slide and cross-fade driven by `CADisplayLink` (zero idle CPU, respecting `Reduce motion` and macOS system Reduce Motion), and a `120 ms` exponential hover follower for Classic pull-out and Stacked wave magnification with sticky `frontTab` paint ordering.

Added `stickies_collapse_strip` to suppress re-reveal during pop-out and already-detached tab activation while clearing suppression immediately when the strip is already collapsed and settled. Added `Editor::reset_hidden` to clear `Always open`, remove the armed inactivity timeout, and dismiss footer submenus and unshared selections when hiding a saved docked note. Updated `StickiesApplication` to activate inactive Stickies windows on non-close control clicks, clear `dragging` on mouse-up, and reset `pressed`/`dragging`/`gridPressed` on `NSApplicationDidResignActiveNotification`. Added `nil` guards in `stickies_set_tabs`, `saveFrame`, and `positionWindow`. Startup defaults and relocatable packaging (6D) and Apple Silicon runtime checks (6E) remain pending.

## Phase 6B native strip parity

Updated the AppKit edge strip in `examples/macos-prototype/panel.m` to match all six themes (`Playful Clean`, `Playful Wavy`, `Paper`, `Minimal Light`, `Minimal Dark`, `Notebook`) on all four screen edges. Uploaded the six bundled edge utility SVGs (`icons/edge/*.svg` and Notebook's `notebook/icon-*.svg`) from `stickies.gresource` via `ui_assets::edge_icon_alpha` and `stickies_set_icon` as owned `CGImage` alpha masks instead of SF Symbols.

Matched tab corners (`10 pt`, `12 pt` Wavy, `8 pt` Notebook), Playful Clean sheen and inner highlights, Playful Wavy `1.5 pt` outline and edge-directed hard shadow, Paper/Minimal/Notebook `2 pt` stripes (preserving Notebook's colored stripe on active tabs), Stacked active inset outlines without ink blending, utility dividers and full-cell hover, light/dark `Bar` markers, flared `Tag` curves with accent or Notebook palette dots, and the themed `8 pt` Delete Undo toast with fade-out.

Tightened the docked gap reserve to `28 pt` (`depth + 6`), added shadow padding to the transparent `EdgePanel` while scoping tracking and `hitTest:` to the real strip bounds, measured horizontal tabs (`64..90 pt`, frozen while revealed) and clamped vertical tabs on short screens, fixed Stacked hover across the `18 pt` outer end insets, switched `Inter` SemiBold lookup to `NSFontDescriptor`, and aligned `1 pt` strokes on 1× displays. Strip timing and motion (6C), startup and packaging (6D), and Apple Silicon runtime checks (6E) remain pending.

## Phase 6A macOS sync and shared parity

Created the `macos-parity` branch off `22f8f86` (keeping `codex/macos-prototype` at `73e8686` untouched) and brought over the 14-file `3fb505f..73e8686` macOS delta without reverting phases 1 to 5.

Reconciled the shared Rust modules: kept `22f8f86`'s unconditional `note_error_toast`, visible-disabled archived `Pop out`, archived `Pin` sync, Escape handling, and Bottom `NorthWest` resize with title clearance; dropped the macOS `adw::BreakpointBin` workaround and stale `26/28 px` `.editor-card` padding overrides; moved `stickies_login_enabled` out of `src/settings.rs` into a `ManagerWindow::on_settings_refresh` hook wired from `examples/macos-prototype/main.rs`; and added `PRIMARY_MODIFIER` (`META_MASK` on macOS) in `src/text_editing.rs` so `Cmd+Z`, `Cmd+Shift+Z`, `Cmd+Y`, `Cmd+B/I/U`, and `Cmd+A` work in both title and body fields.

Updated `examples/macos-prototype/main.rs` to load `assets/notebook.css` at `STYLE_PROVIDER_PRIORITY_APPLICATION + 2`, sync `gtk-enable-animations` with `Reduce motion`, switch Bottom-docked grip to `NorthWest`, attach `win.new` to All Notes, and sync open session pins on `ManagerChange::Pin`. Updated `dragNote` in `examples/macos-prototype/panel.m` to anchor Bottom `NorthWest` resizes to `NSMaxX(start)` and clamp detached/Left/Top widening at `NSMaxX(work)` without shifting `x` left.

Local Linux static checks and the single `shortcut_modifiers_reject_altgr_super_and_unexpected_shift` unit test are recorded in the Phase 6A handoff. Native strip visuals (6B), strip timing and motion (6C), startup/bundle packaging (6D), and Apple Silicon build and runtime verification (6E) remain pending.

## Phase 5 design baseline

[SPEC.md](SPEC.md) records the Linux and Windows design after phases 1 through 5. Keep the inline footer, pink Playful controls, six theme treatments and current strip measurements as the reference for parity work.

The Linux title follow-up on headless Sway reproduced the lost selection when the seat had no keyboard. GTK reported an unfocused title and reset the cursor to zero. With a virtual keyboard connected throughout the interaction, dragging from the first letter selected "Studio". Backspace deleted the selection, then removed a separately inserted first character in a second edit. The saved title matched the editor. No change to editing or resize behavior was needed.

Removed unused widget classes and consolidated the shared All Notes layout and edge panel styles. The Playful list dots keep their circular shape and Notebook keeps its row dividers. The Tag marker still uses `.dot-capsule` for padding and the native emoji chooser still uses `.note-popover`.

The before-and-after review used identical disposable profiles on a 1480 × 860 Sway display at 1× with reduced motion. All six All Notes views and all six Reposition panels matched pixel for pixel. Of 24 screenshot pairs, 20 matched exactly. Three Quick Search captures differed only along the 1 × 16 px caret. The Minimal Light color page showed a focus outline on the first swatch only in the earlier capture. The selection checkmark and footer layout matched. The focus rules are unchanged.

Formatting, whitespace checks, the offline build, the all-targets check and Clippy passed. The four focused regression tests ran in phase 4. Windows verification at 100% and 150%, mixed-DPI placement and broader release checks remain open. Finish mainline verification before macOS parity. Keep native Mac integrations and search routing to All Notes. Match mainline defaults on fresh installs.

## Design remediation, phases 1 to 4

Restored pink Playful selections and kept dark text after visual review. All Notes and individual notes share footer styles. Notebook keeps blue active controls, readable swatch checkmarks and red Delete. Archived previews now read the disabled Pin state from the selected note.

The phase 1 review used disposable notes on headless Sway at 1×. It covered all six looks in All Notes and minimum-size docked and detached notes, including the Wavy footer, Notebook Indigo and Black swatches, and archived controls. A follow-up confirmed that the disabled Pin cleared on an unpinned archive and filled again on a pinned archive.

Phase 2 moved the bottom-docked grip to the top left. Linux and Windows use the change in actual width to adjust the horizontal dock offset and leave the start of the title clear of the grip. Detached grips sit inside the paper. All Notes handles Escape across the editor. Quick Search removes the arrow on native dismissal. Hover reveal resumes even when the strip was already dormant.

On headless Sway at 1×, the right edge stayed fixed through a multi-step drag and a shrink to 268 × 240. Title selection and Close worked. The review also covered detached resizing, hover after pop-out and refocus, Escape on More and a body selection, and outside-click dismissal of Quick Search.

A simulated write failure preserved the edit through retry. The first wrapped error widened the note, so the follow-up change narrowed the label and reduced the toast corner radius. The Wayland follow-up confirmed that the full error, including the filename, fit in All Notes and a 268 × 240 note without resizing the note. The edit saved on retry.

Phase 3 keeps the deeper note colors, violet accent, Clean sheen and redesigned strip. Classic reserves 4 px at each end and Stacked keeps 18 px. Notebook keeps the note's accent stripe alongside the blue active title and pale blue background.

Quick Search and the strip's Undo message share the theme's colors and Wavy outline and shadow. The search arrow sits inside the popup and uses the panel's fill and stroke. Quick Search uses 8 px corners in Notebook and 12 px elsewhere.

The phase 3 review on headless Sway at 1× covered Classic and Stacked spacing and all six looks across the four edges. The active tab, Quick Search and Undo were visible in each look. Undo restored the disposable note in Wavy, Paper, Notebook and both Minimal modes. Phase 4 confirmed the Clean restore.

Phase 4 applies the existing Windows UI scale to paper patterns, shadows, accents, resize marks, the Tag marker and Quick Search arrow. Edge spacing, slide distance, pointer targets and Undo placement follow the scaled layout. Both editors set body line spacing once in the shared text view.

Phase 4 also gives Playful Clean tabs and utilities 10 px corners and softens the tab highlight. Stacked marks the active tab with a theme-specific border or inset outline. Reposition uses the Quick Search palette and Wavy shadow. Bottom titles add 10 px on Linux and 16 px on Windows to clear the top-left grip. Tag strokes compensate for the Windows scale like the search arrow.

All four focused Wayland regressions passed, covering inline Escape and failed saves, strip geometry, hover and clicks, and the 268 × 240 minimum across all six looks. The edge test now checks that a 700 px request stops at the documented 640 px cap. The 1× Sway review confirmed the Clean bottom strip, Stacked borders and Reposition across all six looks, and Clean Undo restoring the same note and contents. The focused title follow-up is recorded above.

## Lockdown and historical cleanup, December 23

Committed the December 17 and December 19 Linux/Windows UI changes on `main` as `3fb505f`. Ran `cargo test --locked --offline` on Linux: 65 passed, 0 failed, 23 display-dependent tests ignored.

Removed obsolete historical assets and logs: `agent-docs/design-previews/`, `agent-docs/design-references/`, `agent-docs/cleanup-review.md`, `agent-docs/code-audit.md`, `agent-docs/gtk-checklist-crash/`, `agent-docs/manual-testing.md`, and the empty `docs/` directory. Runtime `assets/` were kept intact. Trimmed `current-milestone.md` and `implementation.md` to the current baseline and remaining work.

Before locking down macOS against this spec, confirm the GitHub Actions CI and Arch/Windows Packages runs on `main` pass, and recheck the December 17 and 19 changes on Windows and Wayland.

## Minimum note size and font controls, December 19

Paper and Notebook keep their writing margins while the centered footer has room for its 228 x 34 layout at the 268 x 240 minimum. Swatch outlines and All Notes icon padding no longer add to the requested size. The font button shows Theme in the inherited typeface and names the family in its tooltip and accessible label. Choosing a named font still keeps it across theme changes.

The Wayland check covers the editor minimum, the footer size and writing area, both color pages and stable placement when opening More. It passed in phase 4. The distinction between Theme and an explicit font remains part of release verification.

## Settings restoration, strip redesign, pop-out collapse, and inline pill menus, December 17

- Restored `TabLayout` (`Classic` default, `Stacked`, keeping `adjacent` and `overlapping` aliases), set `MarkerStyle::Bar` as default, stopped stripping `tab_layout` on load, and restored Settings rows for `Tabs` (`Classic` | `Stacked`), `Marker` (`Bar` | `Tag`), and Playful-only `Edges` (`Clean` | `Wavy`).
- Fixed pop-out collapse by scoping hover reveal to `strip_root`, adding `suppress_reveal_until_settled` until collapse settles, closing docked notes without bouncing through `reveal()` in `open_separate`, and collapsing the strip when `open_docked` focuses an already-detached window.
- Refined strip geometry (`22 px` depth, `10 px` uppercase titles at `0.04em`, `22 x 22 px` utility buttons with `13 px` icons, `72/84 px` vertical caps, `64..90 px` horizontal width clamp, `3 px` Classic gap and `-6 px` Stacked overlap, `4 px` Classic pull-out, `22 px` reveal slide, `18 px` end inset), tightened the docked gap to `6 px`, and removed the docked-note curved bridge (Quick Search retains its arrow).
- Kept the `.dot-capsule` layout class and switched the marker background to a Cairo-drawn `15 px` outward-flared `Tag` tab flush with all four screen edges (`5 px` dots with `5 px` spacing) alongside the inset `3 x 36 px` `Bar` marker. Oversampled SVG icon masks with the Cairo CTM scale and a `2x` minimum.
- Replaced floating footer popovers with a fixed `228 x 34 px` inline `gtk::Stack` capsule inside `.note-footer` (`8+8` swatches with `+` toggle, fixed `94 px` `font_cycle` + `S | M | L`, `pattern_cycle` + list/copy/pop-out or archive/restore/Windows capture-exclusion/delete, plus `selection`), guarded `SelectionTools` against resetting inline pages on non-selection cursor moves, converted All Notes Sort to a 1-click `Recent`/`Title` toggle, and cleared stale `current-note` tab classes in `place_edge`.
- Added morphing pill icons (`180 ms`, respecting GTK animation settings): `pattern_cycle` interpolates six round-cap Cairo strokes across `Plain`, `Dots`, `Grid`, and `Ruled`, `color_expand` rotates `+` 45 degrees into `×`, and both `font_cycle` and `pattern_cycle` spin their dual-arc cue 180 degrees on click.
- Deepened Playful fills with Purple `(143, 111, 214)`, tightened `.editor-card` padding, shrank default individual notes to `280 x 310` logical pixels (`268 x 240` minimum), and revised the corner radii. See [Edge strip](SPEC.md#edge-strip) for the final tab and panel radii.

Static checks passed with zero warnings: `cargo fmt --all -- --check`, `git diff --check`, `cargo check --locked --offline --all-targets`, and `cargo clippy --locked --offline --bin stickies -- -D warnings`. Suggested manual checks: popping out a docked note, clicking a tab for an already-detached note, switching `Classic`/`Stacked`, `Bar`/`Tag`, and Playful `Clean`/`Wavy` across four edges and all six themes, checking inline pill pages, morphing icons, and `Escape`/outside-click dismissal at minimum note width, All Notes Sort toggle, and Windows detached capture exclusion inside `more`.

## Windows verification and review remediation, December 16

`scripts/prepare-windows-notices.py` pins MSYS2 `MINGW-packages` commit `83aa1b54e6ffc3c97d2ca966426674b4b76770bc` with `gstreamer 1.28.10-1`, `gst-plugins-base 1.28.10-1`, and `gst-plugins-bad-libs 1.28.10-2`. All three upstream `.tar.xz` SHA-256 hashes match the PKGBUILDs, and all 12 original notice files match `1.28.9`.

[Packages run 49741155424](https://github.com/0atxl/stickies/actions/runs/49741155424) at `8cfa677373a45b5d84478f3429cdb81d58cb0556` passed Arch Linux x86_64 and Windows x86_64. The owner verified the extracted Windows bundle on a clean Windows 11 Pro VM (launch, edge strip, taskbar suppression, pop-out collapse, detached resize, delete toast, tray, and capture exclusion). 150% display scaling remains unverified because Windows asked to sign out over RDP. [CI run 49746296972](https://github.com/0atxl/stickies/actions/runs/49746296972) passed formatting, desktop-entry validation, all-target compilation, Clippy, 65 automated tests (23 ignored), and the release build.

The December 16 audit remediation (`844914b`) staged `migrations/004_annotations.sql`, unioned `extra_bounds` into Linux `apply_input_region` during the delete toast, fixed Windows foreground/region/capture-protection edge cases, guarded draft creation and deletion flows, restored `:focus-visible` outlines and contrast fixes, added accessible names, and broke the `DndWatch` monitor `Rc` cycle. Deferred items remain `L6`/`L7` DPI scaling, `L35` performance refactors, `L27` live dark-mode listening, `L56` migration renaming, `L57` to `L59` packaging/website copy, `N1` version bump, latent cleanups `L2`/`L36`/`L37`/`L41`/`L42`/`L60`, and minor diff-review follow-ups (two `is_draft(..).unwrap_or(false)` calls in `main.rs` and `manager.rs`, `edge.rs` search-child unwrap, and `presentation.rs:249-263` pre-call ordering).
