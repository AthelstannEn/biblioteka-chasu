//! Дрібні обгортки над Windows API.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Стінний годинник, UTC мс.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Монотонний годинник, що НЕ йде під час сну (QueryUnbiasedInterruptTime), мс.
pub fn mono_ms() -> i64 {
    let mut t: u64 = 0;
    unsafe {
        let _ = QueryUnbiasedInterruptTime(&mut t);
    }
    (t / 10_000) as i64
}

/// Поточний зсув часового поясу в хвилинах (місцевий = UTC + зсув).
/// GetTimeZoneInformation щоразу читає актуальні налаштування системи.
pub fn tz_offset_min() -> i32 {
    let mut tzi = TIME_ZONE_INFORMATION::default();
    let id = unsafe { GetTimeZoneInformation(&mut tzi) };
    let mut bias = tzi.Bias;
    match id {
        1 => bias += tzi.StandardBias,
        2 => bias += tzi.DaylightBias,
        _ => {}
    }
    -bias
}

/// UTC-мітка останнього введення (GetLastInputInfo).
pub fn last_input_ms(now: i64) -> i64 {
    let mut lii = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut lii).as_bool() {
            return now;
        }
        let idle = GetTickCount().wrapping_sub(lii.dwTime) as i64;
        now - idle
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Іменований м'ютекс: друга копія збирача не запуститься.
pub struct SingleInstance(#[allow(dead_code)] HANDLE);

pub fn single_instance(name: &str) -> Option<SingleInstance> {
    let w = wide(name);
    unsafe {
        let h = CreateMutexW(None, true, PCWSTR(w.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return None;
        }
        Some(SingleInstance(h))
    }
}

/// Світла панель завдань (Параметри → Персоналізація → Кольори → «Режим Windows»).
pub fn light_taskbar() -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut v: u32 = 0;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        ) == ERROR_SUCCESS
            && v == 1
    }
}

pub fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

/// Економія заряду (Battery saver / Energy saver) увімкнена.
pub fn power_saving() -> bool {
    let mut st = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut st).is_ok() && st.SystemStatusFlag == 1 }
}

/// «Ефекти анімації» Windows (Параметри → Спеціальні можливості → Візуальні ефекти).
pub fn animation_effects() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut on = windows::Win32::Foundation::BOOL(1);
    unsafe {
        let ok = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut _ as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        ok.is_err() || on.as_bool()
    }
}
