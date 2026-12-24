//! What the app needs from macOS. `linux` offers the same interface.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::model::AudioDevice;
use crate::store;

pub mod emoji;
#[path = "../linux/ipc.rs"]
pub mod ipc;
pub mod media;
pub mod tap;

/// Phones and TVs, which only control other players
pub const MOBILE: bool = false;
/// The system draws the window buttons, on top of the app's own title bar
pub const NATIVE_BUTTONS: bool = true;
pub const SOLOIST: &str = "soloist";

/// Space the system covers on each side: left, top, right, bottom.
pub fn insets(_: &eframe::egui::Context) -> [f32; 4] {
    [0.0; 4]
}

pub fn is_tv() -> bool {
    false
}

/// Runs before anything else, while the process has a single thread.
pub fn prepare(_cli: bool) {}

pub fn init_log(mut log: env_logger::Builder) {
    let _ = std::fs::create_dir_all(store::cache_dir());
    // Apps started from the Finder have no terminal to log to.
    if let Ok(f) = std::fs::File::create(store::cache_dir().join("spotifast.log")) {
        log.target(env_logger::Target::Pipe(Box::new(f)));
    }
    log.init();
}

pub fn window_created(_: &eframe::CreationContext<'_>) {}

/// Tell the user about an error that keeps the window from opening.
pub fn fatal(message: &str) {
    eprintln!("{message}");
    // The text is passed as an argument, so nothing in it can act as a script.
    let script = "on run argv\ndisplay alert \"Spotifast\" message (item 1 of argv)\nend run";
    let _ = Command::new("osascript").args(["-e", script, message]).status();
}

pub fn open_folder(path: &Path) {
    let _ = Command::new("open").arg(path).stdin(Stdio::null()).spawn();
}

/// Fonts for scripts Inter lacks.
pub fn script_fonts() -> Vec<String> {
    [
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/Library/Fonts/Arial Unicode.ttf",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "/System/Library/Fonts/Apple Symbols.ttf",
    ]
    .map(String::from)
    .into()
}

// ───────────── Soloist ─────────────

pub fn soloist_data_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("soloist"))
}

/// Program name of a running process.
pub fn process_name(pid: u32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the size passed is that of the buffer.
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let path = PathBuf::from(std::str::from_utf8(buf.get(..usize::try_from(n).ok()?)?).ok()?);
    Some(path.file_name()?.to_str()?.to_string())
}

fn started_file() -> PathBuf {
    store::cache_dir().join("soloist.pid")
}

/// Whether the daemon was started by Spotifast, this run or an earlier one.
pub fn started_by_us(pid: u32) -> bool {
    std::fs::read_to_string(started_file()).is_ok_and(|p| p.trim() == pid.to_string())
}

pub fn remember_started(pid: u32) {
    let _ = std::fs::write(started_file(), pid.to_string());
}

/// Where the daemon writes its log. Unknown when it was started by something else.
pub fn daemon_log(pid: u32) -> Option<PathBuf> {
    started_by_us(pid).then(crate::soloist::log_path)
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
    // SAFETY: a null status pointer is allowed; signal 0 only asks whether the process exists.
    unsafe {
        // Reaps it when it is our child; harmless (ECHILD) when it is not.
        libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG);
        libc::kill(pid as i32, 0) != 0
    }
}

pub fn kill(pid: u32) {
    // SAFETY: as above.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
        libc::waitpid(pid as i32, std::ptr::null_mut(), 0);
    }
}

/// Let the user type their API key into Soloist itself, in a Terminal window.
pub fn enter_api_key(soloist: &Path) -> bool {
    let script = store::cache_dir().join("enter-key.command");
    let quoted = soloist.display().to_string().replace('\'', r"'\''");
    let run = || -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&script, format!("#!/bin/sh\nexec '{quoted}' setup-api-key\n"))?;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
        Command::new("open").args(["-a", "Terminal"]).arg(&script).spawn().map(|_| ())
    };
    run().is_ok()
}

/// Playback follows the output chosen in the system.
pub fn audio_devices() -> Vec<AudioDevice> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_are_named_and_stopped() {
        let child = Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(process_name(pid).as_deref(), Some("sleep"));
        assert!(!has_exited(pid));
        interrupt(pid);
        let stopped = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            has_exited(pid)
        });
        assert!(stopped);
        assert!(process_name(pid).is_none());
    }
}
