//! Paths and the on-disk metadata cache. Everything here is disposable: a missing or
//! unreadable file only costs a refetch.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Serialize, de::DeserializeOwned};

/// Bump when a cached type changes shape.
const VERSION: &str = "v3";

pub fn config_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    return crate::os::data_dir().unwrap_or_default().join("config");
    #[cfg(not(target_os = "android"))]
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("spotifast")
}

pub fn cache_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    return crate::os::data_dir().unwrap_or_default().join("cache");
    #[cfg(not(target_os = "android"))]
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("spotifast")
}

fn entry_path(name: &str) -> PathBuf {
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    cache_dir().join("meta").join(VERSION).join(format!("{safe}.json"))
}

/// Write through a temporary file so a crash never leaves a half-written one behind.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let result = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(data))
        .and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(entry_path(name)).ok()?).ok()
}

pub fn save<T: Serialize>(name: &str, value: &T) {
    let Ok(data) = serde_json::to_vec(value) else { return };
    if let Err(e) = write_atomic(&entry_path(name), &data) {
        log::warn!("could not cache {name}: {e}");
    }
}

/// Age of a cache entry in seconds, None if it does not exist.
pub fn age(name: &str) -> Option<u64> {
    let modified = std::fs::metadata(entry_path(name)).ok()?.modified().ok()?;
    Some(modified.elapsed().map(|d| d.as_secs()).unwrap_or(0))
}

/// Drop the oldest files in `dir` until it holds at most `max_bytes`.
pub fn prune_dir(dir: &Path, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().ok(), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}
