use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, HANDLE,
    HWND, LPARAM,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, REG_SZ,
};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, QueryFullProcessImageNameW, ReleaseMutex, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
    ShowWindow, SW_RESTORE, SW_SHOW,
};

static ACTIVE_INSTANCE_HANDLES: Mutex<Vec<Arc<AtomicIsize>>> = Mutex::new(Vec::new());

pub struct SingleInstanceGuard {
    handle: Arc<AtomicIsize>,
}

fn close_mutex_handle(raw: isize) {
    if raw != 0 {
        let handle = HANDLE(raw as *mut std::ffi::c_void);
        unsafe {
            let _ = ReleaseMutex(handle);
            let _ = CloseHandle(handle);
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let raw = self.handle.swap(0, Ordering::AcqRel);
        close_mutex_handle(raw);
        match ACTIVE_INSTANCE_HANDLES.lock() {
            Ok(mut list) => list.retain(|entry| !Arc::ptr_eq(entry, &self.handle)),
            Err(poisoned) => poisoned
                .into_inner()
                .retain(|entry| !Arc::ptr_eq(entry, &self.handle)),
        }
    }
}

pub fn release_single_instance() {
    let handles = match ACTIVE_INSTANCE_HANDLES.lock() {
        Ok(mut list) => std::mem::take(&mut *list),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for handle in handles {
        let raw = handle.swap(0, Ordering::AcqRel);
        close_mutex_handle(raw);
    }
}

unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

pub fn acquire_single_instance(name: &str) -> (bool, Option<SingleInstanceGuard>) {
    let name_wide: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(Some(0))
        .collect();

    unsafe {
        let res = CreateMutexW(None, true, PCWSTR(name_wide.as_ptr()));
        let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;

        match res {
            Ok(handle) => {
                if already_exists {
                    let _ = CloseHandle(handle);
                    (false, None)
                } else {
                    let shared = Arc::new(AtomicIsize::new(handle.0 as isize));
                    match ACTIVE_INSTANCE_HANDLES.lock() {
                        Ok(mut list) => list.push(Arc::clone(&shared)),
                        Err(poisoned) => poisoned.into_inner().push(Arc::clone(&shared)),
                    }
                    (true, Some(SingleInstanceGuard { handle: shared }))
                }
            }
            Err(_) => (false, None),
        }
    }
}

// Keep Result<(), ()> return type for compatibility with src/ui/settings_window.rs callers.
#[allow(clippy::result_unit_err)]
pub fn set_autostart(enable: bool) -> Result<(), ()> {
    let subkey: Vec<u16> =
        std::ffi::OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .encode_wide()
            .chain(Some(0))
            .collect();
    let app_name: Vec<u16> = std::ffi::OsStr::new("BatteryDock")
        .encode_wide()
        .chain(Some(0))
        .collect();

    unsafe {
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut hkey).is_ok() {
            if enable {
                if let Ok(exe_path) = std::env::current_exe() {
                    let path_str = format!("\"{}\"", exe_path.to_string_lossy());
                    let path_wide: Vec<u16> = std::ffi::OsStr::new(&path_str)
                        .encode_wide()
                        .chain(Some(0))
                        .collect();
                    let _ = RegSetValueExW(
                        hkey,
                        PCWSTR(app_name.as_ptr()),
                        0,
                        REG_SZ,
                        Some(std::slice::from_raw_parts(
                            path_wide.as_ptr() as *const u8,
                            path_wide.len() * 2,
                        )),
                    );
                }
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(app_name.as_ptr()));
            }
            let _ = RegCloseKey(hkey);
        }
    }
    Ok(())
}

pub fn is_autostart_enabled() -> bool {
    let subkey: Vec<u16> =
        std::ffi::OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .encode_wide()
            .chain(Some(0))
            .collect();
    let app_name: Vec<u16> = std::ffi::OsStr::new("BatteryDock")
        .encode_wide()
        .chain(Some(0))
        .collect();

    unsafe {
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
        {
            let mut val_type = REG_SZ;
            let mut data_len = 0u32;
            let query_res = RegQueryValueExW(
                hkey,
                PCWSTR(app_name.as_ptr()),
                None,
                Some(&mut val_type),
                None,
                Some(&mut data_len),
            );
            let _ = RegCloseKey(hkey);
            query_res.is_ok() && data_len > 0
        } else {
            false
        }
    }
}

pub fn open_settings_window() {
    open_settings_with_params("--settings");
}

pub fn open_settings_and_check_updates() {
    open_settings_with_params("--settings --check-updates");
}

fn image_path_matches_current_exe(candidate: &str, current_exe: &Path) -> bool {
    if candidate.is_empty() {
        return false;
    }
    let current_str = current_exe.to_string_lossy();
    if candidate.eq_ignore_ascii_case(current_str.as_ref()) {
        return true;
    }
    let candidate_name = Path::new(candidate).file_name();
    let current_name = current_exe.file_name();
    match (candidate_name, current_name) {
        (Some(cand), Some(curr)) => cand.to_string_lossy().eq_ignore_ascii_case(&curr.to_string_lossy()),
        _ => false,
    }
}

fn process_matches_current_exe(pid: u32, current_exe: &Path) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    unsafe {
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = vec![0u16; 512];
        let matched = loop {
            let mut len = buf.len() as u32;
            match QueryFullProcessImageNameW(
                proc_handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            ) {
                Ok(()) => {
                    let path = String::from_utf16_lossy(&buf[..len as usize]);
                    break image_path_matches_current_exe(&path, current_exe);
                }
                Err(err) if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() && buf.len() < 32768 => {
                    buf.resize(buf.len() * 2, 0);
                }
                Err(_) => break false,
            }
        };
        let _ = CloseHandle(proc_handle);
        matched
    }
}

struct WindowSearchContext<'a> {
    target_title: &'a [u16],
    current_exe: &'a Path,
    found: Option<HWND>,
}

unsafe extern "system" fn enum_settings_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut WindowSearchContext<'_>);
    if !IsWindow(hwnd).as_bool() {
        return BOOL(1);
    }

    let mut title_buf = [0u16; 32];
    let len = GetWindowTextW(hwnd, &mut title_buf);
    if len <= 0 || &title_buf[..len as usize] != ctx.target_title {
        return BOOL(1);
    }

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if process_matches_current_exe(pid, ctx.current_exe) {
        ctx.found = Some(hwnd);
        return BOOL(0);
    }

    BOOL(1)
}

pub fn find_own_settings_window() -> Option<HWND> {
    let current_exe = std::env::current_exe().ok()?;
    let target_title: Vec<u16> = "BatteryDock".encode_utf16().collect();
    let mut ctx = WindowSearchContext {
        target_title: &target_title,
        current_exe: &current_exe,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_settings_window_proc),
            LPARAM(&mut ctx as *mut _ as isize),
        );
    }
    ctx.found
}

fn open_settings_with_params(params: &str) {
    unsafe {
        if let Some(existing) = find_own_settings_window() {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return;
        }

        if let Ok(exe) = std::env::current_exe() {
            let exe_str = exe.to_string_lossy().to_string();
            let exe_hstring = windows::core::HSTRING::from(exe_str);
            let open_hstring = windows::core::HSTRING::from("open");
            let param_hstring = windows::core::HSTRING::from(params);
            let _ = windows::Win32::UI::Shell::ShellExecuteW(
                HWND(std::ptr::null_mut()),
                PCWSTR(open_hstring.as_ptr()),
                PCWSTR(exe_hstring.as_ptr()),
                PCWSTR(param_hstring.as_ptr()),
                PCWSTR(std::ptr::null()),
                SW_SHOW,
            );
        }
    }
}

pub fn restart_app() {
    release_single_instance();
    if let Ok(exe) = std::env::current_exe() {
        let exe_str = exe.to_string_lossy().to_string();
        let exe_hstring = windows::core::HSTRING::from(exe_str);
        let open_hstring = windows::core::HSTRING::from("open");
        unsafe {
            let _ = windows::Win32::UI::Shell::ShellExecuteW(
                HWND(std::ptr::null_mut()),
                PCWSTR(open_hstring.as_ptr()),
                PCWSTR(exe_hstring.as_ptr()),
                PCWSTR(std::ptr::null()),
                PCWSTR(std::ptr::null()),
                SW_SHOW,
            );
        }
    }
    std::process::exit(0);
}

/// Extracts the 64x64 RGBA pixels of the embedded application icon (`assets/icon.ico`,
/// resource ID 1 via `winres`) so `eframe` windows display the BatteryDock logo instead of
/// the default `eframe` "e" icon.
pub fn load_embedded_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, LoadImageW, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR,
    };

    unsafe {
        let hmod = GetModuleHandleW(None).ok()?;
        let hinst: windows::Win32::Foundation::HINSTANCE = hmod.into();
        // Win32 MAKEINTRESOURCEW(1) requires integer value 1, not std::ptr::dangling::<u16>() (2).
        #[allow(clippy::manual_dangling_ptr)]
        let icon_resource = PCWSTR(1usize as *const u16);
        let handle = LoadImageW(
            Some(&hinst),
            icon_resource,
            IMAGE_ICON,
            64,
            64,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        if handle.0.is_null() {
            return None;
        }
        let hicon = HICON(handle.0);

        let mut icon_info = ICONINFO::default();
        if GetIconInfo(hicon, &mut icon_info).is_err() {
            let _ = DestroyIcon(hicon);
            return None;
        }

        let res = (|| -> Option<(Vec<u8>, u32, u32)> {
            if icon_info.hbmColor.0.is_null() {
                return None;
            }
            let mut bmp = BITMAP::default();
            let got = GetObjectW(
                icon_info.hbmColor,
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut _ as *mut std::ffi::c_void),
            );
            if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
                return None;
            }
            let w = bmp.bmWidth as u32;
            let h = bmp.bmHeight as u32;

            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut rgba = vec![0u8; (w * h * 4) as usize];
            let hdc = GetDC(None);
            let lines = GetDIBits(
                hdc,
                icon_info.hbmColor,
                0,
                h,
                Some(rgba.as_mut_ptr() as *mut std::ffi::c_void),
                &mut bi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, hdc);
            if lines == 0 {
                return None;
            }

            // Convert BGRA -> RGBA
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            Some((rgba, w, h))
        })();

        if !icon_info.hbmColor.0.is_null() {
            let _ = DeleteObject(icon_info.hbmColor);
        }
        if !icon_info.hbmMask.0.is_null() {
            let _ = DeleteObject(icon_info.hbmMask);
        }
        let _ = DestroyIcon(hicon);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_image_path_matches_current_exe() {
        let current = Path::new(r"C:\Program Files\BatteryDock\BatteryDock.exe");
        assert!(image_path_matches_current_exe(
            r"C:\Program Files\BatteryDock\BatteryDock.exe",
            current
        ));
        assert!(image_path_matches_current_exe(
            r"c:\program files\batterydock\batterydock.exe",
            current
        ));
        assert!(image_path_matches_current_exe(
            r"D:\Portable\BatteryDock.exe",
            current
        ));
        assert!(!image_path_matches_current_exe(
            r"C:\Windows\explorer.exe",
            current
        ));
        assert!(!image_path_matches_current_exe(
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            current
        ));
        assert!(!image_path_matches_current_exe("", current));
    }

    #[test]
    fn test_release_single_instance_prevents_double_close() {
        let name = format!(
            "Local\\BatteryDockReleaseTest_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let (acquired, guard) = acquire_single_instance(&name);
        assert!(acquired);
        assert!(guard.is_some());

        // Second acquire while held must fail
        let (acquired2, _) = acquire_single_instance(&name);
        assert!(!acquired2);

        // Explicitly release before dropping guard (mirrors restart_app)
        release_single_instance();

        // Mutex must now be immediately acquirable again
        let (acquired3, guard3) = acquire_single_instance(&name);
        assert!(acquired3);
        assert!(guard3.is_some());

        // Dropping original guard after release must not close the new handle
        drop(guard);
        let (acquired4, _) = acquire_single_instance(&name);
        assert!(!acquired4);

        drop(guard3);
    }
}
