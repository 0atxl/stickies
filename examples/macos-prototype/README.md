# Stickies Edge Prototype

This Apple Silicon prototype uses the shared compact editor and All Notes window. Hover over the marker on the right edge by default to reveal up to five recent notes, with pinned notes first. Click a tab to open or switch notes. The plus button and Command-N start a draft. Type a title or body to keep it. The magnifying glass focuses search in All Notes. The grid opens All Notes, where you can also manage archived notes or change settings.

Click the note icon in the Mac menu bar for New Note, All Notes, Settings or Quit Stickies. Press **Option-Command-N** while another app is active to start a draft with the title focused. If macOS refuses the shortcut, the menu shows "⌥⌘N unavailable" and New Note still works by click. Command-N works in docked notes, detached notes, and All Notes. Command-Z, Command-Shift-Z, Command-Y, and Command-B/I/U handle undo, redo, and formatting.

Choose **More → Pop out** in a docked note or **Pop out** in All Notes to open a separate window. Click that note’s tab to bring the same window forward. Drag the grip above the title to move it. Closing the window leaves the note in All Notes. Its tab opens it at the edge again.

In Settings, choose Left, Right, Top or Bottom under Edge. Position moves the strip to the start, center or end of that edge. The marker and docked editor follow the selection and stay clear of the menu bar and Dock. Changing the edge leaves detached windows in place.

Under **Tabs**, choose Classic for separate tabs or Stacked for overlapping tabs that grow under the pointer. Under **Marker**, choose Bar or Tag. Tag shows a colored dot for each visible note and one neutral dot when the strip is empty.

Choose **More → Delete** in a docked or detached note. Stickies saves pending edits before deleting. If saving fails, the editor stays open. For a saved note, click **Undo** beside the strip within six seconds to restore it. A newer deletion replaces the previous Undo button. Discarding a blank draft does not offer Undo.

**Launch at login** starts off. Turn it on in Settings to register the current app bundle with macOS. Keep the app in a stable location. If macOS requests approval, check System Settings → General → Login Items & Extensions. Reopen the drawer to see the current system status. The prototype never enables itself at startup.

Drag the lower-left grip when docked on the right, the upper-left grip on the bottom, or the lower-right grip on the left or top. The side next to the strip stays anchored. Detached notes resize from the lower right. New windows start at 280 × 310 points. The size limits are 268 × 240 and 640 × 720, subject to available screen space. The docked editor remembers its size and position along the selected edge. Each detached note and All Notes remember their own size and position. macOS stores these frames in the prototype’s preferences. Launch shows the strip and menu bar icon without opening a note. Open a window to restore its frame within the available screen area.

The first launch creates Scratch. The editor autosaves to `~/Library/Application Support/Stickies Prototype/notes.db`. Settings live beside it in `config.toml`. Only one instance can use this database at a time. Closing All Notes returns keyboard focus to an open edge editor. Escape dismisses an inline menu or selection first. With neither open, Escape or the close button hides the docked editor or closes the detached window.

Switching notes, closing a window and quitting all save pending edits first. If saving fails, the operation stops. Command-Q, Quit Stickies and AppleScript quit use the same checks. AppleScript reports cancellation if saving fails.

The initial theme is Playful with Wavy edges. The line and shadow follow the paper outline. Choose Clean under Settings → Edges for a lighter border. The AppKit window behind the note is transparent.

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
3. Click the first tab once and type immediately. Check the first visible frame separately from where the letters land. Switch to a disposable TextEdit document, click back into the note body and type again. Verify the text in both windows. System Events can still list TextEdit as frontmost while Stickies receives keys. Click the center of one checkbox and three points above another. Only the intended rows should toggle, with the caret unchanged.
4. With the editor open, open All Notes from the grid and close it. Type without another click. The text should land in the note. With no selection or menu open, press Escape once and type again. Check that TextEdit receives the letters.
5. Create a second note with Command-N. Edit it, then use the tabs to switch between the two. Check both titles, body text, checklist states and formatting.
6. With the editor active, press Command-Q immediately after editing. Relaunch and check both notes. Record the macOS version, display scale and commit with any failures.
7. Resize the docked editor and check that its right edge stays fixed. Pop it out, move it and drag its lower-right grip to grow and shrink it. Check that the toolbar fits at the minimum size.
8. Edit the detached note and pop out a second one from All Notes. Click the first note’s tab. Check that it brings the same window forward, then close it and reopen it from the strip. The edit should remain and the other window should stay open.
9. With a detached note open and the edge editor hidden, click the grid once. Check that one All Notes window appears. Move and resize it. Quit with Command-Q, relaunch, then open the docked editor, the same detached note and All Notes. Compare their positions and sizes with the frames saved before quitting.
10. With TextEdit active, press Option-Command-N and type immediately. Check that one draft opens and receives the title. Press Escape, then type in TextEdit without clicking. Try New Note from the menu. Choose Settings twice and check that the drawer stays open. Choose All Notes to return to the list. Quit Stickies from the menu and check that the icon disappears.
11. Check all four edges and a noncentral position. Hover, click a tab and check the editor opens inward. Resize a bottom-docked note from its upper-left grip and check both the lower and right edges stay fixed. Relaunch and check the last edge and position.
12. Toggle Launch at login and check the registration in macOS. Restore the original setting. A fresh sign-in is a separate check.
13. On a 1× display, open Settings with the Edge and Position rows fully visible. Check the top strokes in Top, Center and Bottom. In Playful with the default font, compare a three-line checklist at 370 × 370 and 268 × 240. All three short lines should fit above the control bar. Check that the bar stays centered with a clear gap above the wavy outline. Restore the original size.
14. With a saved note open, run `osascript -e 'tell application id "dev.stickies.EdgePrototype" to quit'`. Check that the command exits with status 0, the process exits and the notes lock is free. Relaunch and open the same note. Check its contents and window size.
15. Launch with a fresh temporary home directory. Use `lsof` to confirm the app opened both `notes.db` and `notes.lock` there. In that disposable database only, add a SQLite trigger that rejects updates to the note body. Type in Scratch and wait for the save error. Check that the entire message wraps inside the note, including the database error at the end. Run the quit command from step 14. Expect cancellation (`-128`), the edit still visible, the stored body unchanged and the lock held. Drop the trigger and choose Quit Stickies without retyping. Check that the edit was saved once and the lock released.
16. In a temporary profile with the default two-minute timeout, type in Scratch and press Escape to hide it. After six seconds, send the quit command from step 14 without moving the pointer or typing. Time the AppleScript reply, process exit and lock release from the same start. All three should finish promptly, before the inactivity timer fires. Check that Scratch kept the edit. Time TextEdit cleanup separately. Dismiss any spelling suggestion in the disposable document before asking TextEdit for its path or saving it through AppleScript.
17. Choose Stacked and Tag with several distinct note colors. On each edge, check dot order, hover growth, clicks where tabs overlap and access to all three tools. Relaunch to check persistence. Switch back to Classic and Bar.
18. With disposable data, delete a pinned docked note and undo it. Check the text and pin in All Notes. Delete a detached note, check that the window closes and let Undo expire. Check replacement after two quick deletions, the neutral Tag when empty and the absence of Undo for a blank draft. With writes blocked as in step 15, check that Delete keeps the unsaved editor open.

The native strip uses one screen. Search opens in All Notes. Dragging the marker to a custom position is not available on Mac.
