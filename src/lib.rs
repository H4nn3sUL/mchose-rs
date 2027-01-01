//! Talking to MCHOSE mice. See PROTOCOL.md.
//!
//! This build speaks HID through the Windows inbox driver. Linux and macOS
//! backends are not compiled.

#[cfg(not(windows))]
compile_error!(
    "mchose-rs currently supports Windows only. Linux and macOS backends are intentionally not built in this version."
);

mod hid_backend;
pub mod buttons;
pub mod device;
pub mod dock;
pub mod g3;
pub mod hidraw;
#[macro_use]
pub mod log;
mod paths;

pub use paths::app_dir;
pub mod preset;
pub mod profile;
pub mod proto;
pub mod v3;
