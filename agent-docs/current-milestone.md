# Current milestone

The active milestone is reliability, Wayland verification, and release finishing for Stickies. The December 17 settings and strip choices supersede earlier layout defaults.

[SPEC.md](SPEC.md) describes current behavior. [implementation.md](implementation.md) tracks remaining roadmap work. Further test execution requires separate authorization under [AGENTS.md](../AGENTS.md).

## Lockdown and historical cleanup, December 23

Committed the December 17 and December 19 Linux/Windows UI changes on `main` as `3fb505f`. Ran `cargo test --locked --offline` on Linux: 65 passed, 0 failed, 23 display-dependent tests ignored.

Removed obsolete historical assets and logs: `agent-docs/design-previews/`, `agent-docs/design-references/`, `agent-docs/cleanup-review.md`, `agent-docs/code-audit.md`, `agent-docs/gtk-checklist-crash/`, `agent-docs/manual-testing.md`, and the empty `docs/` directory. Runtime `assets/` were kept intact. Trimmed `current-milestone.md` and `implementation.md` to the current baseline and remaining work.

Before locking down macOS against this spec, confirm the GitHub Actions CI and Arch/Windows Packages runs on `main` pass, and recheck the December 17 and 19 changes on Windows and Wayland.

## Minimum note size and font controls, December 19

Paper and Notebook keep their writing margins while the centered footer has room for its 228 x 34 layout at the 268 x 240 minimum. Swatch outlines and All Notes icon padding no longer add to the requested size. The font button shows Theme in the inherited typeface and names the family in its tooltip and accessible label. Choosing a named font still keeps it across theme changes.

The existing Wayland check now uses the editor minimum, checks the footer against its requested size and the writing area, and checks that opening More keeps the footer in place. It has not been run. Verify the minimum size, both color pages, and the distinction between Theme and an explicit font in a disposable profile.

## Settings restoration, strip redesign, pop-out collapse, and inline pill menus, December 17

- Restored `TabLayout` (`Classic` default, `Stacked`, keeping `adjacent` and `overlapping` aliases), set `MarkerStyle::Bar` as default, stopped stripping `tab_layout` on load, and restored Settings rows for `Tabs` (`Classic` | `Stacked`), `Marker` (`Bar` | `Tag`), and Playful-only `Edges` (`Clean` | `Wavy`).
- Fixed pop-out collapse by scoping hover reveal to `strip_root`, adding `suppress_reveal_until_settled` until collapse settles, closing docked notes without bouncing through `reveal()` in `open_separate`, and collapsing the strip when `open_docked` focuses an already-detached window.
- Refined strip geometry (`22 px` depth, `10 px` uppercase titles at `0.04em`, `22 x 22 px` utility buttons with `13 px` icons, `72/84 px` vertical caps, `64..90 px` horizontal width clamp, `3 px` Classic gap and `-6 px` Stacked overlap, `4 px` Classic pull-out, `22 px` reveal slide, `18 px` end inset), tightened the docked gap to `6 px`, and removed the docked-note curved bridge (Quick Search retains its arrow).
- Replaced `.dot-capsule` with a Cairo-drawn `15 px` outward-flared `Tag` tab flush with all four screen edges (`5 px` dots with `5 px` spacing) alongside the inset `3 x 36 px` `Bar` marker. Oversampled SVG icon masks with the Cairo CTM scale and a `2x` minimum.
- Replaced floating footer popovers with a fixed `228 x 34 px` inline `gtk::Stack` capsule inside `.note-footer` (`8+8` swatches with `+` toggle, fixed `94 px` `font_cycle` + `S | M | L`, `pattern_cycle` + list/copy/pop-out or archive/restore/Windows capture-exclusion/delete, plus `selection`), guarded `SelectionTools` against resetting inline pages on non-selection cursor moves, converted All Notes Sort to a 1-click `Recent`/`Title` toggle, and cleared stale `current-note` tab classes in `place_edge`.
- Added morphing pill icons (`180 ms`, respecting GTK animation settings): `pattern_cycle` interpolates six round-cap Cairo strokes across `Plain`, `Dots`, `Grid`, and `Ruled`, `color_expand` rotates `+` 45 degrees into `×`, and both `font_cycle` and `pattern_cycle` spin their dual-arc cue 180 degrees on click.
- Deepened Playful fills with Purple `(143, 111, 214)`, tightened `.editor-card` padding, shrank default individual notes to `280 x 310` logical pixels (`268 x 240` minimum), and matched corner radii to the `12 px` scale (`16 px` Playful Clean, `12 px` Playful Wavy, `10 px` Paper and Minimal Light/Dark, `8 px` Notebook, `20 px` Minimal note cards, `12 px` Quick Search).

Static checks passed with zero warnings: `cargo fmt --all -- --check`, `git diff --check`, `cargo check --locked --offline --all-targets`, and `cargo clippy --locked --offline --bin stickies -- -D warnings`. Suggested manual checks: popping out a docked note, clicking a tab for an already-detached note, switching `Classic`/`Stacked`, `Bar`/`Tag`, and Playful `Clean`/`Wavy` across four edges and all six themes, checking inline pill pages, morphing icons, and `Escape`/outside-click dismissal at minimum note width, All Notes Sort toggle, and Windows detached capture exclusion inside `more`.

## Windows verification and review remediation, December 16

`scripts/prepare-windows-notices.py` pins MSYS2 `MINGW-packages` commit `83aa1b54e6ffc3c97d2ca966426674b4b76770bc` with `gstreamer 1.28.10-1`, `gst-plugins-base 1.28.10-1`, and `gst-plugins-bad-libs 1.28.10-2`. All three upstream `.tar.xz` SHA-256 hashes match the PKGBUILDs, and all 12 original notice files match `1.28.9`.

[Packages run 49741155424](https://github.com/0atxl/stickies/actions/runs/49741155424) at `8cfa677373a45b5d84478f3429cdb81d58cb0556` passed Arch Linux x86_64 and Windows x86_64. The owner verified the extracted Windows bundle on a clean Windows 11 Pro VM (launch, edge strip, taskbar suppression, pop-out collapse, detached resize, delete toast, tray, and capture exclusion). 150% display scaling remains unverified because Windows asked to sign out over RDP. [CI run 49746296972](https://github.com/0atxl/stickies/actions/runs/49746296972) passed formatting, desktop-entry validation, all-target compilation, Clippy, 65 automated tests (23 ignored), and the release build.

The December 16 audit remediation (`844914b`) staged `migrations/004_annotations.sql`, unioned `extra_bounds` into Linux `apply_input_region` during the delete toast, fixed Windows foreground/region/capture-protection edge cases, guarded draft creation and deletion flows, restored `:focus-visible` outlines and contrast fixes, added accessible names, and broke the `DndWatch` monitor `Rc` cycle. Deferred items remain `L6`/`L7` DPI scaling, `L35` performance refactors, `L27` live dark-mode listening, `L56` migration renaming, `L57` to `L59` packaging/website copy, `N1` version bump, latent cleanups `L2`/`L36`/`L37`/`L41`/`L42`/`L60`, and minor diff-review follow-ups (`clean-note`, two `is_draft(..).unwrap_or(false)` calls in `main.rs` and `manager.rs`, `edge.rs` search-child unwrap, and `presentation.rs:249-263` pre-call ordering).
