# Cinema Mode + Fullscreen Button Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a `⤢` button that shows the capture edge to edge on the current screen with no bar, HUD, menu bar, Dock or cursor, while keeping macOS native fullscreen on the green button.

**Architecture:** Cinema mode reuses the existing window: save its frame, switch the style mask to borderless, set the frame to the current screen, hide the bar/margins/HUD, hide the menu bar and Dock with `NSApplicationPresentationOptions`, and restore everything on exit. Native fullscreen stays native. The two states never nest: entering cinema from native fullscreen exits it first.

**Tech Stack:** Rust 2024, `objc2` 0.6 / `objc2-app-kit` 0.3, AppKit, AVFoundation preview layer. No new crates.

**Spec:** `docs/superpowers/specs/2026-12-17-cinema-mode-design.md`

## Global Constraints

- macOS 12+ only: do not use macOS 14+ APIs.
- `cargo test` stays hardware-free and GUI-free: test pure helpers only (`model.rs`).
- Never merge audio into the video session.
- No new dependencies.
- The working tree already contains uncommitted work from the previous session. Do **not** run `git commit`, `git checkout` or `git stash`; leave existing changes untouched and only edit the files below.
- UI copy stays English, consistent with the existing menus and README.
- Do not persist cinema mode across launches.

## Review Focus

1. **Esc must always leave cinema mode**, including when the menu bar is hidden — verify the `Exit Cinema Mode ⎋` key equivalent fires with the menu bar hidden.
2. **Window restore must be exact**: frame, style mask, rounded corners, border, bar and background return to their pre-cinema state, including at the 720 px minimum width.
3. **No HUD in cinema**: LIVE badge / format pill never appear on mouse move, source change or hot-plug while in cinema mode.
4. **Native fullscreen never nests with cinema**: clicking `⤢` inside native fullscreen exits it first; native fullscreen is disabled while cinema is active.
5. **Hot-unplug in cinema**: the centered "No signal" empty state still appears; the capture card must never fall back to the webcam.
6. **Cursor**: hidden on entry, shown on mouse move, hidden again after 2 s idle, and visible again after leaving cinema.

---

## File Structure

- `src/model.rs` — pure bar/content geometry. Gains `BarLayout.cinema`, `ContentLayout`, `content_layout()`, `BAR_TOTAL_HEIGHT`.
- `src/controls.rs` — adds the `⤢` button to `ControlBar`; re-exports `BAR_TOTAL_HEIGHT` from `model`.
- `src/theme.rs` — adds the cinema background color constant.
- `src/app_delegate.rs` — cinema state machine, window save/restore, presentation options, HUD/cursor suppression, View menu, native-fullscreen coordination.
- `README.md`, `AGENTS.md` — user and contributor documentation.

---

### Task 1: Bar and content geometry + cinema button

**Files:**
- Modify: `src/model.rs`
- Modify: `src/controls.rs`
- Test: `src/model.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: nothing new.
- Produces:
  - `model::BAR_TOTAL_HEIGHT: f64` (= `BAR_HEIGHT + LABEL_STRIP`), re-exported as `controls::BAR_TOTAL_HEIGHT`.
  - `BarLayout` gains `pub cinema: Rect` (32 pt square at the far right of the bar).
  - `pub struct ContentLayout { pub bar: Rect, pub video: Rect, pub show_bar: bool }`.
  - `pub fn content_layout(width: f64, height: f64, cinema: bool) -> ContentLayout`.
  - `ControlBar` gains `pub cinema_button: Retained<NSButton>`.

- [ ] **Step 1: Write the failing geometry tests in `src/model.rs`**

Replace the existing `bar_layout_matches_the_design_at_960` and
`bar_layout_hides_status_and_avoids_overlap_at_min_width` assertions and
extend the overlap test; add the two `content_layout` tests:

```rust
#[test]
fn bar_layout_matches_the_design_at_960() {
    let layout = bar_layout(960.0);

    assert!((layout.source.x - 16.0).abs() < 0.01);
    assert!((layout.source.w - 249.6).abs() < 0.01);
    assert!((layout.format.x - 277.6).abs() < 0.01);
    assert!((layout.mute.x - 500.0).abs() < 0.01);
    assert!((layout.slider.x - 564.0).abs() < 0.01);
    assert!((layout.status.x - 720.0).abs() < 0.01);
    assert!((layout.status.w - 180.0).abs() < 0.01);
    assert!((layout.cinema.x - 912.0).abs() < 0.01);
    assert!((layout.cinema.w - 32.0).abs() < 0.01);
    assert!(layout.show_status);
}

#[test]
fn bar_layout_hides_status_and_avoids_overlap_at_min_width() {
    let layout = bar_layout(720.0);

    assert!(!layout.show_status);
    assert!(layout.format.x + layout.format.w + 8.0 <= layout.mute.x);
    assert!((layout.cinema.x - 672.0).abs() < 0.01);
}

#[test]
fn bar_layout_never_overlaps_across_supported_widths() {
    for width in [720.0, 800.0, 900.0, 952.0, 960.0, 1200.0, 1600.0] {
        let layout = bar_layout(width);
        assert!(
            layout.format.x + layout.format.w + 8.0 <= layout.mute.x,
            "overlap at width {width}"
        );
        assert!(
            layout.cinema.x + layout.cinema.w <= width - 16.0 + 0.01,
            "cinema button leaves the bar at width {width}"
        );
    }
}

#[test]
fn content_layout_in_cinema_fills_the_whole_window() {
    let layout = content_layout(1920.0, 1080.0, true);

    assert!(!layout.show_bar);
    assert_eq!(
        (layout.video.x, layout.video.y, layout.video.w, layout.video.h),
        (0.0, 0.0, 1920.0, 1080.0)
    );
}

#[test]
fn content_layout_windowed_keeps_margins_and_bar() {
    let layout = content_layout(960.0, 600.0, false);

    assert!(layout.show_bar);
    assert!((layout.video.x - 16.0).abs() < 0.01);
    assert!((layout.video.y - 64.0).abs() < 0.01);
    assert!((layout.video.w - 928.0).abs() < 0.01);
    assert!((layout.video.h - 520.0).abs() < 0.01);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test model::tests`
Expected: compile error — `no field cinema`, `cannot find function content_layout`.

- [ ] **Step 3: Implement the geometry in `src/model.rs`**

- Add `pub const BAR_TOTAL_HEIGHT: f64 = BAR_HEIGHT + LABEL_STRIP;` next to the existing constants.
- Add `pub cinema: Rect` to `BarLayout`.
- In `bar_layout`, derive the new right-hand chain:

```rust
let cinema = Rect::new(
    width - WINDOW_MARGIN - CONTROL_HEIGHT,
    control_y,
    CONTROL_HEIGHT,
    CONTROL_HEIGHT,
);
let show_status = width >= 960.0;
let status_w = if show_status { 180.0 } else { 0.0 };
let status_x = cinema.x - 12.0 - status_w;
// slider_x, speaker_x, mute_x keep their existing formulas, relative to status_x.
```

- Add before the tests:

```rust
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentLayout {
    pub bar: Rect,
    pub video: Rect,
    pub show_bar: bool,
}

pub fn content_layout(width: f64, height: f64, cinema: bool) -> ContentLayout {
    let bar = Rect::new(0.0, 0.0, width, BAR_TOTAL_HEIGHT);
    if cinema {
        ContentLayout {
            bar,
            video: Rect::new(0.0, 0.0, width, height),
            show_bar: false,
        }
    } else {
        ContentLayout {
            bar,
            video: Rect::new(
                WINDOW_MARGIN,
                BAR_TOTAL_HEIGHT,
                (width - 2.0 * WINDOW_MARGIN).max(80.0),
                (height - BAR_TOTAL_HEIGHT - WINDOW_MARGIN).max(80.0),
            ),
            show_bar: true,
        }
    }
}
```

- [ ] **Step 4: Run the geometry tests to verify they pass**

Run: `cargo test model::tests`
Expected: all tests pass.

- [ ] **Step 5: Add the `⤢` button to `src/controls.rs`**

- Replace the local `pub const BAR_TOTAL_HEIGHT` with `pub use crate::model::BAR_TOTAL_HEIGHT;`.
- Add `pub cinema_button: Retained<NSButton>` to `ControlBar`.
- In `build`, after the mute button:

```rust
let cinema_icon = symbol("arrow.up.left.and.arrow.down.right", "Cinema mode");
cinema_icon.setSize(NSSize::new(15.0, 15.0));
let cinema_button = NSButton::new(mtm);
cinema_button.setBezelStyle(NSBezelStyle::Push);
cinema_button.setBordered(true);
cinema_button.setControlSize(NSControlSize::Large);
cinema_button.setImage(Some(&cinema_icon));
cinema_button.setImagePosition(NSCellImagePosition::ImageOnly);
cinema_button.setToolTip(Some(&NSString::from_str("Cinema mode (⇧⌘F)")));
cinema_button.setContentTintColor(Some(&theme::color(theme::TEXT_PRIMARY)));
view.addSubview(&cinema_button);
```

- Include it in the returned struct and place it in `relayout`:
  `set_frame(&self.cinema_button, layout.cinema);`
- Set the status micro-label width from `layout.status.w` instead of the hardcoded `220.0`.

- [ ] **Step 6: Build and run the full suite**

Run: `cargo test`
Expected: all tests pass.

Run: `cargo build`
Expected: success, no warnings about unused fields.

---

### Task 2: Cinema window lifecycle, HUD and cursor

**Files:**
- Modify: `src/app_delegate.rs`
- Modify: `src/theme.rs`

**Interfaces:**
- Consumes: `model::content_layout`, `ControlBar::cinema_button`, `model::BAR_TOTAL_HEIGHT`.
- Produces: `UiState` fields `cinema: bool`, `saved_frame: Option<NSRect>`, `pending_cinema: bool`, `cursor_suppressed: bool`, `last_mouse_at: Instant`; free functions `enter_cinema(&mut UiState)`, `exit_cinema(&mut UiState)`, `toggle_cinema(&mut UiState)`; ObjC action `toggleCinema:`.

- [ ] **Step 1: Add the state and layout switch**

- `theme.rs`: add `pub const BG_CINEMA: u32 = 0x000000;`.
- `UiState`: add the five fields listed above; initialize `cinema: false`, `saved_frame: None`, `pending_cinema: false`, `cursor_suppressed: false`, `last_mouse_at: Instant::now()`.
- Rewrite `layout_content` to use `model::content_layout(bounds.width, bounds.height, state.cinema)`:

```rust
let layout = model::content_layout(width, height, state.cinema);
state.bar.view.setFrame(rect(layout.bar.x, layout.bar.y, layout.bar.w, layout.bar.h));
state.bar.view.setHidden(!layout.show_bar);
state.bar.relayout(width);
state.video_container.setFrame(rect(
    layout.video.x,
    layout.video.y,
    layout.video.w,
    layout.video.h,
));
state.preview_view.setFrame(rect(0.0, 0.0, layout.video.w, layout.video.h));
state.overlay.view.setFrame(rect(0.0, 0.0, layout.video.w, layout.video.h));
state.overlay.relayout(layout.video.w, layout.video.h);
```

- [ ] **Step 2: Implement enter/exit/toggle**

In `app_delegate.rs`, imports: `NSApplication, NSCursor, NSScreen` from `objc2_app_kit`, `NSApplicationPresentationOptions`, and `NSRect` from `objc2_foundation`.

```rust
fn enter_cinema(state: &mut UiState) {
    if state.cinema {
        return;
    }
    if state.window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        state.pending_cinema = true;
        state.window.toggleFullScreen(None);
        return;
    }
    let Some(screen) = state.window.screen().or_else(|| NSScreen::mainScreen(state.mtm)) else {
        return;
    };
    state.saved_frame = Some(state.window.frame());
    state.cinema = true;
    state.window.setStyleMask(NSWindowStyleMask::Borderless);
    state.window.setFrame_display(screen.frame(), true);
    state.window.setBackgroundColor(Some(&theme::color(theme::BG_CINEMA)));
    let app = NSApplication::sharedApplication(state.mtm);
    app.setPresentationOptions(
        NSApplicationPresentationOptions::HideDock
            | NSApplicationPresentationOptions::HideMenuBar,
    );
    state.overlay.set_signal(None);
    theme::round_and_clip(&state.video_container, 0.0);
    theme::add_border(&state.video_container, theme::LINE, 0.0);
    layout_content(state);
    state.window.makeKeyAndOrderFront(None);
    NSCursor::setHiddenUntilMouseMoves(true);
    state.cursor_suppressed = true;
}
```

`exit_cinema` mirrors it: return if not `state.cinema`; set `cinema = false`; restore
`Titled | Closable | Miniaturizable | Resizable`; apply and take `saved_frame` with
`setFrame_display(frame, true)`; restore `theme::BG_WINDOW`; clear presentation options
with `NSApplicationPresentationOptions::empty()`; show the bar; restore
`theme::round_and_clip(&state.video_container, 8.0)` and
`theme::add_border(&state.video_container, theme::LINE, 1.0)`; `layout_content`;
`NSCursor::setHiddenUntilMouseMoves(false)`; `cursor_suppressed = false`; set
`hud_until = Instant::now() + HUD_DURATION` and `last_signal_key = None` so the HUD
reappears on the next tick.

`toggle_cinema` calls `exit_cinema` when `cinema`, `enter_cinema` otherwise.

- [ ] **Step 3: Wire the button and the delegate action**

- In `install`, inside the existing `unsafe` target/action block:
  `bar.cinema_button.setTarget(Some(target));`
  `bar.cinema_button.setAction(Some(sel!(toggleCinema:)));`
- Add to `impl AppDelegate`:

```rust
#[unsafe(method(toggleCinema:))]
fn toggle_cinema_action(&self, _sender: &AnyObject) {
    with_state(toggle_cinema);
}
```

- Add `windowDidExitFullScreen:` handling of the deferred switch:

```rust
#[unsafe(method(windowDidExitFullScreen:))]
fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
    with_state(|state| {
        if state.pending_cinema {
            state.pending_cinema = false;
            enter_cinema(state);
        }
    });
}
```

- [ ] **Step 4: Suppress the HUD and manage the cursor**

- `show_hud`: return immediately when `state.cinema`.
- `mouse_moved` / `mouse_entered`: when `state.cinema`, set
  `state.last_mouse_at = Instant::now()` and `state.cursor_suppressed = false`
  before calling `show_hud`.
- `tick`: at the very top, before the `last_error` early return:

```rust
if state.cinema
    && !state.cursor_suppressed
    && Instant::now().duration_since(state.last_mouse_at) >= HUD_DURATION
{
    NSCursor::setHiddenUntilMouseMoves(true);
    state.cursor_suppressed = true;
}
```

- In `tick`, change the HUD condition to
  `let hud_visible = !state.cinema && signal.is_some() && now < state.hud_until;`.
- In `open_video`, guard the direct signal pill update:
  `if !state.cinema { state.overlay.set_signal(Some(&model::status_text(&active, active.fps))); }`.

- [ ] **Step 5: Verify**

Run: `cargo test`
Expected: all tests pass.

Run: `cargo build`
Expected: success.

Manual (after Task 4 bundles the app): `⤢` enters cinema; moving the mouse never shows
the LIVE badge/pill; mouse move shows the cursor and it hides again after 2 s; Esc exits;
window frame and bar are restored.

---

### Task 3: View menu, Esc exit and native-fullscreen coordination

**Files:**
- Modify: `src/app_delegate.rs`

**Interfaces:**
- Consumes: `enter_cinema`, `exit_cinema`, `toggle_cinema`, `UiState.cinema`, `UiState.pending_cinema`.
- Produces: `struct Menus { source, format, audio, native_fs_item, cinema_item }`; `UiState` fields `native_fs_item: Retained<NSMenuItem>` and `cinema_item: Retained<NSMenuItem>`.

- [ ] **Step 1: Return the new items from `build_menus`**

- Change the return type to a private struct:

```rust
struct Menus {
    source: Retained<NSMenu>,
    format: Retained<NSMenu>,
    audio: Retained<NSMenu>,
    native_fs_item: Retained<NSMenuItem>,
    cinema_item: Retained<NSMenuItem>,
}
```

- Add a `View` menu after `Audio`:
  - `native_fs_item = make_menu_item(mtm, "Enter Full Screen", sel!(toggleFullScreen:), "f", 0, None)` — nil target routes through the responder chain to the key window; set its modifier mask to `NSEventModifierFlags::Control | NSEventModifierFlags::Command`.
  - `cinema_item = make_menu_item(mtm, "Cinema Mode", sel!(toggleCinema:), "f", 0, Some(target))` — set its modifier mask to `NSEventModifierFlags::Shift | NSEventModifierFlags::Command`.
- Update `install` to store the five items in `UiState`.

- [ ] **Step 2: Toggle the menu titles and the Esc shortcut**

- `enter_cinema`: after the window changes, set
  `native_fs_item.setEnabled(false)`, `cinema_item.setTitle("Exit Cinema Mode")`,
  `cinema_item.setKeyEquivalent("\u{1b}")` and
  `cinema_item.setKeyEquivalentModifierMask(NSEventModifierFlags::empty())`.
- `exit_cinema`: reverse it — `native_fs_item.setEnabled(true)`,
  `cinema_item.setTitle("Cinema Mode")`, key equivalent `"f"`, mask
  `Shift | Command`.
- Add `windowDidEnterFullScreen:` and extend `windowDidExitFullScreen:` to set
  `native_fs_item.setTitle("Exit Full Screen"/"Enter Full Screen")`.

- [ ] **Step 3: Guard native fullscreen while cinema is active**

`native_fs_item.setEnabled(false)` in `enter_cinema` already blocks the shortcut;
keep this explicit in the code path. Do not add any other fullscreen entry point.

- [ ] **Step 4: Verify**

Run: `cargo test`
Expected: all tests pass.

Run: `cargo build`
Expected: success.

Manual: Esc exits cinema with the menu bar hidden; ⇧⌘F toggles; ⌃⌘F enters/exits native
fullscreen with the bar visible; the View item titles follow both states; clicking `⤢`
inside native fullscreen exits it and then enters cinema.

---

### Task 4: Documentation and final verification

**Files:**
- Modify: `README.md`
- Modify: `AGENTS.md`

**Interfaces:**
- Consumes: the finished behaviour.
- Produces: user and contributor documentation.

- [ ] **Step 1: Update `README.md`**

- Usage step 4: mention `⤢` (cinema mode, ⇧⌘F, Esc to exit) next to the existing shortcuts.
- Interface section: add a bullet describing cinema mode (borderless, no bar/HUD/menu
  bar/Dock/cursor, letterboxed capture) and native fullscreen (green button / ⌃⌘F, bar and
  HUD kept).
- Architecture: note that `app_delegate.rs` also owns cinema mode.

- [ ] **Step 2: Update `AGENTS.md`**

Add to "Gotchas that already caused bugs":

- Cinema mode is a borderless window at the current screen frame plus
  `HideDock | HideMenuBar`; never nest it with native fullscreen — use `pending_cinema`.
- The HUD and cursor are suppressed in cinema; all `overlay.set_signal` call sites must
  respect `state.cinema`.
- Exiting cinema must restore the exact saved frame, style mask, corner radius and border.

- [ ] **Step 3: Final verification**

Run: `cargo test`
Expected: all tests pass.

Run: `./scripts/build-app.sh`
Expected: `dist/Inlet.app` built without errors.

Manual checklist on the `.app`:

1. `⤢` enters edge-to-edge cinema on the current screen; no bar, LIVE badge or pill.
2. Mouse move shows the cursor; it hides again after 2 s; no HUD ever appears.
3. Esc and ⇧⌘F exit; the window returns to its exact previous frame and the bar returns.
4. The green button and ⌃⌘F still enter native fullscreen with bar + HUD.
5. Click `⤢` while in native fullscreen: it exits native fullscreen and enters cinema.
6. Unplug the card in cinema: the centered "No signal" state appears; replug restores.
7. Resize the window to 720 px before entering cinema; exit restores width and layout.
