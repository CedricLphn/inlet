use std::cell::RefCell;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, ClassType, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSBackingStoreType, NSButton, NSMenu, NSMenuItem,
    NSPopUpButton, NSSlider, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVMediaTypeAudio, AVMediaTypeVideo, AVCaptureDevice,
    AVCaptureDeviceWasConnectedNotification, AVCaptureDeviceWasDisconnectedNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSString, NSTimer,
};

use crate::audio::{self, AudioDeviceInfo, AudioEngine};
use crate::capture::{self, CaptureEngine};
use crate::controls::{ControlBar, BAR_HEIGHT};
use crate::model::{self, looks_like_capture_device, VideoDeviceInfo, VideoFormatInfo};
use crate::prefs::{self, UserDefaultsStore};

const WINDOW_WIDTH: f64 = 960.0;
const WINDOW_HEIGHT: f64 = 600.0;

struct UiState {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    preview_view: Retained<NSView>,
    bar: ControlBar,
    source_menu: Retained<NSMenu>,
    format_menu: Retained<NSMenu>,
    audio_menu: Retained<NSMenu>,
    engine: Option<CaptureEngine>,
    audio_engine: Option<AudioEngine>,
    devices: Vec<VideoDeviceInfo>,
    formats: Vec<VideoFormatInfo>,
    audio_devices: Vec<AudioDeviceInfo>,
    selected_device: Option<String>,
    selected_format: usize,
    selected_audio: Option<String>,
    preferred_format: Option<(i32, i32, f64)>,
    muted: bool,
    last_frames: u64,
    last_frames_at: Instant,
    prefs: UserDefaultsStore,
}

thread_local! {
    static STATE: RefCell<Option<UiState>> = const { RefCell::new(None) };
}

static TARGET: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());

fn stored_target() -> &'static AnyObject {
    unsafe { &*TARGET.load(Ordering::Relaxed) }
}

fn with_state<R>(f: impl FnOnce(&mut UiState) -> R) -> Option<R> {
    STATE.with(|cell| cell.borrow_mut().as_mut().map(f))
}

fn target_of(delegate: &AppDelegate) -> &AnyObject {
    unsafe { &*(delegate as *const AppDelegate as *const AnyObject) }
}

/// Reads the selected index from either an NSPopUpButton (control tag is
/// always 0; the interesting tag lives on the selected item) or an
/// NSMenuItem (its own tag).
fn sender_tag(sender: &AnyObject) -> isize {
    if sender.class() == NSPopUpButton::class() {
        let popup: &NSPopUpButton =
            unsafe { &*(sender as *const AnyObject as *const NSPopUpButton) };
        popup.selectedTag()
    } else {
        unsafe { msg_send![sender, tag] }
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> objc2_foundation::NSRect {
    use objc2_foundation::{NSPoint, NSSize};
    objc2_foundation::NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn make_menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: objc2::runtime::Sel,
    key: &str,
    tag: isize,
    target: Option<&AnyObject>,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    item.setTag(tag);
    unsafe {
        item.setTarget(target);
    }
    item
}

fn build_menus(
    app: &NSApplication,
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> (Retained<NSMenu>, Retained<NSMenu>, Retained<NSMenu>) {
    let main_menu = NSMenu::new(mtm);

    let app_item = NSMenuItem::new(mtm);
    app_item.setTitle(&NSString::from_str("CaptureView"));
    main_menu.addItem(&app_item);
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&make_menu_item(
        mtm,
        "Quit CaptureView",
        sel!(terminate:),
        "q",
        0,
        None,
    ));
    app_item.setSubmenu(Some(&app_menu));

    let file_item = NSMenuItem::new(mtm);
    file_item.setTitle(&NSString::from_str("File"));
    main_menu.addItem(&file_item);
    let file_menu = NSMenu::new(mtm);
    file_menu.addItem(&make_menu_item(
        mtm,
        "Refresh Sources",
        sel!(refreshSources:),
        "r",
        0,
        Some(target),
    ));
    file_item.setSubmenu(Some(&file_menu));

    let source_item = NSMenuItem::new(mtm);
    source_item.setTitle(&NSString::from_str("Source"));
    main_menu.addItem(&source_item);
    let source_menu = NSMenu::new(mtm);
    source_item.setSubmenu(Some(&source_menu));

    let format_item = NSMenuItem::new(mtm);
    format_item.setTitle(&NSString::from_str("Format"));
    main_menu.addItem(&format_item);
    let format_menu = NSMenu::new(mtm);
    format_item.setSubmenu(Some(&format_menu));

    let audio_item = NSMenuItem::new(mtm);
    audio_item.setTitle(&NSString::from_str("Audio"));
    main_menu.addItem(&audio_item);
    let audio_menu = NSMenu::new(mtm);
    audio_item.setSubmenu(Some(&audio_menu));

    app.setMainMenu(Some(&main_menu));
    (source_menu, format_menu, audio_menu)
}

fn install(app: &NSApplication, target: &AnyObject, mtm: MainThreadMarker) {
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect(120.0, 120.0, WINDOW_WIDTH, WINDOW_HEIGHT),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setTitle(&NSString::from_str("CaptureView"));
    window.setMinSize(objc2_foundation::NSSize::new(720.0, 420.0));

    let content_view = NSView::initWithFrame(
        NSView::alloc(mtm),
        rect(0.0, 0.0, WINDOW_WIDTH, WINDOW_HEIGHT),
    );
    window.setContentView(Some(&content_view));

    let preview_view = NSView::initWithFrame(
        NSView::alloc(mtm),
        rect(0.0, BAR_HEIGHT, WINDOW_WIDTH, WINDOW_HEIGHT - BAR_HEIGHT),
    );
    preview_view.setAutoresizingMask(
        objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
            | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    preview_view.setWantsLayer(true);
    content_view.addSubview(&preview_view);

    let bar = ControlBar::build(WINDOW_WIDTH, mtm);
    content_view.addSubview(&bar.view);

    unsafe {
        bar.source_popup.setTarget(Some(target));
        bar.source_popup.setAction(Some(sel!(sourceChanged:)));
        bar.format_popup.setTarget(Some(target));
        bar.format_popup.setAction(Some(sel!(formatChanged:)));
        bar.mute_button.setTarget(Some(target));
        bar.mute_button.setAction(Some(sel!(toggleMute:)));
        bar.volume_slider.setTarget(Some(target));
        bar.volume_slider.setAction(Some(sel!(volumeChanged:)));
    }

    let (source_menu, format_menu, audio_menu) = build_menus(app, target, mtm);
    let prefs_store = UserDefaultsStore::new();
    let saved = prefs::load(&prefs_store);
    bar.volume_slider.setFloatValue(saved.volume);
    if saved.muted {
        bar.mute_button.setTitle(&NSString::from_str("Unmute"));
    }

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(UiState {
            mtm,
            window: window.clone(),
            preview_view,
            bar,
            source_menu,
            format_menu,
            audio_menu,
            engine: None,
            audio_engine: None,
            devices: Vec::new(),
            formats: Vec::new(),
            audio_devices: Vec::new(),
            selected_device: saved.selected_device,
            selected_format: 0,
            selected_audio: saved.selected_audio,
            preferred_format: saved.selected_format,
            muted: saved.muted,
            last_frames: 0,
            last_frames_at: Instant::now(),
            prefs: prefs_store,
        })
    });

    let center = NSNotificationCenter::defaultCenter();
    unsafe {
        center.addObserver_selector_name_object(
            target,
            sel!(devicesChanged:),
            Some(AVCaptureDeviceWasConnectedNotification),
            None,
        );
        center.addObserver_selector_name_object(
            target,
            sel!(devicesChanged:),
            Some(AVCaptureDeviceWasDisconnectedNotification),
            None,
        );
    }

    unsafe {
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            0.5,
            target,
            sel!(tick:),
            None,
            true,
        );
    }

    window.center();
    window.makeKeyAndOrderFront(None);

    TARGET.store(target as *const AnyObject as *mut AnyObject, Ordering::Relaxed);
    with_state(|state| refresh(state, target));
    request_permissions();
}

fn no_device_message() -> String {
    let status =
        unsafe { AVCaptureDevice::authorizationStatusForMediaType(AVMediaTypeVideo.unwrap()) };
    if status == AVAuthorizationStatus::Denied || status == AVAuthorizationStatus::Restricted {
        "Camera access denied — enable it in Settings › Privacy & Security › Camera.".to_string()
    } else {
        "No capture device found — plug in your HDMI capture card.".to_string()
    }
}

fn request_permissions() {
    let media_types = unsafe { [AVMediaTypeVideo.unwrap(), AVMediaTypeAudio.unwrap()] };
    for media in media_types {
        let handler = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {
            dispatch2::DispatchQueue::main().exec_async(|| {
                with_state(|state| refresh(state, stored_target()));
            });
        });
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &handler);
        }
    }
}

fn rebuild_source_ui(state: &mut UiState, target: &AnyObject) {
    state.source_menu.removeAllItems();
    state.bar.source_popup.removeAllItems();

    for (index, device) in state.devices.iter().enumerate() {
        state
            .bar
            .source_popup
            .addItemWithTitle(&NSString::from_str(&device.name));
        if let Some(item) = state.bar.source_popup.lastItem() {
            item.setTag(index as isize);
        }
        state.source_menu.addItem(&make_menu_item(
            state.mtm,
            &device.name,
            sel!(sourceChanged:),
            "",
            index as isize,
            Some(target),
        ));
    }

    if let Some(selected) = &state.selected_device {
        if let Some(index) = state
            .devices
            .iter()
            .position(|device| &device.unique_id == selected)
        {
            state.bar.source_popup.selectItemAtIndex(index as isize);
            if let Some(item) = state.source_menu.itemAtIndex(index as isize) {
                item.setState(objc2_app_kit::NSControlStateValueOn);
            }
        }
    }
}

fn rebuild_format_ui(state: &mut UiState, target: &AnyObject) {
    state.format_menu.removeAllItems();
    state.bar.format_popup.removeAllItems();

    for (index, format) in state.formats.iter().enumerate() {
        let title = model::format_label(format);
        state
            .bar
            .format_popup
            .addItemWithTitle(&NSString::from_str(&title));
        if let Some(item) = state.bar.format_popup.lastItem() {
            item.setTag(index as isize);
        }
        state.format_menu.addItem(&make_menu_item(
            state.mtm,
            &title,
            sel!(formatChanged:),
            "",
            index as isize,
            Some(target),
        ));
    }

    if !state.formats.is_empty() {
        let index = state.selected_format.min(state.formats.len() - 1);
        state.bar.format_popup.selectItemAtIndex(index as isize);
    }
}

fn rebuild_audio_ui(state: &mut UiState, target: &AnyObject) {
    state.audio_menu.removeAllItems();

    for (index, device) in state.audio_devices.iter().enumerate() {
        state.audio_menu.addItem(&make_menu_item(
            state.mtm,
            &device.name,
            sel!(audioChanged:),
            "",
            index as isize,
            Some(target),
        ));
    }

    if let Some(selected) = &state.selected_audio {
        if let Some(index) = state
            .audio_devices
            .iter()
            .position(|device| &device.id == selected)
        {
            if let Some(item) = state.audio_menu.itemAtIndex(index as isize) {
                item.setState(objc2_app_kit::NSControlStateValueOn);
            }
        }
    }
}

fn best_index(formats: &[VideoFormatInfo]) -> usize {
    model::best_format(formats)
        .and_then(|best| formats.iter().position(|format| *format == best))
        .unwrap_or(0)
}

fn open_video(state: &mut UiState, device_id: &str, target: &AnyObject) {
    let previous_format = state.formats.get(state.selected_format).cloned();
    state.engine = None;
    state.formats.clear();

    match CaptureEngine::open(device_id) {
        Ok(mut engine) => {
            state.formats = engine.formats().iter().map(|entry| entry.info.clone()).collect();
            engine.attach_to_view(&state.preview_view);

            let index = state
                .preferred_format
                .and_then(|format| {
                    state.formats.iter().position(|candidate| {
                        (candidate.width, candidate.height, candidate.fps) == format
                    })
                })
                .or_else(|| {
                    previous_format.and_then(|format| {
                        state.formats.iter().position(|candidate| *candidate == format)
                    })
                })
                .unwrap_or_else(|| best_index(&state.formats));

            if !state.formats.is_empty() {
                let _ = engine.set_format(index);
            }
            state.selected_format = index;
            state.preferred_format = state
                .formats
                .get(index)
                .map(|format| (format.width, format.height, format.fps));
            state.selected_device = Some(device_id.to_string());
            state.engine = Some(engine);
            state.last_frames = 0;
            state.last_frames_at = Instant::now();

            rebuild_format_ui(state, target);
            maybe_open_audio(state, target);
            save_prefs(state);
        }
        Err(error) => {
            state.selected_device = None;
            state.bar.status_label.setStringValue(&NSString::from_str(&format!(
                "Cannot open capture device: {error}"
            )));
        }
    }

    rebuild_source_ui(state, target);
}

fn choose_audio(state: &UiState, video_name: &str) -> Option<String> {
    let video_tokens: Vec<String> = video_name
        .split_whitespace()
        .map(|token| token.to_lowercase())
        .filter(|token| token.len() > 3 && token != "video")
        .collect();

    state
        .audio_devices
        .iter()
        .find(|device| {
            let name = device.name.to_lowercase();
            looks_like_capture_device(&name)
                || video_tokens.iter().any(|token| name.contains(token))
        })
        .or_else(|| state.audio_devices.first())
        .map(|device| device.id.clone())
}

fn maybe_open_audio(state: &mut UiState, target: &AnyObject) {
    let Some(device_id) = state.selected_device.clone() else {
        return;
    };
    let video_name = state
        .devices
        .iter()
        .find(|device| device.unique_id == device_id)
        .map(|device| device.name.clone())
        .unwrap_or_default();

    if !looks_like_capture_device(&video_name) || state.audio_engine.is_some() {
        return;
    }

    if let Some(saved) = state.selected_audio.clone() {
        if state.audio_devices.iter().any(|device| device.id == saved) {
            open_audio(state, &saved, target);
            return;
        }
    }

    if let Some(audio_id) = choose_audio(state, &video_name) {
        open_audio(state, &audio_id, target);
    }
}

fn open_audio(state: &mut UiState, audio_id: &str, _target: &AnyObject) {
    state.audio_engine = None;
    match AudioEngine::open(audio_id) {
        Ok(mut engine) => {
            engine.set_volume(state.bar.volume_slider.floatValue());
            engine.set_muted(state.muted);
            state.selected_audio = Some(audio_id.to_string());
            state.audio_engine = Some(engine);
        }
        Err(error) => {
            state.selected_audio = None;
            state
                .bar
                .status_label
                .setStringValue(&NSString::from_str(&format!("Audio error: {error}")));
        }
    }
    save_prefs(state);
}

fn save_prefs(state: &UiState) {
    let app_state = model::AppState {
        selected_device: state.selected_device.clone(),
        selected_format: state
            .formats
            .get(state.selected_format)
            .map(|format| (format.width, format.height, format.fps)),
        selected_audio: state.selected_audio.clone(),
        volume: state.bar.volume_slider.floatValue(),
        muted: state.muted,
    };
    prefs::save(&state.prefs, &app_state);
}

fn refresh(state: &mut UiState, target: &AnyObject) {
    state.devices = capture::list_video_devices();
    state.audio_devices = audio::list_audio_inputs();

    if state.selected_device.is_none() {
        if let Ok(wanted) = std::env::var("CAPTUREVIEW_DEVICE") {
            state.selected_device = state
                .devices
                .iter()
                .find(|device| {
                    device.name.to_lowercase().contains(&wanted.to_lowercase())
                        || device.unique_id == wanted
                })
                .map(|device| device.unique_id.clone());
        }
    }

    rebuild_source_ui(state, target);
    rebuild_audio_ui(state, target);

    if state.devices.is_empty() {
        state.engine = None;
        state.audio_engine = None;
        state.selected_device = None;
        state
            .bar
            .status_label
            .setStringValue(&NSString::from_str(&no_device_message()));
        state.window.setTitle(&NSString::from_str("CaptureView"));
        rebuild_format_ui(state, target);
        return;
    }

    let still_available = state
        .selected_device
        .as_ref()
        .map(|selected| state.devices.iter().any(|device| &device.unique_id == selected))
        .unwrap_or(false);

    let device_id = if still_available {
        state.selected_device.clone().unwrap()
    } else {
        state.devices[0].unique_id.clone()
    };

    let already_open = state.devices.iter().any(|device| {
        Some(&device.unique_id) == state.selected_device.as_ref()
    }) && state.engine.is_some();

    if !already_open {
        open_video(state, &device_id, target);
    }
}

fn tick(state: &mut UiState) {
    let status = if let Some(engine) = state.engine.as_ref() {
        let now = Instant::now();
        let frames = engine.frames();
        let elapsed = now.duration_since(state.last_frames_at).as_secs_f64();

        if frames > state.last_frames {
            let fps = (frames - state.last_frames) as f64 / elapsed.max(0.001);
            state.last_frames = frames;
            state.last_frames_at = now;
            let format = state
                .formats
                .get(state.selected_format)
                .map(model::format_label)
                .unwrap_or_else(|| "Streaming".to_string());
            format!("{format} · {fps:.0} fps")
        } else if elapsed >= 1.0 {
            "No signal".to_string()
        } else {
            return;
        }
    } else if state.devices.is_empty() {
        no_device_message()
    } else {
        return;
    };

    state
        .bar
        .status_label
        .setStringValue(&NSString::from_str(&status));
    state.window.setTitle(&NSString::from_str(&format!("CaptureView — {status}")));
}

pub struct AppDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "CVAppDelegate"]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            let mtm = MainThreadMarker::new().expect("main thread");
            let app = NSApplication::sharedApplication(mtm);
            install(&app, target_of(self), mtm);
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _sender: &NSApplication) -> bool {
            true
        }
    }

    impl AppDelegate {
        #[unsafe(method(refreshSources:))]
        fn refresh_sources(&self, _sender: &AnyObject) {
            let target = target_of(self);
            with_state(|state| refresh(state, target));
        }

        #[unsafe(method(devicesChanged:))]
        fn devices_changed(&self, _notification: &NSNotification) {
            let target = target_of(self);
            with_state(|state| refresh(state, target));
        }

        #[unsafe(method(sourceChanged:))]
        fn source_changed(&self, sender: &AnyObject) {
            let tag = sender_tag(sender);
            let target = target_of(self);
            with_state(|state| {
                if let Some(device) = state.devices.get(tag.max(0) as usize).cloned() {
                    open_video(state, &device.unique_id, target);
                }
            });
        }

        #[unsafe(method(formatChanged:))]
        fn format_changed(&self, sender: &AnyObject) {
            let tag = sender_tag(sender);
            let index = tag.max(0) as usize;
            with_state(|state| {
                if state.formats.get(index).is_none() {
                    return;
                }
                if let Some(engine) = state.engine.as_mut() {
                    if let Err(error) = engine.set_format(index) {
                        state
                            .bar
                            .status_label
                            .setStringValue(&NSString::from_str(&format!("Format error: {error}")));
                        return;
                    }
                }
                state.selected_format = index;
                state.preferred_format = state
                    .formats
                    .get(index)
                    .map(|format| (format.width, format.height, format.fps));
                state.last_frames = 0;
                state.last_frames_at = Instant::now();
                for item_index in 0..state.format_menu.numberOfItems() {
                    if let Some(item) = state.format_menu.itemAtIndex(item_index) {
                        item.setState(if item_index == index as isize {
                            objc2_app_kit::NSControlStateValueOn
                        } else {
                            objc2_app_kit::NSControlStateValueOff
                        });
                    }
                }
                save_prefs(state);
            });
        }

        #[unsafe(method(audioChanged:))]
        fn audio_changed(&self, sender: &AnyObject) {
            let tag = sender_tag(sender);
            let target = target_of(self);
            with_state(|state| {
                if let Some(device) = state.audio_devices.get(tag.max(0) as usize).cloned() {
                    open_audio(state, &device.id, target);
                    rebuild_audio_ui(state, target);
                }
            });
        }

        #[unsafe(method(volumeChanged:))]
        fn volume_changed(&self, sender: &NSSlider) {
            let volume = sender.floatValue();
            with_state(|state| {
                if let Some(engine) = state.audio_engine.as_mut() {
                    engine.set_volume(volume);
                    state.muted = false;
                    state
                        .bar
                        .mute_button
                        .setTitle(&NSString::from_str("Mute"));
                }
                save_prefs(state);
            });
        }

        #[unsafe(method(toggleMute:))]
        fn toggle_mute(&self, _sender: &NSButton) {
            with_state(|state| {
                state.muted = !state.muted;
                if let Some(engine) = state.audio_engine.as_mut() {
                    engine.set_muted(state.muted);
                }
                state.bar.mute_button.setTitle(&NSString::from_str(if state.muted {
                    "Unmute"
                } else {
                    "Mute"
                }));
                save_prefs(state);
            });
        }

        #[unsafe(method(tick:))]
        fn tick_timer(&self, _timer: &NSTimer) {
            with_state(tick);
        }
    }
);

impl AppDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm);
        let this = this.set_ivars(AppDelegateIvars);
        unsafe { msg_send![super(this), init] }
    }
}

pub fn run() {
    let mtm = MainThreadMarker::new().expect("CaptureView must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);

    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    std::mem::forget(delegate);

    app.activate();
    app.run();
}
