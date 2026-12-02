# AGENTS.md

CaptureView is a tiny macOS viewer for UVC HDMI capture cards (target: UGREEN 25854 / CM716). Rust + AppKit/AVFoundation through `objc2`; no webview, FFmpeg, GStreamer, or recording pipeline. Plan/spec: `docs/superpowers/plans/2026-12-02-captureview.md`.

## Commands

- `cargo test` — full suite; pure Rust tests, no camera or GUI needed.
- `cargo test model::tests::best_format_prefers_1080p60` — one test.
- `./scripts/build-app.sh` then `open dist/CaptureView.app` — release build + bundle (the realistic target).
- `cargo run --release` — quick run, but TCC permissions attach to the terminal and UserDefaults uses the bare-executable domain instead of `dev.cedric.captureview`. Use the `.app` when testing permissions or persisted prefs.
- Diagnostics: `CAPTUREVIEW_LIST=1 <binary>` lists video devices, formats and audio inputs; `CAPTUREVIEW_DEVICE=USB <binary>` forces a source (name substring or exact uniqueID, overrides prefs); `CAPTUREVIEW_AUDIO_TEST=<audio-id> <binary>` opens one audio session muted for a second.

Requires macOS 12+, Xcode Command Line Tools, Rust 1.85+ (edition 2024).

## Architecture (non-obvious)

- Video is `AVCaptureSession` + `AVCaptureVideoPreviewLayer` installed as the backing layer of an `NSView` (`preview_view.rs`) → GPU zero-copy preview. The `AVCaptureVideoDataOutput` exists only to count frames for the fps/status display.
- Audio has its **own** `AVCaptureSession` + `AVCaptureAudioPreviewOutput` (`audio.rs`). Never merge audio into the video session: AVFoundation then synchronises both and drops video frames.
- AppKit and AVFoundation objects are main-thread-only. Do not move sessions/devices to worker threads: `Retained` is not `Send` and most classes are `MainThreadOnly`.
- All UI state lives in a main-thread `thread_local` (`STATE` in `app_delegate.rs`); actions are Objective-C selectors on `CVAppDelegate`.

## Gotchas that already caused bugs

- **Popup actions**: an `NSPopUpButton` sender reports the control tag (usually -1), not the selected item. Use `selectedTag()` (`sender_tag()` helper).
- **Frame durations**: never construct `CMTime` from a rounded fps. Apply the exact `AVFrameRateRange.minFrameDuration()` stored in `FormatEntry`. `1/60` for 59.94 or `1/30` for 29.97 can throw `NSInvalidArgumentException`.
- **Formats**: prefer MJPEG on equal fps (USB 2.0 cannot carry uncompressed 1080p60); deduplicate by `(width, height, fps)` and expose both min and max fps of each range. After applying a format, read back `activeFormat` + `activeVideoMinFrameDuration`; the UI must show the negotiated mode, not the request.
- **macOS 12 target** (`LSMinimumSystemVersion`): avoid 14+ APIs. Use `activateIgnoringOtherApps` (not `activate`) and `AVCaptureDeviceTypeExternalUnknown` (not `AVCaptureDeviceTypeExternal`). A 14+ symbol is a strong undefined reference and breaks dyld on macOS 12/13.
- **Permissions**: keep `NSCameraUsageDescription` / `NSMicrophoneUsageDescription` in `Info.plist`; request access before starting a session. Grants are tied to the `.app` identity.
- **Hot-unplug**: a vanished selection must stay "No signal — capture card disconnected"; never fall back to the built-in webcam. `decide_device` is unit-tested.
- **Audio pairing**: the UGREEN exposes identical names for its video and audio interfaces; `choose_audio` matches exact names. Do not fall back to the built-in microphone.

## Layout

- `src/capture.rs` — device/format enumeration, video session, preview layer, frame counter.
- `src/audio.rs` — separate audio session, volume/mute.
- `src/app_delegate.rs` — lifecycle, menus, actions, UI state, hot-plug, status tick.
- `src/controls.rs` — native bottom control bar.
- `src/model.rs` — pure helpers (best format, labels, closest negotiated format, capture-device heuristic).
- `src/prefs.rs` — `PrefsStore` trait, `NSUserDefaults` impl, `MemoryStore` for tests.
- `scripts/build-app.sh`, `Info.plist`, `build.rs` — bundling.

## Testing constraints

- Keep `cargo test` hardware-free and GUI-free: never construct AppKit/AVFoundation objects in tests (main-thread-only; test threads are not the main thread). Test pure helpers instead.
- Hardware checks are manual: 1080p60 preview + audio, source/format switching, unplug/replug, HDCP/no-signal, permission denial. Run them against the `.app` bundle.
- No CI and no enforced clippy clean: `cargo clippy` still reports accepted `collapsible_if` style warnings.

## Scope

Viewer only — no recording, streaming, overlays, or scenes. Build is host-arch only (no universal binary) and unsigned.
