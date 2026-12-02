use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

mod capture;
mod model;
mod preview_view;

fn main() {
    let mtm = MainThreadMarker::new().expect("CaptureView must run on the main thread");

    if std::env::var("CAPTUREVIEW_LIST").is_ok() {
        for device in capture::list_video_devices() {
            println!("{} ({})", device.name, device.unique_id);
            if let Some(found) = capture::find_video_device(&device.unique_id) {
                for format in capture::list_formats(&found) {
                    println!("   {}", model::format_label(&format.info));
                }
            }
        }
        return;
    }

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    let rect = NSRect::new(NSPoint::new(120.0, 120.0), NSSize::new(960.0, 600.0));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };

    window.setTitle(&NSString::from_str("CaptureView"));

    let content_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(960.0, 600.0));
    let content_view = NSView::initWithFrame(NSView::alloc(mtm), content_rect);
    window.setContentView(Some(&content_view));

    let _engine = capture::list_video_devices()
        .first()
        .and_then(|device| capture::CaptureEngine::open(&device.unique_id).ok())
        .map(|engine| {
            engine.attach_to_view(&content_view);
            engine
        });

    window.center();
    window.makeKeyAndOrderFront(None);

    app.activate();
    app.run();
}
