//! What the app needs from Linux. `windows` offers the same interface.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::model::AudioDevice;

pub mod emoji;
pub mod ipc;
pub mod media;
pub mod tap;

/// Phones and TVs, which only control other players
pub const MOBILE: bool = false;
/// The system draws the window buttons, on top of the app's own title bar
pub const NATIVE_BUTTONS: bool = false;

/// Space the system covers on each side: left, top, right, bottom.
pub fn insets(_: &eframe::egui::Context) -> [f32; 4] {
    [0.0; 4]
}

pub fn is_tv() -> bool {
    std::env::var_os("SPOTIFAST_TV").is_some()
}

pub const SOLOIST: &str = "soloist";

/// Runs before anything else, while the process has a single thread.
pub fn prepare(_cli: bool) {
    // Run through XWayland: the native Wayland surface does not present reliably on this
    // project's target machine, and window moves and resizes are better behaved under X11.
    // SAFETY: no other thread exists yet.
    unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
}

pub fn init_log(mut log: env_logger::Builder) {
    log.init();
}

pub fn window_created(_: &eframe::CreationContext<'_>) {}

/// Tell the user about an error that keeps the window from opening.
pub fn fatal(message: &str) {
    eprintln!("{message}");
}

pub fn open_folder(path: &std::path::Path) {
    let _ = Command::new("xdg-open").arg(path).stdin(Stdio::null()).spawn();
}

/// Fonts for scripts Inter lacks.
pub fn script_fonts() -> Vec<String> {
    [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoNaskhArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansGeorgian-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansArmenian-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMath-Regular.ttf",
    ]
    .map(String::from)
    .into()
}

// ───────────── Soloist ─────────────

pub fn soloist_data_dir() -> Option<PathBuf> {
    match std::env::var("STATE_DIRECTORY") {
        Ok(d) if !d.is_empty() => d.split(':').next().map(PathBuf::from),
        _ => dirs::data_local_dir().map(|d| d.join("soloist")),
    }
}

/// Program name of a running process.
pub fn process_name(pid: u32) -> Option<String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(exe.file_name()?.to_str()?.to_string())
}

/// Whether the daemon was started by Spotifast, this run or an earlier one.
pub fn started_by_us(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .is_ok_and(|c| c.split(|b| *b == 0).any(|a| a == crate::soloist::INTEGRATOR.as_bytes()))
}

pub fn remember_started(_pid: u32) {}

/// Where the daemon writes its log, also when it was started by something else.
pub fn daemon_log(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/fd/1")).ok()
}

pub fn background(cmd: &mut Command) -> &mut Command {
    cmd
}

pub struct Interrupt;

/// Ask a process to exit cleanly.
pub fn interrupt(pid: u32) -> Interrupt {
    // SAFETY: plain signal; the caller verified what the process is.
    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    Interrupt
}

pub fn has_exited(pid: u32) -> bool {
    // Reaps it when it is our child; harmless (ECHILD) when it is not.
    // SAFETY: a null status pointer is allowed.
    unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG) };
    !std::path::Path::new(&format!("/proc/{pid}")).exists()
}

pub fn kill(pid: u32) {
    // SAFETY: as above.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
        libc::waitpid(pid as i32, std::ptr::null_mut(), 0);
    }
}

/// Let the user type their API key into Soloist itself. False if they have to run it themselves.
pub fn enter_api_key(_soloist: &std::path::Path) -> bool {
    false
}

/// Output devices as (PipeWire node name, description).
pub fn audio_devices() -> Vec<AudioDevice> {
    let Ok(out) = Command::new("pactl").args(["-f", "json", "list", "sinks"]).stdin(Stdio::null()).output() else {
        return Vec::new();
    };
    let sinks: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap_or_default();
    sinks
        .iter()
        .filter_map(|s| {
            Some(AudioDevice { id: s["name"].as_str()?.into(), name: s["description"].as_str()?.into(), ..Default::default() })
        })
        .collect()
}
