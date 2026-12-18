//! Dark "broadcast instrument" theme, matching the Inlet Penpot design.
//!
//! Colors are kept as `0xRRGGBB` integers so the palette lives in one place and
//! can be mirrored by the design tokens in Penpot.

use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSFont, NSFontWeight, NSView};
use objc2_quartz_core::CALayer;

pub const BG_WINDOW: u32 = 0x0B0C0E;
pub const BG_CINEMA: u32 = 0x000000;
pub const BG_SURFACE: u32 = 0x121317;
pub const BG_INSET: u32 = 0x050607;
pub const LINE: u32 = 0x232529;
pub const LINE_STRONG: u32 = 0x2A2C30;
pub const TEXT_PRIMARY: u32 = 0xE8EAED;
pub const TEXT_SECONDARY: u32 = 0x9AA0A6;
pub const TEXT_MUTED: u32 = 0x80868B;
pub const ACCENT_REC: u32 = 0xFF3B30;
pub const STATUS_LIVE: u32 = 0x30D158;
pub const STATUS_WARN: u32 = 0xFF9F0A;
pub const STATUS_ERROR: u32 = 0xFF5F57;
pub const OVERLAY_TEXT: u32 = 0xD6D9DE;
pub const WHITE: u32 = 0xFFFFFF;

// NSFontWeight values (the AppKit statics are extern statics and need unsafe
// to read; the documented values are stable).
pub const WEIGHT_REGULAR: NSFontWeight = 0.0;
pub const WEIGHT_MEDIUM: NSFontWeight = 0.23;
pub const WEIGHT_SEMIBOLD: NSFontWeight = 0.3;
pub const WEIGHT_BOLD: NSFontWeight = 0.4;

pub fn color(hex: u32) -> Retained<NSColor> {
    color_alpha(hex, 1.0)
}

pub fn color_alpha(hex: u32, alpha: f64) -> Retained<NSColor> {
    let red = f64::from((hex >> 16) & 0xFF) / 255.0;
    let green = f64::from((hex >> 8) & 0xFF) / 255.0;
    let blue = f64::from(hex & 0xFF) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha)
}

pub fn ui_font(size: f64, weight: NSFontWeight) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, weight)
}

pub fn mono_font(size: f64, weight: NSFontWeight) -> Retained<NSFont> {
    NSFont::monospacedSystemFontOfSize_weight(size, weight)
}

/// Ensures the view is layer-backed and returns its backing layer.
pub fn layer(view: &NSView) -> Option<Retained<CALayer>> {
    view.setWantsLayer(true);
    view.layer()
}

pub fn fill_layer(view: &NSView, hex: u32, alpha: f64) {
    if let Some(layer) = layer(view) {
        layer.setBackgroundColor(Some(&color_alpha(hex, alpha).CGColor()));
    }
}

pub fn round_and_clip(view: &NSView, radius: f64) {
    if let Some(layer) = layer(view) {
        layer.setCornerRadius(radius);
        layer.setMasksToBounds(true);
    }
}

pub fn add_border(view: &NSView, hex: u32, width: f64) {
    if let Some(layer) = layer(view) {
        layer.setBorderWidth(width);
        layer.setBorderColor(Some(&color(hex).CGColor()));
    }
}
