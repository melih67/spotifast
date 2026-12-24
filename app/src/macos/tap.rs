//! macOS lets no program listen to another without asking for recording permission, so the visuals
//! follow Spotify's analysis of the song instead. Phones use this too.

use std::sync::Arc;

use anyhow::{Result, bail};

use crate::spectrum::Tap;

pub const AVAILABLE: bool = false;

pub async fn listen(_: &Arc<Tap>, _pid: u32) -> Result<()> {
    bail!("not supported on this system")
}
