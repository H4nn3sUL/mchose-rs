//! Tray, file dialogs, clipboard and the single-instance lock.
//! The window itself is winit. This file only talks to the OS around it.

use std::path::PathBuf;

pub enum TrayEvent {
    Show,
    Quit,
    Profile(u8),
    Stage(u8),
}

pub struct Tray {
    #[cfg(windows)]
    hwnd: *mut core::ffi::c_void,
    #[cfg(windows)]
    added: bool,
    profiles: Vec<String>,
    stages: u8,
    battery: String,
}

impl Tray {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            hwnd: std::ptr::null_mut(),
            #[cfg(windows)]
            added: false,
            profiles: Vec::new(),
            stages: 0,
            battery: String::new(),
        }
    }

    pub fn ensure(&mut self) {
        #[cfg(windows)]
        if self.hwnd.is_null() {
            self.hwnd = win::create_tray_window();
            if !self.hwnd.is_null() {
                win::add_icon(self.hwnd);
                self.added = true;
            }
        }
    }

    pub fn set_state(&mut self, profiles: Vec<String>, stages: u8, battery: &str) {
        self.profiles = profiles;
        self.stages = stages;
        if battery != self.battery {
            self.battery = battery.to_string();
            self.tip(&self.battery.clone());
        }
    }

    pub fn tip(&self, text: &str) {
        #[cfg(windows)]
        if self.added {
            win::modify_tip(self.hwnd, text);
        }
        #[cfg(not(windows))]
        let _ = text;
    }

    pub fn balloon(&self, title: &str, body: &str) {
        #[cfg(windows)]
        if self.added {
            win::balloon(self.hwnd, title, body);
        }
        #[cfg(not(windows))]
        {
            let _ = (title, body);
        }
    }

    pub fn poll(&mut self) -> Vec<TrayEvent> {
        #[cfg(windows)]
        {
            if self.hwnd.is_null() {
                return Vec::new();
            }
            win::poll(self.hwnd, &self.profiles, self.stages)
        }
        #[cfg(not(windows))]
        {
            if take_show_request() {
                vec![TrayEvent::Show]
            } else {
                Vec::new()
            }
        }
    }

    pub fn remove(&mut self) {
        #[cfg(windows)]
        if self.added {
            win::remove_icon(self.hwnd);
            self.added = false;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

pub fn open_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        win::file_dialog(false, "mchose.json")
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn save_file(name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        win::file_dialog(true, name)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
}

pub fn copy_text(text: &str) -> bool {
    #[cfg(windows)]
    {
        win::copy_text(text)
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        false
    }
}

pub struct Instance {
    path: PathBuf,
    #[cfg(windows)]
    mutex: *mut core::ffi::c_void,
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        #[cfg(windows)]
        unsafe {
            if !self.mutex.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.mutex);
            }
        }
    }
}

/// Returns Ok if we own the instance. Err(true) if another copy is running and
/// was asked to show itself.
pub fn claim() -> Result<Instance, bool> {
    let dir = mchose::app_dir();
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(windows)]
    {
        if win::mutex_taken() {
            win::poke();
            let _ = std::fs::write(dir.join("show.req"), "1");
            return Err(true);
        }
    }
    let path = dir.join("instance.pid");
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(pid) = text.trim().parse::<u32>() {
            if pid != std::process::id() && alive(pid) {
                let _ = std::fs::write(dir.join("show.req"), "1");
                #[cfg(windows)]
                win::poke();
                return Err(true);
            }
        }
    }
    let _ = std::fs::write(&path, std::process::id().to_string());
    Ok(Instance {
        path,
        #[cfg(windows)]
        mutex: win::mutex_handle(),
    })
}

pub fn poke_running() -> bool {
    let dir = mchose::app_dir();
    let path = dir.join("instance.pid");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(pid) = text.trim().parse::<u32>() else {
        return false;
    };
    if pid == std::process::id() || !alive(pid) {
        return false;
    }
    let _ = std::fs::write(dir.join("show.req"), "1");
    #[cfg(windows)]
    win::poke();
    true
}

pub fn take_show_request() -> bool {
    let path = mchose::app_dir().join("show.req");
    if path.exists() {
        let _ = std::fs::remove_file(path);
        true
    } else {
        false
    }
}

fn alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        win::pid_alive(pid)
    }
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
        false
    }
}

#[cfg(windows)]
mod win {
    use super::TrayEvent;
    use std::path::PathBuf;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    const CF_UNICODETEXT: u32 = 13;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::System::Threading::{CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CLASS: &str = "mchose-rs-tray\0";
    const SHOW_MSG: u32 = WM_APP + 2;
    const TRAY_MSG: u32 = WM_APP + 1;
    static mut CLASS_ATOM: u16 = 0;
    static mut MUTEX: *mut c_void = std::ptr::null_mut();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn mutex_taken() -> bool {
        unsafe {
            let name = wide("Local\\mchose-rs");
            let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
            if h.is_null() {
                return false;
            }
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            if taken {
                CloseHandle(h);
            } else {
                MUTEX = h;
            }
            taken
        }
    }

    pub fn mutex_handle() -> *mut c_void {
        unsafe { MUTEX }
    }

    pub fn pid_alive(pid: u32) -> bool {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return false;
            }
            CloseHandle(h);
            true
        }
    }

    pub fn poke() {
        unsafe {
            let class = wide(CLASS.trim_end_matches('\0'));
            let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, SHOW_MSG, 0, 0);
            }
        }
    }

    pub fn create_tray_window() -> *mut c_void {
        unsafe {
            let class = wide(CLASS.trim_end_matches('\0'));
            if CLASS_ATOM == 0 {
                let mut wc: WNDCLASSW = std::mem::zeroed();
                wc.lpfnWndProc = Some(tray_proc);
                wc.hInstance = GetModuleHandleW(std::ptr::null());
                wc.lpszClassName = class.as_ptr();
                wc.hbrBackground = CreateSolidBrush(0);
                CLASS_ATOM = RegisterClassW(&wc);
            }
            CreateWindowExW(
                0,
                class.as_ptr(),
                wide("mchose").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        }
    }

    unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(hwnd, msg, w, l)
    }

    pub fn add_icon(hwnd: *mut c_void) {
        unsafe {
            let mut nid = icon_data(hwnd, "mchose");
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = TRAY_MSG;
            nid.hIcon = LoadIconW(GetModuleHandleW(std::ptr::null()), 1 as *const u16);
            if nid.hIcon.is_null() {
                nid.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            }
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    pub fn modify_tip(hwnd: *mut c_void, tip: &str) {
        unsafe {
            let mut nid = icon_data(hwnd, tip);
            nid.uFlags = NIF_TIP;
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn balloon(hwnd: *mut c_void, title: &str, body: &str) {
        unsafe {
            let mut nid = icon_data(hwnd, "mchose");
            nid.uFlags = NIF_INFO;
            copy_tip(&mut nid.szInfoTitle, title);
            copy_tip(&mut nid.szInfo, body);
            nid.dwInfoFlags = NIIF_INFO;
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn remove_icon(hwnd: *mut c_void) {
        unsafe {
            let nid = icon_data(hwnd, "");
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn icon_data(hwnd: *mut c_void, tip: &str) -> NOTIFYICONDATAW {
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            copy_tip(&mut nid.szTip, tip);
            nid
        }
    }

    fn copy_tip(dst: &mut [u16], text: &str) {
        for (i, u) in text.encode_utf16().take(dst.len().saturating_sub(1)).enumerate() {
            dst[i] = u;
        }
    }

    pub fn poll(hwnd: *mut c_void, profiles: &[String], stages: u8) -> Vec<TrayEvent> {
        unsafe {
            let mut out = Vec::new();
            let mut msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                if msg.message == SHOW_MSG {
                    out.push(TrayEvent::Show);
                } else if msg.message == TRAY_MSG {
                    let ev = (msg.lParam & 0xffff) as u32;
                    if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                        out.push(TrayEvent::Show);
                    } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                        if let Some(id) = popup(hwnd, profiles, stages) {
                            out.push(id);
                        }
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if super::take_show_request() {
                out.push(TrayEvent::Show);
            }
            out
        }
    }

    unsafe fn popup(hwnd: *mut c_void, profiles: &[String], stages: u8) -> Option<TrayEvent> {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        let show = wide(&super::super::i18n::tr("Show"));
        let quit = wide(&super::super::i18n::tr("Quit"));
        AppendMenuW(menu, MF_STRING, 1, show.as_ptr());
        if stages > 0 {
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            for i in 0..stages {
                let label = wide(&format!("DPI {}", i + 1));
                AppendMenuW(menu, MF_STRING, 100 + i as usize, label.as_ptr());
            }
        }
        if !profiles.is_empty() {
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            for (i, name) in profiles.iter().take(8).enumerate() {
                let label = wide(name);
                AppendMenuW(menu, MF_STRING, 200 + i, label.as_ptr());
            }
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, 2, quit.as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        match id {
            1 => Some(TrayEvent::Show),
            2 => Some(TrayEvent::Quit),
            n if (100..108).contains(&n) => Some(TrayEvent::Stage((n - 100) as u8)),
            n if (200..208).contains(&n) => Some(TrayEvent::Profile((n - 200) as u8)),
            _ => None,
        }
    }

    pub fn file_dialog(save: bool, name: &str) -> Option<PathBuf> {
        unsafe {
            let mut buf = [0u16; 520];
            for (i, u) in name.encode_utf16().take(200).enumerate() {
                buf[i] = u;
            }
            let filter = wide("JSON and backup\0*.json;*.bin\0All\0*.*\0\0");
            let title = wide("mchose");
            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.lpstrFilter = filter.as_ptr();
            ofn.lpstrFile = buf.as_mut_ptr();
            ofn.nMaxFile = buf.len() as u32;
            ofn.lpstrTitle = title.as_ptr();
            ofn.Flags = OFN_PATHMUSTEXIST | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST };
            let ok = if save { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) };
            if ok == 0 {
                return None;
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
        }
    }

    pub fn copy_text(text: &str) -> bool {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            EmptyClipboard();
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = wide.len() * 2;
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if h.is_null() {
                CloseClipboard();
                return false;
            }
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                GlobalUnlock(h);
                SetClipboardData(CF_UNICODETEXT, h);
            }
            CloseClipboard();
            true
        }
    }
}
