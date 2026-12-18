# Inlet

A minimalist macOS viewer for UVC HDMI capture cards — built for the
**UGREEN 25854 / CM716** (1080p60, integrated USB audio) but compatible with
any UVC card.

HDMI in. One window. Sound. Nothing else.

## Why

OBS, QuickTime, or a full streaming suite just to watch a console or a
mini-PC over HDMI? No thanks. Inlet opens a window, shows the feed at
1080p60 with sound, and that's it.

- **Direct GPU preview** through `AVCaptureVideoPreviewLayer`: frames are
  never copied into application memory (~1–4% CPU).
- **Audio in a separate AVFoundation session**, so the card's sound never
  drops video frames.
- **Native AppKit UI**: macOS menus, source / format / audio selection,
  volume + mute, fps counter, hot-plug.
- **Dark studio design** (built from the Penpot mockups): rounded video well,
  floating micro labels, LIVE badge, format/fps pill, monospaced status
  readout, and WCAG 2.1 AA contrast.
- **Binary < 1 MB**, no heavy dependencies (no webview, FFmpeg, GStreamer).
- **Persisted settings**: last source, format, audio input, volume and mute
  are restored on launch.

## Requirements

- macOS 12 or newer
- Xcode Command Line Tools (`xcode-select --install`)
- Rust stable (1.85+)

## Build

```bash
./scripts/build-app.sh
open "dist/Inlet.app"
```

Or run without the bundle (permissions then attach to the terminal):

```bash
cargo run --release
```

## Usage

1. Plug the capture card into USB (avoid USB 2.0 hubs when possible) with an
   HDMI source connected.
2. On first launch, allow **Camera** and **Microphone** in
   System Settings › Privacy & Security.
3. Pick the source from the **Source** menu (or the bottom popup), the format
   from **Format**, and the audio input from **Audio**.
4. Volume and mute live in the bottom bar; `⤢` enters **cinema mode**
   (`⇧⌘F`, `Esc` to exit), the green button / `⌃⌘F` enters macOS fullscreen;
   `⌘R` refreshes sources, `⌘Q` quits.

Connecting or disconnecting the card refreshes the lists automatically.

## Interface

The window uses a dark studio look tuned for video monitoring:

- a charcoal window with a **16 pt margin** around a rounded, hairlined video
  well;
- a `● LIVE` badge in the top-left corner while frames are flowing;
- a translucent **format / measured-fps pill** in the bottom-right corner so
  the readout stays legible over any video content — both the badge and the
  pill auto-hide after two seconds and come back for another two seconds when
  the mouse moves over the video;
- a **48 pt control bar** with a 16 pt strip of tracked micro labels
  (`SOURCE`, `FORMAT`, `AUDIO`, `STATUS`) sitting between the video and the
  bar;
- a monospaced status readout: green while live, amber for no signal, red for
  errors;
- a centered empty state (icon, title, hint) when no capture device is
  available or the card is unplugged;
- a `⤢` **cinema mode** button at the far right of the bar: the window goes
  borderless on the current screen and shows the capture only — no bar, no
  HUD, no menu bar, no Dock, no cursor (letterboxed, never cropped). `Esc` or
  `⇧⌘F` exits and restores the exact previous window;
- the green button / `⌃⌘F` keeps macOS native fullscreen, with the bar and
  HUD available as usual. Both presentation modes keep the display awake:
  the screen saver / display sleep cannot interrupt the viewing.

Controls remain native AppKit widgets (popup buttons, button, slider), so
keyboard focus rings, VoiceOver labels and dark-mode rendering keep working.
Below a 960 pt window width the status readout moves into the window title to
avoid crowding the bar.

## Accessibility

The theme targets WCAG 2.1 AA:

- body text `#E8EAED` on `#1C1D21` = **13.97:1**;
- micro labels `#80868B` on `#121317` = **5.04:1**;
- live status `#30D158` = **9.18:1**, warning `#FF9F0A` = **9.03:1**;
- native focus rings and VoiceOver labels on every control;
- 32 pt minimum control targets, text never below 10 pt;
- state is never conveyed by color alone (`LIVE` = dot + text, no signal =
  icon + text).

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| Stuck at 30 fps (or 480p) | Card behind a hub/adapter: it negotiated USB 2.0 and has to compress. Plug it in directly. |
| `No signal` while the source is on | HDCP-protected source (PS5: disable HDCP), bad HDMI cable, or input resolution above 4K30. |
| Black preview, no frames | Camera permission denied, or the card is already in use by OBS/QuickTime. |
| No sound | Pick the right input in the **Audio** menu; make sure the HDMI source outputs PCM. |
| No card found | Run `INLET_LIST=1 ./target/release/inlet` (lists devices + formats) and check permissions. |

## Architecture

```
src/
├── app_delegate.rs   # app lifecycle, menus, actions, UI state, cinema mode, hot-plug, status tick
├── capture.rs        # AVCaptureSession video, device/format enumeration, fps
├── audio.rs          # separate audio session + AVCaptureAudioPreviewOutput
├── controls.rs       # native bottom bar (popups, mute, slider, micro labels, status)
├── overlay.rs        # LIVE badge, format pill, centered empty state over the preview
├── theme.rs          # dark palette, fonts and CALayer helpers (mirrors the Penpot design)
├── model.rs          # shared types, best-format selection, bar geometry
├── prefs.rs          # NSUserDefaults (source/format/audio/volume/mute)
└── preview_view.rs   # attaches the preview layer to the NSView
```

Video goes through `AVCaptureVideoPreviewLayer`: zero copies into application
memory. A lightweight `AVCaptureVideoDataOutput` only counts frames (for the
`No signal` state and the fps readout). Audio uses its own
`AVCaptureSession` with `AVCaptureAudioPreviewOutput`, routed to the default
system output.

## Diagnostic environment variables

```bash
INLET_LIST=1 cargo run --release            # list video/audio devices + formats
INLET_DEVICE=USB cargo run --release        # force a source at startup
INLET_AUDIO_TEST=<audio-device-id> ...      # open one muted audio session
```

## Project docs

- `AGENTS.md` — commands, architecture notes and gotchas for contributors.
- `docs/superpowers/plans/2026-12-02-inlet.md` — implementation plan.
- The UI design lives in Penpot (dark studio boards: live, no signal, open
  source menu, keyboard focus, accessibility guide, spec annotations).
