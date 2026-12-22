//! Процес і заголовок вікна.

use std::collections::HashMap;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowTextW, GetWindowThreadProcessId};

const MAX_TITLE: usize = 300;
const CACHE_TTL_MS: i64 = 10 * 60_000;

pub struct WindowInfo {
    /// PID власника вікна (для підписки на зміну заголовка).
    pub owner_pid: u32,
    /// Справжній процес (для UWP — процес усередині ApplicationFrameHost).
    pub exe: String,
    pub title: Option<String>,
}

#[derive(Default)]
pub struct ProcCache {
    map: HashMap<u32, (String, i64)>,
}

impl ProcCache {
    pub fn exe(&mut self, pid: u32, now: i64) -> String {
        if let Some((exe, at)) = self.map.get(&pid) {
            if now - at < CACHE_TTL_MS {
                return exe.clone();
            }
        }
        let exe = query_exe(pid).unwrap_or_else(|| "unknown".to_string());
        if self.map.len() > 256 {
            self.map.clear();
        }
        self.map.insert(pid, (exe.clone(), now));
        exe
    }
}

fn query_exe(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Some(path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string())
    }
}

pub fn window_title(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if n <= 0 {
        return None;
    }
    let mut s = String::from_utf16_lossy(&buf[..n as usize]);
    if s.chars().count() > MAX_TITLE {
        s = s.chars().take(MAX_TITLE).collect();
    }
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

struct ChildSearch {
    frame_pid: u32,
    found: u32,
}

unsafe extern "system" fn enum_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let st = &mut *(lparam.0 as *mut ChildSearch);
    let pid = window_pid(hwnd);
    if pid != 0 && pid != st.frame_pid {
        st.found = pid;
        return BOOL(0);
    }
    BOOL(1)
}

pub fn window_info(hwnd: HWND, cache: &mut ProcCache, now: i64) -> Option<WindowInfo> {
    if hwnd.0.is_null() {
        return None;
    }
    let owner_pid = window_pid(hwnd);
    if owner_pid == 0 {
        return None;
    }
    let mut exe = cache.exe(owner_pid, now);
    if exe.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        // UWP-програма: справжній процес живе в дочірньому вікні.
        let mut st = ChildSearch { frame_pid: owner_pid, found: 0 };
        unsafe {
            let _ = EnumChildWindows(hwnd, Some(enum_child), LPARAM(&mut st as *mut _ as isize));
        }
        if st.found != 0 {
            exe = cache.exe(st.found, now);
        }
    }
    Some(WindowInfo { owner_pid, exe, title: window_title(hwnd) })
}
