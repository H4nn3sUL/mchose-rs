//! Node discovery and probing.
//!
//! Three protocol families show up under the MCHOSE vendor IDs (0x5253 and
//! 0x3837) on vendor collection 0xFF01:
//! - L7: feature reports 0x11 / 0x12 with inverted payloads
//! - G3: unnumbered 64-byte interrupt IN/OUT reports (`55 <cmd>` / `AA <cmd>`)
//! - V3: 64-byte interrupt IN/OUT reports on report ID 0x4D with XOR checksum

use crate::g3;
use crate::hidraw::{self, HidRaw, Node};
use crate::logln;
use crate::proto;
use crate::v3;
use std::io;
use std::path::Path;

/// Vendor IDs we have seen MCHOSE mice use.
pub const VENDORS: [u16; 2] = [0x5253, 0x3837];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    L7,
    G3,
    V3,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Family::L7 => "L7",
            Family::G3 => "G3",
            Family::V3 => "V3",
        }
    }
}

/// An opened, probed mouse.
pub struct Mouse {
    pub dev: HidRaw,
    pub family: Family,
    pub vid: u16,
    pub pid: u16,
    pub name: String,
}

impl Mouse {
    fn new(dev: HidRaw, family: Family, node: &Node) -> Self {
        Self {
            dev,
            family,
            vid: node.vid,
            pid: node.pid,
            name: node.name.clone(),
        }
    }
}

/// Nodes whose report descriptor has the vendor collection (usage page
/// 0xFF01) this tool speaks.
pub fn candidates() -> io::Result<Vec<Node>> {
    let nodes = hidraw::nodes()?;
    Ok(nodes
        .into_iter()
        .filter(|n| {
            VENDORS.contains(&n.vid)
                && (n.usage_page == 0xFF01 || hidraw::has_config_collection(&n.descriptor))
        })
        .collect())
}

/// MagDock wireless charging base nodes (3837:1012, usage page 0xFF00).
pub fn dock_candidates() -> io::Result<Vec<Node>> {
    let nodes = hidraw::nodes()?;
    Ok(nodes
        .into_iter()
        .filter(|n| {
            n.vid == 0x3837
                && n.pid == 0x1012
                && (n.usage_page == 0xFF00 || hidraw::has_usage_page(&n.descriptor, 0xFF00))
        })
        .collect())
}

pub fn family_of(node: &Node) -> Family {
    if v3::is_v3_device(node.vid, node.pid, &node.descriptor) {
        Family::V3
    } else if hidraw::has_feature_report(&node.descriptor) {
        Family::L7
    } else if node.descriptor.is_empty() {
        // macOS cannot read the report descriptor. An empty buffer is not a
        // G3 mouse; guessing G3 is what labeled L7 mice as G3 there. Probing
        // still tries every family.
        Family::L7
    } else {
        Family::G3
    }
}

fn is_preferred_wired(node: &Node) -> bool {
    if node.descriptor.is_empty() {
        return !proto::is_dongle_pid(node.pid) && !v3::is_dongle(node.pid);
    }
    match family_of(node) {
        Family::L7 => !proto::is_dongle_pid(node.pid),
        Family::G3 => node.pid == 0x418c,
        Family::V3 => !v3::is_dongle(node.pid),
    }
}

fn first_responsive<T>(
    nodes: Vec<Node>,
    mut probe: impl FnMut(&Node) -> io::Result<T>,
) -> io::Result<T> {
    let mut failures = Vec::new();
    for node in nodes {
        match probe(&node) {
            Ok(device) => return Ok(device),
            Err(error) => failures.push(format!("{}: {error}", node.dev.display())),
        }
    }
    let detail = if failures.is_empty() {
        "Connect the mouse by USB cable or its receiver.".to_string()
    } else {
        failures.join("; ")
    };
    Err(io::Error::new(
        io::ErrorKind::NotConnected,
        format!("No responding MCHOSE mouse. {detail}"),
    ))
}

/// A feature-report stall means the collection does not speak this protocol.
/// On Windows that is ERROR_INVALID_FUNCTION (1) or ERROR_GEN_FAILURE (31),
/// mapped to `ErrorKind::BrokenPipe` by the HID backend. Sharing violation
/// (32) is a different failure and must not be reported as "unsupported".
fn refused(node: &Node, error: io::Error) -> io::Error {
    let stall = error.kind() == io::ErrorKind::BrokenPipe
        || matches!(error.raw_os_error(), Some(1) | Some(31));
    if stall {
        return io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "{} ({:04x}:{:04x}) is not supported: it refuses the L7-family protocol this tool speaks",
                node.name, node.vid, node.pid
            ),
        );
    }
    if error.kind() == io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(5) {
        return io::Error::new(
            io::ErrorKind::PermissionDenied,
            "permission denied opening the HID device",
        );
    }
    error
}

/// A descriptor (or a known V3 PID) that already names the family. An empty
/// descriptor on an unknown PID is not a guess: probing G3 just because the
/// descriptor could not be read would skip L7.
fn decisive_family(node: &Node) -> Option<Family> {
    if hidraw::has_feature_report(&node.descriptor) {
        return Some(Family::L7);
    }
    if hidraw::has_report_id(&node.descriptor, 0x4D) {
        return Some(Family::V3);
    }
    if node.vid == 0x3837 && v3::is_v3_device(node.vid, node.pid, &[]) {
        return Some(Family::V3);
    }
    if !node.descriptor.is_empty() && hidraw::has_config_collection(&node.descriptor) {
        return Some(Family::G3);
    }
    None
}

fn probe_order(node: &Node) -> Vec<Family> {
    match decisive_family(node) {
        Some(family) => vec![family],
        None => vec![Family::L7, Family::V3, Family::G3],
    }
}

fn open_probed(node: &Node) -> io::Result<Mouse> {
    let dev = HidRaw::open(&node.dev).map_err(|e| refused(node, e))?;
    let mut last = None;
    for family in probe_order(node) {
        match probe(&dev, family, node) {
            Ok(_) => return Ok(Mouse::new(dev, family, node)),
            Err(e) if e.kind() == io::ErrorKind::NotConnected => return Err(refused(node, e)),
            Err(e) => last = Some(refused(node, e)),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no response")))
}

/// Discover and probe the first responding mouse. Wired nodes are preferred
/// ahead of dongles so an idle or caching receiver does not shadow a cabled
/// mouse.
pub fn open() -> io::Result<Mouse> {
    let mut found = candidates()?;
    found.sort_by_key(|n| !is_preferred_wired(n));
    first_responsive(found, open_probed)
}

/// An explicitly named node (`--device /dev/hidrawN`), probed the same way.
/// When sysfs knows the node its descriptor and PID pick the first family to
/// try; otherwise L7, V3 and G3 are tried in order.
pub fn open_path(path: &Path) -> io::Result<Mouse> {
    let node = hidraw::nodes()?
        .into_iter()
        .find(|n| n.dev == path)
        .unwrap_or_else(|| Node {
            dev: path.to_path_buf(),
            ..Node::default()
        });
    open_probed(&node)
}

/// Wire check for each family.
fn probe(dev: &HidRaw, family: Family, node: &Node) -> io::Result<Family> {
    match family {
        Family::L7 => {
            let id = proto::identity(dev)?;
            if id.connect_mode == 1 && !id.connected {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "receiver has no active mouse",
                ));
            }
            logln!("device {:04x}:{:04x} answered (L7 family)", id.vid, id.pid);
        }
        Family::G3 => {
            g3::version(dev)?;
            logln!("device answered (G3 family)");
        }
        Family::V3 => {
            let info = v3::info(dev)?;
            if v3::is_dongle(node.pid) && info.vid == 0 && info.pid == 0 && info.battery == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "receiver has no active mouse",
                ));
            }
            logln!(
                "device {:04x}:{:04x} answered (V3 family)",
                info.vid,
                info.pid
            );
        }
    }
    Ok(family)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(path: &str) -> Node {
        Node {
            dev: path.into(),
            vid: 0x5253,
            ..Node::default()
        }
    }

    #[test]
    fn idle_receiver_does_not_hide_wired_mouse() {
        let mut attempts = Vec::new();
        let selected = first_responsive(vec![node("receiver"), node("mouse")], |n| {
            attempts.push(n.dev.clone());
            if n.dev.to_str() == Some("receiver") {
                Err(io::ErrorKind::NotConnected.into())
            } else {
                Ok(n.dev.clone())
            }
        })
        .unwrap();
        assert_eq!(selected.to_str(), Some("mouse"));
        assert_eq!(attempts.len(), 2);
    }

    #[test]
    fn stalled_request_names_the_unsupported_model() {
        let g3 = Node {
            dev: "g3".into(),
            vid: 0x3837,
            pid: 0x4245,
            name: "YJX-CHIP MCHOSE G3 V2".into(),
            descriptor: vec![],
            ..Node::default()
        };
        let error = refused(
            &g3,
            io::Error::new(
                io::ErrorKind::BrokenPipe,
                "A device attached to the system is not functioning.",
            ),
        );
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert!(error.to_string().contains("MCHOSE G3 V2 (3837:4245) is not supported"));
        let other = refused(&g3, io::ErrorKind::PermissionDenied.into());
        assert_eq!(other.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn no_device_is_an_error_not_empty_success() {
        assert!(first_responsive::<()>(vec![], |_| Ok(())).is_err());
    }

    #[test]
    fn inaccessible_device_does_not_hide_next_device() {
        let selected = first_responsive(vec![node("denied"), node("ok")], |n| {
            if n.dev.to_str() == Some("denied") {
                Err(io::ErrorKind::PermissionDenied.into())
            } else {
                Ok(n.dev.clone())
            }
        })
        .unwrap();
        assert_eq!(selected.to_str(), Some("ok"));
    }

    #[test]
    fn family_detection_splits_l7_g3_and_v3() {
        let l7 = Node {
            dev: "l7".into(),
            vid: 0x5253,
            pid: 0x1020,
            name: "RealTek MCHOSE L7 Pro".into(),
            descriptor: vec![0x06, 0x01, 0xff, 0x85, 0x11, 0xb1, 0x02],
            ..Node::default()
        };
        assert_eq!(family_of(&l7), Family::L7);

        let g3 = Node {
            dev: "g3".into(),
            vid: 0x3837,
            pid: 0x4245,
            name: "YJX-CHIP MCHOSE G3 V2".into(),
            descriptor: vec![0x06, 0x01, 0xff, 0x81, 0x02, 0x91, 0x02],
            ..Node::default()
        };
        assert_eq!(family_of(&g3), Family::G3);

        // A7 V3 dongle (3837:1018) with empty descriptor still classifies as V3 via PID table.
        let a7v3_dongle = Node {
            dev: "a7v3".into(),
            vid: 0x3837,
            pid: 0x1018,
            name: "MCHOSE MCHOSE A7 V3".into(),
            descriptor: vec![0x06, 0x01, 0xff, 0x81, 0x02, 0x91, 0x02],
            ..Node::default()
        };
        assert_eq!(family_of(&a7v3_dongle), Family::V3);

        // Future V3 device with unknown PID classifies as V3 via Report ID 0x4D in descriptor.
        let unknown_v3 = Node {
            dev: "v3".into(),
            vid: 0x3837,
            pid: 0x9999,
            name: "MCHOSE Future".into(),
            descriptor: vec![0x06, 0x01, 0xff, 0x85, 0x4d, 0x81, 0x02, 0x91, 0x02],
            ..Node::default()
        };
        assert_eq!(family_of(&unknown_v3), Family::V3);
    }

    #[test]
    fn wired_l7_preferred_over_dongles() {
        let dongle = Node {
            dev: "dongle".into(),
            vid: 0x5253,
            pid: 0x1020,
            name: "RealTek MCHOSE K7 Ultra".into(),
            descriptor: vec![0x06, 0x01, 0xff, 0x85, 0x11, 0xb1, 0x02],
            ..Node::default()
        };
        let wired_k7 = Node {
            dev: "wired".into(),
            vid: 0x3837,
            pid: 0x4150,
            name: "MCHOSE K7 Ultra".into(),
            descriptor: vec![0x06, 0x01, 0xff, 0x85, 0x11, 0xb1, 0x02],
            ..Node::default()
        };
        assert!(!is_preferred_wired(&dongle));
        assert!(is_preferred_wired(&wired_k7));
    }

    #[test]
    fn empty_descriptor_is_not_classified_as_g3() {
        let unknown = Node {
            dev: "new".into(),
            vid: 0x3837,
            pid: 0x4016,
            name: "MCHOSE L7 Ultra+".into(),
            ..Node::default()
        };
        assert!(decisive_family(&unknown).is_none());
        assert_eq!(
            probe_order(&unknown),
            vec![Family::L7, Family::V3, Family::G3]
        );
    }

    /// Windows error 32 is a sharing violation, not EPIPE. On Linux the same
    /// number is EPIPE and Rust reports it as BrokenPipe, which `refused`
    /// correctly treats as unsupported.
    #[cfg(windows)]
    #[test]
    fn sharing_violation_is_not_an_unsupported_mouse() {
        let g3 = node("busy");
        let error = refused(&g3, io::Error::from_raw_os_error(32));
        assert_ne!(error.kind(), io::ErrorKind::Unsupported);
    }
}
