# Cinema Mode + Fullscreen Button — Design

**Goal:** A button in the control bar that shows only the capture, edge to edge, on the current screen. macOS native fullscreen stays available and unchanged.

**Why:** Watching a console or mini-PC over HDMI should not show the control bar, the LIVE badge, the format pill, the menu bar, the Dock, or the cursor.

## Two Modes

| | Cinema mode (new ⤢ button) | Native fullscreen (green button / ⌃⌘F) |
|---|---|---|
| Window | Borderless, current screen frame | macOS fullscreen Space |
| Bar + HUD | Hidden, never shown | Visible, current behaviour |
| Menu bar / Dock | Hidden (presentation options) | System-managed |
| Cursor | Hidden until mouse moves, re-hidden after 2 s idle | Unchanged |
| Exit | Esc, ⇧⌘F | Esc, ⌃⌘F, green button |

## Approaches Considered

- **A — native fullscreen only:** simplest, but keeps the controls and cannot be chrome-free without repurposing the green button.
- **B — borderless window only:** true "capture only", but loses standard macOS fullscreen.
- **A + B (chosen):** ⤢ enters a borderless cinema window; the green button keeps native fullscreen with controls. Both coexist because they are separate states.

## Behaviour

- New 32 pt ⤢ button at the far right of the control bar, tooltip `Cinema mode (⇧⌘F)`, VoiceOver description.
- Entering cinema:
  - save the current window frame;
  - switch the window style mask to borderless and set the frame to the current screen;
  - hide the bar, remove the 16 pt margin, rounded corners and hairline border;
  - hide the menu bar and Dock with `NSApplicationPresentationOptions`;
  - hide the LIVE badge and format pill, and suppress the HUD on mouse move;
  - hide the cursor (`setHiddenUntilMouseMoves`), re-hide after 2 s idle.
- Exiting (Esc / ⇧⌘F):
  - restore style mask, frame, background, corner radius and border;
  - show the bar, restore menu bar/Dock;
  - show the HUD for 2 s.
- If the card is unplugged in cinema mode, the centered "No signal" empty state remains (it is a placeholder, not the HUD). Everything else stays black.
- Video keeps its aspect ratio (letterbox); no cropping.
- Clicking ⤢ while in native fullscreen exits native fullscreen first, then enters cinema. Native fullscreen is disabled while in cinema.

## Menu

- New **View** menu:
  - `Enter Full Screen` — ⌃⌘F, native fullscreen, title toggles to `Exit Full Screen`.
  - `Cinema Mode` — ⇧⌘F; while active becomes `Exit Cinema Mode` with Esc as key equivalent.

## Files

- `src/model.rs` — cinema button rect in `BarLayout` (status 180 pt, shown at ≥ 960 pt) and a pure `content_layout(width, height, cinema)` helper, with tests.
- `src/controls.rs` — ⤢ button and placement.
- `src/app_delegate.rs` — `cinema` state, window save/restore, presentation options, HUD/cursor suppression, View menu, native-fullscreen transition.
- `README.md`, `AGENTS.md` — document the two modes.

## Testing

- Pure `cargo test`: bar geometry at 720/960/1200 px, cinema content layout.
- Manual on the `.app`: ⤢ enters chrome-free cinema; mouse move never shows the HUD; Esc/⇧⌘F exit and restore the window; green button still gives native fullscreen with bar; unplug/replug in cinema; exit with the window at the 720 px minimum.

## Non-goals

- No recording, streaming, cropping or aspect-ratio forcing.
- No persisted cinema state across launches.
- No cursor-position UI or click interactions in cinema mode.
