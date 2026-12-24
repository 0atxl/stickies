# Stickies: current product specification

This is the Linux and Windows design baseline after phase 5. See [current-milestone.md](current-milestone.md) for release status and [implementation.md](implementation.md) for follow-up work.

## Edge strip

Sources: [edge.rs](../src/edge.rs), [main.rs](../src/main.rs), [motion.rs](../src/motion.rs), [edge-strip.css](../assets/edge-strip.css).

The strip starts dormant. It shows up to four active notes by default. The file-only `visible_notes` preference also accepts five. The strip follows the current All Notes sort. Each launch starts with Recent.

| State | Visible content and behavior |
|---|---|
| `Dormant` | An inset `3 × 36 px` rounded `Bar` by default (translucent fill with a `1 px` hairline rim), or a Cairo-drawn `15 px` outward-flared `Tag` tab flush with the screen edge (`5 px` borderless dots with `5 px` spacing, one per visible saved note or one neutral dot when empty). Click to reveal tabs or hover for 140 ms with hover enabled. |
| `Tabs` | Title tabs plus New note, Search and All Notes buttons. Pointer departure schedules collapse after 350 ms. Escape starts collapse without the leave grace. |
| `Search` | Tabs remain visible beside an input and active-note results, including notes beyond the configured slots. Pointer departure and focus loss leave Search open. |
| `Docked(id)` | Tabs remain visible beside one editable note. Hover and pointer departure do not replace or collapse it. Selecting another tab saves and switches directly. |
| `Reposition` | Expanded strip with a temporary drag preview and Done/Cancel controls. Done persists the position; Cancel or Escape restores the saved position. |

- Closing Search or manually closing a docked note returns to Tabs; the normal leave grace can then collapse it. Opening the docked note away closes without bouncing through `Tabs` reveal, clears pointer state, and suppresses hover re-reveal until collapse settles so transient enter events on the note panel or handover cannot reopen the strip. Clicking a tab or search result for a note already open in a separate window collapses the strip and focuses that window. Hover reveal listens on `strip_root` only, never the note panel `root`. Opening a different note away from All Notes does not collapse an unrelated docked editor. A docked inactivity timeout saves/closes the note and collapses the strip to its marker. A failed save keeps the editor and tabs open. Search also closes through its button, opening a result, or Toggle strip.
- Quick Search requests 224 px width and always reserves a 128 px results area. Fewer matches leave unused space; the no-match/create action occupies the top of that same area. Query changes do not shrink or expand the outer popup. Content changes share one queued measurement/placement pass; unchanged popup bounds do not request another presentation. Its scrollbar is hidden; wheel scrolling and keyboard selection still reach all matches. The no-match creation label stays short.
- Quick Search draws its arrow inside the native autohiding GTK popover. The arrow uses the panel fill and border. An outside click dismisses the popover and its arrow together. Moving the pointer away leaves it open. Escape and control/result actions still close it. Native dismissal may consume the first outside click, requiring another click to activate the underlying application. Reopening search starts with a blank query.
- Search uses title/body matching and the active collection's sort. Up/Down selects a result and scrolls it into view while focus remains in the entry; Enter opens it. Refreshed results keep their selected row visible after allocation. With no matches and a nonblank query, Enter or the displayed create action makes a note whose title is the trimmed query. An empty query never creates a note.
- Opening a tab/result for a note already in a separate window focuses that window. It does not create a second individual editor for the same note.
- Tabs show 22 px of depth at rest. Labels use 10 px semibold uppercase Inter with 0.04 em tracking, or 0.03 em in Notebook. Long titles truncate without tooltips. Left and Right rotate the labels. Top and Bottom use a common width based on the widest title plus 14 px, clamped to 64–90 px and limited by available space. The width stays fixed during editing while the revealed tab count and available space stay the same.
- Classic is the default. Tabs have a 3 px gap, a 4 px inset at each end and a vertical length of at most 72 px. Each tab is 26 px deep, with 4 px beyond the screen edge at rest. Hover pulls the tab 4 px inward. The docked note's tab stays pulled out. Adjacent tabs stay still.
- Stacked overlaps tabs by 6 px, reserves 18 px at each end and caps vertical length at 84 px. Hover uses the resting centers, magnifying the nearest tab up to 24% with a cosine falloff over 1.5 pitches. At a tab's center, each immediate neighbor grows by 6%. Drawing proceeds from the farthest neighbor to the hovered tab. Hit testing reverses that order.
- The utility group contains contiguous 22 × 22 px New note, Search and All Notes buttons with 13 px icons and faint dividers. Docked notes sit 6 px from the resting strip without a connecting bridge.
- Tabs and utilities have flat screen edges and rounded exposed corners. Stacked identifies the active note by its frame. Titles stay semibold without underlines. Each tab keeps the note's fill or accent stripe and the theme's shadows.

| Look | Exposed corners | Tab treatment and Stacked active state |
|---|---|---|
| Playful Clean | 10 px | Pastel fill, sheen gradient and 1 px white inset highlight at 26% opacity. The active tab adds a dark inset outline. |
| Playful Wavy | 12 px | Pastel fill, 1.5 px `#202923` border and 2 px hard shadow. The active tab adds a thin outline inside the border. |
| Paper | 10 px | Warm `#faf4e4` paper with a 2 px color stripe at the top of vertical tabs or the left of horizontal tabs. The active tab has a stronger warm border and shadow. |
| Minimal Light | 10 px | White with a 2 px stripe along the free edge. The active border darkens. |
| Minimal Dark | 10 px | `#262a33` with a 2 px stripe along the free edge. The active border lightens. |
| Notebook | 8 px | `#fbf8f1` with a 2 px note-colored stripe. Active tabs keep the stripe, with `#e7edf4` paper, `#2c4f9e` text and a stronger blue border in Stacked. |

- Quick Search, Reposition and the strip's Undo message share the theme's surface, ink and border colors. Wavy adds a 1.5 px dark border and a hard shadow 2 px down and right. Quick Search and Reposition use 8 px corners in Notebook and 12 px elsewhere. Undo uses 8 px corners in every look. Only Quick Search draws an arrow.
- Marker dragging in Dormant saves its along-edge position on release. Settings Reposition previews dragging without writing until Done. A failed Done keeps the preview and error for retry or cancellation. DND or closing All Notes cancels Reposition. Entering it first saves/closes any docked note; a failed save blocks entry.
- Reveal uses a shared 160 ms slide/fade; collapse uses 110 ms. The bar, all tabs and utilities use one progress value, including reversal, with no per-tab stagger. Quick Search and its arrow fade together over 120 ms on programmatic close. Docked notes use the same fade duration. Switching between docked notes keeps the sheet opaque, retains its dimensions and keeps its position when the new tab still falls within the sheet's span, and crossfades the two editor children over 120 ms. The existing save/release guards run before switching; the incoming session loads before the current view is released. The outgoing editor cannot receive input and is removed after the transition. Repeated switches, closure and reduced motion clean up the outgoing child. Reopening the same Search panel during its outgoing fade reverses from its painted opacity, with the arrow sharing that opacity. Hover uses a frame-clock follower in the existing motion helper, covering 99% of the remaining distance in 120 ms and stopping within 0.001 of its target. New pointer positions update the destination of the running callback instead of restarting an animation. Its first frame uses the pointer-event timestamp so an idle clock cannot consume the entrance. Motion reverses from the painted progress; leave grace waits for reveal to finish.
- Custom motion uses opacity/transforms inside stable geometry. It respects Reduce motion and GTK animation settings; Reposition settles strip motion and returns hover scale to its resting value. Typing settles an unfinished Search panel fade. Input uses final tab bounds during reveal and retains them through collapse, with the existing stable 20 px hit allowance and a 7 px dormant bar hit allowance.
- Two Layer Shell windows use namespaces `stickies-strip` and `stickies`, reserve no desktop space (`exclusive_zone(-1)`), and keep a screen-sized extent across states. Transparent space outside their input regions passes pointer input through.
- On Linux with GTK 4.22 or newer, a scoped CSS provider sets `backdrop-filter: none` on both `window.edge-window` nodes above user CSS priority. This prevents theme window filters from requesting blur across their transparent screen-sized backgrounds. Older GTK versions skip this unsupported property. Compositor-enforced effects remain compositor-owned.
- Transient content uses Layer `Top` when `hide_in_fullscreen` is true and `Overlay` otherwise. A docked note uses `Overlay`. This is a layer policy; there is no explicit fullscreen-window detector.
- With `hide_in_dnd`, Omarchy DND hides the strip and transient panel while preserving an open docked note. When `OMARCHY_PATH` is present, watch `~/.local/state/omarchy/notifications/quiet.json` or the legacy `~/.local/state/omarchy/notifications.json` if the notifications directory is absent. Missing or invalid state means false.
- Dormant surfaces take no keyboard focus. Explicit opening requests focus, then returns to on-demand focus after activation. Hover alone does not request exclusive focus.
- The first valid GDK monitor is selected at startup and explicitly assigned to both layer windows. The strip retains that monitor while available, irrespective of pointer movement or list reordering. Removal selects the first valid remaining monitor in GDK list order. Geometry uses its logical width/height with an output-local origin of zero, without adding desktop coordinates or multiplying by scale.
- On Windows, the app applies the part of the system DPI scale that GDK has not already applied. The strip slides by its visible depth. Panel gaps, input padding, the Tag curve and the Quick Search arrow follow the same scale as the controls. The Tag and arrow strokes compensate for the extra scale to match the 1 px CSS hairlines or 1.5 px Wavy border. On Wayland, GTK handles display scaling.
- Monitor-list, invalidation, geometry and scale notifications update tab bounds and clamp placement. Native layout and final widget allocation changes on both layer windows schedule a coalesced final placement pass. These observers do not request recurring frames. Output replacement temporarily unmaps both windows while retaining the docked editor and Search query/results/selection. Search recovery waits for widget/native allocation, without an exclusive-focus request. New recovery cancels obsolete queued work. With no output, both windows remain hidden even through ordinary visibility refreshes; docked inactivity cannot close the retained editor during suspension. Recovery restarts its inactivity interval. Save guards and shared buffers remain unchanged.
- Existing minimum layout sizes remain. Docked notes need at least 268 × 240 logical pixels plus the adjacent strip and gap. Outputs below the layout minimum cannot keep every control visible. Clamps avoid negative placement and invalid resize ranges; no compact layout or fallback UI is provided. The owner confirmed resolution placement, accepted fixed-size Search and confirmed no-match jitter was gone. Focus previously passed. Multi-monitor behavior remains unverified. Temporary geometry diagnostics have been removed; no renderer override is enabled by the app.
- Intended compatibility is Wayland broadly. The implementation requires `zwlr_layer_shell_v1` v4+ through gtk4-layer-shell because OnDemand keyboard focus was added in v4. Before constructing layer windows, startup checks protocol availability/version and prints a diagnostic on failure. No Hyprland IPC or desktop-configuration mutation is used by production code. Unsupported protocol environments have no fallback. Hyprland is the current testing environment; earlier isolated Sway checks do not verify the final build or other compositors. See the staged compatibility work in the roadmap.

## Note windows and editing

Sources: [editor.rs](../src/editor.rs), [main.rs](../src/main.rs), [note_session.rs](../src/note_session.rs), [note_controls.rs](../src/note_controls.rs).

- Individual docked and detached titles show their beginning when not focused, including after resizing or shared-buffer changes. Leaving the title resets its cursor to the start. While the title has keyboard focus, GTK handles selection, Backspace and horizontal scrolling.
- At most one note is docked. Several different notes can have separate windows; reopening an existing separate note focuses it. Popping out a docked note transfers its view without removing its collection membership.
- Bottom-docked notes resize from the top left. Dragging left expands the note to the left while the right edge stays fixed. The bottom title adds 10 px to the 18 px padding on Linux and 16 px on Windows. This clears the Linux grip ending at 26 px and the 32 × 32 px Windows hit box. Right-docked notes resize from the bottom left. Other docked and detached notes use the bottom right, with the grip inset inside the paper.
- Individual editors start at 280 × 310 logical pixels, request a 268 × 240 minimum and cap resizing at 640 × 720. Both platforms reduce that cap to the current monitor's width/height minus 48 logical pixels when needed, while preserving the minimum. Docked resizing also retains its available-screen/strip-gap clamp and uses the corner appropriate to the edge. Separate windows are undecorated ordinary GTK top-levels with native movement; their existing corner grip requests bounded sizes through the app. Linux keeps compositor resizing disabled. Windows enables resizing so GTK's fixed-size native hints do not block the grip; a detached-window subclass enforces the same limits for native resizing, maximization and programmatic size changes. The grip still appears only while hovering over the note. Floating placement is controlled by the compositor. Separate notes retain the 40 × 14 px native WindowHandle in the existing top margin, with its subtle grip and grab cursor.
- Title and wrapped, scrollable body are editable. The header contains only title and Close. The reserved footer is one opaque, theme-colored, fixed `228 × 34 px` pill capsule (homogeneous `gtk::Stack`) with `28 × 28 px` round buttons and no floating footer popovers. All menu states swap inline inside `controls.pages`, with `×` pinned to the right end on submenus:
  - The `settings` row shows Color, `Aa`, Checklist and More. Docked notes add Always open. All Notes adds ordering Pin and Pop out. Detached notes omit both pin controls.
  - `color`: eight `17 px` swatches with `3 px` gaps, a `+` toggle that swaps between primary and extra eight colors, and `×` back.
  - The `font` page has a `94 px` button that cycles through Theme, Virgil, Inter, Mono and Kalam. It previews the active typeface. Inherited fonts show `Theme` on the button and the family name in the tooltip and accessible label. The page also has an `S | M | L` size selector and `×` to go back.
  - `more`: a live click-cycle paper pattern icon (`Plain`, `Dots`, `Grid`, `Ruled`), bullet/numbered toggles on individual notes, Copy, Pop out (docked) or Archive/Restore (All Notes), Windows detached capture-exclusion toggle icon, red Delete, and `×` back (`26 × 26 px` icon buttons on `more`).
  - `selection`: centered `B/I/U/S`, Highlight and Circle while editable body text is selected.
  `pattern_cycle` morphs smoothly between `Plain`, `Dots`, `Grid` and `Ruled` via six interpolated Cairo strokes, `color_expand` rotates `+` `45°` into `×`, and the font/pattern cycle cues spin `180°` on click (all `180 ms`, respecting Reduce motion / GTK animations).
  Whole-note Regular/Bold controls and setters remain removed; existing stored whole-note weight is retained only for appearance compatibility.
- Docked notes, detached notes and All Notes share round footer buttons, hover feedback and a theme-specific fill for checked controls, including the active text size. Delete stays red. Notebook uses blue for active controls and keeps each swatch's contrasting checkmark and keyboard outline. The archived row uses the same unboxed archive icon as other themes.
- Clicking outside `.note-footer` returns `color`, `font` or `more` to `settings`. Cursor movement without a selection keeps an open menu in place.
- Native emoji and right-click context menus remain native popovers with rounded corners.
- Individual-note footer controls live inside the owning note window, so they can never open behind it or overhang its bottom edge. On Windows, native text/emoji popovers are still raised after mapping in their owner's window band without activation.

- The individual pin glyph means **Always open**: a per-view, non-persistent inactivity override. It does not change note ordering or request compositor pinning/always-on-top. Close remains available while enabled.
- Only docked editors have an inactivity timer. Off disables it; otherwise the selected 1/2/5-minute interval starts when opened. Keys, clicks, scroll, pointer-enter, pointer motion and note-control changes count as activity. A stationary pointer alone does not repeatedly reset it.
- Always open cancels the timer; disabling it starts a fresh interval. Changing the timeout restarts/cancels an existing docked timer immediately. Separate windows and All Notes have no inactivity timeout.
- Escape dismisses an inline menu or clears the body selection from anywhere in the editor, including the All Notes preview. With neither active, All Notes passes Escape through and an individual editor closes the note. Close still observes save and removal guards.
- Saved checklist lines beginning `- [ ] ` or `- [x] ` display native check buttons in active editors. The GTK buffer contains the checkbox anchor and item text, with no invisible marker characters. Completion and any formatting on the serialized prefix belong to the anchor. Saving, clipboard transfer, history and formatting offsets reconstruct the existing plain-text markers. All themes use the same rounded outline and tick. Wrapped items align beneath the text. Checking an item mutes the text and draws a tapered stroke per visual line over 160 ms. Reduced motion, restored tasks and archived items use the final stroke immediately. Archived previews use the same representation without allowing changes. No anchor/widget objects are stored.
- The Checklist footer toggle adds/removes checklist mode on the current line. Embedded checkboxes toggle completion. Bullet and numbering controls toggle the current line's prefix. Bullet toggling recognizes `- ` and `* `. Numbering removes any leading ASCII-digit `u32` prefix followed by `. `, including continued items, and rejects signed prefixes like `+1.`; otherwise it inserts `1. `. Enter without Shift continues a recognized list, using an unchecked next checklist item and incrementing numbers. An empty list item ends the list. Backspace at the checklist prefix removes it. These controls are not a general Markdown renderer.
- Active views of the same note share one title buffer, body buffer, style, color, pin state and save owner. A change in All Notes or an individual window is immediately available to the other live view.

- Both body editors have no editing bar, floating selection popup or Find in note. While editable body text is selected, B/I/U/S, Highlight and Circle replace the normal controls in the existing footer. The switch has no animation and depends on the current buffer's selection Boolean, not cursor geometry or focus. Formatting clicks retain the selection. Clearing selection restores the normal page; archived views never show formatting. Switching buffers disconnects the old selection notifications. The six marks use a selected fill when the whole visible selection has that mark; mixed selections remain inactive. Mark and selection changes refresh these states without changing the writing area. Titles remain plain text and do not offer inline formatting. Undo/Redo remain off the footer. The existing native right-click menu entries in body and title editors use the shared custom history, with availability refreshed when the menu opens and while it is open. Keyboard shortcuts remain unchanged. Ctrl+B/I/U and the footer reuse the existing formatting handler; Ctrl+Z undoes, Ctrl+Shift+Z and Ctrl+Y redo. The native TextView paints readable underline/strike strokes, preserving tags, stored spans and history. Decoration starts from a logical visible line without coordinate hit-testing. Checkbox toggles preserve the text caret/selection; a collapsed caret before the checkbox anchor moves to the item text before native editing. Copy exports plain text with textual checklist markers. GTK's formatting transfer for pasting within the same shared note remains available, including keyboard-anchor copy/cut ranges. The native emoji chooser uses compact UI typography, eight-column emoji grids and a 180 px results-height cap. It opens beside the sheet toward the screen interior for docked notes, preferring the left side for pop-outs and All Notes, with GTK screen-edge adjustment. The context menu and footer panels close when it opens.

- Shared sessions keep up to 100 custom text/formatting history states, including title edits. Both title and body shortcuts use that shared stack; GTK's own undo is disabled for these editing buffers. History is session-local and excludes presentation anchors. Continuous, adjacent insertion or deletion groups up to 100 Unicode characters. A pause of at least one second, a typed newline, a change of edit direction or field, or cursor/selection movement ends the group. Clipboard/drop operations, formatting marks, list-prefix and checkbox toggles and list continuation are isolated steps. The grouping clock is injectable; production uses monotonic elapsed time. Undo restores text and formatting together and places the cursor at the changed range. A new edit after undo clears redo. List-prefix changes preserve formatting on the item text. A formatting-load failure blocks saving that session.
- Selecting an emoji keeps the native chooser available for another selection in title and body editors. GTK still inserts the emoji and updates recents; its selection-triggered close restores the chooser with its search and scroll position. Escape and outside-click dismissal remain native. Insertion continues at the updated caret through the existing editing/history path. Recorded native checks passed repeated title/body insertion, search/scroll retention, skin-tone selection, recents, dismissal, history and persistence. Complete keyboard-only navigation and frame-level flicker remain unverified.
- Hover labels are concise. Redundant checkbox, date and resize hints are omitted; screen-reader labels remain on icon actions. Compositor shortcut examples live in README, not Settings.

## Capture exclusion

See [presentation.rs](../src/presentation.rs), [note_controls.rs](../src/note_controls.rs) and [edge_surface.rs](../src/edge_surface.rs).

- Windows offers **Exclude this window from capture** for each detached note. The choice lasts for the app session and survives closing and reopening that note. The window requests `WDA_EXCLUDEFROMCAPTURE` on realization, toggle and show. Protected menus check the owner and request the same affinity on map. Failure hides the note and offers Keep hidden or Show without exclusion. Other copies of the note stay visible.
- Linux provides no capture exclusion control. Visible notes and edge tabs can appear in full-screen and region recordings.

## All Notes

Sources: [manager.rs](../src/manager.rs), [main.rs](../src/main.rs), [storage.rs](../src/storage.rs), [all-notes.css](../assets/all-notes.css).

- One reusable ordinary application window, default 720 × 500 px, minimum request 680 × 480 px, with a 240 px list column. Opening an existing window presents it with its current state.
- A newly created All Notes window starts in Active with an empty search and **no selected note or preview**, even when notes exist. Its preview says “Choose a note.” Clicking or keyboard-selecting a row opens it. Refresh retains a chosen note only while it remains in the results; it does not select a replacement automatically. Creating a draft opens its editable preview while leaving rows, list selection, filter and search unchanged. Its row is selected after the first successful non-blank save. Deletion Undo returns to Active with an empty search and selects the restored note when it belongs to Active. Back to notes also uses Active. The show-all-notes action presents an existing window with its current state or creates one with these defaults.
- All includes active and archived notes; Active excludes archived; Archived shows only archived. Every collection excludes deleted notes. Search matches title/body within the selected collection.
- When no saved, non-deleted notes exist across Active and Archived, the collection filters and list column, including its divider, are hidden. The welcome content is centered across the workspace, says "Welcome to Stickies", offers "Create your first note" and explains access through the edge marker on a separate line. Its explanatory text wraps within a bounded width with centered alignment. Unpublished drafts do not make filters or the list column appear. Empty search results and an empty collection keep both when saved notes exist elsewhere; deleting the last note hides them, and Undo restores them.
- Recent orders All/Active by pinned first, updated time descending, stored `sort_order` ascending, then ID descending. Title orders them by pinned first, title with SQLite `NOCASE`, then updated time/ID descending. Archived omits pinned priority. The header Sort control is a single 1-click button showing `Recent` or `Title` that toggles order immediately. The sort choice survives closing/reopening All Notes within the same process, but resets to Recent at application restart.
- Checklist prefixes in row snippets appear as an empty square or a checkmark. The preview shows the update time with creation time in its tooltip.
- Active selections edit the shared session directly. Archived selections are read-only snapshots with completed-line styling; they must be restored before editing, pinning or popping out.
- The reserved preview footer reuses the shared fixed `228 × 34 px` inline morphing pill (`Color`, `Aa`, `Checklist`, ordering `Pin`, `Pop out`, `More`), with no floating popovers. `More` contains the live paper-pattern cycle icon, `Copy`, `Archive` or `Restore` and `Delete`. Editable selections replace the normal page with `B/I/U/S`, Highlight and Circle in the same capsule. Archived selections keep `More` enabled for `Copy` and `Restore` while disabling editing, color, font, pattern, checklist, pin, pop out and delete. Copy text copies the current body, including checklist markers.
- Ordering Pin persists on the note and affects All/Active and the edge. The disabled Pin in an archived preview shows that note's saved state. It is distinct from an individual editor's Always open toggle.
- Archive preserves the note and removes it from Active/the edge. Restore returns it to Active. Delete is soft deletion; a six-second Undo toast restores its previous collection and pin state. All Notes uses a compact toast sized to its content, retaining the native dismiss control, queue and timeout behavior. Archive/Delete close matching individual views through the coordinator after the initiating save guard.
- Individual Delete uses the same collection mutation path and shared save guards. It closes the note. Published notes offer a six-second Undo toast on the strip. Empty drafts do not offer Undo. The toast is clamped beside the current strip, has only "Note deleted" and Undo, and replaces any earlier toast. On both Linux and Windows, the strip surface accepts input within the toast bounds and the visible strip bounds so controls stay clickable while the toast is shown. It uses Overlay and survives DND like a docked note. The existing motion helper provides a 120 ms fade, skipped for reduced motion. Undo uses the existing storage restore operation. All Notes retains its own toast.
- A selected active note has saving/saved/error feedback. Individual notes omit the routine saved indicator. Both editors wrap save errors as plain text, including long filenames. Empty collections/searches offer Create a note, Back to notes or Clear search as appropriate.
- Closing All Notes releases its editor and leaves other note windows available. Failed text/color saves or blank-note removal block closing/replacing that editor.

## Settings

Sources: [settings.rs](../src/settings.rs), [manager.rs](../src/manager.rs), [main.rs](../src/main.rs), [autostart.rs](../src/autostart.rs).

The gear toggles one scrollable Settings drawer inside All Notes. Its width is 260 px; an explicit breakpoint overlays it, with the native scrim covering both filters and notes, at widths up to 979 px. At wider widths it occupies sidebar space.

| Section | Implemented controls |
|---|---|
| Appearance | Minimal, Paper, Playful or Notebook. Minimal has System, Light and Dark modes. Playful shows `Edges`: `Clean` or `Wavy`. |
| Edge strip | Choose an edge, a position preset or Reposition (presets save offsets 0, 0.5 and 1), `Tabs` (`Classic` or `Stacked`) and `Marker` (`Bar` or `Tag`). |
| Behavior | Docked note timeout: Off / 1 / 2 / 5 minutes; Reduce motion, Hover to reveal and Launch at login switches at the bottom. Visible notes, fullscreen and DND policies are config-file-only. |

- Theme previews appear first, without a redundant Appearance heading. The choice rows are Mode, Edges (Playful only), Edge, Position, Tabs, Marker and Auto-close. Position includes Reposition beneath its choices. Edge strip and Behavior section headings are removed.
- Footer and Settings buttons show a keyboard focus outline. Footer/menu options and Settings buttons use a subtle gray hover fill. Settings separates choice rows with 16 px gaps and gives Edge, Position and Auto-close full-width choices below their labels. Theme previews request 42 × 48 logical pixels, and Reposition has a button fill and boundary. Checkmarks, switch positions, selected value fills, collection filters and selected note/search rows remain to identify actual state. Static paper edges, control boundaries and shadows remain.
- Changes validate and save config before replacing live application config, then refresh open views. Settings changes are blocked during Reposition and after an invalid/unreadable startup config.
- Missing `playful_edges` loads as Clean. Visible note count (`4` or `5`), fullscreen and DND policies are file-only options.
- Errors are displayed. Position, timeout and Appearance controls resynchronize to the accepted live config after rejected writes. Appearance synchronization restores theme, Minimal mode visibility, Reduce motion and samples under a signal guard, without submitting another save.
- App Reduce motion forces GTK animations off. Turning it off releases the application override so GTK follows the current system preference. Unrelated settings writes leave that preference alone; rejected writes do not change it.
- Settings offers Quit Stickies followed by the Star on GitHub link. Quit flushes shared edits. A failed save keeps the app open and reports the error.
- There is no Settings control for true strip enablement, default new-note color, or shape. There is no About section. Corresponding stored keys below remain available where implemented.
- `launch_at_login` reconciles `$XDG_CONFIG_HOME/autostart/dev.stickies.Stickies.desktop` on valid startup. True installs the supplied entry (`Exec=stickies`); false removes it. This does not establish that an installed login launch has been verified.

## Themes and note appearance

Sources: [appearance.rs](../src/appearance.rs), [app.rs](../src/app.rs), [config.rs](../src/config.rs), [ui_assets.rs](../src/ui_assets.rs), [all-notes.css](../assets/all-notes.css).

| Theme | Note surface and theme-default content font |
|---|---|
| Paper | Opaque warm paper, colored left accent, soft shadow; default Ticket/Torn treatment tears the bottom edge. Virgil. |
| Minimal Light | Opaque white, colored top accent, smooth rounded rectangle. Inter. |
| Minimal Dark | Opaque dark slate, colored top accent, smooth rounded rectangle. Inter. |
| Playful (default) | Clean note cards use 22 px rounded corners, a soft shadow, pastel fill and Kalam. Wavy keeps the dark outline and offset shadow. |
| Notebook | Looseleaf-inspired cold-stock paper grain, warm umber shadow, four-side crimped edges on individual notes (cut edge with left spiral in All Notes), Notebook-only masking tape (docked) and steel clip (detached), folded color corner with crease, restrained ballpoint-blue accents, and hand-drawn Notebook icons. Kevin Sans (with Virgil fallback). |

- Playful Clean and Wavy use bright pink `#ff4f91` with dark ink `#202923` for the active collection filter, checked switches and the theme badge. Selected rows, Settings choices, Sort and checked footer buttons use pale pink `#ffe5ee`. Settings keeps its `#fffefe` background. The note palette is independent of these control colors.
- Minimal's System mode reads GTK's prefer-dark flag/theme name. Light/Dark override it. Paper and Playful do not gain a separate dark appearance from this preference.
- Font family, size, canvas and color are per-note controls available in individual docked/separate editors and the All Notes selected-note editor. Both share live changes and persistence. Font choices are Virgil, Inter, JetBrains Mono and Kalam. New notes follow their theme font until a family is chosen. Size and weight apply to title and body.
- S/M/L body sizes are 14/17/20 px in every theme. Titles are 27/30/33 px in Paper/Playful/Notebook and 25/28/31 px in Minimal. New styles default to Medium with weight 400. Previously saved whole-note bold uses 700, without a UI control. Cycling back to Theme clears the note's font override.
- All Notes and individual notes use 1 logical px above and 3 below each body paragraph. Paper patterns, accent bars, outlines, shadows and resize marks scale with the editor. Notebook keeps its own paper renderer.
- Plain/Dots/Grid/Ruled patterns work in all themes. New notes use Plain; each note stores its own choice. Optional stored shape overrides also resolve over the global shape, but there is no shape picker. Minimal always draws the smooth rectangle; Paper Square is smooth and Ticket/Torn currently share the bottom-tear path; Playful Wavy retains the original waves on every edge; Playful Clean draws a rounded rectangle, including notes with stored shape overrides. The edge preference persists while another theme is selected.
- The shared 16-color palette is stored as `yellow`, `blue`, `purple`, `green`, `orange`, `red`, `pink`, `lime`, `teal`, `cyan`, `indigo`, `magenta`, `brown`, `gray`, `black`, `white`. The original four appear as Amber, Blue, Lilac and Sage. Color supplies list/edge markers, Paper/Minimal accents and Playful fill; there is no separate Playful fill preference.
- Bundled Virgil, Inter, JetBrains Mono, Kalam Regular/Bold and Kevin Sans Regular/Bold TTF files are cached under `$XDG_CACHE_HOME/stickies/fonts` and registered with Fontconfig. An individual font failure logs a warning and registration continues; resource-registration failure can still stop UI initialization.

## Configuration

Source: [config.rs](../src/config.rs); consumers are the modules above. Path: GLib's user config directory plus `stickies/config.toml` (normally `$XDG_CONFIG_HOME/stickies/config.toml`). Enum strings use lowercase.

| Key | Default | Accepted values / current effect |
|---|---|---|
| `edge` | `right` | `left`, `right`, `top`, `bottom`; strip anchor/orientation. |
| `marker_offset` | `0.5` | Finite 0–1; along-edge position, with placement clamping. |
| `edge_hover_enabled` | `true` | Boolean; permits hover reveal. False still permits click/action reveal. |
| `launch_at_login` | `false` | Boolean; reconciles the autostart desktop entry. |
| `theme` | `playful` | `minimal`, `paper`, `playful`, `notebook`; legacy `glass` loads as Minimal. |
| `playful_edges` | `clean` | `wavy` or `clean`; only affects Playful. |
| `appearance` | `system` | `system`, `light`, `dark`; controls Minimal's mode. |
| legacy `font` | absent | Read for startup migration into existing note styles, then omitted on save. |
| legacy `paper` | absent | Read for startup migration into notes without a pattern override, then omitted on save. |
| `shape` | `ticket` | `square`, `ticket`, `torn`; default shape subject to theme drawing rules. |
| `tab_layout` | `classic` | `classic` (`adjacent` alias) or `stacked` (`overlapping` alias). |
| `marker_style` | `bar` | `bar` shows an inset `3 × 36 px` rounded line with a `1 px` rim. `dots` (`Tag` in Settings) shows a Cairo-drawn `15 px` outward-flared tab flush with the screen edge, holding `5 px` borderless note-color dots spaced `5 px` apart. |
| `visible_notes` | `4` | File-only. Both 4 and 5 remain valid. |
| `inactivity_seconds` | `120` | Saves accept 0, 60, 120, 300; docked timeout only, 0 means Off. |
| `reduced_motion` | `false` | Boolean; suppresses application animations alongside system settings. |
| `hide_in_fullscreen` | `true` | File-only Boolean; transient Top versus Overlay layer policy. |
| `hide_in_dnd` | `true` | File-only Boolean; Omarchy DND visibility policy. |
| legacy `font_size` | absent | Optional unsigned integer accepted on input, ignored, omitted on save. |

- Missing config creates/saves defaults. Missing keys in an existing file use these defaults. Unknown keys, invalid enums/types and invalid validated values are rejected.
- On load, legacy custom timeouts in 30–1800 seconds other than 60/120/300 normalize to 120 in memory. Loading alone does not rewrite an existing file unless it contains retired choices. Other unsupported durations reject the config.
- Valid configs containing retired `white_paper` or experimental `footer_style` entries are saved atomically without those entries, after any required legacy note-default migration. If that cleanup rewrite fails, the valid config remains active in memory and the write error is logged. Other preferences retain their accepted values.
- Invalid/unreadable startup config logs an error and uses defaults for that run, preserves the existing file, blocks config writes and skips autostart reconciliation.
- Saving writes `config.toml.tmp`, syncs the file and renames it over the destination. The code does not sync the parent directory.
- Per-note style is TOML in SQLite, with `text_size=medium`, optional `font`, `paper` and `shape` absent by default. Size accepts small/medium/large; pattern/shape use the enum values above. Legacy `text_weight` accepts regular/bold; regular is omitted on save, while existing bold is preserved so style edits do not reset old notes. There is no whole-note weight UI or setter. Missing fields default; unknown fields reject. Per-note `font` is now active and persisted. At startup, legacy global font/paper values migrate transactionally into existing notes before removing their config keys. Global font wins over formerly ignored legacy note font entries; existing pattern overrides remain. Archived and deleted notes are included. Migration failure stops startup without removing the old config. The database schema stays at version 4.

## Actions and shortcuts

Sources: [cli.rs](../src/cli.rs), [main.rs](../src/main.rs), [settings.rs](../src/settings.rs).

GApplication ID/session-bus name is `dev.stickies.Stickies`. The CLI actions below and `quit` are exported through `org.gtk.Actions` at `/dev/stickies/Stickies`.

| Action / CLI flag | Behavior | Settings example |
|---|---|---|
| `new-note` / `--new-note` | Create a blank draft with a persistent random palette color different from the previous new note, dock it and focus its title. | `bind = SUPER, N, exec, stickies --new-note` |
| `search` / `--search` | Open/focus edge Search. If already open, keep its query. | `bind = SUPER, slash, exec, stickies --search` |
| `toggle-strip` / `--toggle-strip` | Reveal/focus a dormant strip; otherwise cancel Reposition, save/close docked content, close Search and collapse. | `bind = SUPER, T, exec, stickies --toggle-strip` |
| `show-all-notes` / `--show-all-notes` | Open or present the single All Notes window. | `bind = SUPER, A, exec, stickies --show-all-notes` |

- GApplication forwards invocations to the primary instance over D-Bus. Plain repeated launches do nothing.
- At most one distinct action flag is accepted per invocation; repeating the same flag is accepted. Unknown flags and combined distinct actions fail. Actions that would replace a docked editor retain it on a failed text/color save.
- UI assets initialize in the primary activation path. No in-app global key capture, automatic Hyprland config editing or conflict detection exists. Bind lines are examples to copy and adapt; they do not reserve keys by themselves.
- Local keys include individual-note layered Escape, edge-state Escape, Search Up/Down/Enter and list-editing Enter/Backspace as described above. There are no registered global accelerators.

To inspect and activate the exported actions while Stickies runs:

```sh
gdbus call --session --dest dev.stickies.Stickies \
  --object-path /dev/stickies/Stickies --method org.gtk.Actions.List
gdbus call --session --dest dev.stickies.Stickies \
  --object-path /dev/stickies/Stickies --method org.gtk.Actions.Activate \
  new-note '[]' '{}'
```

Replace `new-note` with another action name. The empty parameter array matches their parameterless registration. These commands document the exported interface; this documentation pass does not constitute a runtime check.

## Data and saving

Sources: [storage.rs](../src/storage.rs), [note_session.rs](../src/note_session.rs), [main.rs](../src/main.rs), [migrations](../migrations).

- Notes are local SQLite data at GLib's user data directory plus `stickies/notes.db` (normally `$XDG_DATA_HOME/stickies/notes.db`). Database opening creates the parent directory, creates new Unix database files with mode `0600`, and applies transactional migrations through schema version 4; a newer schema is rejected.
- Stored note fields are ID, title, body, color, pinned, `sort_order`, created/updated timestamps and nullable archived/deleted timestamps. Styles live in a separate `note_styles` table as TOML. No example notes are inserted at startup.
- New notes from the strip, All Notes, search creation or the new-note action choose a random color from the existing 16-color palette, excluding the color stored on the most recently created non-deleted note with a recognized color when one exists. The chosen color is stored once; existing notes and manual color choices are preserved. Blank creation inserts a draft for editing. Drafts are excluded from edge tabs and their order/configured slot limit, the marker, All Notes rows/order/counts/list selection and every search result. Search creation with a non-whitespace title inserts a normal visible note immediately. Existing blank notes remain visible.
- Drafts use `created_at = -1` in the existing schema 4. The first successful title/body save with non-whitespace content replaces that marker with a real creation timestamp and assigns the usual Recent order in the same transaction as text and formatting. Failed saves keep the draft hidden and the editor open. Style, color and pin changes alone cannot publish a blank draft. Once published, clearing its content never makes it a draft again.
- Text/color edits save after 750 ms of quiet time through one shared session; further edits reset the debounce. Per-note style and ordering-pin changes write immediately.
- Title/body/color saves update the timestamp and refresh ordering/edge data. Failed text/color saves retain dirty buffers and display an error. Close, switch, dock replacement and initiating archive/delete operations flush first and stop if that flush fails. Failed style/pin writes retain the previous preference and report the error.
- An active draft still whitespace-only in both title and body is soft-deleted when its last editing view leaves. Other shared views keep it alive. Existing blank notes and published notes remain. Save/cleanup failures retain the view for retry. On startup, storage transactionally removes remaining unpublished draft rows and their styles before loading any list. This also removes blank drafts left by a crash or forced exit without removing pre-existing blank notes.
- Checklists persist as textual markers. Schema 4 keeps bold, italic, underline and strike spans in `notes.formatting`. The optional `notes.annotations` column holds Highlight and Circle. Both use JSON arrays with Unicode character offsets. Opening a database without that column adds it and separates any December preview marks in one transaction. Each save commits both sets of marks with the body. A trigger clears stale annotations when a legacy client edits the body. Editing only the title preserves them.
- SQL search uses literal `instr` matching with GLib Unicode case folding of title, body and query through a connection-local SQLite function. Folding includes case expansions such as `Straße`/`STRASSE`; it preserves accents and adds no normalization. Ordering still uses SQLite `NOCASE`.
- Storage uses a synchronous connection on the UI thread. The application does not configure WAL or a busy timeout and has no sync transport, accounts or application-level encryption.
- SIGTERM, SIGHUP and SIGINT use GLib Unix signal sources to request normal application shutdown. Shutdown flushes every active shared note session before releasing its views, logs each failed flush with the note ID and error to stderr, and exits even after a failed write. GTK session registration is enabled; session-end notifications that GTK receives use the same shutdown path. SIGKILL, crashes and session termination without a delivered notification or catchable signal cannot flush pending text.

## Verification and retained compatibility

The owner accepts the current UI design. See [current-milestone.md](current-milestone.md) for current verification status and remaining checks. Multi-monitor behavior, broader compositor compatibility, ordinary-use resource observations, installed login/session-end delivery, and Windows runtime checks of the December 17 and 19 UI changes remain unverified. Further verification requires separate execution authorization.

Keep migrations 1-4 and compatibility parsing. Legacy whole-note bold, font/canvas defaults, shape overrides, Glass, and adjacent/overlapping aliases are saved-data concerns even when the old controls are absent.


## Windows branch behavior

The Windows port retains shared sessions, autosave/save guards, anchor-based checklist serialization, formatting/history and schema 4. It emulates the edge hosts through Win32 rather than Layer Shell. Linux continues using Layer Shell, including ordinary pointer-leave collapse handling. Pango 1.56+ is required on both platforms by font-file registration.

The Windows edge hosts do not appear in the taskbar when displaying the strip, docked note or Search. All Notes and detached notes retain normal taskbar behavior. The system tray remains available when only the edge is showing. This policy does not change edge placement, hover/collapse, keyboard focus or note storage.

Windows adds a tray-only `quit` action beyond the four CLI actions above. It flushes every shared session and quits only when all flushes succeed. A failed flush retains every view and presents a modal error owned by the failed editor's window. OS-requested shutdown retains the existing best-effort flush/log/exit policy. Explorer taskbar recreation re-adds the existing tray icon.

Windows hide-in-DND currently follows explicit Presentation Mode only. First-login/upgrade quiet time is ignored; the modern DND switch is not detected by this implementation. Fullscreen detection and window/DPI/focus behavior remain subject to Windows verification.

The [Windows ZIP guide](../packaging/windows.md) owns packaging and storage details. The ZIP is installation-free, with normal user-directory storage, normally `%LOCALAPPDATA%\stickies` for notes/configuration. There is no adjacent-data mode and no saved-format migration introduced by this port. Source/build manifests and original distribution notices accompany a newly packaged binary. The old repository-root ZIP has not been regenerated for these fixes.
