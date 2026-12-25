//! What the app needs from Windows. `linux` offers the same interface.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, STILL_ACTIVE};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, GetStdHandle,
    STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetStdHandle,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, PWSTR, w};

use crate::model::AudioDevice;
use crate::store;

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
    false
}

pub const SOLOIST: &str = "soloist.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// Runs before anything else, while the process has a single thread.
pub fn prepare(cli: bool) {
    // SAFETY: plain system calls without pointers.
    unsafe {
        // Lets any thread use COM and WinRT objects without setting that up itself.
        let _ = CoIncrementMTAUsage();
        // A windowed program starts without a console; borrow the shell's to print to.
        if cli {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// There is no console to log to, so keep a file.
pub fn init_log(mut log: env_logger::Builder) {
    let _ = std::fs::create_dir_all(store::cache_dir());
    if let Ok(f) = std::fs::File::create(store::cache_dir().join("spotifast.log")) {
        log.target(env_logger::Target::Pipe(Box::new(f)));
    }
    log.init();
}

pub fn window_created(cc: &eframe::CreationContext<'_>) {
    if let Ok(RawWindowHandle::Win32(h)) = cc.window_handle().map(|h| h.as_raw()) {
        media::attach(HWND(h.hwnd.get() as *mut _));
    }
}

/// Tell the user about an error that keeps the window from opening.
pub fn fatal(message: &str) {
    // SAFETY: both strings outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(message), w!("Spotifast"), MB_OK | MB_ICONERROR) };
}

pub fn open_folder(path: &Path) {
    let _ = Command::new("explorer").arg(path).spawn();
}

/// Fonts for scripts Inter lacks. All of them come with Windows or its language packs.
pub fn script_fonts() -> Vec<String> {
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    [
        "segoeui.ttf",  // Arabic, Hebrew, Armenian, Georgian
        "msyh.ttc",     // Simplified Chinese
        "YuGothR.ttc",  // Japanese
        "malgun.ttf",   // Korean
        "msjh.ttc",     // Traditional Chinese
        "Nirmala.ttc",  // Indic scripts, Windows 11
        "Nirmala.ttf",  // and 10
        "LeelawUI.ttf", // Thai, Lao, Khmer
        "seguisym.ttf", // Symbols
    ]
    .map(|f| format!(r"{dir}\Fonts\{f}"))
    .into()
}

// ───────────── Soloist ─────────────

pub fn soloist_data_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("soloist").join("data"))
}

/// Closes the handle when done.
struct Process(HANDLE);

impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // SAFETY: the handle is owned by the returned value.
        unsafe { OpenProcess(access, false, pid) }.ok().map(Self)
    }

    fn is_running(&self) -> bool {
        let mut code = 0;
        // SAFETY: valid handle and out pointer.
        unsafe { GetExitCodeProcess(self.0, &mut code) }.is_ok() && code == STILL_ACTIVE.0 as u32
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: owned and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Program name of a running process.
pub fn process_name(pid: u32) -> Option<String> {
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).filter(Process::is_running)?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `len` holds the size of `buf`.
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    let path = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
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

/// Keep a console program from opening a window. It still gets a hidden console, which
/// `interrupt` relies on.
pub fn background(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// Keeps this process deaf to the Ctrl+C it sends to another. Must not outlive that, because
/// programs started meanwhile would inherit it.
pub struct Interrupt;

impl Drop for Interrupt {
    fn drop(&mut self) {
        // SAFETY: no handler is passed.
        let _ = unsafe { SetConsoleCtrlHandler(None, false) };
    }
}

/// Ask a console process to exit cleanly, by pressing Ctrl+C in its hidden console.
pub fn interrupt(pid: u32) -> Interrupt {
    let streams = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    // SAFETY: plain system calls without pointers.
    unsafe {
        let _ = SetConsoleCtrlHandler(None, true);
        // Visiting another console replaces these with handles that die with the visit, after which
        // no program could be started any more.
        let saved = streams.map(|s| GetStdHandle(s).unwrap_or_default());
        let _ = FreeConsole();
        match AttachConsole(pid) {
            Ok(()) => {
                if let Err(e) = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) {
                    log::warn!("could not interrupt Soloist: {e}");
                }
                let _ = FreeConsole();
            }
            Err(e) => log::warn!("could not reach Soloist's console: {e}"),
        }
        for (stream, handle) in streams.into_iter().zip(saved) {
            let _ = SetStdHandle(stream, handle);
        }
    }
    Interrupt
}

pub fn has_exited(pid: u32) -> bool {
    !Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|p| p.is_running())
}

pub fn kill(pid: u32) {
    if let Some(p) = Process::open(pid, PROCESS_TERMINATE) {
        // SAFETY: valid handle; the caller verified what the process is.
        let _ = unsafe { TerminateProcess(p.0, 1) };
    }
}

/// Let the user type their API key into Soloist itself, in a console window of its own.
pub fn enter_api_key(soloist: &Path) -> bool {
    Command::new(soloist).arg("setup-api-key").creation_flags(CREATE_NEW_CONSOLE).spawn().is_ok()
}

/// Output devices as (endpoint id, name).
pub fn audio_devices() -> Vec<AudioDevice> {
    let list = || -> Result<Vec<AudioDevice>, wasapi::WasapiError> {
        let devices = wasapi::DeviceEnumerator::new()?.get_device_collection(wasapi::Direction::Render)?;
        Ok((&devices)
            .into_iter()
            .flatten()
            .filter_map(|d| Some(AudioDevice { id: d.get_id().ok()?, name: d.get_friendlyname().ok()?, ..Default::default() }))
            .collect())
    };
    list().unwrap_or_else(|e| {
        log::warn!("could not list output devices: {e}");
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::Duration;

    #[test]
    fn background_programs_stop_when_interrupted() {
        // Twice, because a second one must not inherit the deafness used to stop the first.
        for round in 1..=2 {
            let mut cmd = Command::new("ping");
            cmd.args(["-n", "60", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let mut child = background(&mut cmd).spawn().unwrap();
            let pid = child.id();
            std::thread::sleep(Duration::from_millis(700));
            assert_eq!(process_name(pid).unwrap().to_lowercase(), "ping.exe");
            assert!(!has_exited(pid));
            let _interrupt = interrupt(pid);
            let stopped = (0..50).any(|_| {
                std::thread::sleep(Duration::from_millis(60));
                has_exited(pid)
            });
            let _ = child.kill();
            assert!(stopped, "round {round}: still running after Ctrl+C");
            assert!(process_name(pid).is_none());
        }
        // Inherits the standard streams, which have to be intact again.
        assert!(Command::new("cmd").args(["/c", "exit 0"]).status().unwrap().success());
    }

    #[test]
    fn a_second_launch_reaches_the_first() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(!ipc::send("nobody is listening"));
        ipc::listen(rt.handle(), move |m| tx.send(m).unwrap());
        std::thread::sleep(Duration::from_millis(300));
        for message in ["raise", "open settings", "next"] {
            assert!(ipc::send(message));
            assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), message);
        }
    }

    #[test]
    fn devices_can_be_listed() {
        prepare(false);
        // A build machine has none; this checks that asking is safe.
        println!("{:?}", audio_devices().iter().map(|d| &d.name).collect::<Vec<_>>());
    }
}
