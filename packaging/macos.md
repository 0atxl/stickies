# macOS Apple Silicon packaging

Stickies for macOS (`Stickies.app`, bundle ID `dev.stickies.Stickies`) builds the `stickies-macos` binary from `src/bin/stickies-macos.rs` and the native AppKit edge panel from `src/macos/panel.m`. It targets Apple Silicon (`arm64`) on macOS 14.0 or newer.

## Behavior and storage

- Hover over the marker on the selected screen edge to reveal recent notes (pinned first), plus New Note, Search (opens All Notes search), and All Notes.
- Menu bar icon provides New Note, All Notes, Settings, and Quit Stickies. Global shortcut `Option-Command-N` creates a draft with the title focused. `Command-N`, `Command-Z`, `Command-Shift-Z`, `Command-Y`, and `Command-B/I/U` work across note editors.
- Fresh installs match mainline defaults: `Playful Clean`, `4` visible notes, `Bar` marker, and `Classic` tabs. An empty database shows the Welcome state in All Notes instead of seeding a sample note.
- Data lives under `~/Library/Application Support/Stickies/` (`notes.db`, `config.toml`, and `notes.lock`). Window frames are stored in app preferences under `dev.stickies.Stickies`. No automatic migration from the earlier `"Stickies Prototype"` directory is performed.
- Launching a second instance notifies the running instance via `NSDistributedNotificationCenter` to open All Notes and exits cleanly.
- Invalid `config.toml` files fall back to defaults without overwriting the file or saving over it in Settings.
- `Hide in fullscreen` updates `collectionBehavior` on the edge strip and Delete Undo toast live. Display changes re-clamp the strip, toast, docked note, and open windows into the safe work area below any notch.
- `SIGTERM`, `SIGINT`, `SIGHUP`, `Command-Q`, and AppleScript quit flush docked, detached, and All Notes editors before exiting.

## Build and package

Use an Apple Silicon Mac running macOS 14.0+ with Xcode Command Line Tools, Rust stable, and Homebrew packages:

```sh
brew install pkgconf gtk4 libadwaita librsvg adwaita-icon-theme
bash scripts/package-macos.sh
```

`scripts/package-macos.sh`:

1. Compiles `stickies-macos` in release mode with `MACOSX_DEPLOYMENT_TARGET=14.0` and `-O2` for `panel.m`.
2. Stamps `packaging/macos/Info.plist.in` with the version from `Cargo.toml` and builds `AppIcon.icns` from `data/dev.stickies.Stickies.png`.
3. Compiles minimal `org.gtk.*.gschema.xml` schemas, copies minimal `Adwaita` and `hicolor` theme files, and copies the SVG `gdk-pixbuf` loader with a relocatable `loaders.cache.in` template (expanded at startup into the user cache directory).
4. Copies every transitive non-system dylib into `Contents/Frameworks/`, rewrites install names to `@rpath`, strips external `/opt/homebrew`, `/usr/local`, and `/Users/` references, and fails if any external reference remains.
5. Runs `scripts/prepare-macos-notices.py` to collect original Homebrew Cellar notices, enabled macOS Rust dependency notices, font licenses, and LGPL relinking notes into `Contents/Resources/Licenses/` and `Contents/Resources/THIRD_PARTY_NOTICES.txt`.
6. Signs inside-out (dylibs and `.so` loaders first, then `Contents/MacOS/Stickies`, then `Stickies.app`), verifies with `codesign --verify --deep --strict`, creates `dist/macos/Stickies-arm64.zip`, `dist/macos/stickies-macos-source.zip`, and `dist/macos/SHA256SUMS`.

## Optional Developer ID signing and notarization

Without signing environment variables, the script applies an ad-hoc signature (`--sign - --timestamp=none`). To sign with Developer ID and hardened runtime:

```sh
export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (TEAMID)"
```

To also notarize and staple automatically, supply either a keychain profile:

```sh
export APPLE_NOTARY_PROFILE="your-notary-profile"
```

or Apple ID credentials:

```sh
export APPLE_ID="you@example.com"
export APPLE_TEAM_ID="TEAMID"
export APPLE_APP_PASSWORD="app-specific-password"
```

## GitHub Actions

Trigger the macOS-only build from Linux:

```sh
gh workflow run packages.yml --ref BRANCH -f macos=true
gh run list --workflow packages.yml --branch BRANCH --event workflow_dispatch
gh run watch RUN_ID --exit-status
gh run download RUN_ID --pattern 'stickies-macos-arm64-*' --dir mac-download
```

Verify checksums with `shasum -a 256 -c SHA256SUMS` (macOS) or `sha256sum -c SHA256SUMS` (Linux).

## Phase 6E manual verification checklist

1. Extract `Stickies-arm64.zip` on a clean or non-Homebrew Apple Silicon Mac (macOS 14.0+), move it to a path with spaces, and launch. Confirm icons, fonts, and SVG utilities render without Homebrew paths.
2. Confirm fresh launch opens no note, creates no `"Scratch"` note, uses `Playful Clean`, `4` visible notes, `Bar` marker, and `Classic` tabs, and shows Welcome in All Notes.
3. Launch a second instance while running; confirm All Notes opens and the second process exits cleanly.
4. Test all six looks and all four edges on Retina (2x) and 1x displays, including Classic/Stacked, Bar/Tag, hover delay (`140 ms`), leave grace (`350 ms`), pop-out suppression, and 3-line checklist fit at `268 x 240`.
5. Test notched display top-edge clearance, external display connect/disconnect re-clamping, and `Hide in fullscreen` across Spaces.
6. Test `Option-Command-N`, `Command-N`, `Command-Z`, `Command-Shift-Z`, `Command-Y`, `Command-B/I/U`, Escape focus return, Delete Undo toast, Bottom `NorthWest` resize, invalid `config.toml` fallback, and quit flushing on `Command-Q`, menu Quit, AppleScript `tell application id "dev.stickies.Stickies" to quit`, and `SIGTERM`.
7. Check `Launch at login` toggle and System Settings status, then restore the original setting.
