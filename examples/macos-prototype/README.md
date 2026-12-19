# Stickies Edge Prototype

This Apple Silicon experiment opens one editable note from the right edge of the primary screen. It uses the shared GTK editor and an AppKit panel. Close the note to hide it. **Quitting discards all edits.** The prototype starts with an in-memory SQLite database and default settings every time.

## Build from Linux

Linux can type-check the shared Rust code with `cargo check --locked --example macos-prototype`. Apple frameworks and the final link require a Mac. The [Packages workflow](../../.github/workflows/packages.yml) has a manual Mac-only option. It uses GitHub's [macos-15 arm64 runner](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) and never launches the application or runs tests.

GitHub can build only a pushed revision. The existing CI workflow runs tests on ordinary pushes. For a build-only branch, use [GitHub's skip instructions](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/skip-workflow-runs) on the pushed commit with the owner's approval. A manual dispatch still works.

Once the prototype is on a remote branch, use the [GitHub CLI](https://cli.github.com/manual/gh_workflow_run) from Linux. The existing Packages workflow is already on the default branch. Supply the new input explicitly when building a branch that introduces it. Substitute the actual remote branch and run ID.

```sh
gh workflow run packages.yml --ref BRANCH -f macos_prototype=true
gh run list --workflow packages.yml --branch BRANCH --event workflow_dispatch
gh run watch RUN_ID --exit-status
gh run download RUN_ID --pattern 'stickies-macos-prototype-arm64-*' --dir mac-download
```

Once the checkbox is available in **Actions → Packages → Run workflow**, selecting **Build only the Apple Silicon prototype** does the same thing. Leaving it unchecked builds Arch and Windows.

In the directory containing `SHA256SUMS`, run `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS. The artifact includes the app ZIP and matching source ZIP. A successful build establishes compilation and packaging only.

## Use an interactive Mac

Use Apple Silicon with macOS 15 or newer and the standard Homebrew installation in `/opt/homebrew`. The app links to Homebrew libraries. Install them on the Mac with `brew install gtk4 libadwaita librsvg adwaita-icon-theme`. Unzip the app in Finder. It has an ad hoc signature and no notarization. If macOS blocks it or the library versions differ, build the matching source locally.

For a local build, install Xcode Command Line Tools, Rust stable via rustup, and `brew install pkgconf` in addition to the libraries. Run `bash examples/macos-prototype/build.sh` from the source root. The result is `target/macos/Stickies Edge Prototype.app`.

## Manual checks after separate approval

1. Launch the prototype and record whether startup takes focus. Return to TextEdit and keep typing while hovering over the right-edge marker. The tab should reveal the title without interrupting typing.
2. Move away. The marker should collapse. Click and scroll next to the marker and in the area the expanded tab just left. TextEdit should receive the first event.
3. Click the tab once. The editor should open to its left with the body focused. Edit the title and checklist. Close, hover and reopen. The updated title and edits should remain.
4. With the editor active, press Command-Q. Relaunching should show the original scratch note. Record the macOS version, display scale and workflow commit with any failures.

This prototype covers one screen and one note. It does not port All Notes, persistent storage, resize, pop-out or login integration.
