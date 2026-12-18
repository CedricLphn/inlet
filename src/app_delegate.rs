use std::cell::RefCell;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    AllocAnyThread, ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameDarkAqua, NSApplication, NSApplicationDelegate,
    NSApplicationPresentationOptions, NSBackingStoreType, NSButton, NSCursor, NSEvent,
    NSEventMask, NSEventModifierFlags, NSMenu, NSMenuItem, NSPopUpButton, NSScreen, NSSlider,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVCaptureDeviceWasConnectedNotification,
    AVCaptureDeviceWasDisconnectedNotification, AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_foundation::{
    NSActivityOptions, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol,
    NSProcessInfo, NSRect, NSString, NSTimer,
};

use crate::audio::{self, AudioDeviceInfo, AudioEngine};
use crate::capture::{self, CaptureEngine};
use crate::controls::{BAR_TOTAL_HEIGHT, ControlBar, StatusTone};
use crate::model::{self, VideoDeviceInfo, VideoFormatInfo, looks_like_capture_device};
use crate::overlay::PreviewOverlay;
use crate::prefs::{self, UserDefaultsStore};
use crate::theme;

const WINDOW_WIDTH: f64 = 960.0;
const WINDOW_HEIGHT: f64 = 600.0;
const HUD_DURATION: Duration = Duration::from_secs(2);

/// Token returned by `NSProcessInfo`: the activity ends when the token is
/// released or passed to `endActivity:`.
type SleepActivity = Retained<ProtocolObject<dyn NSObjectProtocol>>;

struct UiState {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    preview_view: Retained<NSView>,
    video_container: Retained<NSView>,
    overlay: PreviewOverlay,
    bar: ControlBar,
    source_menu: Retained<NSMenu>,
    format_menu: Retained<NSMenu>,
    audio_menu: Retained<NSMenu>,
    native_fs_item: Retained<NSMenuItem>,
    cinema_item: Retained<NSMenuItem>,
    engine: Option<CaptureEngine>,
    audio_engine: Option<AudioEngine>,
    devices: Vec<VideoDeviceInfo>,
    formats: Vec<VideoFormatInfo>,
    audio_devices: Vec<AudioDeviceInfo>,
    selected_device: Option<String>,
    selected_format: usize,
    active_format: Option<VideoFormatInfo>,
    selected_audio: Option<String>,
    preferred_format: Option<(i32, i32, f64)>,
    muted: bool,
    last_error: Option<String>,
    last_signal: Option<String>,
    last_signal_key: Option<String>,
    hud_until: Instant,
    last_frames: u64,
    last_frames_at: Instant,
    cinema: bool,
    saved_frame: Option<NSRect>,
    pending_cinema: bool,
    display_activity: Option<SleepActivity>,
    cursor_suppressed: bool,
    last_mouse_at: Instant,
    escape_monitor: Option<Retained<AnyObject>>,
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

/// Runs `f` on the UI state, deferring to the next main-queue turn when a
/// transition already holds the borrow: AppKit delivers some delegate
/// callbacks (resize, fullscreen) synchronously from inside state mutations.
fn with_state_guarded(f: impl FnOnce(&mut UiState) + 'static + Send) {
    if STATE.with(|cell| cell.try_borrow_mut().is_err()) {
        dispatch2::DispatchQueue::main().exec_async(move || {
            with_state(f);
        });
    } else {
        with_state(f);
    }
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

struct Menus {
    source: Retained<NSMenu>,
    format: Retained<NSMenu>,
    audio: Retained<NSMenu>,
    native_fs_item: Retained<NSMenuItem>,
    cinema_item: Retained<NSMenuItem>,
}

fn build_menus(app: &NSApplication, target: &AnyObject, mtm: MainThreadMarker) -> Menus {
    let main_menu = NSMenu::new(mtm);

    let app_item = NSMenuItem::new(mtm);
    app_item.setTitle(&NSString::from_str("Inlet"));
    main_menu.addItem(&app_item);
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&make_menu_item(
        mtm,
        "Quit Inlet",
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

    let view_item = NSMenuItem::new(mtm);
    view_item.setTitle(&NSString::from_str("View"));
    main_menu.addItem(&view_item);
    let view_menu = NSMenu::new(mtm);
    // Both View items are controlled manually (the native-fullscreen item is
    // disabled during cinema); auto-enabling would overwrite setEnabled.
    view_menu.setAutoenablesItems(false);

    // Native macOS fullscreen: nil target so the key window handles it.
    let native_fs_item = make_menu_item(
        mtm,
        "Enter Full Screen",
        sel!(toggleFullScreen:),
        "f",
        0,
        None,
    );
    native_fs_item.setKeyEquivalentModifierMask(
        NSEventModifierFlags::Control | NSEventModifierFlags::Command,
    );
    view_menu.addItem(&native_fs_item);

    let cinema_item = make_menu_item(
        mtm,
        "Cinema Mode",
        sel!(toggleCinema:),
        "f",
        0,
        Some(target),
    );
    cinema_item
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Shift | NSEventModifierFlags::Command);
    view_menu.addItem(&cinema_item);

    view_item.setSubmenu(Some(&view_menu));

    app.setMainMenu(Some(&main_menu));
    Menus {
        source: source_menu,
        format: format_menu,
        audio: audio_menu,
        native_fs_item,
        cinema_item,
    }
}

fn layout_content(state: &mut UiState) {
    let Some(content) = state.window.contentView() else {
        return;
    };
    let bounds = content.bounds();
    let layout = model::content_layout(bounds.size.width, bounds.size.height, state.cinema);

    state
        .bar
        .view
        .setFrame(rect(layout.bar.x, layout.bar.y, layout.bar.w, layout.bar.h));
    state.bar.view.setHidden(!layout.show_bar);
    state.bar.relayout(bounds.size.width);

    state.video_container.setFrame(rect(
        layout.video.x,
        layout.video.y,
        layout.video.w,
        layout.video.h,
    ));
    state
        .preview_view
        .setFrame(rect(0.0, 0.0, layout.video.w, layout.video.h));
    state
        .overlay
        .view
        .setFrame(rect(0.0, 0.0, layout.video.w, layout.video.h));
    state.overlay.relayout(layout.video.w, layout.video.h);
}

fn set_status(state: &UiState, text: &str, tone: StatusTone) {
    state.bar.set_status(text, tone);
}

/// Shows the HUD (LIVE badge + format pill) for another two seconds.
fn show_hud(state: &mut UiState) {
    if state.cinema {
        return;
    }
    state.hud_until = Instant::now() + HUD_DURATION;
    if let Some(signal) = &state.last_signal {
        state.overlay.set_signal(Some(signal));
    }
}

fn state_is_cinema() -> bool {
    STATE.with(|cell| {
        cell.try_borrow()
            .map(|state| state.as_ref().is_some_and(|state| state.cinema))
            .unwrap_or(false)
    })
}

/// Esc, or F with Command+Shift (⇧⌘F), leaves cinema mode.
fn is_cinema_exit_key(key: u16, flags: NSEventModifierFlags) -> bool {
    const ESCAPE_KEY: u16 = 53;
    const F_KEY: u16 = 3;

    let command = NSEventModifierFlags::Command;
    let control = NSEventModifierFlags::Control;
    let option = NSEventModifierFlags::Option;
    let shift = NSEventModifierFlags::Shift;

    if key == ESCAPE_KEY {
        !flags.intersects(command | control | option)
    } else {
        key == F_KEY
            && flags.contains(command)
            && flags.contains(shift)
            && !flags.intersects(control | option)
    }
}

/// Esc and ⇧⌘F leave cinema even with the menu bar hidden. A local key
/// monitor does not depend on menu key-equivalent dispatch.
fn install_escape_monitor(state: &mut UiState) {
    if state.escape_monitor.is_some() {
        return;
    }
    let handler = block2::RcBlock::new(|event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        let event_ref = unsafe { event.as_ref() };
        if !is_cinema_exit_key(event_ref.keyCode(), event_ref.modifierFlags())
            || !state_is_cinema()
        {
            return event.as_ptr();
        }
        // Leave the monitor before mutating the window: the exit runs on the
        // next main-queue turn, outside this event dispatch.
        dispatch2::DispatchQueue::main().exec_async(|| {
            with_state(exit_cinema);
        });
        std::ptr::null_mut()
    });
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler)
    };
    state.escape_monitor = monitor;
}

fn remove_escape_monitor(state: &mut UiState) {
    if let Some(monitor) = state.escape_monitor.take() {
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
}

/// Keeps the display awake for as long as a live capture is presented
/// full screen. macOS does not suspend idle display sleep just because a
/// window covers the screen (native fullscreen included): without an explicit
/// activity the screen saver / display sleep interrupts the viewing.
fn display_sleep_activity_options() -> NSActivityOptions {
    NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled
}

fn keeps_display_awake(cinema: bool, native_fullscreen: bool) -> bool {
    cinema || native_fullscreen
}

/// Brings the power-management activity in line with the current window mode:
/// cinema and native fullscreen both hold it, windowed viewing does not.
fn sync_display_activity(state: &mut UiState) {
    let native_fullscreen = state
        .window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen);
    let needed = keeps_display_awake(state.cinema, native_fullscreen);
    if needed && state.display_activity.is_none() {
        let process = NSProcessInfo::processInfo();
        state.display_activity = Some(process.beginActivityWithOptions_reason(
            display_sleep_activity_options(),
            &NSString::from_str("Showing live capture full screen"),
        ));
    } else if !needed {
        if let Some(activity) = state.display_activity.take() {
            unsafe { NSProcessInfo::processInfo().endActivity(&activity) };
        }
    }
}

/// Borderless, chrome-free presentation on the current screen. Keeps the
/// same window (and AVCapture sessions) so the preview never restarts.
fn enter_cinema(state: &mut UiState) {
    if state.cinema {
        return;
    }
    if state.window.isMiniaturized() {
        state.window.deminiaturize(None);
        return;
    }
    // Never nest the borderless window inside a native fullscreen Space:
    // leave the Space first, then re-enter cinema from the delegate callback.
    if state
        .window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
    {
        state.pending_cinema = true;
        state.window.toggleFullScreen(None);
        return;
    }
    let Some(screen) = state.window.screen().or_else(|| NSScreen::mainScreen(state.mtm)) else {
        return;
    };

    state.saved_frame = Some(state.window.frame());
    state.cinema = true;
    state.window.setStyleMask(NSWindowStyleMask::Borderless);
    state.window.setFrame_display(screen.frame(), true);
    state
        .window
        .setBackgroundColor(Some(&theme::color(theme::BG_CINEMA)));
    let app = NSApplication::sharedApplication(state.mtm);
    app.setPresentationOptions(
        NSApplicationPresentationOptions::HideDock
            | NSApplicationPresentationOptions::HideMenuBar,
    );

    state.overlay.set_signal(None);
    theme::fill_layer(&state.video_container, theme::BG_CINEMA, 1.0);
    theme::round_and_clip(&state.video_container, 0.0);
    theme::add_border(&state.video_container, theme::LINE, 0.0);
    layout_content(state);
    state.window.makeKeyAndOrderFront(None);
    state.native_fs_item.setEnabled(false);
    state
        .cinema_item
        .setTitle(&NSString::from_str("Exit Cinema Mode"));
    install_escape_monitor(state);
    NSCursor::setHiddenUntilMouseMoves(true);
    state.cursor_suppressed = true;
    sync_display_activity(state);
}

fn exit_cinema(state: &mut UiState) {
    if !state.cinema {
        return;
    }
    state.cinema = false;
    state.window.setStyleMask(
        NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable,
    );
    if let Some(frame) = state.saved_frame.take() {
        state.window.setFrame_display(frame, true);
    }
    state
        .window
        .setBackgroundColor(Some(&theme::color(theme::BG_WINDOW)));
    let app = NSApplication::sharedApplication(state.mtm);
    app.setPresentationOptions(NSApplicationPresentationOptions::empty());

    state.overlay.set_signal(None);
    theme::fill_layer(&state.video_container, theme::BG_INSET, 1.0);
    theme::round_and_clip(&state.video_container, 8.0);
    theme::add_border(&state.video_container, theme::LINE, 1.0);
    layout_content(state);
    state.native_fs_item.setEnabled(true);
    state.cinema_item.setTitle(&NSString::from_str("Cinema Mode"));
    remove_escape_monitor(state);
    NSCursor::setHiddenUntilMouseMoves(false);
    state.cursor_suppressed = false;
    // Bring the HUD back briefly so the exit is visible.
    state.hud_until = Instant::now() + HUD_DURATION;
    state.last_signal_key = None;
    sync_display_activity(state);
}

fn toggle_cinema(state: &mut UiState) {
    if state.cinema {
        exit_cinema(state);
    } else {
        enter_cinema(state);
    }
}

fn install(app: &NSApplication, delegate: &AppDelegate, mtm: MainThreadMarker) {
    let target = target_of(delegate);
    let window: Retained<NSWindow> = unsafe {
        let window: Retained<InletWindow> = msg_send![
            InletWindow::alloc(mtm),
            initWithContentRect: rect(120.0, 120.0, WINDOW_WIDTH, WINDOW_HEIGHT),
            styleMask: NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            backing: NSBackingStoreType::Buffered,
            defer: objc2::runtime::Bool::NO
        ];
        window.into_super()
    };
    window.setTitle(&NSString::from_str("Inlet"));
    window.setMinSize(objc2_foundation::NSSize::new(720.0, 420.0));
    window.setBackgroundColor(Some(&theme::color(theme::BG_WINDOW)));

    let content_view = NSView::initWithFrame(
        NSView::alloc(mtm),
        rect(0.0, 0.0, WINDOW_WIDTH, WINDOW_HEIGHT),
    );
    window.setContentView(Some(&content_view));

    // Rounded video well: 16 pt page margin, dark inset, hairline border.
    let video_container = NSView::initWithFrame(
        NSView::alloc(mtm),
        rect(
            16.0,
            BAR_TOTAL_HEIGHT,
            WINDOW_WIDTH - 32.0,
            WINDOW_HEIGHT - BAR_TOTAL_HEIGHT - 16.0,
        ),
    );
    video_container.setAutoresizingMask(
        objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
            | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    theme::fill_layer(&video_container, theme::BG_INSET, 1.0);
    theme::round_and_clip(&video_container, 8.0);
    theme::add_border(&video_container, theme::LINE, 1.0);
    content_view.addSubview(&video_container);

    let preview_view = NSView::initWithFrame(
        NSView::alloc(mtm),
        rect(
            0.0,
            0.0,
            WINDOW_WIDTH - 32.0,
            WINDOW_HEIGHT - BAR_TOTAL_HEIGHT - 16.0,
        ),
    );
    preview_view.setAutoresizingMask(
        objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
            | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    preview_view.setWantsLayer(true);
    video_container.addSubview(&preview_view);

    let overlay = PreviewOverlay::build(mtm);
    overlay.view.setFrame(video_container.bounds());
    video_container.addSubview(&overlay.view);

    // Mouse movement over the video re-shows the HUD for another couple of
    // seconds; InVisibleRect keeps the tracking area in sync with resizes.
    window.setAcceptsMouseMovedEvents(true);
    let tracking_area = unsafe {
        NSTrackingArea::initWithRect_options_owner_userInfo(
            NSTrackingArea::alloc(),
            rect(0.0, 0.0, 1.0, 1.0),
            NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveInKeyWindow
                | NSTrackingAreaOptions::InVisibleRect,
            Some(target),
            None,
        )
    };
    video_container.addTrackingArea(&tracking_area);

    let bar = ControlBar::build(WINDOW_WIDTH, mtm);
    content_view.addSubview(&bar.view);

    window.setDelegate(Some(ProtocolObject::from_ref(delegate)));

    unsafe {
        bar.source_popup.setTarget(Some(target));
        bar.source_popup.setAction(Some(sel!(sourceChanged:)));
        bar.format_popup.setTarget(Some(target));
        bar.format_popup.setAction(Some(sel!(formatChanged:)));
        bar.mute_button.setTarget(Some(target));
        bar.mute_button.setAction(Some(sel!(toggleMute:)));
        bar.cinema_button.setTarget(Some(target));
        bar.cinema_button.setAction(Some(sel!(toggleCinema:)));
        bar.volume_slider.setTarget(Some(target));
        bar.volume_slider.setAction(Some(sel!(volumeChanged:)));
    }

    let (source_menu, format_menu, audio_menu, native_fs_item, cinema_item) = {
        let menus = build_menus(app, target, mtm);
        (
            menus.source,
            menus.format,
            menus.audio,
            menus.native_fs_item,
            menus.cinema_item,
        )
    };
    let prefs_store = UserDefaultsStore::new();
    let saved = prefs::load(&prefs_store);
    bar.volume_slider.setFloatValue(saved.volume);
    bar.set_muted(saved.muted);

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(UiState {
            mtm,
            window: window.clone(),
            preview_view,
            video_container,
            overlay,
            bar,
            source_menu,
            format_menu,
            audio_menu,
            native_fs_item,
            cinema_item,
            engine: None,
            audio_engine: None,
            devices: Vec::new(),
            formats: Vec::new(),
            audio_devices: Vec::new(),
            selected_device: saved.selected_device,
            selected_format: 0,
            active_format: None,
            selected_audio: saved.selected_audio,
            preferred_format: saved.selected_format,
            muted: saved.muted,
            last_error: None,
            last_signal: None,
            last_signal_key: None,
            hud_until: Instant::now(),
            last_frames: 0,
            last_frames_at: Instant::now(),
            cinema: false,
            saved_frame: None,
            pending_cinema: false,
            display_activity: None,
            cursor_suppressed: false,
            last_mouse_at: Instant::now(),
            escape_monitor: None,
            prefs: prefs_store,
        })
    });

    with_state(layout_content);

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

    TARGET.store(
        target as *const AnyObject as *mut AnyObject,
        Ordering::Relaxed,
    );
    // Ask for permissions first; the completion handler refreshes once the
    // user has answered, so we never start a session before the TCC grant.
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

fn audio_permission_denied() -> bool {
    let status =
        unsafe { AVCaptureDevice::authorizationStatusForMediaType(AVMediaTypeAudio.unwrap()) };
    status == AVAuthorizationStatus::Denied || status == AVAuthorizationStatus::Restricted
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
    state.active_format = None;

    match CaptureEngine::open(device_id) {
        Ok(mut engine) => {
            state.formats = engine
                .formats()
                .iter()
                .map(|entry| entry.info.clone())
                .collect();

            let requested = state
                .preferred_format
                .and_then(|format| {
                    state.formats.iter().position(|candidate| {
                        (candidate.width, candidate.height, candidate.fps) == format
                    })
                })
                .or_else(|| {
                    previous_format.and_then(|format| {
                        state
                            .formats
                            .iter()
                            .position(|candidate| *candidate == format)
                    })
                })
                .unwrap_or_else(|| best_index(&state.formats));

            let mut format_error = None;
            if !state.formats.is_empty() {
                if let Err(error) = engine.set_format(requested) {
                    format_error = Some(format!("Format error: {error}"));
                }
            }

            // Trust what the device actually negotiated, not what we asked.
            let active = engine.active_format();
            let index = model::closest_format_index(
                &state.formats,
                active.width,
                active.height,
                active.fps,
            )
            .unwrap_or(requested);

            state.selected_format = index;
            state.active_format = Some(active.clone());
            state.preferred_format = Some((active.width, active.height, active.fps));
            state.selected_device = Some(device_id.to_string());
            state.last_error = format_error;
            engine.attach_to_view(&state.preview_view);

            let frames = engine.frames();
            state.engine = Some(engine);
            state.last_frames = frames;
            state.last_frames_at = Instant::now();

            if let Some(error) = &state.last_error {
                set_status(state, error, StatusTone::Error);
            } else {
                state.overlay.hide_empty();
                if !state.cinema {
                    state
                        .overlay
                        .set_signal(Some(&model::status_text(&active, active.fps)));
                }
            }

            rebuild_format_ui(state, target);
            maybe_open_audio(state, target);
            save_prefs(state);
        }
        Err(error) => {
            let message = format!("Cannot open capture device: {error}");
            state.selected_device = Some(device_id.to_string());
            state.last_error = Some(message.clone());
            set_status(state, &message, StatusTone::Error);
            state.overlay.set_signal(None);
            state
                .overlay
                .show_empty("Cannot open capture device", &error);
            clear_preview(state);
        }
    }

    rebuild_source_ui(state, target);
}

fn choose_audio(state: &UiState, video_name: &str) -> Option<String> {
    let video = video_name.trim().to_lowercase();

    // The UGREEN card exposes the exact same name for its video and audio
    // interfaces. Prefer that pairing, then any obvious capture interface.
    state
        .audio_devices
        .iter()
        .find(|device| {
            let audio = device.name.trim().to_lowercase();
            !video.is_empty()
                && (audio == video || audio.contains(&video) || video.contains(&audio))
        })
        .or_else(|| {
            state
                .audio_devices
                .iter()
                .find(|device| looks_like_capture_device(&device.name))
        })
        .map(|device| device.id.clone())
}

fn maybe_open_audio(state: &mut UiState, target: &AnyObject) {
    if state.audio_engine.is_some() {
        return;
    }
    let Some(device_id) = state.selected_device.clone() else {
        return;
    };
    let video_name = state
        .devices
        .iter()
        .find(|device| device.unique_id == device_id)
        .map(|device| device.name.clone())
        .unwrap_or_default();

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
            let message = if audio_permission_denied() {
                "Microphone access denied — enable it in Settings › Privacy & Security › Microphone."
                    .to_string()
            } else {
                format!("Audio error: {error}")
            };
            state.last_error = Some(message.clone());
            set_status(state, &message, StatusTone::Error);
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

fn clear_preview(state: &UiState) {
    state.preview_view.setLayer(None);
    state.preview_view.setWantsLayer(true);
}

#[derive(Debug, PartialEq)]
enum DeviceDecision {
    Open(String),
    Missing,
    Nothing,
}

/// Keeps a vanished selection as "missing" instead of silently falling back
/// to another camera (which used to open the built-in webcam on unplug).
fn decide_device(selected: Option<&str>, devices: &[VideoDeviceInfo]) -> DeviceDecision {
    match selected {
        Some(id) if devices.iter().any(|device| device.unique_id == id) => {
            DeviceDecision::Open(id.to_string())
        }
        Some(_) => DeviceDecision::Missing,
        None => devices
            .iter()
            .find(|device| looks_like_capture_device(&device.name))
            .map(|device| DeviceDecision::Open(device.unique_id.clone()))
            .unwrap_or(DeviceDecision::Nothing),
    }
}

fn refresh(state: &mut UiState, target: &AnyObject) {
    state.devices = capture::list_video_devices();
    state.audio_devices = audio::list_audio_inputs();

    if let Ok(wanted) = std::env::var("INLET_DEVICE") {
        if let Some(device) = state.devices.iter().find(|device| {
            device.name.to_lowercase().contains(&wanted.to_lowercase())
                || device.unique_id == wanted
        }) {
            state.selected_device = Some(device.unique_id.clone());
        }
    }

    rebuild_source_ui(state, target);
    rebuild_audio_ui(state, target);

    match decide_device(state.selected_device.as_deref(), &state.devices) {
        DeviceDecision::Open(device_id) => {
            let already_open = state.engine.is_some()
                && state.selected_device.as_deref() == Some(device_id.as_str());
            if !already_open {
                open_video(state, &device_id, target);
            }
        }
        DeviceDecision::Missing => {
            state.engine = None;
            state.audio_engine = None;
            state.formats.clear();
            state.selected_format = 0;
            state.active_format = None;
            state.last_error = None;
            clear_preview(state);
            set_status(
                state,
                "No signal — capture card disconnected",
                StatusTone::Warn,
            );
            state.overlay.set_signal(None);
            state.overlay.show_empty(
                "No signal — capture card disconnected",
                "Replug the HDMI capture card and it will resume automatically.",
            );
            state.window.setTitle(&NSString::from_str("Inlet"));
            rebuild_format_ui(state, target);
        }
        DeviceDecision::Nothing => {
            state.engine = None;
            state.audio_engine = None;
            state.formats.clear();
            state.selected_format = 0;
            state.active_format = None;
            clear_preview(state);
            let message = if state.devices.is_empty() {
                no_device_message()
            } else {
                "Select a source in the Source menu.".to_string()
            };
            set_status(state, &message, StatusTone::Warn);
            state.overlay.set_signal(None);
            let title = if state.devices.is_empty() {
                "No capture device found"
            } else {
                "Select a source"
            };
            let subtitle = if state.devices.is_empty() {
                "Plug in your HDMI capture card or check camera permissions."
            } else {
                "Choose a capture device in the Source menu."
            };
            state.overlay.show_empty(title, subtitle);
            rebuild_format_ui(state, target);
        }
    }
}

fn tick(state: &mut UiState) {
    // Cinema mode hides the pointer; a mouse move shows it, two idle seconds
    // hide it again.
    if state.cinema
        && !state.cursor_suppressed
        && Instant::now().duration_since(state.last_mouse_at) >= HUD_DURATION
    {
        NSCursor::setHiddenUntilMouseMoves(true);
        state.cursor_suppressed = true;
    }

    if state.last_error.is_some() {
        return;
    }

    let sample = state
        .engine
        .as_ref()
        .map(|engine| (engine.frames(), engine.active_format()));

    let (status, tone, signal, signal_key) = if let Some((frames, active)) = sample {
        let now = Instant::now();
        let elapsed = now.duration_since(state.last_frames_at).as_secs_f64();

        if frames > state.last_frames {
            let fps = (frames - state.last_frames) as f64 / elapsed.max(0.001);
            state.last_frames = frames;
            state.last_frames_at = now;
            if active.fps > 0.0 {
                if let Some(index) = model::closest_format_index(
                    &state.formats,
                    active.width,
                    active.height,
                    active.fps,
                ) {
                    state.selected_format = index;
                }
                state.active_format = Some(active.clone());
            }
            let status = model::status_text(&active, fps);
            (
                status.clone(),
                StatusTone::Live,
                Some(status),
                Some(model::format_label(&active)),
            )
        } else if elapsed >= 1.0 {
            ("No signal".to_string(), StatusTone::Warn, None, None)
        } else {
            return;
        }
    } else if state.devices.is_empty() {
        (no_device_message(), StatusTone::Warn, None, None)
    } else {
        return;
    };

    set_status(state, &status, tone);
    let now = Instant::now();
    let signal_changed = state.last_signal_key != signal_key;
    state.last_signal = signal.clone();
    state.last_signal_key = signal_key;
    if signal_changed && signal.is_some() {
        state.hud_until = now + HUD_DURATION;
    }
    let hud_visible = !state.cinema && signal.is_some() && now < state.hud_until;
    state
        .overlay
        .set_signal(if hud_visible { signal.as_deref() } else { None });
    if signal.is_some() {
        state.overlay.hide_empty();
    } else if state.devices.is_empty() {
        state.overlay.show_empty(
            "No capture device found",
            "Plug in your HDMI capture card or check camera permissions in Settings.",
        );
    }
    state
        .window
        .setTitle(&NSString::from_str(&format!("Inlet — {status}")));
}

pub struct InletWindowIvars;

define_class!(
    #[unsafe(super(NSWindow))]
    #[name = "InletWindow"]
    #[thread_kind = MainThreadOnly]
    #[ivars = InletWindowIvars]
    struct InletWindow;

    impl InletWindow {
        /// AppKit refuses key/main status to a borderless window. Cinema mode
        /// needs both so the app can regain focus after Cmd-Tab or a click on
        /// another app.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            true
        }
    }
);

pub struct AppDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "InletAppDelegate"]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            let mtm = MainThreadMarker::new().expect("main thread");
            let app = NSApplication::sharedApplication(mtm);
            install(&app, self, mtm);
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _sender: &NSApplication) -> bool {
            true
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            with_state_guarded(layout_content);
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _notification: &NSNotification) {
            with_state_guarded(|state| {
                state.pending_cinema = false;
                state
                    .native_fs_item
                    .setTitle(&NSString::from_str("Exit Full Screen"));
                sync_display_activity(state);
            });
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
            with_state_guarded(|state| {
                state
                    .native_fs_item
                    .setTitle(&NSString::from_str("Enter Full Screen"));
                if state.pending_cinema {
                    state.pending_cinema = false;
                    enter_cinema(state);
                }
                sync_display_activity(state);
            });
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn window_did_fail_to_enter_full_screen(&self, _notification: &NSNotification) {
            with_state_guarded(|state| state.pending_cinema = false);
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn window_did_fail_to_exit_full_screen(&self, _notification: &NSNotification) {
            with_state_guarded(|state| state.pending_cinema = false);
        }
    }

    impl AppDelegate {
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {
            with_state(|state| {
                state.last_mouse_at = Instant::now();
                state.cursor_suppressed = false;
                show_hud(state);
            });
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            with_state(|state| {
                state.last_mouse_at = Instant::now();
                state.cursor_suppressed = false;
                show_hud(state);
            });
        }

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

                let mut applied = index;
                let mut active_info = None;
                if let Some(engine) = state.engine.as_mut() {
                    if let Err(error) = engine.set_format(index) {
                        let message = format!("Format error: {error}");
                        state.last_error = Some(message.clone());
                        set_status(state, &message, StatusTone::Error);
                        return;
                    }
                    let active = engine.active_format();
                    applied = model::closest_format_index(
                        &state.formats,
                        active.width,
                        active.height,
                        active.fps,
                    )
                    .unwrap_or(index);
                    active_info = Some(active);
                    state.last_frames = engine.frames();
                }

                state.selected_format = applied;
                state.active_format = active_info;
                state.preferred_format = state
                    .formats
                    .get(applied)
                    .map(|format| (format.width, format.height, format.fps));
                state.last_error = None;
                state.last_frames_at = Instant::now();
                state
                    .bar
                    .format_popup
                    .selectItemAtIndex(applied as isize);
                for item_index in 0..state.format_menu.numberOfItems() {
                    if let Some(item) = state.format_menu.itemAtIndex(item_index) {
                        item.setState(if item_index == applied as isize {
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
                    state.bar.set_muted(false);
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
                state.bar.set_muted(state.muted);
                save_prefs(state);
            });
        }

        #[unsafe(method(toggleCinema:))]
        fn toggle_cinema_action(&self, _sender: &AnyObject) {
            with_state(toggle_cinema);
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

#[allow(deprecated)]
pub fn run() {
    let mtm = MainThreadMarker::new().expect("Inlet must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);
    // The design is a dark studio instrument; keep the chrome dark even when
    // the system is set to light appearance.
    if let Some(appearance) = unsafe { NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) } {
        app.setAppearance(Some(&appearance));
    }

    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    std::mem::forget(delegate);

    // `activate()` is macOS 14+; keep the 10.x method so the declared
    // macOS 12 minimum actually launches.
    app.activateIgnoringOtherApps(true);
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> VideoDeviceInfo {
        VideoDeviceInfo {
            unique_id: id.to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn escape_key_exits_cinema() {
        assert!(is_cinema_exit_key(53, NSEventModifierFlags::empty()));
    }

    #[test]
    fn display_sleep_activity_disables_idle_display_and_system_sleep() {
        let options = display_sleep_activity_options();
        assert!(options.contains(NSActivityOptions::IdleDisplaySleepDisabled));
        assert!(options.contains(NSActivityOptions::IdleSystemSleepDisabled));
    }

    #[test]
    fn fullscreen_presentation_modes_keep_the_display_awake() {
        assert!(keeps_display_awake(true, false));
        assert!(keeps_display_awake(false, true));
        assert!(keeps_display_awake(true, true));
        assert!(!keeps_display_awake(false, false));
    }

    #[test]
    fn shift_command_f_exits_cinema() {
        assert!(is_cinema_exit_key(
            3,
            NSEventModifierFlags::Shift | NSEventModifierFlags::Command
        ));
    }

    #[test]
    fn plain_f_and_command_f_do_not_exit_cinema() {
        assert!(!is_cinema_exit_key(3, NSEventModifierFlags::empty()));
        assert!(!is_cinema_exit_key(3, NSEventModifierFlags::Command));
    }

    #[test]
    fn modified_escape_does_not_exit_cinema() {
        assert!(!is_cinema_exit_key(53, NSEventModifierFlags::Command));
        assert!(!is_cinema_exit_key(53, NSEventModifierFlags::Control));
        assert!(!is_cinema_exit_key(53, NSEventModifierFlags::Option));
    }

    #[test]
    fn extra_modifiers_on_shift_command_f_do_not_exit_cinema() {
        assert!(!is_cinema_exit_key(
            3,
            NSEventModifierFlags::Shift | NSEventModifierFlags::Command | NSEventModifierFlags::Control
        ));
        assert!(!is_cinema_exit_key(
            3,
            NSEventModifierFlags::Shift | NSEventModifierFlags::Command | NSEventModifierFlags::Option
        ));
        assert!(!is_cinema_exit_key(
            3,
            NSEventModifierFlags::Shift | NSEventModifierFlags::Option
        ));
    }

    #[test]
    fn missing_selection_stays_missing_instead_of_falling_back() {
        let devices = vec![device("facetime", "FaceTime HD Camera")];

        assert_eq!(
            decide_device(Some("ugreen"), &devices),
            DeviceDecision::Missing
        );
    }

    #[test]
    fn present_selection_is_reopened() {
        let devices = vec![device("ugreen", "UGREEN-25854")];

        assert_eq!(
            decide_device(Some("ugreen"), &devices),
            DeviceDecision::Open("ugreen".to_string())
        );
    }

    #[test]
    fn first_launch_prefers_a_capture_card_over_a_webcam() {
        let devices = vec![
            device("facetime", "FaceTime HD Camera"),
            device("ugreen", "UGREEN-25854"),
        ];

        assert_eq!(
            decide_device(None, &devices),
            DeviceDecision::Open("ugreen".to_string())
        );
    }

    #[test]
    fn first_launch_does_not_auto_open_the_webcam() {
        let devices = vec![device("facetime", "FaceTime HD Camera")];

        assert_eq!(decide_device(None, &devices), DeviceDecision::Nothing);
    }
}
