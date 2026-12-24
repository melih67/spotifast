//! Android phones, tablets and TVs.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;

use eframe::egui;
use winit::platform::android::activity::{AndroidApp, WindowManagerFlags, ndk::configuration::UiModeType};

static APP: OnceLock<AndroidApp> = OnceLock::new();

pub fn app() -> &'static AndroidApp {
    APP.get().expect("started by Android")
}

/// The app's private folder.
pub fn data_dir() -> Option<PathBuf> {
    app().internal_data_path()
}

pub fn init_log(_: env_logger::Builder) {
    let level = log::LevelFilter::Info;
    let filter = android_logger::FilterBuilder::new().parse("warn,spotifast=info").build();
    android_logger::init_once(
        android_logger::Config::default().with_max_level(level).with_tag("spotifast").with_filter(filter),
    );
}

pub fn window_created(_: &eframe::CreationContext<'_>) {
    // The visuals are worth nothing on a dark screen, and TVs start their screensaver otherwise.
    if is_tv() {
        app().set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON, WindowManagerFlags::empty());
    }
}

/// Space covered by the system's bars and the keyboard: left, top, right, bottom.
pub fn insets(ctx: &egui::Context) -> [f32; 4] {
    let free = app().content_rect();
    let scale = ctx.pixels_per_point();
    let screen = ctx.screen_rect().size() * scale;
    if free.right <= free.left || free.bottom <= free.top {
        return [0.0; 4];
    }
    [free.left as f32, free.top as f32, screen.x - free.right as f32, screen.y - free.bottom as f32]
        .map(|px| (px / scale).max(0.0))
}

pub fn is_tv() -> bool {
    static TV: OnceLock<bool> = OnceLock::new();
    *TV.get_or_init(|| app().config().ui_mode_type() == UiModeType::Television)
}

/// Fonts for scripts Inter lacks. Every one of them is part of Android.
pub fn script_fonts() -> Vec<String> {
    [
        "NotoSansCJK-Regular.ttc",
        "NotoNaskhArabic-Regular.ttf",
        "NotoSansHebrew-Regular.ttf",
        "NotoSansDevanagari-VF.ttf",
        "NotoSansDevanagari-Regular.otf",
        "NotoSansThai-Regular.ttf",
        "NotoSansGeorgian-VF.ttf",
        "NotoSansArmenian-VF.ttf",
        "NotoSansSymbols-Regular-Subsetted.ttf",
        "NotoSansSymbols-Regular-Subsetted2.ttf",
    ]
    .map(|f| format!("/system/fonts/{f}"))
    .into()
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let _ = APP.set(app);
    let mut options = crate::options(&crate::model::Settings::load());
    options.event_loop_builder = Some(Box::new(|builder| {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        builder.with_android_app(self::app().clone());
    }));
    let _ = crate::start(options, None);
}

#[allow(non_snake_case)]
unsafe extern "C" {
    fn ANativeActivity_onCreate(activity: *mut ndk_sys::ANativeActivity, state: *mut c_void, size: usize);
}

unsafe extern "C" fn on_destroy(_: *mut ndk_sys::ANativeActivity) {
    // The event loop cannot be started twice in one process, and it would keep Android waiting here.
    // Nothing is lost: everything worth keeping is written when it changes.
    // SAFETY: ends the process without touching anything.
    unsafe { libc::_exit(0) }
}

/// Where Android enters, named in the manifest.
///
/// # Safety
/// Only for Android's NativeActivity, which passes valid arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spotifast_on_create(activity: *mut ndk_sys::ANativeActivity, state: *mut c_void, size: usize) {
    // SAFETY: passed on unchanged; the callback table belongs to the activity, which is alive.
    unsafe {
        ANativeActivity_onCreate(activity, state, size);
        (*(*activity).callbacks).onDestroy = Some(on_destroy);
    }
}
