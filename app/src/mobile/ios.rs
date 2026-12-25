//! iPhones and iPads.

use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{ClassType, DeclaredClass, class, declare_class, msg_send, msg_send_id, mutability, sel};
use objc2_foundation::{MainThreadMarker, NSRunLoop, NSRunLoopCommonModes, NSString};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::{UIScreen, UIView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[path = "web.rs"]
pub mod web;

static VIEW: AtomicPtr<UIView> = AtomicPtr::new(std::ptr::null_mut());
static UI: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// The app's own view, once there is one.
fn view() -> Option<&'static UIView> {
    // SAFETY: null, or the view retained in `window_created` for the life of the app.
    unsafe { VIEW.load(Ordering::Acquire).as_ref() }
}

/// Something changed outside of the UI that it should look at.
fn wake() {
    if let Some(ctx) = UI.get() {
        ctx.request_repaint();
    }
}

/// Writes to the system's log, which a computer can read over the cable.
struct SystemLog;

impl std::io::Write for SystemLog {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        unsafe extern "C" {
            fn NSLog(format: *const NSString, ...);
        }
        // The simulator's output is read directly and does not understand the format below.
        if std::env::var_os("SIMULATOR_MODEL_IDENTIFIER").is_some() {
            return std::io::stderr().write(bytes);
        }
        let text = NSString::from_str(String::from_utf8_lossy(bytes).trim_end());
        // SAFETY: the format takes the one object it is given.
        unsafe { NSLog(&*NSString::from_str("%{public}@"), &*text) };
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn init_log(mut log: env_logger::Builder) {
    log.target(env_logger::Target::Pipe(Box::new(SystemLog))).init();
}

thread_local! {
    static PACE: OnceCell<Option<Retained<CADisplayLink>>> = const { OnceCell::new() };
    static MOVED: Cell<Option<Instant>> = const { Cell::new(None) };
}

declare_class!(
    struct Pacer;

    // SAFETY: a plain object without state of its own.
    unsafe impl ClassType for Pacer {
        type Super = NSObject;
        type Mutability = mutability::InteriorMutable;
        const NAME: &'static str = "SpotifastPacer";
    }

    impl DeclaredClass for Pacer {}

    unsafe impl Pacer {
        #[method(tick:)]
        fn tick(&self, link: &CADisplayLink) {
            // Without this the screen would stay at its highest rate and use up the battery.
            if MOVED.get().is_none_or(|at| at.elapsed() > Duration::from_millis(300)) {
                unsafe { link.setPaused(true) };
            }
        }
    }
);

/// Something on screen moves. iOS leaves apps at 60 Hz until one asks for more, which only a display
/// link can do. Called from the UI, which runs on the main thread.
pub fn moving() {
    MOVED.set(Some(Instant::now()));
    PACE.with(|pace| {
        if let Some(link) = pace.get_or_init(display_link) {
            unsafe { link.setPaused(false) };
        }
    });
}

fn display_link() -> Option<Retained<CADisplayLink>> {
    #[allow(deprecated)]
    let fastest = UIScreen::mainScreen(MainThreadMarker::new()?).maximumFramesPerSecond() as f32;
    // SAFETY: the class and its method are declared above, and the link keeps its target alive.
    unsafe {
        let target: Retained<Pacer> = msg_send_id![Pacer::class(), new];
        let link = CADisplayLink::displayLinkWithTarget_selector(&target, sel!(tick:));
        if !link.respondsToSelector(sel!(setPreferredFrameRateRange:)) {
            return None; // before iOS 15
        }
        link.setPreferredFrameRateRange(CAFrameRateRange { minimum: fastest / 1.5, maximum: fastest, preferred: fastest });
        link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
        log::info!("the screen shows up to {fastest} frames per second");
        Some(link)
    }
}

pub fn window_created(cc: &eframe::CreationContext<'_>) {
    let _ = UI.set(cc.egui_ctx.clone());
    if let Ok(RawWindowHandle::UiKit(h)) = cc.window_handle().map(|h| h.as_raw()) {
        // SAFETY: a live view; it is kept for the life of the app.
        if let Some(view) = unsafe { Retained::retain(h.ui_view.as_ptr().cast::<UIView>()) } {
            VIEW.store(Retained::into_raw(view), Ordering::Release);
        }
    }
}

/// Space covered by the notch and the home indicator: left, top, right, bottom.
pub fn insets(ctx: &egui::Context) -> [f32; 4] {
    let Some(view) = view() else { return [0.0; 4] };
    let free = view.safeAreaInsets();
    [free.left, free.top, free.right, free.bottom].map(|v| v as f32 / ctx.zoom_factor())
}

/// Points between the two ears of phones with a notch; it became smaller with the iPhone 13.
pub fn notch_width() -> Option<f32> {
    static WIDTH: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *WIDTH.get_or_init(|| {
        let model = std::env::var("SIMULATOR_MODEL_IDENTIFIER").ok().or_else(|| {
            // SAFETY: plain C data that `uname` fills with terminated text.
            let info = unsafe {
                let mut info: libc::utsname = std::mem::zeroed();
                (libc::uname(&mut info) == 0).then_some(info)
            }?;
            Some(unsafe { std::ffi::CStr::from_ptr(info.machine.as_ptr()) }.to_string_lossy().into_owned())
        })?;
        let major: u32 = model.strip_prefix("iPhone")?.split(',').next()?.parse().ok()?;
        Some(if major >= 14 { 162.0 } else { 210.0 })
    })
}

pub fn tick() {
    thread_local! {
        static TAPS: Option<Retained<NSObject>> = {
            // SAFETY: a class of UIKit without arguments to its initialiser, used on the main thread.
            MainThreadMarker::new().map(|_| unsafe { msg_send_id![class!(UISelectionFeedbackGenerator), new] })
        };
    }
    TAPS.with(|taps| {
        if let Some(taps) = taps {
            let _: () = unsafe { msg_send![taps, selectionChanged] };
        }
    });
}

/// Ask for the half minute iOS gives to apps that finish something after another one was opened.
pub fn keep_running() {
    const GRANTED: Duration = Duration::from_secs(28);
    static TASK: AtomicUsize = AtomicUsize::new(0);
    fn end() {
        let task = TASK.swap(0, Ordering::AcqRel);
        if task != 0 {
            // SAFETY: may be called from any thread, with an identifier that was given out once.
            unsafe {
                let app: Retained<NSObject> = msg_send_id![class!(UIApplication), sharedApplication];
                let _: () = msg_send![&app, endBackgroundTask: task];
            }
        }
    }
    end();
    // The system closes apps that are still at it when their time is up.
    let expired = block2::RcBlock::new(end);
    // SAFETY: as above; the system copies the block.
    let task: usize = unsafe {
        let app: Retained<NSObject> = msg_send_id![class!(UIApplication), sharedApplication];
        msg_send![&app, beginBackgroundTaskWithExpirationHandler: &*expired]
    };
    TASK.store(task, Ordering::Release);
    std::thread::spawn(move || {
        std::thread::sleep(GRANTED);
        // Unless another one took its place.
        if TASK.load(Ordering::Acquire) == task {
            end();
        }
    });
}

/// Hand an address to the app it belongs to. False if there is none.
pub fn open_app(address: &str) -> bool {
    // SAFETY: documented UIKit, called from the UI and so on the main thread.
    unsafe {
        let url: Option<Retained<NSObject>> = msg_send_id![class!(NSURL), URLWithString: &*NSString::from_str(address)];
        let Some(url) = url else { return false };
        let app: Retained<NSObject> = msg_send_id![class!(UIApplication), sharedApplication];
        let known: bool = msg_send![&app, canOpenURL: &*url];
        if known {
            let options: Retained<NSObject> = msg_send_id![class!(NSDictionary), dictionary];
            let done: *const block2::Block<dyn Fn(objc2::runtime::Bool)> = std::ptr::null();
            let _: () = msg_send![&app, openURL: &*url, options: &*options, completionHandler: done];
        }
        known
    }
}

/// The system's menu for sending a link to someone. False if it cannot be shown.
pub fn share(url: &str) -> bool {
    let Some(view) = view() else { return false };
    // SAFETY: UIKit on the main thread, with the argument types its headers give.
    unsafe {
        let link: Option<Retained<NSObject>> = msg_send_id![class!(NSURL), URLWithString: &*NSString::from_str(url)];
        let Some(link) = link else { return false };
        let items: Retained<NSObject> = msg_send_id![class!(NSArray), arrayWithObject: &*link];
        let nothing: Option<&NSObject> = None;
        let menu: Option<Retained<NSObject>> = msg_send_id![
            msg_send_id![class!(UIActivityViewController), alloc],
            initWithActivityItems: &*items,
            applicationActivities: nothing
        ];
        let window: Option<Retained<NSObject>> = msg_send_id![view, window];
        let (Some(menu), Some(window)) = (menu, window) else { return false };
        let root: Option<Retained<NSObject>> = msg_send_id![&window, rootViewController];
        let Some(root) = root else { return false };
        // iPads show it as a bubble that needs to know where it points.
        let bubble: Option<Retained<NSObject>> = msg_send_id![&menu, popoverPresentationController];
        if let Some(bubble) = bubble {
            let _: () = msg_send![&bubble, setSourceView: view];
        }
        let done: *const block2::Block<dyn Fn()> = std::ptr::null();
        let _: () = msg_send![&root, presentViewController: &*menu, animated: true, completion: done];
        true
    }
}

pub fn is_tv() -> bool {
    false
}

/// Fonts for scripts Inter lacks. Where they are differs between versions of iOS.
pub fn script_fonts() -> Vec<String> {
    [
        "LanguageSupport/PingFang.ttc",
        "Core/PingFang.ttc",
        "Core/AppleSDGothicNeo.ttc",
        "Core/HiraginoKakuGothic.ttc",
        "CoreAddition/ArialUnicode.ttf",
        "CoreAddition/GeezaPro.ttc",
        "CoreAddition/ArialHB.ttc",
        "CoreAddition/Thonburi.ttc",
        "UnicodeSupport/AppleSymbols.ttf",
        "Core/AppleSymbols.ttf",
    ]
    .map(|f| format!("/System/Library/Fonts/{f}"))
    .into()
}
