use crate::config::{DockPositionMode, OverlayCorner};
#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::sync::{Mutex, OnceLock};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use super::visibility::get_window_class_lower;
#[cfg(windows)]
use windows::core::w;
#[cfg(windows)]
pub use windows::Win32::Foundation::RECT;
#[cfg(windows)]
use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HDC, HMONITOR,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
#[cfg(windows)]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
#[cfg(windows)]
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ButtonControlTypeId,
};
#[cfg(windows)]
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
#[cfg(windows)]
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETTASKBARPOS, APPBARDATA};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetSystemMetrics, GetWindowRect, IsWindow,
    SM_CXSCREEN, SM_CYSCREEN,
};

#[cfg(windows)]
const MONITORINFOF_PRIMARY: u32 = 1;

#[cfg(windows)]
unsafe extern "system" fn monitor_enum_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let monitors = &mut *(lparam.0 as *mut Vec<HMONITOR>);
    monitors.push(hmonitor);
    BOOL(1)
}

#[cfg(not(windows))]
#[allow(clippy::upper_case_acronyms)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone)]
pub struct TaskbarGeometry {
    pub taskbar_rect: RECT,
    pub tray_rect: Option<RECT>,
    pub apps_right: Option<i32>,
    pub is_secondary: bool,
    #[allow(dead_code)]
    pub taskbar_hwnd: isize,
    #[allow(dead_code)]
    pub monitor_rect: RECT,
    pub dpi_scale: f32,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct MonitorTaskbarGeometry {
    pub monitor_id: usize,
    pub is_primary: bool,
    pub monitor_rect: RECT,
    pub work_rect: RECT,
    pub geometry: TaskbarGeometry,
}

#[cfg(windows)]
pub(super) unsafe fn get_monitor_rect_and_scale(hmon: HMONITOR) -> (RECT, f32) {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let rect = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        mi.rcMonitor
    } else {
        let w = GetSystemMetrics(SM_CXSCREEN).max(1920);
        let h = GetSystemMetrics(SM_CYSCREEN).max(1080);
        RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        }
    };

    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
        && dpi_x >= 72
    {
        (dpi_x as f32 / 96.0).clamp(0.75, 4.0)
    } else {
        1.0
    };
    (rect, scale)
}


#[cfg(windows)]
struct SecondaryTaskbarSearch {
    target_monitor: HMONITOR,
    found_hwnd: HWND,
}

#[cfg(windows)]
unsafe extern "system" fn enum_secondary_taskbar_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut SecondaryTaskbarSearch);
    let class = get_window_class_lower(hwnd);
    if class == "shell_secondarytraywnd" {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon == state.target_monitor {
            state.found_hwnd = hwnd;
            return BOOL(0);
        }
    }
    BOOL(1)
}

#[cfg(windows)]
pub(super) unsafe fn find_secondary_taskbar_for_monitor(target_monitor: HMONITOR) -> HWND {
    let mut search = SecondaryTaskbarSearch {
        target_monitor,
        found_hwnd: HWND(std::ptr::null_mut()),
    };
    let _ = EnumWindows(
        Some(enum_secondary_taskbar_proc),
        LPARAM(&mut search as *mut SecondaryTaskbarSearch as isize),
    );
    search.found_hwnd
}


#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
struct CachedTaskbarUiaBounds {
    tray_left: Option<i32>,
    apps_right: Option<i32>,
    updated_at: Option<Instant>,
    in_flight: bool,
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
struct UiaRequest {
    hwnd_val: isize,
    tb: RECT,
    scale: f32,
    detect_tray: bool,
    is_secondary: bool,
}

#[cfg(windows)]
static TASKBAR_UIA_CACHE: OnceLock<Mutex<HashMap<isize, CachedTaskbarUiaBounds>>> = OnceLock::new();
#[cfg(windows)]
static TASKBAR_UIA_TX: OnceLock<crossbeam_channel::Sender<UiaRequest>> = OnceLock::new();

#[cfg(windows)]
fn is_tray_or_clock_uia_element(id_lower: &str, cls_lower: &str) -> bool {
    const TRAY_TOKENS: &[&str] = &[
        "clock",
        "systemtray",
        "notification",
        "trayclock",
        "traynotify",
        "overflow",
        "chevron",
        "showdesktop",
    ];
    TRAY_TOKENS
        .iter()
        .any(|tok| id_lower.contains(tok) || cls_lower.contains(tok))
}

#[cfg(windows)]
fn is_taskbar_app_or_start_uia_element(id_lower: &str, cls_lower: &str) -> bool {
    const APP_TOKENS: &[&str] = &[
        "start",
        "search",
        "taskview",
        "widgets",
        "copilot",
        "chat",
        "tasklist",
        "appid:",
        "experiencetogglebutton",
    ];
    APP_TOKENS
        .iter()
        .any(|tok| id_lower.contains(tok) || cls_lower.contains(tok))
}

#[cfg(windows)]
unsafe fn probe_taskbar_uia_bounds_with_uia(
    uia: &IUIAutomation,
    hwnd_val: isize,
    tb: RECT,
    scale: f32,
    detect_tray: bool,
    is_secondary: bool,
) -> Option<(Option<i32>, Option<i32>)> {
    if hwnd_val == 0 || tb.right <= tb.left {
        return Some((None, None));
    }

    let root = uia
        .ElementFromHandle(HWND(hwnd_val as *mut c_void))
        .ok()?;
    let cond = uia.CreateTrueCondition().ok()?;
    let elements = root.FindAll(TreeScope_Descendants, &cond).ok()?;
    let count = elements.Length().ok()?;

    let tb_w = (tb.right - tb.left) as f32;
    let max_elem_w = (tb_w * 0.65).max(200.0 * scale);
    let min_tray_left = tb.left + (tb_w * 0.45) as i32;
    let fallback_tray_left =
        tb.right - (if is_secondary { 108.0 } else { 290.0 } * scale) as i32;

    let mut tray_left: Option<i32> = None;
    let mut candidates: Vec<(i32, i32, bool, bool)> = Vec::new();

    for i in 0..count {
        let Ok(el) = elements.GetElement(i) else {
            continue;
        };
        let Ok(br) = el.CurrentBoundingRectangle() else {
            continue;
        };
        let el_left = br.left;
        let el_right = br.right;
        let el_top = br.top;
        let el_bottom = br.bottom;
        let el_w = (el_right - el_left) as f32;

        if el_right <= el_left
            || el_bottom <= el_top
            || el_w <= 1.0
            || el_w > max_elem_w
            || el_right < tb.left
            || el_left > tb.right
        {
            continue;
        }

        let id_lower = el
            .CurrentAutomationId()
            .map(|s| s.to_string().to_lowercase())
            .unwrap_or_default();
        let cls_lower = el
            .CurrentClassName()
            .map(|s| s.to_string().to_lowercase())
            .unwrap_or_default();
        let is_button = el
            .CurrentControlType()
            .map(|ct| ct == UIA_ButtonControlTypeId)
            .unwrap_or(false);

        let is_tray = is_tray_or_clock_uia_element(&id_lower, &cls_lower);
        if detect_tray
            && is_tray
            && el_left > min_tray_left
            && el_left < tb.right
            && el_w < 350.0 * scale
        {
            tray_left = Some(tray_left.map_or(el_left, |cur| cur.min(el_left)));
        }

        if !is_tray {
            let is_app = is_taskbar_app_or_start_uia_element(&id_lower, &cls_lower)
                || (is_button && el_w <= 180.0 * scale);
            if is_app && el_left >= tb.left - 4 {
                candidates.push((el_left, el_right, true, is_button));
            }
        }
    }

    let tray_bound = tray_left.unwrap_or(fallback_tray_left);
    let apps_right = candidates
        .into_iter()
        .filter(|&(_l, r, _app, _btn)| r <= tray_bound - (4.0 * scale) as i32)
        .map(|(_l, r, _app, _btn)| r)
        .max();

    Some((tray_left, apps_right))
}

#[cfg(windows)]
fn taskbar_uia_sender() -> &'static crossbeam_channel::Sender<UiaRequest> {
    TASKBAR_UIA_TX.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::bounded::<UiaRequest>(8);
        let _ = std::thread::Builder::new()
            .name("batterydock-uia-worker".to_string())
            .spawn(move || unsafe {
                let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
                let com_initialized = com_hr.is_ok();
                let mut uia: Option<IUIAutomation> =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();

                while let Ok(req) = rx.recv() {
                    if uia.is_none() {
                        uia = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
                    }
                    let (tray_left, apps_right) = match uia.as_ref() {
                        Some(client) => probe_taskbar_uia_bounds_with_uia(
                            client,
                            req.hwnd_val,
                            req.tb,
                            req.scale,
                            req.detect_tray,
                            req.is_secondary,
                        )
                        .unwrap_or((None, None)),
                        None => (None, None),
                    };

                    let cache = TASKBAR_UIA_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
                    if let Ok(mut guard) = cache.lock() {
                        guard.insert(
                            req.hwnd_val,
                            CachedTaskbarUiaBounds {
                                tray_left,
                                apps_right,
                                updated_at: Some(Instant::now()),
                                in_flight: false,
                            },
                        );
                    }
                }

                drop(uia);
                if com_initialized {
                    CoUninitialize();
                }
            });
        tx
    })
}

#[cfg(windows)]
fn get_cached_taskbar_uia_bounds(
    hwnd_val: isize,
    tb: RECT,
    scale: f32,
    detect_tray: bool,
    is_secondary: bool,
) -> (Option<i32>, Option<i32>) {
    if hwnd_val == 0 {
        return (None, None);
    }

    let cache = TASKBAR_UIA_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut should_send = false;
    let mut cached = (None, None);

    if let Ok(mut guard) = cache.try_lock() {
        let entry = guard.entry(hwnd_val).or_insert(CachedTaskbarUiaBounds {
            tray_left: None,
            apps_right: None,
            updated_at: None,
            in_flight: false,
        });
        cached = (entry.tray_left, entry.apps_right);
        let stale = entry
            .updated_at
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(1500));
        if stale && !entry.in_flight {
            entry.in_flight = true;
            should_send = true;
        }
    }

    if should_send {
        let req = UiaRequest {
            hwnd_val,
            tb,
            scale,
            detect_tray,
            is_secondary,
        };
        if taskbar_uia_sender().try_send(req).is_err() {
            if let Ok(mut guard) = cache.lock() {
                if let Some(entry) = guard.get_mut(&hwnd_val) {
                    entry.in_flight = false;
                }
            }
        }
    }

    cached
}

impl TaskbarGeometry {
    #[cfg(windows)]
    pub fn detect() -> Option<Self> {
        unsafe {
            // 1. Prefer live Shell_TrayWnd window geometry in physical pixels (accurate under PerMonitorV2)
            if let Ok(taskbar_hwnd) = FindWindowW(w!("Shell_TrayWnd"), None) {
                if !taskbar_hwnd.0.is_null() && IsWindow(taskbar_hwnd).as_bool() {
                    let mut taskbar_rect = RECT::default();
                    if GetWindowRect(taskbar_hwnd, &mut taskbar_rect).is_ok()
                        && taskbar_rect.right > taskbar_rect.left
                        && taskbar_rect.bottom > taskbar_rect.top
                    {
                        let tray_hwnd = FindWindowExW(
                            taskbar_hwnd,
                            HWND(std::ptr::null_mut()),
                            w!("TrayNotifyWnd"),
                            None,
                        )
                        .ok();
                        let mut tray_rect = None;
                        if let Some(tray) = tray_hwnd {
                            if !tray.0.is_null() {
                                let mut r = RECT::default();
                                if GetWindowRect(tray, &mut r).is_ok() && r.right > r.left {
                                    tray_rect = Some(r);
                                }
                            }
                        }
                        let hmon = MonitorFromWindow(taskbar_hwnd, MONITOR_DEFAULTTOPRIMARY);
                        let (monitor_rect, dpi_scale) = get_monitor_rect_and_scale(hmon);
                        let (uia_tray_left, apps_right) = get_cached_taskbar_uia_bounds(
                            taskbar_hwnd.0 as isize,
                            taskbar_rect,
                            dpi_scale,
                            tray_rect.is_none(),
                            false,
                        );
                        if tray_rect.is_none() {
                            if let Some(tl) = uia_tray_left {
                                tray_rect = Some(RECT {
                                    left: tl,
                                    top: taskbar_rect.top,
                                    right: taskbar_rect.right,
                                    bottom: taskbar_rect.bottom,
                                });
                            }
                        }
                        return Some(Self {
                            taskbar_rect,
                            tray_rect,
                            apps_right,
                            is_secondary: false,
                            taskbar_hwnd: taskbar_hwnd.0 as isize,
                            monitor_rect,
                            dpi_scale,
                        });
                    }
                }
            }

            // 2. Fallback to official Windows Shell AppBar API
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                ..Default::default()
            };
            let res = SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd);
            if res != 0 && abd.rc.right > abd.rc.left && abd.rc.bottom > abd.rc.top {
                let hmon = MonitorFromRect(&abd.rc, MONITOR_DEFAULTTOPRIMARY);
                let (monitor_rect, dpi_scale) = get_monitor_rect_and_scale(hmon);
                return Some(Self {
                    taskbar_rect: abd.rc,
                    tray_rect: None,
                    apps_right: None,
                    is_secondary: false,
                    taskbar_hwnd: 0,
                    monitor_rect,
                    dpi_scale,
                });
            }

            // 3. Headless / fallback to primary screen bottom 48px
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            if screen_w > 0 && screen_h > 0 {
                return Some(Self {
                    taskbar_rect: RECT {
                        left: 0,
                        top: screen_h - 48,
                        right: screen_w,
                        bottom: screen_h,
                    },
                    tray_rect: None,
                    apps_right: None,
                    is_secondary: false,
                    taskbar_hwnd: 0,
                    monitor_rect: RECT {
                        left: 0,
                        top: 0,
                        right: screen_w,
                        bottom: screen_h,
                    },
                    dpi_scale: 1.0,
                });
            }

            None
        }
    }

    #[cfg(target_os = "macos")]
    pub fn detect() -> Option<Self> {
        crate::ui::macos_taskbar::detect()
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn detect() -> Option<Self> {
        Some(Self {
            taskbar_rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 28,
            },
            tray_rect: Some(RECT {
                left: 1720,
                top: 0,
                right: 1920,
                bottom: 28,
            }),
            apps_right: None,
            is_secondary: false,
            taskbar_hwnd: 0,
            monitor_rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            dpi_scale: 1.0,
        })
    }

    /// Detects taskbars on ALL active connected monitors (primary and all secondaries).
    #[cfg(windows)]
    pub fn detect_all() -> Vec<MonitorTaskbarGeometry> {
        let mut results = Vec::new();
        unsafe {
            let mut monitors: Vec<HMONITOR> = Vec::new();
            let _ = EnumDisplayMonitors(
                HDC(std::ptr::null_mut()),
                None,
                Some(monitor_enum_proc),
                LPARAM(&mut monitors as *mut _ as isize),
            );

            if monitors.is_empty() {
                if let Some(primary) = Self::detect() {
                    results.push(MonitorTaskbarGeometry {
                        monitor_id: 0,
                        is_primary: true,
                        monitor_rect: primary.monitor_rect,
                        work_rect: primary.monitor_rect,
                        geometry: primary,
                    });
                }
                return results;
            }

            for (idx, &hmon) in monitors.iter().enumerate() {
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    continue;
                }

                let is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0;
                let dpi_scale = get_monitor_rect_and_scale(hmon).1;

                if is_primary {
                    let geom = Self::detect().unwrap_or_else(|| Self {
                        taskbar_rect: RECT {
                            left: mi.rcMonitor.left,
                            top: mi.rcMonitor.bottom - (48.0 * dpi_scale) as i32,
                            right: mi.rcMonitor.right,
                            bottom: mi.rcMonitor.bottom,
                        },
                        tray_rect: None,
                        apps_right: None,
                        is_secondary: false,
                        taskbar_hwnd: 0,
                        monitor_rect: mi.rcMonitor,
                        dpi_scale,
                    });
                    results.push(MonitorTaskbarGeometry {
                        monitor_id: idx,
                        is_primary: true,
                        monitor_rect: mi.rcMonitor,
                        work_rect: mi.rcWork,
                        geometry: geom,
                    });
                } else {
                    let secondary_tb = find_secondary_taskbar_for_monitor(hmon);
                    let (taskbar_rect, taskbar_hwnd, tray_rect, apps_right) = if !secondary_tb.0.is_null() && IsWindow(secondary_tb).as_bool() {
                        let mut r = RECT::default();
                        if GetWindowRect(secondary_tb, &mut r).is_ok() && r.right > r.left {
                            let mut tray_r = None;
                            let max_tray_w = (((r.right - r.left) as f32) * 0.55) as i32;
                            let mut child = FindWindowExW(secondary_tb, HWND(std::ptr::null_mut()), None, None).ok();
                            while let Some(ch) = child {
                                if !ch.0.is_null() {
                                    let mut cr = RECT::default();
                                    if GetWindowRect(ch, &mut cr).is_ok()
                                        && cr.right > cr.left
                                        && (cr.right - cr.left) < max_tray_w
                                        && cr.right >= r.right - (25.0 * dpi_scale) as i32
                                        && cr.left > r.left + (50.0 * dpi_scale) as i32
                                    {
                                        tray_r = Some(cr);
                                        break;
                                    }
                                }
                                child = FindWindowExW(secondary_tb, ch, None, None).ok();
                            }
                            let (uia_tray_left, apps_r) = get_cached_taskbar_uia_bounds(
                                secondary_tb.0 as isize,
                                r,
                                dpi_scale,
                                tray_r.is_none(),
                                true,
                            );
                            if tray_r.is_none() {
                                if let Some(tl) = uia_tray_left {
                                    tray_r = Some(RECT {
                                        left: tl,
                                        top: r.top,
                                        right: r.right,
                                        bottom: r.bottom,
                                    });
                                }
                            }
                            (r, secondary_tb.0 as isize, tray_r, apps_r)
                        } else {
                            (
                                Self::fallback_taskbar_rect_for_monitor(mi.rcMonitor, mi.rcWork, dpi_scale),
                                0,
                                None,
                                None,
                            )
                        }
                    } else {
                        (
                            Self::fallback_taskbar_rect_for_monitor(mi.rcMonitor, mi.rcWork, dpi_scale),
                            0,
                            None,
                            None,
                        )
                    };

                    results.push(MonitorTaskbarGeometry {
                        monitor_id: idx,
                        is_primary: false,
                        monitor_rect: mi.rcMonitor,
                        work_rect: mi.rcWork,
                        geometry: TaskbarGeometry {
                            taskbar_rect,
                            tray_rect,
                            apps_right,
                            is_secondary: true,
                            taskbar_hwnd,
                            monitor_rect: mi.rcMonitor,
                            dpi_scale,
                        },
                    });
                }
            }
        }

        results
    }

    #[cfg(target_os = "macos")]
    pub fn detect_all() -> Vec<MonitorTaskbarGeometry> {
        crate::ui::macos_taskbar::detect_all()
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn detect_all() -> Vec<MonitorTaskbarGeometry> {
        if let Some(geom) = Self::detect() {
            vec![MonitorTaskbarGeometry {
                monitor_id: 0,
                is_primary: true,
                monitor_rect: geom.monitor_rect,
                work_rect: RECT {
                    left: 0,
                    top: 28,
                    right: 1920,
                    bottom: 1080,
                },
                geometry: geom,
            }]
        } else {
            Vec::new()
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn fallback_taskbar_rect_for_monitor(rc_mon: RECT, rc_work: RECT, dpi_scale: f32) -> RECT {
        if rc_work.bottom < rc_mon.bottom {
            RECT {
                left: rc_mon.left,
                top: rc_work.bottom,
                right: rc_mon.right,
                bottom: rc_mon.bottom,
            }
        } else if rc_work.top > rc_mon.top {
            RECT {
                left: rc_mon.left,
                top: rc_mon.top,
                right: rc_mon.right,
                bottom: rc_work.top,
            }
        } else if rc_work.left > rc_mon.left {
            RECT {
                left: rc_mon.left,
                top: rc_mon.top,
                right: rc_work.left,
                bottom: rc_mon.bottom,
            }
        } else if rc_work.right < rc_mon.right {
            RECT {
                left: rc_work.right,
                top: rc_mon.top,
                right: rc_mon.right,
                bottom: rc_mon.bottom,
            }
        } else {
            let tb_h = (48.0 * dpi_scale).round() as i32;
            RECT {
                left: rc_mon.left,
                top: rc_mon.bottom - tb_h,
                right: rc_mon.right,
                bottom: rc_mon.bottom,
            }
        }
    }

    #[cfg(windows)]
    pub fn is_custom_rect_on_any_monitor(x: f32, y: f32, w: f32, h: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
            return false;
        }
        if x == 0.0 && y == 0.0 {
            return false;
        }
        let rc = RECT {
            left: x.round() as i32,
            top: y.round() as i32,
            right: (x + w.max(40.0)).round() as i32,
            bottom: (y + h.max(20.0)).round() as i32,
        };
        unsafe { !MonitorFromRect(&rc, MONITOR_DEFAULTTONULL).is_invalid() }
    }

    #[cfg(target_os = "macos")]
    pub fn is_custom_rect_on_any_monitor(x: f32, y: f32, w: f32, h: f32) -> bool {
        crate::ui::macos_taskbar::is_custom_rect_on_any_monitor(x, y, w, h)
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn is_custom_rect_on_any_monitor(x: f32, y: f32, _w: f32, _h: f32) -> bool {
        x >= 0.0 && y >= 0.0
    }

    #[cfg(windows)]
    pub fn dpi_scale_for_rect(rect: RECT) -> f32 {
        unsafe {
            let hmon = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
            get_monitor_rect_and_scale(hmon).1
        }
    }

    #[cfg(target_os = "macos")]
    pub fn dpi_scale_for_rect(rect: RECT) -> f32 {
        crate::ui::macos_taskbar::dpi_scale_for_rect(rect)
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn dpi_scale_for_rect(_rect: RECT) -> f32 {
        1.0
    }

    /// Computes physical pixel `(x, y)` for the dock given logical width/height.
    pub fn calculate_dock_position(
        &self,
        mode: DockPositionMode,
        logical_dock_width: f32,
        logical_dock_height: f32,
        custom_x: f32,
        custom_y: f32,
    ) -> (f32, f32) {
        self.calculate_dock_position_scaled(
            mode,
            (logical_dock_width, logical_dock_height),
            (custom_x, custom_y),
            self.dpi_scale,
            Self::is_custom_rect_on_any_monitor,
        )
    }

    pub fn calculate_dock_position_scaled<F>(
        &self,
        mode: DockPositionMode,
        logical_size: (f32, f32),
        custom_pos: (f32, f32),
        scale: f32,
        is_custom_valid: F,
    ) -> (f32, f32)
    where
        F: Fn(f32, f32, f32, f32) -> bool,
    {
        let (logical_dock_width, logical_dock_height) = logical_size;
        let (custom_x, custom_y) = custom_pos;
        let scale = scale.clamp(0.75, 4.0);
        let phys_w = logical_dock_width * scale;
        let phys_h = logical_dock_height * scale;

        let tb = &self.taskbar_rect;
        let tb_h = (tb.bottom - tb.top) as f32;
        let clamped_h = phys_h.min((tb_h - 4.0).max(16.0));
        let center_y = tb.top as f32 + (tb_h - clamped_h) / 2.0;

        let fallback_tray_reserve = if self.is_secondary {
            108.0 * scale
        } else {
            290.0 * scale
        };
        let min_tray_left = tb.left + (if self.is_secondary { 60.0 } else { 120.0 } * scale) as i32;

        match mode {
            DockPositionMode::TaskbarLeftOfTray => {
                let tray_left = if let Some(tray) = &self.tray_rect {
                    if tray.right > tray.left && tray.left > min_tray_left && tray.left < tb.right {
                        tray.left as f32
                    } else {
                        tb.right as f32 - fallback_tray_reserve
                    }
                } else {
                    tb.right as f32 - fallback_tray_reserve
                };
                let target_x = (tray_left - phys_w - (12.0 * scale))
                    .max(tb.left as f32 + (8.0 * scale));
                (target_x, center_y)
            }
            DockPositionMode::TaskbarRight => {
                let target_x =
                    (tb.right as f32 - phys_w - (12.0 * scale)).max(tb.left as f32 + (8.0 * scale));
                (target_x, center_y)
            }
            DockPositionMode::TaskbarLeft => {
                let target_x = tb.left as f32 + (12.0 * scale);
                (target_x, center_y)
            }
            DockPositionMode::Custom => {
                if is_custom_valid(custom_x, custom_y, phys_w, phys_h) {
                    (custom_x, custom_y)
                } else {
                    self.calculate_dock_position_scaled(
                        DockPositionMode::TaskbarLeftOfTray,
                        (logical_dock_width, logical_dock_height),
                        (0.0, 0.0),
                        scale,
                        is_custom_valid,
                    )
                }
            }
        }
    }

    /// Returns the maximum logical width available for the pill between the taskbar's
    /// app icons (`apps_right`) and the system tray/clock (`tray_rect`), if known.
    pub fn available_logical_width(&self, mode: DockPositionMode, scale: f32) -> Option<f32> {
        if mode != DockPositionMode::TaskbarLeftOfTray {
            return None;
        }
        let scale = scale.clamp(0.75, 4.0);
        let tb = &self.taskbar_rect;
        let fallback_tray_reserve = if self.is_secondary {
            108.0 * scale
        } else {
            290.0 * scale
        };
        let min_tray_left = tb.left + (if self.is_secondary { 60.0 } else { 120.0 } * scale) as i32;
        let tray_left = if let Some(tray) = &self.tray_rect {
            if tray.right > tray.left && tray.left > min_tray_left && tray.left < tb.right {
                tray.left as f32
            } else {
                tb.right as f32 - fallback_tray_reserve
            }
        } else {
            tb.right as f32 - fallback_tray_reserve
        };

        let apps_right = self.apps_right?;
        if apps_right <= tb.left || apps_right >= tb.right {
            return None;
        }
        let margin_left = 10.0 * scale;
        let margin_right = 12.0 * scale;
        let avail_phys = (tray_left - margin_right) - (apps_right as f32 + margin_left);
        Some((avail_phys / scale).max(36.0))
    }

}

/// Pure, DPI-aware physical rect calculator for the Gaming / Fullscreen HUD Overlay.
#[allow(clippy::too_many_arguments)]
pub fn calculate_overlay_physical_rect(
    monitor_rect: RECT,
    dpi_scale: f32,
    logical_w: f32,
    logical_h: f32,
    corner: OverlayCorner,
    margin_logical: f32,
    custom_x_pct: f32,
    custom_y_pct: f32,
) -> (RECT, i32, i32) {
    let scale = dpi_scale.clamp(0.75, 4.0);
    let phys_w = (logical_w * scale).round().max(32.0) as i32;
    let phys_h = (logical_h * scale).round().max(16.0) as i32;
    let margin = (margin_logical.clamp(0.0, 200.0) * scale).round() as i32;

    let min_x = monitor_rect.left;
    let min_y = monitor_rect.top;
    let max_x = (monitor_rect.right - phys_w).max(min_x);
    let max_y = (monitor_rect.bottom - phys_h).max(min_y);

    let (raw_x, raw_y) = match corner {
        OverlayCorner::TopLeft => (min_x + margin, min_y + margin),
        OverlayCorner::TopRight => (max_x - margin, min_y + margin),
        OverlayCorner::BottomLeft => (min_x + margin, max_y - margin),
        OverlayCorner::BottomRight => (max_x - margin, max_y - margin),
        OverlayCorner::Custom => {
            let avail_w = (max_x - min_x) as f32;
            let avail_h = (max_y - min_y) as f32;
            let x = min_x + (avail_w * (custom_x_pct.clamp(0.0, 100.0) / 100.0)).round() as i32;
            let y = min_y + (avail_h * (custom_y_pct.clamp(0.0, 100.0) / 100.0)).round() as i32;
            (x, y)
        }
    };

    let x = raw_x.clamp(min_x, max_x);
    let y = raw_y.clamp(min_y, max_y);

    let rect = RECT {
        left: x,
        top: y,
        right: x + phys_w,
        bottom: y + phys_h,
    };
    (rect, phys_w, phys_h)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }

    #[test]
    fn test_position_math_100_and_150_dpi_and_negative_custom_coords() {
        let geo = TaskbarGeometry {
            taskbar_rect: rect(0, 1392, 2560, 1440),
            tray_rect: Some(rect(2250, 1392, 2560, 1440)),
            apps_right: None,
            is_secondary: false,
            taskbar_hwnd: 0,
            monitor_rect: rect(0, 0, 2560, 1440),
            dpi_scale: 1.0,
        };

        // 100% DPI: centered inside 48px taskbar -> y = 1392 + (48 - 32)/2 = 1400
        let (x, y) = geo.calculate_dock_position_scaled(
            DockPositionMode::TaskbarLeftOfTray,
            (150.0, 32.0),
            (0.0, 0.0),
            1.0,
            |_, _, _, _| true,
        );
        assert_eq!(x, 2250.0 - 150.0 - 12.0);
        assert_eq!(y, 1400.0);

        // 150% DPI: 72px taskbar, 48px pill -> y = 1392 + (72 - 48)/2 = 1404
        let geo_150 = TaskbarGeometry {
            taskbar_rect: rect(0, 1368, 2560, 1440),
            tray_rect: Some(rect(2100, 1368, 2560, 1440)),
            apps_right: None,
            is_secondary: false,
            taskbar_hwnd: 0,
            monitor_rect: rect(0, 0, 2560, 1440),
            dpi_scale: 1.5,
        };
        let (x150, y150) = geo_150.calculate_dock_position_scaled(
            DockPositionMode::TaskbarLeftOfTray,
            (150.0, 32.0),
            (0.0, 0.0),
            1.5,
            |_, _, _, _| true,
        );
        assert_eq!(x150, 2100.0 - (150.0 * 1.5) - (12.0 * 1.5));
        assert_eq!(y150, 1368.0 + (72.0 - 48.0) / 2.0);

        // TaskbarLeft and TaskbarRight should use symmetric 12px scaled edge margins
        let (lx, _) = geo.calculate_dock_position_scaled(
            DockPositionMode::TaskbarLeft,
            (150.0, 32.0),
            (0.0, 0.0),
            1.0,
            |_, _, _, _| true,
        );
        assert_eq!(lx, 12.0);

        let (rx, _) = geo.calculate_dock_position_scaled(
            DockPositionMode::TaskbarRight,
            (150.0, 32.0),
            (0.0, 0.0),
            1.0,
            |_, _, _, _| true,
        );
        assert_eq!(rx, 2560.0 - 150.0 - 12.0);

        // Negative left-monitor custom coordinates must be preserved when valid
        let (cx, cy) = geo.calculate_dock_position_scaled(
            DockPositionMode::Custom,
            (150.0, 32.0),
            (-800.0, 1285.0),
            1.0,
            |x, y, _, _| x == -800.0 && y == 1285.0,
        );
        assert_eq!((cx, cy), (-800.0, 1285.0));

        // Stale minimized-style coordinates fallback cleanly to taskbar
        let (fx, fy) = geo.calculate_dock_position_scaled(
            DockPositionMode::Custom,
            (150.0, 32.0),
            (-32000.0, -32000.0),
            1.0,
            |x, y, _, _| x > -2000.0 && y > -2000.0,
        );
        assert_eq!(fx, 2250.0 - 150.0 - 12.0);
        assert_eq!(fy, 1400.0);
    }


    #[test]
    fn test_calculate_overlay_physical_rect_all_corners_and_custom_dpi() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };

        // TopRight at 100% DPI with 16px margin
        let (tr, w, h) = calculate_overlay_physical_rect(
            mon,
            1.0,
            100.0,
            32.0,
            OverlayCorner::TopRight,
            16.0,
            0.0,
            0.0,
        );
        assert_eq!((w, h), (100, 32));
        assert_eq!((tr.left, tr.top), (2560 - 100 - 16, 16));

        // TopLeft at 150% DPI with 20px logical margin (30px physical)
        let (tl, w150, h150) = calculate_overlay_physical_rect(
            mon,
            1.5,
            100.0,
            32.0,
            OverlayCorner::TopLeft,
            20.0,
            0.0,
            0.0,
        );
        assert_eq!((w150, h150), (150, 48));
        assert_eq!((tl.left, tl.top), (30, 30));

        // BottomLeft
        let (bl, _, _) = calculate_overlay_physical_rect(
            mon,
            1.0,
            100.0,
            32.0,
            OverlayCorner::BottomLeft,
            16.0,
            0.0,
            0.0,
        );
        assert_eq!((bl.left, bl.top), (16, 1440 - 32 - 16));

        // BottomRight
        let (br, _, _) = calculate_overlay_physical_rect(
            mon,
            1.0,
            100.0,
            32.0,
            OverlayCorner::BottomRight,
            16.0,
            0.0,
            0.0,
        );
        assert_eq!((br.left, br.top), (2560 - 100 - 16, 1440 - 32 - 16));

        // Custom centered (50%, 50%) on negative-coordinate secondary monitor
        let mon_left = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let (cust, cw, ch) = calculate_overlay_physical_rect(
            mon_left,
            1.0,
            120.0,
            32.0,
            OverlayCorner::Custom,
            16.0,
            50.0,
            50.0,
        );
        assert_eq!((cw, ch), (120, 32));
        assert_eq!(cust.left, -1920 + (1920 - 120) / 2);
        assert_eq!(cust.top, (1080 - 32) / 2);
    }


    #[test]
    fn test_fallback_taskbar_rect_for_monitor() {
        let rc_mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };

        // Bottom taskbar
        let rc_work_bottom = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let fb_b = TaskbarGeometry::fallback_taskbar_rect_for_monitor(rc_mon, rc_work_bottom, 1.0);
        assert_eq!(fb_b.left, 0);
        assert_eq!(fb_b.top, 1032);
        assert_eq!(fb_b.right, 1920);
        assert_eq!(fb_b.bottom, 1080);

        // Top taskbar
        let rc_work_top = RECT {
            left: 0,
            top: 48,
            right: 1920,
            bottom: 1080,
        };
        let fb_t = TaskbarGeometry::fallback_taskbar_rect_for_monitor(rc_mon, rc_work_top, 1.0);
        assert_eq!(fb_t.left, 0);
        assert_eq!(fb_t.top, 0);
        assert_eq!(fb_t.right, 1920);
        assert_eq!(fb_t.bottom, 48);

        // Left taskbar
        let rc_work_left = RECT {
            left: 60,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let fb_l = TaskbarGeometry::fallback_taskbar_rect_for_monitor(rc_mon, rc_work_left, 1.0);
        assert_eq!(fb_l.left, 0);
        assert_eq!(fb_l.top, 0);
        assert_eq!(fb_l.right, 60);
        assert_eq!(fb_l.bottom, 1080);

        // Right taskbar
        let rc_work_right = RECT {
            left: 0,
            top: 0,
            right: 1860,
            bottom: 1080,
        };
        let fb_r = TaskbarGeometry::fallback_taskbar_rect_for_monitor(rc_mon, rc_work_right, 1.0);
        assert_eq!(fb_r.left, 1860);
        assert_eq!(fb_r.top, 0);
        assert_eq!(fb_r.right, 1920);
        assert_eq!(fb_r.bottom, 1080);

        // Auto-hidden or identical work area
        let fb_hidden = TaskbarGeometry::fallback_taskbar_rect_for_monitor(rc_mon, rc_mon, 1.5);
        assert_eq!(fb_hidden.left, 0);
        assert_eq!(fb_hidden.top, 1080 - 72);
        assert_eq!(fb_hidden.right, 1920);
        assert_eq!(fb_hidden.bottom, 1080);
    }


    #[test]
    fn test_detect_all_monitors() {
        let monitors = TaskbarGeometry::detect_all();
        assert!(!monitors.is_empty(), "detect_all should return at least one monitor");
        let primary_count = monitors.iter().filter(|m| m.is_primary).count();
        assert_eq!(primary_count, 1, "Exactly one primary monitor must be detected");
    }


    #[test]
    fn test_secondary_monitor_fallback_and_available_width() {
        // Secondary vertical monitor (1080x1920) without tray_rect: must reserve ~108px (clock+bell),
        // not 290px (primary full tray).
        let sec_geo = TaskbarGeometry {
            taskbar_rect: rect(1920, 1872, 3000, 1920),
            tray_rect: None,
            apps_right: Some(2600),
            is_secondary: true,
            taskbar_hwnd: 0,
            monitor_rect: rect(1920, 0, 3000, 1920),
            dpi_scale: 1.0,
        };

        let (x, _) = sec_geo.calculate_dock_position_scaled(
            DockPositionMode::TaskbarLeftOfTray,
            (180.0, 32.0),
            (0.0, 0.0),
            1.0,
            |_, _, _, _| true,
        );
        assert_eq!(x, 3000.0 - 108.0 - 180.0 - 12.0);

        // Available width between apps_right (2600 + 10) and tray_left (3000 - 108 - 12 = 2880) is 270px
        let avail = sec_geo
            .available_logical_width(DockPositionMode::TaskbarLeftOfTray, 1.0)
            .expect("available width expected when apps_right is known");
        assert_eq!(avail, 270.0);

        // When taskbar icons extend further right (e.g. apps_right = 2800), available width shrinks to 70px
        let crowded_sec = TaskbarGeometry {
            apps_right: Some(2800),
            ..sec_geo
        };
        let avail_crowded = crowded_sec
            .available_logical_width(DockPositionMode::TaskbarLeftOfTray, 1.0)
            .unwrap();
        assert_eq!(avail_crowded, 70.0);
    }
}
