/// Control bar geometry, kept pure so the responsive layout can be unit-tested
/// without touching AppKit.
pub const BAR_HEIGHT: f64 = 48.0;
pub const LABEL_STRIP: f64 = 16.0;
pub const BAR_TOTAL_HEIGHT: f64 = BAR_HEIGHT + LABEL_STRIP;
pub const CONTROL_HEIGHT: f64 = 32.0;
pub const WINDOW_MARGIN: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarLayout {
    pub source: Rect,
    pub format: Rect,
    pub mute: Rect,
    pub cinema: Rect,
    pub speaker: Rect,
    pub slider: Rect,
    pub status: Rect,
    pub show_status: bool,
    pub source_label_x: f64,
    pub format_label_x: f64,
    pub audio_label_x: f64,
    pub status_label_x: f64,
}

/// Computes the control bar geometry for a window width. The design targets
/// 960 px; below that the popups shrink and the status readout is hidden
/// (the window title keeps showing it) so nothing overlaps at 720 px.
pub fn bar_layout(width: f64) -> BarLayout {
    let width = width.max(720.0);
    let source_w = (width * 0.26).clamp(180.0, 250.0);
    let format_w = (width * 0.22).clamp(160.0, 210.0);
    let source_x = WINDOW_MARGIN;
    let format_x = source_x + source_w + 12.0;

    let control_y = (BAR_HEIGHT - CONTROL_HEIGHT) / 2.0;

    let cinema = Rect::new(
        width - WINDOW_MARGIN - CONTROL_HEIGHT,
        control_y,
        CONTROL_HEIGHT,
        CONTROL_HEIGHT,
    );
    let show_status = width >= 960.0;
    let status_w = if show_status { 180.0 } else { 0.0 };
    let status_x = cinema.x - 12.0 - status_w;

    let slider_w = 140.0;
    let slider_x = status_x - WINDOW_MARGIN - slider_w;
    let speaker_x = slider_x - 8.0 - 16.0;
    let mute_x = speaker_x - 8.0 - CONTROL_HEIGHT;

    BarLayout {
        source: Rect::new(source_x, control_y, source_w, CONTROL_HEIGHT),
        format: Rect::new(format_x, control_y, format_w, CONTROL_HEIGHT),
        mute: Rect::new(mute_x, control_y, CONTROL_HEIGHT, CONTROL_HEIGHT),
        cinema,
        speaker: Rect::new(speaker_x, (BAR_HEIGHT - 16.0) / 2.0, 16.0, 16.0),
        slider: Rect::new(slider_x, (BAR_HEIGHT - 22.0) / 2.0, slider_w, 22.0),
        status: Rect::new(status_x, (BAR_HEIGHT - 14.0) / 2.0, status_w, 14.0),
        show_status,
        source_label_x: source_x,
        format_label_x: format_x,
        audio_label_x: speaker_x,
        status_label_x: status_x,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentLayout {
    pub bar: Rect,
    pub video: Rect,
    pub show_bar: bool,
}

/// Window geometry for the two modes: windowed (16 pt margin + bottom bar)
/// and cinema (video fills the window, bar hidden).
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

#[derive(Debug, Clone, PartialEq)]
pub struct VideoDeviceInfo {
    pub unique_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoFormatInfo {
    pub width: i32,
    pub height: i32,
    pub fps: f64,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppState {
    pub selected_device: Option<String>,
    pub selected_format: Option<(i32, i32, f64)>,
    pub selected_audio: Option<String>,
    pub volume: f32,
    pub muted: bool,
}

pub fn best_format(formats: &[VideoFormatInfo]) -> Option<VideoFormatInfo> {
    formats
        .iter()
        .max_by(|a, b| {
            let is_1080p = |f: &VideoFormatInfo| f.width == 1920 && f.height == 1080;
            let area = |f: &VideoFormatInfo| i64::from(f.width) * i64::from(f.height);
            is_1080p(a)
                .cmp(&is_1080p(b))
                .then(area(a).cmp(&area(b)))
                .then(
                    a.fps
                        .partial_cmp(&b.fps)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
        })
        .cloned()
}

pub fn fps_text(fps: f64) -> String {
    if (fps - fps.round()).abs() < 0.005 {
        format!("{}", fps.round() as i64)
    } else {
        let text = format!("{fps:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

pub fn format_label(format: &VideoFormatInfo) -> String {
    format!(
        "{}×{} · {} fps",
        format.width,
        format.height,
        fps_text(format.fps)
    )
}

/// Status readout: the negotiated resolution plus the measured frame rate,
/// e.g. `1920×1080 · 59.94 fps`.
pub fn status_text(format: &VideoFormatInfo, measured_fps: f64) -> String {
    format!(
        "{}×{} · {} fps",
        format.width,
        format.height,
        fps_text(measured_fps)
    )
}

/// Cheap heuristic for "this looks like a USB/UVC capture device or its
/// paired USB audio interface" as opposed to a built-in camera or a phone.
pub fn looks_like_capture_device(name: &str) -> bool {
    let lower = name.to_lowercase();
    [
        "usb",
        "capture",
        "uvc",
        "ugreen",
        "hdmi",
        "elgato",
        "avermedia",
        "magewell",
        "cam link",
        "camlink",
    ]
    .iter()
    .any(|token| lower.contains(token))
}

/// Finds the advertised entry matching the format AVFoundation actually
/// negotiated, within one frame per second. Prefers the closest fps.
pub fn closest_format_index(
    formats: &[VideoFormatInfo],
    width: i32,
    height: i32,
    fps: f64,
) -> Option<usize> {
    formats
        .iter()
        .enumerate()
        .filter(|(_, format)| {
            format.width == width && format.height == height && (format.fps - fps).abs() <= 1.0
        })
        .min_by(|(_, a), (_, b)| {
            (a.fps - fps)
                .abs()
                .partial_cmp(&(b.fps - fps).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(width: i32, height: i32, fps: f64) -> VideoFormatInfo {
        VideoFormatInfo {
            width,
            height,
            fps,
            description: String::new(),
        }
    }

    #[test]
    fn best_format_prefers_1080p60() {
        let formats = vec![
            fmt(1280, 720, 60.0),
            fmt(1920, 1080, 30.0),
            fmt(1920, 1080, 60.0),
        ];

        let best = best_format(&formats).expect("a format should be selected");

        assert_eq!((best.width, best.height, best.fps), (1920, 1080, 60.0));
    }

    #[test]
    fn best_format_falls_back_to_1080p30_when_no_60() {
        let formats = vec![fmt(1280, 720, 60.0), fmt(1920, 1080, 30.0)];

        let best = best_format(&formats).expect("a format should be selected");

        assert_eq!((best.width, best.height, best.fps), (1920, 1080, 30.0));
    }

    #[test]
    fn best_format_returns_none_when_empty() {
        assert!(best_format(&[]).is_none());
    }

    #[test]
    fn format_label_uses_integer_fps_without_decimals() {
        assert_eq!(format_label(&fmt(1920, 1080, 60.0)), "1920×1080 · 60 fps");
    }

    #[test]
    fn format_label_keeps_fractional_fps() {
        assert_eq!(
            format_label(&fmt(1920, 1080, 59.94)),
            "1920×1080 · 59.94 fps"
        );
    }

    #[test]
    fn status_text_uses_measured_frame_rate() {
        let format = fmt(1920, 1080, 60.0);
        assert_eq!(status_text(&format, 59.94), "1920×1080 · 59.94 fps");
        assert_eq!(status_text(&format, 60.0), "1920×1080 · 60 fps");
    }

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
    fn bar_layout_hides_status_just_below_the_threshold() {
        let layout = bar_layout(959.0);

        assert!(!layout.show_status);
        assert_eq!(layout.status.w, 0.0);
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

    #[test]
    fn closest_format_matches_negotiated_rate() {
        let formats = vec![fmt(1920, 1080, 60.0), fmt(1920, 1080, 30.0)];

        assert_eq!(closest_format_index(&formats, 1920, 1080, 30.0), Some(1));
        assert_eq!(closest_format_index(&formats, 1920, 1080, 59.94), Some(0));
    }

    #[test]
    fn closest_format_rejects_other_resolutions() {
        let formats = vec![fmt(1920, 1080, 60.0)];

        assert_eq!(closest_format_index(&formats, 1280, 720, 60.0), None);
    }

    #[test]
    fn ugreen_name_is_recognized_as_capture_device() {
        assert!(looks_like_capture_device("UGREEN-25854"));
        assert!(!looks_like_capture_device("MacBook Pro Microphone"));
    }
}
