mod api;
mod engine;
mod model;
mod theme;
mod ui;

use model::Settings;

fn main() -> eframe::Result<()> {
    // Run through XWayland/X11: avoids the Wayland/EGL mismatch seen on this machine
    // and keeps window management/present reliable.
    #[cfg(target_os = "linux")]
    unsafe {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            std::env::remove_var("WAYLAND_DISPLAY");
        }
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,spotifast=info"))
        .format_timestamp(None)
        .init();

    let settings = Settings::load();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([1024.0, 660.0])
            .with_title("Spotifast"),
        ..Default::default()
    };

    eframe::run_native(
        "Spotifast",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(ui::App::new(cc, settings)))
        }),
    )
}
