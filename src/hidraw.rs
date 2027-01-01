//! HID node identity and report-descriptor parsers.
//!
//! Opening the device and moving bytes is `hid_backend` (hidapi, Windows
//! native). The parsers stay here because L7, G3 and V3 are told apart by the
//! descriptor, not by which backend read it.

use std::path::PathBuf;

pub use crate::hid_backend::HidRaw;

/// One HID collection we might open.
pub struct Node {
    /// Opaque hidapi device path. Not a filesystem path.
    pub dev: PathBuf,
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub descriptor: Vec<u8>,
    /// Usage page of the collection hidapi opened. 0 when unknown.
    pub usage_page: u16,
    /// Usage ID of that collection. 0 when unknown.
    pub usage: u16,
    /// USB interface number, or -1 when the platform does not report one.
    pub interface: i32,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            dev: PathBuf::new(),
            vid: 0,
            pid: 0,
            name: String::new(),
            descriptor: Vec::new(),
            usage_page: 0,
            usage: 0,
            interface: -1,
        }
    }
}

/// Config collections for the known vendor IDs. Boot mouse/keyboard collections
/// and the L7 sibling page 0xFF0B are not included.
pub fn nodes() -> std::io::Result<Vec<Node>> {
    crate::hid_backend::enumerate()
}

/// Every vendor interface, for `mchose devices --debug`.
pub fn all_interfaces() -> std::io::Result<Vec<Node>> {
    crate::hid_backend::enumerate_all()
}

/// True when the descriptor declares the given 16-bit vendor usage page:
/// `06 LO HI` = Usage Page (16-bit little-endian).
pub fn has_usage_page(descriptor: &[u8], page: u16) -> bool {
    let lo = (page & 0xFF) as u8;
    let hi = (page >> 8) as u8;
    descriptor.windows(3).any(|w| w == [0x06, lo, hi])
}

/// True when the descriptor declares the vendor usage page the config
/// protocol lives on: `06 01 FF` = Usage Page (Vendor 0xFF01).
pub fn has_config_collection(descriptor: &[u8]) -> bool {
    has_usage_page(descriptor, 0xFF01)
}

/// True when the descriptor declares any Feature report. L7-family mice
/// configure through feature reports 0x11/0x12, while G3 and V3 mice speak
/// interrupt IN/OUT frames.
pub fn has_feature_report(descriptor: &[u8]) -> bool {
    let mut i = 0;
    while i < descriptor.len() {
        let b = descriptor[i];
        if b == 0xFE {
            // Long item: length byte, tag byte, then the data.
            let len = descriptor.get(i + 1).copied().unwrap_or(0) as usize;
            i += 3 + len;
            continue;
        }
        let size = match b & 0x03 {
            3 => 4,
            s => s as usize,
        };
        if b & 0xFC == 0xB0 {
            // Main item, tag 1011: Feature.
            return true;
        }
        i += 1 + size;
    }
    false
}

/// True when the descriptor declares a Global `Report ID` item with `report_id`.
pub fn has_report_id(descriptor: &[u8], report_id: u8) -> bool {
    let mut i = 0;
    while i < descriptor.len() {
        let b = descriptor[i];
        if b == 0xFE {
            let len = descriptor.get(i + 1).copied().unwrap_or(0) as usize;
            i += 3 + len;
            continue;
        }
        let size = match b & 0x03 {
            3 => 4,
            s => s as usize,
        };
        // Global item (type 01), tag 1000 (Report ID), 1-byte payload -> 0x85.
        if b == 0x85 && descriptor.get(i + 1) == Some(&report_id) {
            return true;
        }
        i += 1 + size;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured report descriptor from a real MCHOSE L7 Pro (5253:1020).
    const L7_PRO_DESC: &[u8] = &[
        0x06, 0x0b, 0xff, 0x0a, 0x04, 0x01, 0xa1, 0x01, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08,
        0x95, 0x3c, 0x85, 0x2a, 0x09, 0x60, 0x82, 0x02, 0x01, 0x09, 0x61, 0x92, 0x02, 0x01, 0x09,
        0x62, 0xb2, 0x02, 0x01, 0x85, 0x2b, 0x09, 0x65, 0xb2, 0x02, 0x01, 0x17, 0x00, 0x00, 0x00,
        0x80, 0x27, 0xff, 0xff, 0xff, 0x7f, 0x75, 0x20, 0x95, 0x04, 0x85, 0x2c, 0x19, 0x66, 0x29,
        0x69, 0x81, 0x02, 0x85, 0x2d, 0x19, 0x8a, 0x29, 0x8d, 0x81, 0x02, 0x19, 0x8e, 0x29, 0x91,
        0x91, 0x02, 0xc0, 0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x11, 0x19, 0x00, 0x29,
        0xff, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x95, 0x14, 0x09, 0x20, 0x91, 0x02, 0x09,
        0x21, 0x81, 0x00, 0x09, 0x22, 0xb1, 0x02, 0x85, 0x12, 0x19, 0x00, 0x29, 0xff, 0x15, 0x00,
        0x26, 0xff, 0x00, 0x75, 0x08, 0x95, 0x40, 0x09, 0x23, 0x91, 0x02, 0x09, 0x24, 0x81, 0x00,
        0x09, 0x25, 0xb1, 0x02, 0x85, 0x13, 0x19, 0x00, 0x29, 0xff, 0x15, 0x00, 0x26, 0xff, 0x00,
        0x75, 0x08, 0x95, 0x14, 0x81, 0x00, 0x85, 0x14, 0x19, 0x00, 0x29, 0xff, 0x15, 0x00, 0x26,
        0xff, 0x00, 0x75, 0x08, 0x95, 0x14, 0x09, 0x26, 0x91, 0x02, 0x09, 0x27, 0x81, 0x00, 0x09,
        0x28, 0xb1, 0x02, 0xc0,
    ];

    #[test]
    fn real_l7_pro_descriptor_classification() {
        assert!(has_config_collection(L7_PRO_DESC));
        assert!(has_feature_report(L7_PRO_DESC));
        assert!(has_report_id(L7_PRO_DESC, 0x11));
        assert!(has_report_id(L7_PRO_DESC, 0x12));
        assert!(!has_report_id(L7_PRO_DESC, 0x4D));
        assert!(has_usage_page(L7_PRO_DESC, 0xFF0B));
    }

    #[test]
    fn g3_and_v3_descriptor_classification() {
        // Minimal G3 vendor collection: 0xFF01, 64B input + 64B output, no feature, no report ID.
        let g3_desc = [
            0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08,
            0x95, 0x40, 0x09, 0x02, 0x81, 0x02, 0x09, 0x03, 0x91, 0x02, 0xc0,
        ];
        assert!(has_config_collection(&g3_desc));
        assert!(!has_feature_report(&g3_desc));
        assert!(!has_report_id(&g3_desc, 0x4D));

        // Minimal V3 vendor collection: 0xFF01, Report ID 0x4D, 63B input + 63B output.
        let v3_desc = [
            0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x4d, 0x15, 0x00, 0x26, 0xff, 0x00,
            0x75, 0x08, 0x95, 0x3f, 0x09, 0x02, 0x81, 0x02, 0x09, 0x03, 0x91, 0x02, 0xc0,
        ];
        assert!(has_config_collection(&v3_desc));
        assert!(!has_feature_report(&v3_desc));
        assert!(has_report_id(&v3_desc, 0x4D));
    }

    #[test]
    fn magdock_descriptor_usage_page_0xff00() {
        // Captured report descriptor from a real MCHOSE MagDock (3837:1012).
        const MAGDOCK_DESC: &[u8] = &[
            0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x02, 0x15, 0x00, 0x26, 0x00, 0xff,
            0x75, 0x08, 0x95, 0x40, 0x81, 0x06, 0x09, 0x02, 0x15, 0x00, 0x26, 0x00, 0xff, 0x75,
            0x08, 0x95, 0x40, 0x91, 0x06, 0xc0,
        ];
        assert!(has_usage_page(MAGDOCK_DESC, 0xFF00));
        assert!(!has_config_collection(MAGDOCK_DESC));
        assert!(!has_feature_report(MAGDOCK_DESC));
    }
}
