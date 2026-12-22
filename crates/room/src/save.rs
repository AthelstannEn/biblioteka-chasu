//! Стандартне вікно Windows «Зберегти як» (IFileSaveDialog) для експорту CSV.
//! Без плагіна Tauri: файл вибирає людина, програма пише лише туди.

use std::path::PathBuf;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM, FOS_NOREADONLYRETURN, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
};

/// Запитати шлях для збереження. None — людина скасувала. `owner` — HWND вікна кімнати.
/// Діалог COM потребує STA, тож він працює у власному потоці.
pub fn ask_csv_path(owner: isize, default_name: String) -> Result<Option<PathBuf>, String> {
    std::thread::spawn(move || unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let r = (|| -> windows::core::Result<Option<PathBuf>> {
            let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            dlg.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Таблиця CSV"), pszSpec: w!("*.csv") }])?;
            dlg.SetDefaultExtension(w!("csv"))?;
            dlg.SetFileName(&HSTRING::from(default_name.as_str()))?;
            dlg.SetTitle(w!("Експорт записів у CSV"))?;
            dlg.SetOptions(dlg.GetOptions()? | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_NOREADONLYRETURN)?;
            if let Err(e) = dlg.Show(HWND(owner as *mut _)) {
                if e.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(None);
                }
                return Err(e);
            }
            let item = dlg.GetResult()?;
            let p = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = p.to_string().map(PathBuf::from).ok();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(path)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        r.map_err(|e| format!("Вікно збереження: {e}"))
    })
    .join()
    .map_err(|_| "Вікно збереження аварійно закрилося".to_string())?
}
