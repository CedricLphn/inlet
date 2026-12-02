use objc2_app_kit::NSView;
use objc2_av_foundation::AVCaptureVideoPreviewLayer;

/// Attaches the hardware-accelerated AVFoundation preview layer as the
/// backing layer of `view`. Frames never enter application memory.
pub fn attach_preview_layer(view: &NSView, layer: &AVCaptureVideoPreviewLayer) {
    view.setWantsLayer(true);
    view.setLayer(Some(&**layer));
}
