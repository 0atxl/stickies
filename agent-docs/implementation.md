# Stickies finishing roadmap

[current-milestone.md](current-milestone.md) defines current authorization and status. [SPEC.md](SPEC.md) describes current behavior. This roadmap tracks remaining reliability and release work.

## Product scope

Stickies is a small, native scratchpad for Linux Wayland, Windows, and macOS Apple Silicon. It uses Rust, GTK4/libadwaita, Wayland Layer Shell on Linux, Win32 edge hosts on Windows, AppKit edge panels (`src/bin/stickies-macos.rs`, `src/macos/panel.m`) on macOS, and SQLite. Local editing works offline without an account. There is no telemetry or application-owned cloud backend.

- Plain-text note bodies, clickable checklists, simple list controls, inline formatting (bold, italic, underline, strike, highlight, circle), and shared title/body undo and redo.
- Copy text is sufficient. Dedicated Markdown editing, Markdown rendering, and file export are not required.
- Basic multi-monitor correctness belongs in the release. Automatic cursor-following is deferred; do not add a monitor picker or separate decks per monitor.
- Google Drive sync remains a future requirement outside the current release, with its scope needing a separate decision. Disconnected local editing must keep working.
- Application-level note encryption is not required.
- Target Wayland broadly, with staged compatibility verification. Hyprland is the development reference, not the product boundary.
- Virgil is the Paper default handwritten font, Inter the Minimal font, JetBrains Mono the monospace choice, Kalam the Playful default, and Kevin Sans the Notebook default.

## Remaining release and verification work

Use roughly 10 to 30 ordinary notes, mostly short, with a few longer notes containing paragraphs, lists, and formatting. Add small boundary fixtures only where needed (empty database, single note, or 4/5 slot boundary). Always use a disposable temporary profile for local verification.

| Item | Complexity | Reason and completion condition |
|---|---|---|
| Checklist caret, wrap, and emoji keyboard coverage | Medium | Shared buffers, hidden markers, and anchors interact. Close remaining caret/wrap and emoji keyboard gaps while preserving shared-view, failure/retry, Unicode, history, and saved encoding behavior. |
| Focus, timeout, shortcuts, accessibility, and scaling | Medium | Input crosses native windows, popovers, and layer surfaces. Verify accessible names, keyboard focus, fractional/high scales (including Windows 150% DPI), and edit retention during output recovery. |
| Startup, shutdown, and installed login | Medium | Verify an installed executable launches after login, delivered session-end flushes active sessions and logs rejected writes before exiting, and invalid config stays untouched. |
| Full-body All Notes excerpts | Small | Confirmed defect: `manager.rs::note_row` and live snippet updates in `sync_editor` flatten full bodies for ellipsized labels. Bound both label inputs without truncating saved text, search, editing, or Copy text. |
| Basic multi-monitor correctness | Medium | Both layer surfaces and geometry must track the same surviving output across hotplug and mixed scale without duplicate strips or lost edits. No automatic cursor following. |
| Cross-compositor Wayland compatibility | Large | Verify placement, focus, input pass-through, resize/movement, fullscreen, scaling, hotplug, and session startup across Sway, KDE Plasma Wayland, and other Layer Shell compositors. |
| GTK object lifetimes and resource use | Medium | Static review exists, and callbacks use weak references. Confirm closed views, menus, and buffer subscriptions release cleanly across repeated open/close cycles at supported scales. |
| Release UI verification | Small | Use the [phase 5 baseline](SPEC.md#edge-strip) for the release build. Verify Classic and Stacked tabs, Bar and Tag markers, Clean and Wavy, inline menus, icon motion, the 268 × 240 minimum and Theme versus an explicit font. Check Windows capture exclusion and 100% and 150% DPI on Windows. The [Wayland review](current-milestone.md#phase-5-design-baseline) covers the completed Linux comparisons. |
| Packaging install, upgrade, and removal verification | Medium | Repeat Arch install, launcher/icon lookup, login, upgrade, and removal checks on the current release candidate without deleting user notes. |

## Focused follow-ups

| Topic | Evidence and smallest follow-up |
|---|---|
| All Notes excerpts | `manager.rs::note_row` and `sync_editor` flatten full bodies for ellipsized labels. Bound both inputs with a Unicode-safe excerpt cap. |
| Monitor selection | Both layer windows retain one GDK monitor and handle removal, geometry, and scale updates. Multi-monitor hotplug and mixed-scale behavior remain unverified. |
| Layer Shell availability | Startup checks `is_supported()` and requires `protocol_version() >= 4` before constructing surfaces. Runtime rejection checks remain pending. |
| Duplicate state | `app.rs::AppState` retains an open-note guard and temporary overflow membership used by `main.rs` and `edge.rs`; returned events have no production consumers. Trace before consolidating. |
| Checklist completion branches | `toggle_checklist` removes an existing prefix itself and calls `toggle_line` only to add an absent prefix. Two x/space swap branches inside `toggle_line` appear unreachable in production; verify callers before removing and updating the test that calls the old contract. |
| High-scale icons and lifetimes | Confirm SVG mask oversampling stays sharp at high scale and that closed editors, sessions, and menus do not accumulate retained objects. |
| Deferred review items | `L6`/`L7` DPI scaling, `L35` performance refactors, `L27` live dark-mode listening, `L56` migration renaming, `L57` to `L59` packaging/website copy, `N1` version bump, latent cleanups `L2`/`L36`/`L37`/`L41`/`L42`/`L60`, plus minor diff-review follow-ups (two `is_draft(..).unwrap_or(false)` calls in `main.rs` and `manager.rs`, `edge.rs` search-child unwrap, and `presentation.rs:249-263` pre-call ordering). |

## Staged Wayland verification

1. Confirm actual dependencies: Wayland, `zwlr_layer_shell_v1` v4+, compatible GTK/libadwaita/gtk4-layer-shell libraries, a session bus, and normal GTK toplevel move/resize support.
2. Use Hyprland as the current regression baseline.
3. Verify Sway and KDE Plasma Wayland next: input/focus, fullscreen layer policy, minimum sizes, movement, login/session-end, and hotplug/mixed scale. No development-machine window rule may be an installation prerequisite.
4. Expand to other Layer Shell implementations (COSMIC, Niri, River, Wayfire) one environment at a time.

GNOME Wayland without Layer Shell v4+ cannot run the edge implementation; document this as a protocol limit rather than a Hyprland restriction. X11 is outside the Wayland release. Omarchy DND is optional; other desktops leave the strip visible. Compositor keybinding examples stay in README.

## Deferred work and explicit exclusions

| Item | Complexity | Notes |
|---|---|---|
| Automatic cursor-following | Large | Global cursor access varies and moving surfaces can remap them. Decide docked-note behavior first. |
| Google Drive sync | Large | Needs separate scope decision covering auth, offline edits, deletions, and conflict handling. Do not copy a live SQLite database. |
| AppImage, Flatpak, Debian, RPM | Medium each | Deferred until after current Arch and Windows releases stabilize. |
| macOS Apple Silicon parity | Medium | First-class target on `macos-parity` (`src/bin/stickies-macos.rs`, `src/macos/panel.m`); Phase 6E VM verification is paused pending shared UI fixes. MCP stays deferred. |

No rich document editor, attachments, team workspace, generic sync framework, application-owned backend, Markdown export, or note-encryption feature is planned.

## Constraints

Keep current module responsibilities and the Rust/GTK4/libadwaita/Layer Shell/Win32/AppKit/SQLite stack. Preserve migrations 1-4, legacy configuration acceptance, and saved styles. Keep MPL-2.0 and bundled asset licenses. Do not add speculative storage, event, or portability abstractions. Commits and pushes need explicit authorization.
