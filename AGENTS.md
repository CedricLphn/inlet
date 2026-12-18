# AGENTS.md

Inlet is a tiny macOS viewer for UVC HDMI capture cards (target: UGREEN 25854 / CM716). Rust + AppKit/AVFoundation through `objc2`; no webview, FFmpeg, GStreamer, or recording pipeline. Plan/spec: `docs/superpowers/plans/2026-12-02-inlet.md`.

## Commands

- `cargo test` — full suite; pure Rust tests, no camera or GUI needed.
- `cargo test model::tests::best_format_prefers_1080p60` — one test.
- `./scripts/build-app.sh` then `open dist/Inlet.app` — release build + bundle (the realistic target).
- `cargo run --release` — quick run, but TCC permissions attach to the terminal and UserDefaults uses the bare-executable domain instead of `net.lastsector.inlet`. Use the `.app` when testing permissions or persisted prefs.
- Diagnostics: `INLET_LIST=1 <binary>` lists video devices, formats and audio inputs; `INLET_DEVICE=USB <binary>` forces a source (name substring or exact uniqueID, overrides prefs); `INLET_AUDIO_TEST=<audio-id> <binary>` opens one audio session muted for a second.

Requires macOS 12+, Xcode Command Line Tools, Rust 1.85+ (edition 2024).

## Architecture (non-obvious)

- Video is `AVCaptureSession` + `AVCaptureVideoPreviewLayer` installed as the backing layer of an `NSView` (`preview_view.rs`) → GPU zero-copy preview. The `AVCaptureVideoDataOutput` exists only to count frames for the fps/status display.
- Audio has its **own** `AVCaptureSession` + `AVCaptureAudioPreviewOutput` (`audio.rs`). Never merge audio into the video session: AVFoundation then synchronises both and drops video frames.
- AppKit and AVFoundation objects are main-thread-only. Do not move sessions/devices to worker threads: `Retained` is not `Send` and most classes are `MainThreadOnly`.
- All UI state lives in a main-thread `thread_local` (`STATE` in `app_delegate.rs`); actions are Objective-C selectors on `InletAppDelegate`.

## Gotchas that already caused bugs

- **Popup actions**: an `NSPopUpButton` sender reports the control tag (usually -1), not the selected item. Use `selectedTag()` (`sender_tag()` helper).
- **Frame durations**: never construct `CMTime` from a rounded fps. Apply the exact `AVFrameRateRange.minFrameDuration()` stored in `FormatEntry`. `1/60` for 59.94 or `1/30` for 29.97 can throw `NSInvalidArgumentException`.
- **Formats**: prefer MJPEG on equal fps (USB 2.0 cannot carry uncompressed 1080p60); deduplicate by `(width, height, fps)` and expose both min and max fps of each range. After applying a format, read back `activeFormat` + `activeVideoMinFrameDuration`; the UI must show the negotiated mode, not the request.
- **macOS 12 target** (`LSMinimumSystemVersion`): avoid 14+ APIs. Use `activateIgnoringOtherApps` (not `activate`) and `AVCaptureDeviceTypeExternalUnknown` (not `AVCaptureDeviceTypeExternal`). A 14+ symbol is a strong undefined reference and breaks dyld on macOS 12/13.
- **Permissions**: keep `NSCameraUsageDescription` / `NSMicrophoneUsageDescription` in `Info.plist`; request access before starting a session. Grants are tied to the `.app` identity.
- **Hot-unplug**: a vanished selection must stay "No signal — capture card disconnected"; never fall back to the built-in webcam. `decide_device` is unit-tested.
- **Audio pairing**: the UGREEN exposes identical names for its video and audio interfaces; `choose_audio` matches exact names. Do not fall back to the built-in microphone.
- **Cinema mode**: a borderless window at the current screen frame plus `HideDock | HideMenuBar` presentation options. Never nest it with native fullscreen — clicking `⤢` in a fullscreen Space sets `pending_cinema`, exits the Space, then enters cinema from `windowDidExitFullScreen:` (failure callbacks clear the flag). Restore the saved frame, style mask, 8 pt corner radius, border and `BG_INSET` fill on exit.
- **Borderless key status**: `InletWindow` overrides `canBecomeKeyWindow`/`canBecomeMainWindow` to YES; without it a plain borderless `NSWindow` cannot regain key status after Cmd-Tab and mouse tracking stops.
- **Cinema exit**: Esc / ⇧⌘F are handled by a local `NSEvent` key monitor installed only in cinema, never by menu key equivalents (unreliable with `HideMenuBar`). The monitor defers `exit_cinema` on the main queue so it never removes itself from inside its own handler; remove it on exit.
- **Menu enabling**: the View menu sets `autoenablesItems = false`; `setEnabled(false)` on the native-fullscreen item is otherwise overwritten by AppKit validation.
- **Cinema HUD/cursor**: `show_hud`, `tick` and the direct `overlay.set_signal` call in `open_video` must all respect `state.cinema`; the cursor hides on entry and re-hides 2 s after the last mouse move.
- **Display sleep**: macOS does not suspend idle display sleep for a fullscreen window (native fullscreen included). Cinema and native fullscreen both hold an `NSProcessInfo` activity (`UserInitiated | IdleDisplaySleepDisabled`) through `sync_display_activity`; release it when returning to windowed mode. Verify with `pmset -g assertions | grep inlet`.

## Layout

- `src/capture.rs` — device/format enumeration, video session, preview layer, frame counter.
- `src/audio.rs` — separate audio session, volume/mute.
- `src/app_delegate.rs` — lifecycle, menus, actions, UI state, cinema mode, hot-plug, status tick.
- `src/controls.rs` — native bottom control bar (48 pt bar + 16 pt micro-label strip) with responsive layout.
- `src/overlay.rs` — LIVE badge, format/fps pill and centered empty state drawn over the preview.
- `src/theme.rs` — dark palette, fonts and CALayer helpers shared by the UI (mirrors the Penpot design).
- `src/model.rs` — pure helpers (best format, labels, closest negotiated format, bar geometry, capture-device heuristic).
- `src/prefs.rs` — `PrefsStore` trait, `NSUserDefaults` impl, `MemoryStore` for tests.
- `scripts/build-app.sh`, `Info.plist`, `build.rs` — bundling.

## Testing constraints

- Keep `cargo test` hardware-free and GUI-free: never construct AppKit/AVFoundation objects in tests (main-thread-only; test threads are not the main thread). Test pure helpers instead.
- Hardware checks are manual: 1080p60 preview + audio, source/format switching, unplug/replug, HDCP/no-signal, permission denial. Run them against the `.app` bundle.
- No CI and no enforced clippy clean: `cargo clippy` still reports accepted `collapsible_if` style warnings.

## Scope

Viewer only — no recording, streaming, overlays, or scenes. Build is host-arch only (no universal binary) and unsigned.
