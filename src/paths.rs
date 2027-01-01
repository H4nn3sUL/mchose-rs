//! Config, presets and backups live in one directory on every platform.
//!
//! On Windows `dirs::config_dir()` is `%APPDATA%`, so everything lands in
//! `%APPDATA%\mchose-rs`. Linux and macOS are intentionally not built here.

use std::path::PathBuf;

pub fn app_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("mchose-rs")
}
