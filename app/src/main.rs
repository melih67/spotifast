// A release build on Windows must not open a console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod auth;
mod engine;
mod images;
mod model;
#[cfg_attr(unix, path = "linux/mod.rs")]
#[cfg_attr(windows, path = "windows/mod.rs")]
mod os;
mod soloist;
mod spectrum;
mod store;
mod theme;
mod ui;

use std::time::Duration;

use eframe::egui;

use model::{Command, Event, Settings};
use os::ipc;

const USAGE: &str = "\
Spotifast, a native Spotify client

Usage: spotifast [COMMAND]

  play-pause | next | previous   Control the running instance
  open <URI or link>             Open a Spotify link, or: home, settings, liked, queue, lyrics, nowplaying
  --help, --version

Without a command, starts Spotifast or brings its window to the front.";

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    os::prepare(!args.is_empty());
    let mut open = None;
    match args.as_slice() {
        [] => {}
        ["--version" | "-V"] => {
            println!("spotifast {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        [c @ ("play-pause" | "next" | "previous")] => {
            if !ipc::send(c) {
                eprintln!("Spotifast is not running");
                std::process::exit(1);
            }
            return Ok(());
        }
        ["open", target] => open = Some(target.to_string()),
        [link] if link.starts_with("spotify:") || link.contains("open.spotify.com/") => open = Some(link.to_string()),
        _ => {
            println!("{USAGE}");
            let ok = matches!(args.as_slice(), ["--help" | "-h"]);
            std::process::exit(if ok { 0 } else { 2 });
        }
    }
    if ipc::send(&open.as_ref().map_or("raise".to_string(), |o| format!("open {o}"))) {
        return Ok(());
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,spotifast=info"))
        .format_timestamp(None)
        .target(os::log_target())
        .init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("start async runtime");
    let handle = runtime.handle().clone();
    let settings = Settings::load();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("bundled icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(settings.window.unwrap_or([1360.0, 860.0]))
            .with_min_inner_size([760.0, 560.0])
            .with_decorations(settings.system_titlebar)
            .with_app_id("spotifast")
            .with_icon(icon)
            .with_title("Spotifast"),
        centered: true,
        ..Default::default()
    };

    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let result = eframe::run_native(
        "Spotifast",
        options,
        Box::new(move |cc| {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = cc.egui_ctx.clone();
            os::window_created(cc);
            let events = engine::Events::new(tx, move || ctx.request_repaint());
            images::init(&handle, cc.egui_ctx.clone());
            spectrum::init(&handle);
            let (cmd, engine) = engine::spawn(&handle, settings.clone(), events.clone());
            let _ = done_tx.send(engine);
            if let Some(target) = open {
                events.emit(Event::Open(target));
            }
            let remote = cmd.clone();
            ipc::listen(&handle, move |msg| {
                let command = match msg.as_str() {
                    "play-pause" => Command::TogglePlay,
                    "next" => Command::Next,
                    "previous" => Command::Prev,
                    other => {
                        if let Some(target) = other.strip_prefix("open ") {
                            events.emit(Event::Open(target.to_string()));
                        }
                        return events.emit(Event::Raise);
                    }
                };
                let _ = remote.send(command);
            });
            Ok(Box::new(ui::App::new(cc, settings, cmd, rx)))
        }),
    );
    // Let the engine stop Soloist cleanly before the process goes away.
    if let Ok(engine) = done_rx.try_recv() {
        let _ = runtime.block_on(async { tokio::time::timeout(Duration::from_secs(5), engine).await });
    }
    runtime.shutdown_background();
    if let Err(e) = &result {
        os::fatal(&format!("Spotifast could not open its window. Updating the graphics driver may help.\n\n{e}"));
    }
    result
}
