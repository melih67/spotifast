//! Single-instance socket: a second launch hands its request to the running window.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

fn socket_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(crate::store::cache_dir)
        .join("spotifast.sock")
}

/// Deliver `message` to a running instance. False when there is none.
pub fn send(message: &str) -> bool {
    UnixStream::connect(socket_path()).and_then(|mut s| s.write_all(message.as_bytes())).is_ok()
}

/// Become the running instance and pass incoming messages to `handler`.
pub fn listen(_: &tokio::runtime::Handle, handler: impl Fn(String) + Send + 'static) {
    let path = socket_path();
    // Nothing answered `send`, so a leftover socket belongs to a dead process.
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return log::warn!("single-instance socket unavailable: {e}"),
    };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut buf = Vec::new();
            if Read::by_ref(&mut stream).take(4096).read_to_end(&mut buf).is_ok() {
                handler(String::from_utf8_lossy(&buf).trim().to_string());
            }
        }
    });
}
