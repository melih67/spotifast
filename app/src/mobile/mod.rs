//! What the app needs from Android and iOS. There is no player here, only the remote control, so
//! everything about Soloist is a stub.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::model::AudioDevice;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "ios")]
pub use ios::*;

#[cfg_attr(target_os = "android", path = "../linux/emoji.rs")]
#[cfg_attr(target_os = "ios", path = "../macos/emoji.rs")]
pub mod emoji;
#[path = "../macos/tap.rs"]
pub mod tap;

pub const MOBILE: bool = true;
pub const NATIVE_BUTTONS: bool = false;
pub const SOLOIST: &str = "soloist";

/// The system allows one instance only.
pub mod ipc {
    pub fn send(_: &str) -> bool {
        false
    }

    pub fn listen(_: &tokio::runtime::Handle, _: impl Fn(String) + Send + 'static) {}
}

/// Media keys belong to the device that plays.
pub mod media {
    pub struct MediaControls;

    impl MediaControls {
        pub async fn new(
            _: tokio::sync::mpsc::UnboundedSender<crate::model::Command>, _: std::sync::Arc<dyn Fn() + Send + Sync>,
        ) -> Option<Self> {
            None
        }

        pub async fn update(&self, _: &crate::model::Player) {}
    }
}

pub fn prepare(_cli: bool) {}

pub fn fatal(message: &str) {
    log::error!("{message}");
}

pub fn open_folder(_: &Path) {}

pub fn soloist_data_dir() -> Option<PathBuf> {
    None
}

pub fn process_name(_: u32) -> Option<String> {
    None
}

pub fn started_by_us(_: u32) -> bool {
    false
}

pub fn remember_started(_: u32) {}

pub fn daemon_log(_: u32) -> Option<PathBuf> {
    None
}

pub fn background(cmd: &mut Command) -> &mut Command {
    cmd
}

pub struct Interrupt;

pub fn interrupt(_: u32) -> Interrupt {
    Interrupt
}

pub fn has_exited(_: u32) -> bool {
    true
}

pub fn kill(_: u32) {}

pub fn enter_api_key(_: &Path) -> bool {
    false
}

pub fn audio_devices() -> Vec<AudioDevice> {
    Vec::new()
}
