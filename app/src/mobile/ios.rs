//! iPhones and iPads.

use std::sync::atomic::{AtomicPtr, Ordering};

use eframe::egui;
use objc2::rc::Retained;
use objc2_ui_kit::UIView;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

static VIEW: AtomicPtr<UIView> = AtomicPtr::new(std::ptr::null_mut());

pub fn init_log(mut log: env_logger::Builder) {
    log.init();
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
