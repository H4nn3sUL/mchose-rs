//! Windows HID access through hidapi's `windows-native` backend.
//!
//! hidapi talks to the inbox HID class driver (`hid.dll`). No Zadig swap, no
//! extra DLL next to the exe. Windows splits each top-level collection into
//! its own device handle, so a mouse shows up several times: the boot mouse
//! collection (usage page 0x01 / usage 0x02), the vendor config collection
//! (0xFF01) and, on L7, a sibling transport collection (0xFF0B). Config
//! traffic goes only to 0xFF01. Opening 0xFF0B is the G3-dongle style conflict:
//! the handle answers, then every feature report stalls.
//!
//! Report descriptors are read with `IOCTL_HID_GET_REPORT_DESCRIPTOR` so the
//! parsers in `hidraw` still decide L7 / G3 / V3. hidapi's own enumeration
//! only exposes the usage page of the collection it opened.

use std::collections::BTreeMap;
use std::ffi::CString;
#[cfg(windows)]
use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::hidraw::Node;

const VENDORS: [u16; 2] = [0x3837, 0x5253];
const PAGE_CONFIG: u16 = 0xFF01;
const PAGE_DOCK: u16 = 0xFF00;
const PAGE_SIBLING: u16 = 0xFF0B;
const DOCK_PID: u16 = 0x1012;

/// A device hidapi enumerated, before we throw away the collections we must
/// not open.
#[derive(Clone, Debug)]
struct Listed {
    path: String,
    vid: u16,
    pid: u16,
    name: String,
    serial: String,
    usage_page: u16,
    usage: u16,
    interface: i32,
}

pub struct HidRaw {
    device: hidapi::HidDevice,
    #[allow(dead_code)]
    pub path: PathBuf,
}

impl HidRaw {
    pub fn open(path: &Path) -> io::Result<Self> {
        let path_str = path.to_str().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "HID path is not valid Unicode")
        })?;
        let c_path = CString::new(path_str).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "HID path contains an interior nul")
        })?;
        with_api(|api| {
            let device = api.open_path(&c_path).map_err(to_io)?;
            Ok(HidRaw {
                device,
                path: path.to_path_buf(),
            })
        })
    }

    /// Interrupt OUT. `payload[0]` is the report ID (0 when the collection
    /// declares none).
    ///
    /// Windows hidapi, like Linux hidraw, does not transmit a leading 0x00:
    /// `WriteFile` is called on `payload[1..]`. The returned count is therefore
    /// one shorter than the buffer the protocol modules pass. The bytes on the
    /// wire are the same as on Linux, so a short count here is success, not a
    /// truncated write.
    pub fn write_report(&self, payload: &[u8]) -> io::Result<()> {
        if payload.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty HID report"));
        }
        let n = self.device.write(payload).map_err(to_io)?;
        // hidapi's Windows backend returns 0 when WriteFile completes inline.
        // That is a full write, not a truncated one. A non-zero short count is
        // still a failure. Linux hidraw never reports success with a zero count.
        let inline = cfg!(windows) && n == 0;
        let stripped = payload[0] == 0 && n + 1 == payload.len();
        if n != payload.len() && !stripped && !inline {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                format!("short write: {n} of {} bytes", payload.len()),
            ));
        }
        Ok(())
    }

    /// Interrupt IN. A zero-byte read is a timeout: hidapi returns 0 when the
    /// wait expires, and the G3 drain loop treats any `Ok` as a real frame.
    pub fn read_report(&self, timeout: Duration) -> io::Result<Vec<u8>> {
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let mut buf = vec![0u8; 256];
        let n = self.device.read_timeout(&mut buf, ms).map_err(to_io)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no input report"));
        }
        buf.truncate(n);
        Ok(buf)
    }

    /// SET_REPORT(Feature). `buf[0]` is the report ID.
    pub fn set_feature(&self, buf: &[u8]) -> io::Result<()> {
        self.device.send_feature_report(buf).map_err(to_io)
    }

    /// GET_REPORT(Feature). `buf[0]` is the report ID on the way in.
    pub fn get_feature(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.device.get_feature_report(buf).map_err(to_io)
    }
}

/// Config collections only: one node per USB interface, never the boot mouse
/// and never usage page 0xFF0B.
pub fn enumerate() -> io::Result<Vec<Node>> {
    let listed = list_vendor_devices()?;
    let mut nodes = Vec::new();
    for device in select_config(listed) {
        nodes.push(to_node(device));
    }
    nodes.sort_by(|a, b| {
        (a.vid, a.pid, a.interface, a.dev.to_string_lossy().into_owned()).cmp(&(
            b.vid,
            b.pid,
            b.interface,
            b.dev.to_string_lossy().into_owned(),
        ))
    });
    Ok(nodes)
}

/// Every vendor interface, including the ones `enumerate` refuses to open.
/// `mchose devices --debug` prints this so a new model can be identified
/// before it is added to a protocol table.
pub fn enumerate_all() -> io::Result<Vec<Node>> {
    let mut nodes: Vec<Node> = list_vendor_devices()?.into_iter().map(to_node).collect();
    nodes.sort_by(|a, b| {
        (a.vid, a.pid, a.interface, a.usage_page, a.usage).cmp(&(
            b.vid,
            b.pid,
            b.interface,
            b.usage_page,
            b.usage,
        ))
    });
    Ok(nodes)
}

fn to_node(device: Listed) -> Node {
    let descriptor = read_report_descriptor(&device.path);
    Node {
        dev: PathBuf::from(&device.path),
        vid: device.vid,
        pid: device.pid,
        name: device.name,
        descriptor,
        usage_page: device.usage_page,
        usage: device.usage,
        interface: device.interface,
    }
}

fn list_vendor_devices() -> io::Result<Vec<Listed>> {
    with_api(|api| {
        let mut out = Vec::new();
        for info in api.device_list() {
            let vid = info.vendor_id();
            if !VENDORS.contains(&vid) {
                continue;
            }
            let path = info.path().to_string_lossy().into_owned();
            let manufacturer = info.manufacturer_string().unwrap_or("").trim();
            let product = info.product_string().unwrap_or("").trim();
            let name = match (manufacturer.is_empty(), product.is_empty()) {
                (false, false) => format!("{manufacturer} {product}"),
                (true, false) => product.to_string(),
                (false, true) => manufacturer.to_string(),
                (true, true) => format!("MCHOSE {vid:04x}:{:04x}", info.product_id()),
            };
            out.push(Listed {
                path,
                vid,
                pid: info.product_id(),
                name,
                serial: info.serial_number().unwrap_or("").to_string(),
                usage_page: info.usage_page(),
                usage: info.usage(),
                interface: info.interface_number(),
            });
        }
        Ok(out)
    })
}

/// Lower is a better config handle. 255 means "do not open".
fn rank(device: &Listed) -> u8 {
    if device.vid == 0x3837 && device.pid == DOCK_PID && device.usage_page == PAGE_DOCK {
        return 0;
    }
    // The cursor stream. Opening it fights the OS mouse driver.
    if device.usage_page == 0x01 && (device.usage == 0x02 || device.usage == 0x06) {
        return 255;
    }
    if device.usage_page == PAGE_CONFIG {
        return 1;
    }
    // Sibling of 0xFF01 on L7. Feature reports to this handle stall.
    if device.usage_page == PAGE_SIBLING {
        return 255;
    }
    if device.usage_page >= 0xFF00 {
        return 2;
    }
    255
}

fn select_config(list: Vec<Listed>) -> Vec<Listed> {
    let mut best: BTreeMap<(u16, u16, String, i32), Listed> = BTreeMap::new();
    for device in list {
        let score = rank(&device);
        if score == 255 {
            continue;
        }
        let key = (device.vid, device.pid, device.serial.clone(), device.interface);
        match best.get(&key) {
            Some(existing) if rank(existing) <= score => {}
            _ => {
                best.insert(key, device);
            }
        }
    }
    best.into_values().collect()
}

fn with_api<T>(f: impl FnOnce(&mut hidapi::HidApi) -> io::Result<T>) -> io::Result<T> {
    static API: OnceLock<Mutex<hidapi::HidApi>> = OnceLock::new();
    if API.get().is_none() {
        let created = hidapi::HidApi::new().map(Mutex::new).map_err(to_io)?;
        // Another thread may have won the race. Dropping the loser is fine.
        let _ = API.set(created);
    }
    let mutex = API.get().expect("HID API initialized above");
    let mut api = mutex
        .lock()
        .map_err(|_| io::Error::other("HID API lock poisoned"))?;
    // Hot-plug: a mouse connected after process start must show up.
    let _ = api.refresh_devices();
    f(&mut api)
}

/// A stalled feature report. On Windows that is ERROR_INVALID_FUNCTION (1) or
/// ERROR_GEN_FAILURE (31). 32 is ERROR_SHARING_VIOLATION there and must not be
/// treated as EPIPE. On Linux and macOS, 32 is EPIPE.
fn is_stall_code(code: Option<i32>) -> bool {
    #[cfg(windows)]
    {
        matches!(code, Some(1) | Some(31))
    }
    #[cfg(not(windows))]
    {
        matches!(code, Some(32))
    }
}

fn is_stall_text(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("not functioning")
        || message.contains("incorrect function")
        || message.contains("invalid function")
        || message.contains("broken pipe")
        || message.contains("epipe")
}

fn to_io(err: hidapi::HidError) -> io::Error {
    match err {
        hidapi::HidError::IoError { error } => classify(error),
        other => classify(io::Error::other(other.to_string())),
    }
}

fn classify(error: io::Error) -> io::Error {
    if is_stall_code(error.raw_os_error()) || is_stall_text(&error.to_string()) {
        return io::Error::new(io::ErrorKind::BrokenPipe, error.to_string());
    }
    let denied = {
        #[cfg(windows)]
        {
            error.raw_os_error() == Some(5)
        }
        #[cfg(not(windows))]
        {
            error.raw_os_error() == Some(13)
        }
    };
    if denied {
        return io::Error::new(io::ErrorKind::PermissionDenied, error.to_string());
    }
    error
}

#[cfg(windows)]
fn read_report_descriptor(path: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut buf = vec![0u8; 4096];
        let mut got = 0u32;
        let ok = DeviceIoControl(
            handle,
            IOCTL_HID_GET_REPORT_DESCRIPTOR,
            std::ptr::null_mut(),
            0,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut got,
            std::ptr::null_mut(),
        );
        CloseHandle(handle);
        if ok == 0 || got == 0 || got as usize > buf.len() {
            return Vec::new();
        }
        buf.truncate(got as usize);
        buf
    }
}

#[cfg(not(windows))]
fn read_report_descriptor(path: &str) -> Vec<u8> {
    #[cfg(target_os = "linux")]
    {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if name.is_empty() {
            return Vec::new();
        }
        let sys = format!("/sys/class/hidraw/{name}/device/report_descriptor");
        return std::fs::read(sys).unwrap_or_default();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        Vec::new()
    }
}

#[cfg(windows)]
type HANDLE = *mut c_void;

#[cfg(windows)]
const GENERIC_READ: u32 = 0x8000_0000;
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x1;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 0x2;
#[cfg(windows)]
const OPEN_EXISTING: u32 = 3;
#[cfg(windows)]
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
/// `CTL_CODE(FILE_DEVICE_KEYBOARD, 1, METHOD_NEITHER, FILE_ANY_ACCESS)`.
/// Function 1 is the raw report descriptor. Function 100 (0x000B0193) is the
/// collection descriptor and cannot classify L7 / G3 / V3.
#[cfg(windows)]
const IOCTL_HID_GET_REPORT_DESCRIPTOR: u32 = 0x000B_0007;
#[cfg(windows)]
const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: HANDLE,
    ) -> HANDLE;
    fn DeviceIoControl(
        device: HANDLE,
        code: u32,
        in_buf: *mut c_void,
        in_len: u32,
        out_buf: *mut c_void,
        out_len: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(handle: HANDLE) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(path: &str, pid: u16, page: u16, usage: u16, interface: i32) -> Listed {
        Listed {
            path: path.into(),
            vid: 0x3837,
            pid,
            name: path.into(),
            serial: "same".into(),
            usage_page: page,
            usage,
            interface,
        }
    }

    #[test]
    fn config_collection_wins_over_sibling_and_mouse() {
        let selected = select_config(vec![
            listed("mouse", 0x4016, 0x01, 0x02, 0),
            listed("sibling", 0x4016, 0xFF0B, 0x01, 1),
            listed("config", 0x4016, 0xFF01, 0x01, 1),
        ]);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].path, "config");
    }

    #[test]
    fn wired_and_dongle_stay_separate() {
        let mut wired = listed("wired", 0x4150, 0xFF01, 0x01, 1);
        wired.serial = "cable".into();
        let dongle = listed("dongle", 0x1020, 0xFF01, 0x01, 1);
        let selected = select_config(vec![wired, dongle]);
        let mut pids: Vec<u16> = selected.iter().map(|d| d.pid).collect();
        pids.sort_unstable();
        assert_eq!(pids, vec![0x1020, 0x4150]);
    }

    #[test]
    fn dock_keeps_ff00_and_drops_the_boot_page() {
        let selected = select_config(vec![
            listed("boot", 0x1012, 0x01, 0x02, 0),
            listed("dock", 0x1012, 0xFF00, 0x01, 1),
        ]);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].path, "dock");
    }

    #[test]
    fn sibling_alone_is_not_opened() {
        assert!(select_config(vec![listed("only-ff0b", 0x4016, 0xFF0B, 0x01, 1)]).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn stall_codes_are_not_sharing_violation() {
        assert!(is_stall_code(Some(1)));
        assert!(is_stall_code(Some(31)));
        assert!(!is_stall_code(Some(32)));
        assert!(is_stall_text(
            "A device attached to the system is not functioning."
        ));
    }
}
