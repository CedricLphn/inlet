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
                .then(a.fps.partial_cmp(&b.fps).unwrap_or(std::cmp::Ordering::Equal))
        })
        .cloned()
}

pub fn format_label(format: &VideoFormatInfo) -> String {
    let fps = if format.fps.fract().abs() < 1e-9 {
        format!("{}", format.fps as i64)
    } else {
        let text = format!("{:.2}", format.fps);
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    format!("{}×{} @ {} fps", format.width, format.height, fps)
}

/// Cheap heuristic for "this looks like a USB/UVC capture device or its
/// paired USB audio interface" as opposed to a built-in camera or a phone.
pub fn looks_like_capture_device(name: &str) -> bool {
    let lower = name.to_lowercase();
    [
        "usb", "capture", "uvc", "ugreen", "hdmi", "elgato", "avermedia", "magewell",
        "cam link", "camlink",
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
        assert_eq!(format_label(&fmt(1920, 1080, 60.0)), "1920×1080 @ 60 fps");
    }

    #[test]
    fn format_label_keeps_fractional_fps() {
        assert_eq!(format_label(&fmt(1920, 1080, 59.94)), "1920×1080 @ 59.94 fps");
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
