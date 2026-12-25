//! iPhones and iPads.

use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
use objc2_foundation::{MainThreadMarker, NSRunLoop, NSRunLoopCommonModes, NSString};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::{UIScreen, UIView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

static VIEW: AtomicPtr<UIView> = AtomicPtr::new(std::ptr::null_mut());

/// Writes to the system's log, which a computer can read over the cable.
struct SystemLog;

impl std::io::Write for SystemLog {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        unsafe extern "C" {
            fn NSLog(format: *const NSString, ...);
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
    if let Ok(RawWindowHandle::UiKit(h)) = cc.window_handle().map(|h| h.as_raw()) {
        // SAFETY: a live view; it is kept for the life of the app.
        if let Some(view) = unsafe { Retained::retain(h.ui_view.as_ptr().cast::<UIView>()) } {
            VIEW.store(Retained::into_raw(view), Ordering::Release);
        }
    }
}

/// Space covered by the notch and the home indicator: left, top, right, bottom.
pub fn insets(ctx: &egui::Context) -> [f32; 4] {
    // SAFETY: null, or the view retained above. The UI runs on the main thread, where views belong.
    let Some(view) = (unsafe { VIEW.load(Ordering::Acquire).as_ref() }) else { return [0.0; 4] };
    let free = view.safeAreaInsets();
    [free.left, free.top, free.right, free.bottom].map(|v| v as f32 / ctx.zoom_factor())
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
