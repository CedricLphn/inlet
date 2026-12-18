//! Floating overlays drawn on top of the video preview: the LIVE badge,
//! the format/fps readout and the centered "no signal" empty state.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSImage, NSImageScaling, NSImageView, NSTextAlignment, NSTextField,
    NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::theme;

pub struct PreviewOverlay {
    pub view: Retained<NSView>,
    badge: Retained<NSView>,
    format_pill: Retained<NSView>,
    format_label: Retained<NSTextField>,
    empty_icon: Retained<NSImageView>,
    empty_title: Retained<NSTextField>,
    empty_subtitle: Retained<NSTextField>,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn symbol(name: &str, description: &str) -> Retained<NSImage> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(description)),
    )
    .unwrap_or_default()
}

impl PreviewOverlay {
    pub fn build(mtm: MainThreadMarker) -> Self {
        let view = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 10.0, 10.0));
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let badge = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 48.0, 20.0));
        theme::fill_layer(&badge, 0x000000, 0.55);
        theme::round_and_clip(&badge, 10.0);

        let dot = NSView::initWithFrame(NSView::alloc(mtm), rect(8.0, 6.0, 8.0, 8.0));
        theme::fill_layer(&dot, theme::ACCENT_REC, 1.0);
        theme::round_and_clip(&dot, 4.0);
        badge.addSubview(&dot);

        let live_label = NSTextField::labelWithString(&NSString::from_str("LIVE"), mtm);
        live_label.setFont(Some(&theme::ui_font(10.0, theme::WEIGHT_BOLD)));
        live_label.setTextColor(Some(&theme::color(theme::WHITE)));
        live_label.setFrame(rect(18.0, 3.0, 28.0, 14.0));
        badge.addSubview(&live_label);
        view.addSubview(&badge);

        let format_pill = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 180.0, 22.0));
        theme::fill_layer(&format_pill, 0x000000, 0.55);
        theme::round_and_clip(&format_pill, 6.0);

        let format_label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        format_label.setFont(Some(&theme::mono_font(11.0, theme::WEIGHT_MEDIUM)));
        format_label.setTextColor(Some(&theme::color(theme::OVERLAY_TEXT)));
        format_label.setAlignment(NSTextAlignment::Right);
        format_label.setFrame(rect(8.0, 4.0, 164.0, 14.0));
        format_pill.addSubview(&format_label);
        view.addSubview(&format_pill);

        let empty_icon =
            NSImageView::imageViewWithImage(&symbol("video.slash", "No video signal"), mtm);
        empty_icon.setContentTintColor(Some(&theme::color(theme::TEXT_SECONDARY)));
        empty_icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        empty_icon.setHidden(true);
        view.addSubview(&empty_icon);

        let empty_title = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        empty_title.setFont(Some(&theme::ui_font(13.0, theme::WEIGHT_MEDIUM)));
        empty_title.setTextColor(Some(&theme::color(theme::TEXT_SECONDARY)));
        empty_title.setAlignment(NSTextAlignment::Center);
        empty_title.setHidden(true);
        view.addSubview(&empty_title);

        let empty_subtitle = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        empty_subtitle.setFont(Some(&theme::ui_font(11.0, theme::WEIGHT_REGULAR)));
        empty_subtitle.setTextColor(Some(&theme::color(theme::TEXT_MUTED)));
        empty_subtitle.setAlignment(NSTextAlignment::Center);
        empty_subtitle.setHidden(true);
        view.addSubview(&empty_subtitle);

        Self {
            view,
            badge,
            format_pill,
            format_label,
            empty_icon,
            empty_title,
            empty_subtitle,
        }
    }

    pub fn relayout(&self, width: f64, height: f64) {
        self.badge
            .setFrame(rect(12.0, height - 12.0 - 20.0, 48.0, 20.0));
        self.format_pill
            .setFrame(rect(width - 16.0 - 180.0, 12.0, 180.0, 22.0));
        // Stack: icon, title, subtitle (top to bottom).
        self.empty_icon
            .setFrame(rect(width / 2.0 - 22.0, height / 2.0 + 8.0, 44.0, 44.0));
        self.empty_title
            .setFrame(rect(24.0, height / 2.0 - 24.0, width - 48.0, 18.0));
        self.empty_subtitle
            .setFrame(rect(24.0, height / 2.0 - 46.0, width - 48.0, 16.0));
    }

    /// Shows the LIVE badge and the format readout when a signal is flowing;
    /// hides both when there is no signal.
    pub fn set_signal(&self, text: Option<&str>) {
        match text {
            Some(text) => {
                self.badge.setHidden(false);
                self.format_pill.setHidden(false);
                self.format_label.setStringValue(&NSString::from_str(text));
            }
            None => {
                self.badge.setHidden(true);
                self.format_pill.setHidden(true);
            }
        }
    }

    pub fn show_empty(&self, title: &str, subtitle: &str) {
        self.empty_icon.setHidden(false);
        self.empty_title.setHidden(false);
        self.empty_title.setStringValue(&NSString::from_str(title));
        self.empty_subtitle.setHidden(subtitle.is_empty());
        self.empty_subtitle
            .setStringValue(&NSString::from_str(subtitle));
    }

    pub fn hide_empty(&self) {
        self.empty_icon.setHidden(true);
        self.empty_title.setHidden(true);
        self.empty_subtitle.setHidden(true);
    }
}
