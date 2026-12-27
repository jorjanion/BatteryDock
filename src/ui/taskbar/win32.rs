#[cfg(not(target_os = "macos"))]
use super::geometry::RECT;
#[cfg(windows)]
use super::geometry::find_secondary_taskbar_for_monitor;
#[cfg(windows)]
use super::geometry::get_monitor_rect_and_scale;
#[cfg(not(target_os = "macos"))]
use crate::config::OverlayHotkey;
#[cfg(not(target_os = "macos"))]
use crate::i18n::Language;
#[cfg(windows)]
use std::ffi::c_void;

#[cfg(windows)]
use windows::core::{w, PCWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, WPARAM};
#[cfg(windows)]
use windows::Win32::Graphics::Dwm::{
    DwmEnableBlurBehindWindow, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND,
};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, MonitorFromRect, MonitorFromWindow, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, FindWindowW, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, IsWindow,
    IsWindowVisible, PostMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowLongW,
    SetWindowPos, ShowWindow, TrackPopupMenuEx, GWLP_HWNDPARENT, GWL_EXSTYLE, GW_HWNDPREV,
    GW_OWNER, HWND_TOPMOST, MF_GRAYED, MF_SEPARATOR, MF_STRING, SM_SWAPBUTTON, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};

/// Ensures the overlay window has `WS_EX_TOOLWINDOW | WS_EX_TOPMOST` and NOT `WS_EX_APPWINDOW`.
#[cfg(windows)]
pub fn apply_overlay_ex_style(hwnd_val: isize) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let desired =
            (ex | WS_EX_TOOLWINDOW.0 as i32 | WS_EX_TOPMOST.0 as i32) & !(WS_EX_APPWINDOW.0 as i32);
        if desired != ex {
            SetWindowLongW(hwnd, GWL_EXSTYLE, desired);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

#[cfg(windows)]
pub fn make_window_transparent(hwnd_val: isize) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        let hrgn = CreateRectRgn(0, 0, -1, -1);
        let bb = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: BOOL(1),
            hRgnBlur: hrgn,
            fTransitionOnMaximized: BOOL(0),
        };
        let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
        let _ = DeleteObject(hrgn);
    }
}

#[cfg(windows)]
unsafe fn is_dock_above_taskbar(our_hwnd: HWND, tb_hwnd: HWND) -> bool {
    let mut cur = GetWindow(tb_hwnd, GW_HWNDPREV).unwrap_or(HWND(std::ptr::null_mut()));
    let mut steps = 0usize;
    while !cur.0.is_null() && steps < 64 {
        if cur == our_hwnd {
            return true;
        }
        cur = GetWindow(cur, GW_HWNDPREV).unwrap_or(HWND(std::ptr::null_mut()));
        steps += 1;
    }
    false
}

/// Ensures `our_hwnd` maintains `HWND_TOPMOST` and sits physically ABOVE `tb_hwnd` in Z-order.
#[cfg(windows)]
pub fn ensure_window_above_taskbar(our_hwnd_val: isize, tb_hwnd_val: isize) {
    if our_hwnd_val == 0 {
        return;
    }
    unsafe {
        let our_hwnd = HWND(our_hwnd_val as *mut c_void);
        if !IsWindow(our_hwnd).as_bool() {
            return;
        }

        let tb_hwnd = HWND(tb_hwnd_val as *mut c_void);
        if !tb_hwnd.0.is_null() && IsWindow(tb_hwnd).as_bool() {
            // Setting Shell_TrayWnd as the OWNER of our dock window permanently guarantees
            // in the Windows DWM window manager that BatteryDock stays above the taskbar,
            // even when Windows Search, Start Menu, or flyouts gain foreground focus!
            let current_owner = GetWindow(our_hwnd, GW_OWNER);
            if current_owner != Ok(tb_hwnd) {
                let _ = SetWindowLongPtrW(our_hwnd, GWLP_HWNDPARENT, tb_hwnd.0 as isize);
            }
        }

        let our_ex = GetWindowLongW(our_hwnd, GWL_EXSTYLE);
        let has_topmost = (our_ex & WS_EX_TOPMOST.0 as i32) != 0;

        let is_above = if !tb_hwnd.0.is_null() && IsWindow(tb_hwnd).as_bool() {
            is_dock_above_taskbar(our_hwnd, tb_hwnd)
        } else {
            has_topmost
        };

        if !has_topmost || !is_above {
            let _ = SetWindowPos(
                our_hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(windows)]
pub fn ensure_window_above_monitor_taskbar(our_hwnd_val: isize, target_rect: RECT) {
    if our_hwnd_val == 0 {
        return;
    }
    unsafe {
        let hmon = MonitorFromRect(&target_rect, MONITOR_DEFAULTTONEAREST);
        let mut tb = HWND(std::ptr::null_mut());
        if let Ok(primary_tb) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !primary_tb.0.is_null()
                && MonitorFromWindow(primary_tb, MONITOR_DEFAULTTOPRIMARY) == hmon
            {
                tb = primary_tb;
            }
        }
        if tb.0.is_null() {
            tb = find_secondary_taskbar_for_monitor(hmon);
        }
        if !tb.0.is_null() {
            ensure_window_above_taskbar(our_hwnd_val, tb.0 as isize);
        } else {
            // Ensure TOPMOST even on a monitor with no taskbar
            let our_hwnd = HWND(our_hwnd_val as *mut c_void);
            if IsWindow(our_hwnd).as_bool() {
                let our_ex = GetWindowLongW(our_hwnd, GWL_EXSTYLE);
                if (our_ex & WS_EX_TOPMOST.0 as i32) == 0 {
                    let _ = SetWindowPos(
                        our_hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }
}

/// Promotes the window into standalone TOPMOST HUD mode, detaching any `Shell_TrayWnd` owner
/// so the overlay floats cleanly above fullscreen/borderless games instead of staying tied
/// to the hidden taskbar.
#[cfg(windows)]
pub fn ensure_window_topmost_standalone(our_hwnd_val: isize) {
    if our_hwnd_val == 0 {
        return;
    }
    unsafe {
        let our_hwnd = HWND(our_hwnd_val as *mut c_void);
        if !IsWindow(our_hwnd).as_bool() {
            return;
        }
        if let Ok(owner) = GetWindow(our_hwnd, GW_OWNER) {
            if !owner.0.is_null() {
                let _ = SetWindowLongPtrW(our_hwnd, GWLP_HWNDPARENT, 0);
            }
        }
        let _ = SetWindowPos(
            our_hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Returns the monitor rect and DPI scale of the currently active foreground window,
/// falling back to the primary monitor if unavailable.
#[cfg(windows)]
pub fn get_active_foreground_monitor_info(fallback_rect: RECT, fallback_dpi: f32) -> (RECT, f32) {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() && IsWindow(fg).as_bool() {
            let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_invalid() {
                let (rect, scale) = get_monitor_rect_and_scale(hmon);
                if rect.right > rect.left && rect.bottom > rect.top {
                    return (rect, scale);
                }
            }
        }
    }
    (fallback_rect, fallback_dpi)
}


/// Checks whether the configured global `OverlayHotkey` is currently pressed via Win32 `GetAsyncKeyState`,
/// requiring exact Ctrl/Alt/Shift modifier match and ignoring keypresses while the BatteryDock
/// settings window has focus (so recording a new shortcut never misfires).
#[cfg(windows)]
pub fn is_hotkey_currently_pressed(hotkey: &OverlayHotkey) -> bool {
    if hotkey.vk_code == 0 {
        return false;
    }
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut title_buf = [0u16; 64];
            let len = GetWindowTextW(fg, &mut title_buf);
            if len > 0 {
                let title = String::from_utf16_lossy(&title_buf[..len as usize]);
                if title == "BatteryDock" {
                    return false;
                }
            }
        }

        let key_down = (GetAsyncKeyState(hotkey.vk_code as i32) as u16 & 0x8000) != 0;
        if !key_down {
            return false;
        }

        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

        ctrl_down == hotkey.ctrl && alt_down == hotkey.alt && shift_down == hotkey.shift
    }
}

#[cfg(windows)]
pub fn get_window_physical_rect(hwnd_val: isize) -> Option<RECT> {
    if hwnd_val == 0 {
        return None;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            Some(r)
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn set_window_physical_rect(hwnd_val: isize, x: i32, y: i32, w: i32, h: i32) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        let mut cur = RECT::default();
        if GetWindowRect(hwnd, &mut cur).is_ok() {
            let dw = cur.right - cur.left;
            let dh = cur.bottom - cur.top;
            if (cur.left - x).abs() <= 1
                && (cur.top - y).abs() <= 1
                && (dw - w).abs() <= 1
                && (dh - h).abs() <= 1
            {
                return;
            }
        }
        let _ = SetWindowPos(
            hwnd,
            HWND(std::ptr::null_mut()),
            x,
            y,
            w.max(40),
            h.max(20),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
pub fn get_cursor_physical_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn set_window_physical_pos(hwnd_val: isize, x: i32, y: i32) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            HWND(std::ptr::null_mut()),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
pub fn is_window_visible_win32(hwnd_val: isize) -> bool {
    if hwnd_val == 0 {
        return false;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        IsWindow(hwnd).as_bool() && IsWindowVisible(hwnd).as_bool()
    }
}

/// Shows or hides the window purely via Win32 (`SW_HIDE` / `SW_SHOWNOACTIVATE`),
/// avoiding `winit` style rewrites. Returns `true` if visibility actually changed.
#[cfg(windows)]
pub fn set_window_visible_noactivate(hwnd_val: isize, visible: bool) -> bool {
    if hwnd_val == 0 {
        return false;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return false;
        }
        let cur_vis = IsWindowVisible(hwnd).as_bool();
        if cur_vis == visible {
            return false;
        }
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        true
    }
}

/// Checks live Win32 mouse button state (immune to uncaptured cursor exits outside the 32px pill).
#[cfg(windows)]
pub fn is_primary_mouse_button_down() -> bool {
    unsafe {
        let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        let vk = if swapped {
            VK_RBUTTON.0 as i32
        } else {
            VK_LBUTTON.0 as i32
        };
        (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockContextMenuAction {
    Settings,
    Refresh,
    CheckUpdates,
    ResetPosition,
    Restart,
    Exit,
}

/// Shows a crisp native Win32 popup menu above/beside the dock pill (never clipped by the 32px viewport).
#[cfg(windows)]
pub fn show_dock_context_menu(hwnd_val: isize, lang: Language) -> Option<DockContextMenuAction> {
    if hwnd_val == 0 {
        return None;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return None;
        }
        let Ok(menu) = CreatePopupMenu() else {
            return None;
        };

        const CMD_SETTINGS: usize = 1001;
        const CMD_REFRESH: usize = 1002;
        const CMD_RESET: usize = 1003;
        const CMD_RESTART: usize = 1004;
        const CMD_EXIT: usize = 1005;
        const CMD_CHECK_UPDATES: usize = 1006;

        let append_item = |id: usize, text: &str| {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(wide.as_ptr()));
        };

        let version_label = format!("BatteryDock v{}", env!("CARGO_PKG_VERSION"));
        let version_wide: Vec<u16> = version_label
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(version_wide.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

        append_item(CMD_SETTINGS, lang.context_menu_settings());
        append_item(CMD_REFRESH, lang.context_menu_refresh());
        append_item(CMD_CHECK_UPDATES, lang.check_updates_now_button());
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        append_item(CMD_RESET, lang.context_menu_reset());
        append_item(CMD_RESTART, lang.context_menu_restart());
        append_item(CMD_EXIT, lang.context_menu_exit());

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            CMD_SETTINGS => Some(DockContextMenuAction::Settings),
            CMD_REFRESH => Some(DockContextMenuAction::Refresh),
            CMD_CHECK_UPDATES => Some(DockContextMenuAction::CheckUpdates),
            CMD_RESET => Some(DockContextMenuAction::ResetPosition),
            CMD_RESTART => Some(DockContextMenuAction::Restart),
            CMD_EXIT => Some(DockContextMenuAction::Exit),
            _ => None,
        }
    }
}


#[cfg(target_os = "macos")]
pub use crate::ui::macos_taskbar::{
    apply_overlay_ex_style, ensure_window_above_monitor_taskbar, ensure_window_above_taskbar,
    ensure_window_topmost_standalone, get_active_foreground_monitor_info, get_cursor_physical_pos,
    get_window_physical_rect, is_hotkey_currently_pressed, is_primary_mouse_button_down,
    is_window_visible_win32, make_window_transparent, set_window_physical_pos,
    set_window_physical_rect, set_window_visible_noactivate, show_dock_context_menu,
};

#[cfg(not(any(windows, target_os = "macos")))]
pub fn apply_overlay_ex_style(_hwnd_val: isize) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn make_window_transparent(_hwnd_val: isize) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn ensure_window_above_taskbar(_our_hwnd_val: isize, _tb_hwnd_val: isize) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn ensure_window_above_monitor_taskbar(_our_hwnd_val: isize, _target_rect: RECT) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn ensure_window_topmost_standalone(_our_hwnd_val: isize) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn get_active_foreground_monitor_info(fallback_rect: RECT, fallback_dpi: f32) -> (RECT, f32) {
    (fallback_rect, fallback_dpi)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn is_hotkey_currently_pressed(_hotkey: &OverlayHotkey) -> bool {
    false
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn get_window_physical_rect(_hwnd_val: isize) -> Option<RECT> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set_window_physical_rect(_hwnd_val: isize, _x: i32, _y: i32, _w: i32, _h: i32) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn get_cursor_physical_pos() -> Option<(i32, i32)> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set_window_physical_pos(_hwnd_val: isize, _x: i32, _y: i32) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn is_window_visible_win32(_hwnd_val: isize) -> bool {
    true
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set_window_visible_noactivate(_hwnd_val: isize, _visible: bool) -> bool {
    true
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn is_primary_mouse_button_down() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn show_dock_context_menu(_hwnd_val: isize, _lang: Language) -> Option<DockContextMenuAction> {
    None
}

