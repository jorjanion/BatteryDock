mod geometry;
mod visibility;
mod win32;

#[allow(unused_imports)]
pub use geometry::{
    calculate_overlay_physical_rect, MonitorTaskbarGeometry, TaskbarGeometry, RECT,
};
#[allow(unused_imports)]
pub use visibility::{
    evaluate_dock_should_be_visible, is_shell_flyout_exe_and_class, CandidateWindowRect,
    MonitorVisibilityInput,
};
#[cfg(windows)]
#[allow(unused_imports)]
pub use win32::make_window_transparent;
#[allow(unused_imports)]
pub use win32::{
    apply_overlay_ex_style, ensure_window_above_monitor_taskbar, ensure_window_above_taskbar,
    ensure_window_topmost_standalone, get_active_foreground_monitor_info, get_cursor_physical_pos,
    get_window_physical_rect, is_hotkey_currently_pressed, is_primary_mouse_button_down,
    is_window_visible_win32, set_window_physical_pos, set_window_physical_rect,
    set_window_visible_noactivate, show_dock_context_menu, DockContextMenuAction,
};
