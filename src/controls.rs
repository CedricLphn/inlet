use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSButton, NSPopUpButton, NSSlider, NSTextField, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

pub const BAR_HEIGHT: f64 = 44.0;

pub struct ControlBar {
    pub view: Retained<NSView>,
    pub source_popup: Retained<NSPopUpButton>,
    pub format_popup: Retained<NSPopUpButton>,
    pub mute_button: Retained<NSButton>,
    pub volume_slider: Retained<NSSlider>,
    pub status_label: Retained<NSTextField>,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

impl ControlBar {
    pub fn build(width: f64, mtm: MainThreadMarker) -> Self {
        let view = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, BAR_HEIGHT)),
        );
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );

        let source_popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            rect(10.0, 8.0, 220.0, 26.0),
            false,
        );

        let format_popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            rect(240.0, 8.0, 180.0, 26.0),
            false,
        );

        let mute_button = NSButton::new(mtm);
        mute_button.setTitle(&NSString::from_str("Mute"));
        mute_button.setFrame(rect(430.0, 8.0, 70.0, 26.0));

        let volume_slider =
            NSSlider::initWithFrame(NSSlider::alloc(mtm), rect(508.0, 10.0, 130.0, 22.0));
        volume_slider.setMinValue(0.0);
        volume_slider.setMaxValue(1.0);
        volume_slider.setFloatValue(1.0);
        volume_slider.setContinuous(true);

        let status_label = NSTextField::labelWithString(&NSString::from_str("No signal"), mtm);
        status_label.setFrame(rect(648.0, 13.0, width - 660.0, 18.0));
        status_label.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);

        view.addSubview(&source_popup);
        view.addSubview(&format_popup);
        view.addSubview(&mute_button);
        view.addSubview(&volume_slider);
        view.addSubview(&status_label);

        Self {
            view,
            source_popup,
            format_popup,
            mute_button,
            volume_slider,
            status_label,
        }
    }
}
