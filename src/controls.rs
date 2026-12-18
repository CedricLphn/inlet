//! Bottom control bar: 48 pt instrument strip with floating micro labels,
//! styled after the Inlet Penpot design. Controls stay native AppKit
//! (popups, button, slider) so focus rings, VoiceOver and dark-mode rendering
//! keep working.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBezelStyle, NSButton, NSCellImagePosition, NSControlSize,
    NSFontAttributeName, NSForegroundColorAttributeName, NSImage, NSImageView, NSKernAttributeName,
    NSPopUpButton, NSSlider, NSTextField, NSView,
};
use objc2_foundation::{
    NSMutableAttributedString, NSNumber, NSPoint, NSRange, NSRect, NSSize, NSString,
};

use crate::model::{BAR_HEIGHT, CONTROL_HEIGHT, Rect, bar_layout};
use crate::theme;

pub use crate::model::BAR_TOTAL_HEIGHT;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Live,
    Warn,
    Error,
}

pub struct ControlBar {
    pub view: Retained<NSView>,
    pub source_popup: Retained<NSPopUpButton>,
    pub format_popup: Retained<NSPopUpButton>,
    pub mute_button: Retained<NSButton>,
    pub cinema_button: Retained<NSButton>,
    pub volume_slider: Retained<NSSlider>,
    pub status_label: Retained<NSTextField>,
    background: Retained<NSView>,
    hairline: Retained<NSView>,
    source_label: Retained<NSTextField>,
    format_label: Retained<NSTextField>,
    audio_label: Retained<NSTextField>,
    status_title: Retained<NSTextField>,
    speaker_view: Retained<NSImageView>,
    muted_icon: Retained<NSImage>,
    sound_icon: Retained<NSImage>,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn set_frame(view: &NSView, layout: Rect) {
    view.setFrame(rect(layout.x, layout.y, layout.w, layout.h));
}

fn symbol(name: &str, description: &str) -> Retained<NSImage> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(description)),
    )
    .unwrap_or_default()
}

fn object<T: ?Sized>(value: &T) -> &AnyObject {
    unsafe { &*(value as *const T as *const AnyObject) }
}

/// Micro label: 10 pt semibold, +0.8 px tracking, muted gray, uppercase.
fn micro_label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    let font = theme::ui_font(10.0, theme::WEIGHT_SEMIBOLD);
    let color = theme::color(theme::TEXT_MUTED);
    let kern = NSNumber::numberWithDouble(0.8);
    let attributed = NSMutableAttributedString::initWithString(
        NSMutableAttributedString::alloc(),
        &NSString::from_str(text),
    );
    let range = NSRange::new(0, NSString::from_str(text).length());
    unsafe {
        attributed.addAttribute_value_range(NSKernAttributeName, object(&*kern), range);
        attributed.addAttribute_value_range(NSFontAttributeName, object(&*font), range);
        attributed.addAttribute_value_range(NSForegroundColorAttributeName, object(&*color), range);
    }
    label.setAttributedStringValue(&attributed);
    label
}

impl ControlBar {
    pub fn build(width: f64, mtm: MainThreadMarker) -> Self {
        let view =
            NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, BAR_TOTAL_HEIGHT));
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );

        let background =
            NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, BAR_HEIGHT));
        background.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        theme::fill_layer(&background, theme::BG_SURFACE, 1.0);
        view.addSubview(&background);

        // Hairline on the top edge of the bar: separates it from the labels.
        let hairline =
            NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, BAR_HEIGHT - 1.0, width, 1.0));
        hairline.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        theme::fill_layer(&hairline, theme::LINE_STRONG, 1.0);
        view.addSubview(&hairline);

        let source_label = micro_label("SOURCE", mtm);
        let format_label = micro_label("FORMAT", mtm);
        let audio_label = micro_label("AUDIO", mtm);
        let status_title = micro_label("STATUS", mtm);
        for label in [&source_label, &format_label, &audio_label, &status_title] {
            view.addSubview(label);
        }

        let source_popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            rect(0.0, 0.0, 10.0, CONTROL_HEIGHT),
            false,
        );
        source_popup.setFont(Some(&theme::ui_font(12.0, theme::WEIGHT_MEDIUM)));
        source_popup.setControlSize(NSControlSize::Large);
        source_popup.setToolTip(Some(&NSString::from_str("Capture source")));
        view.addSubview(&source_popup);

        let format_popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            rect(0.0, 0.0, 10.0, CONTROL_HEIGHT),
            false,
        );
        format_popup.setFont(Some(&theme::ui_font(12.0, theme::WEIGHT_MEDIUM)));
        format_popup.setControlSize(NSControlSize::Large);
        format_popup.setToolTip(Some(&NSString::from_str("Video format")));
        view.addSubview(&format_popup);

        let muted_icon = symbol("speaker.slash.fill", "Muted");
        let sound_icon = symbol("speaker.wave.2.fill", "Audio on");
        muted_icon.setSize(NSSize::new(15.0, 15.0));
        sound_icon.setSize(NSSize::new(15.0, 15.0));

        let mute_button = NSButton::new(mtm);
        mute_button.setBezelStyle(NSBezelStyle::Push);
        mute_button.setBordered(true);
        mute_button.setControlSize(NSControlSize::Large);
        mute_button.setImage(Some(&muted_icon));
        mute_button.setImagePosition(NSCellImagePosition::ImageOnly);
        mute_button.setToolTip(Some(&NSString::from_str("Mute audio")));
        mute_button.setContentTintColor(Some(&theme::color(theme::TEXT_PRIMARY)));
        view.addSubview(&mute_button);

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

        // Decorative speaker next to the fader, like the design.
        let speaker_icon = symbol("speaker.wave.2", "Volume");
        speaker_icon.setSize(NSSize::new(14.0, 14.0));
        let speaker_view = NSImageView::imageViewWithImage(&speaker_icon, mtm);
        speaker_view.setContentTintColor(Some(&theme::color(theme::TEXT_SECONDARY)));
        view.addSubview(&speaker_view);

        let volume_slider =
            NSSlider::initWithFrame(NSSlider::alloc(mtm), rect(0.0, 0.0, 140.0, 22.0));
        volume_slider.setMinValue(0.0);
        volume_slider.setMaxValue(1.0);
        volume_slider.setFloatValue(1.0);
        volume_slider.setContinuous(true);
        volume_slider.setControlSize(NSControlSize::Small);
        volume_slider.setToolTip(Some(&NSString::from_str("Audio volume")));
        volume_slider.setTrackFillColor(Some(&theme::color(theme::TEXT_SECONDARY)));
        view.addSubview(&volume_slider);

        let status_label = NSTextField::labelWithString(&NSString::from_str("No signal"), mtm);
        status_label.setFont(Some(&theme::mono_font(11.0, theme::WEIGHT_REGULAR)));
        status_label.setTextColor(Some(&theme::color(theme::STATUS_WARN)));
        status_label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
        view.addSubview(&status_label);

        let bar = Self {
            view,
            source_popup,
            format_popup,
            mute_button,
            cinema_button,
            volume_slider,
            status_label,
            background,
            hairline,
            source_label,
            format_label,
            audio_label,
            status_title,
            speaker_view,
            muted_icon,
            sound_icon,
        };
        bar.relayout(width);
        bar
    }

    pub fn relayout(&self, width: f64) {
        let layout = bar_layout(width);
        self.background.setFrame(rect(0.0, 0.0, width, BAR_HEIGHT));
        self.hairline
            .setFrame(rect(0.0, BAR_HEIGHT - 1.0, width, 1.0));

        set_frame(&self.source_popup, layout.source);
        set_frame(&self.format_popup, layout.format);
        set_frame(&self.mute_button, layout.mute);
        set_frame(&self.cinema_button, layout.cinema);
        set_frame(&self.speaker_view, layout.speaker);
        set_frame(&self.volume_slider, layout.slider);
        set_frame(&self.status_label, layout.status);

        let label_y = BAR_HEIGHT + 1.0;
        self.source_label
            .setFrame(rect(layout.source_label_x, label_y, layout.source.w, 13.0));
        self.format_label
            .setFrame(rect(layout.format_label_x, label_y, layout.format.w, 13.0));
        self.audio_label
            .setFrame(rect(layout.audio_label_x, label_y, 120.0, 13.0));
        self.status_title
            .setFrame(rect(layout.status_label_x, label_y, layout.status.w, 13.0));

        self.status_label.setHidden(!layout.show_status);
        self.status_title.setHidden(!layout.show_status);
    }

    pub fn set_status(&self, text: &str, tone: StatusTone) {
        self.status_label.setStringValue(&NSString::from_str(text));
        let color = match tone {
            StatusTone::Live => theme::STATUS_LIVE,
            StatusTone::Warn => theme::STATUS_WARN,
            StatusTone::Error => theme::STATUS_ERROR,
        };
        self.status_label.setTextColor(Some(&theme::color(color)));
    }

    pub fn set_muted(&self, muted: bool) {
        let icon = if muted {
            &self.muted_icon
        } else {
            &self.sound_icon
        };
        self.mute_button.setImage(Some(icon));
        self.mute_button
            .setToolTip(Some(&NSString::from_str(if muted {
                "Unmute audio"
            } else {
                "Mute audio"
            })));
    }
}
