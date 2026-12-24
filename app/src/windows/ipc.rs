//! Single-instance pipe: a second launch hands its request to the running window.

use std::io::Write;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

const ERROR_PIPE_BUSY: i32 = 231;

fn pipe_name() -> String {
    // Tests must not talk to a Spotifast that happens to be open.
    let suffix = if cfg!(test) { "-test" } else { "" };
    format!(r"\\.\pipe\spotifast-{}{suffix}", std::env::var("USERNAME").unwrap_or_default())
}

/// Deliver `message` to a running instance. False when there is none.
pub fn send(message: &str) -> bool {
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(pipe_name()) {
            Ok(mut pipe) => {
                // Only the program the user just started may bring a window to the front; pass that on.
                // SAFETY: plain system call.
                let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                return pipe.write_all(message.as_bytes()).is_ok();
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
    false
}

fn server(first: bool) -> std::io::Result<NamedPipeServer> {
    ServerOptions::new().access_outbound(false).first_pipe_instance(first).create(pipe_name())
}

/// Become the running instance and pass incoming messages to `handler`.
pub fn listen(rt: &tokio::runtime::Handle, handler: impl Fn(String) + Send + 'static) {
    rt.spawn(async move {
        if let Err(e) = serve(handler).await {
            log::warn!("single-instance pipe unavailable: {e}");
        }
    });
}

async fn serve(handler: impl Fn(String)) -> std::io::Result<()> {
    let mut pipe = server(true)?;
    loop {
        pipe.connect().await?;
        // The next instance has to exist before this one closes, or a client would find none.
        let client = std::mem::replace(&mut pipe, server(false)?);
        let mut buf = Vec::new();
        // Ends with an error once the client hangs up; what it sent is in `buf` by then.
        let _ = tokio::time::timeout(Duration::from_secs(1), client.take(4096).read_to_end(&mut buf)).await;
        if !buf.is_empty() {
            handler(String::from_utf8_lossy(&buf).trim().to_string());
        }
    }
}
