//! Talking to MCHOSE mice. See PROTOCOL.md.
//!
//! Windows uses the inbox HID driver. Linux uses hidraw. macOS uses IOKit.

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
pub mod web;
