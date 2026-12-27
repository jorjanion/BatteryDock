use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

static ACTIVE_INSTANCE_LOCKS: Mutex<Vec<Arc<Mutex<Option<File>>>>> = Mutex::new(Vec::new());

pub struct SingleInstanceGuard {
    file: Arc<Mutex<Option<File>>>,
    _path: PathBuf,
}

fn unlock_and_close_lock(lock: &Arc<Mutex<Option<File>>>) {
    let file_opt = match lock.lock() {
        Ok(mut guard) => guard.take(),
        Err(poisoned) => poisoned.into_inner().take(),
    };
    if let Some(file) = file_opt {
        unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_UN);
        }
        drop(file);
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unlock_and_close_lock(&self.file);
        if let Ok(mut list) = ACTIVE_INSTANCE_LOCKS.lock() {
            list.retain(|entry| !Arc::ptr_eq(entry, &self.file));
        }
    }
}

pub fn release_single_instance() {
    let locks = match ACTIVE_INSTANCE_LOCKS.lock() {
        Ok(mut list) => std::mem::take(&mut *list),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for lock in locks {
        unlock_and_close_lock(&lock);
    }
}

pub fn get_macos_app_support_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("BatteryDock");
    }
    if let Some(proj) = directories::ProjectDirs::from("com", "battery-dock", "BatteryDock") {
        return proj.data_local_dir().to_path_buf();
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/BatteryDock-{uid}"))
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "app support path is not a regular directory",
        ));
    }
    let uid = unsafe { libc::getuid() };
    if meta.uid() != uid {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "app support directory is not owned by current user",
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub fn acquire_single_instance(name: &str) -> (bool, Option<SingleInstanceGuard>) {
    let dir = get_macos_app_support_dir();
    if ensure_private_dir(&dir).is_err() {
        return (false, None);
    }
    let lock_path = dir.join(format!("{}.lock", name.replace('\\', "_").replace('/', "_")));

    let file = match fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)
    {
        Ok(f) => f,
        Err(_) => return (false, None),
    };

    let fd = file.as_raw_fd();
    let ret = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
    if ret == 0 {
        let shared = Arc::new(Mutex::new(Some(file)));
        match ACTIVE_INSTANCE_LOCKS.lock() {
            Ok(mut list) => list.push(Arc::clone(&shared)),
            Err(poisoned) => poisoned.into_inner().push(Arc::clone(&shared)),
        }
        (
            true,
            Some(SingleInstanceGuard {
                file: shared,
                _path: lock_path,
            }),
        )
    } else {
        (false, None)
    }
}

fn get_launch_agent_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join("com.battery-dock.plist"),
    )
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn build_notification_osascript_args(title: &str, message: &str) -> Vec<String> {
    let clean_title = title.replace('\0', "");
    let clean_msg = message.replace('\0', "");
    vec![
        "-e".to_string(),
        "on run argv".to_string(),
        "-e".to_string(),
        "display notification (item 2 of argv) with title (item 1 of argv)".to_string(),
        "-e".to_string(),
        "end run".to_string(),
        "--".to_string(),
        clean_title,
        clean_msg,
    ]
}

#[allow(clippy::result_unit_err)]
pub fn set_autostart(enable: bool) -> Result<(), ()> {
    let plist_path = match get_launch_agent_path() {
        Some(p) => p,
        None => return Err(()),
    };

    if enable {
        if let Some(parent) = plist_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let current_exe = match std::env::current_exe() {
            Ok(p) => p.to_string_lossy().to_string(),
            Err(_) => return Err(()),
        };

        let escaped_exe = xml_escape(&current_exe);

        let plist_content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.battery-dock</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>"#,
            escaped_exe
        );

        fs::write(&plist_path, plist_content).map_err(|_| ())?;
    } else if plist_path.exists() {
        let _ = fs::remove_file(&plist_path);
    }

    Ok(())
}

pub fn is_autostart_enabled() -> bool {
    get_launch_agent_path().is_some_and(|p| p.exists())
}

pub fn play_sound_chime() {
    // Try pleasant system ping/tink sound on macOS asynchronously
    let _ = Command::new("/usr/bin/afplay")
        .arg("/System/Library/Sounds/Tink.aiff")
        .spawn();
}

pub fn show_system_notification(title: &str, message: &str) {
    let args = build_notification_osascript_args(title, message);
    let _ = Command::new("osascript").args(args).spawn();
}

pub fn open_settings_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--settings").spawn();
    }
}

pub fn open_settings_and_check_updates() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .args(["--settings", "--check-updates"])
            .spawn();
    }
}

pub fn restart_app() {
    release_single_instance();
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).spawn();
    }
    std::process::exit(0);
}

pub fn load_embedded_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    None
}

const EMBEDDED_ICON_PNG: &[u8] = include_bytes!("../../assets/logo.png");

/// Configures macOS NSApplication activation policy and Dock icon.
/// - `is_background_agent = true`: hides from the macOS Dock (Menu Bar agent only).
/// - `is_background_agent = false`: shows in the macOS Dock with the BatteryDock icon (Settings window).
pub fn configure_macos_app_mode(is_background_agent: bool) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};

    let apply = move || unsafe {
        let Some(ns_app_cls) = AnyClass::get(c"NSApplication") else {
            return;
        };
        let app: *mut AnyObject = msg_send![ns_app_cls, sharedApplication];
        if app.is_null() {
            return;
        }
        // 1 = NSApplicationActivationPolicyAccessory (no Dock icon)
        // 0 = NSApplicationActivationPolicyRegular (normal Dock icon)
        let policy: isize = if is_background_agent { 1 } else { 0 };
        let _: Bool = msg_send![app, setActivationPolicy: policy];

        if !is_background_agent {
            if let (Some(ns_data_cls), Some(ns_image_cls)) =
                (AnyClass::get(c"NSData"), AnyClass::get(c"NSImage"))
            {
                let data: *mut AnyObject = msg_send![
                    ns_data_cls,
                    dataWithBytes: EMBEDDED_ICON_PNG.as_ptr() as *const std::ffi::c_void,
                    length: EMBEDDED_ICON_PNG.len()
                ];
                if !data.is_null() {
                    let alloc_img: *mut AnyObject = msg_send![ns_image_cls, alloc];
                    let img: *mut AnyObject = msg_send![alloc_img, initWithData: data];
                    if !img.is_null() {
                        let _: () = msg_send![app, setApplicationIconImage: img];
                        let _: () = msg_send![img, release];
                    }
                }
            }
            let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
        }
    };

    apply();
    dispatch2::DispatchQueue::main().exec_async(apply);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_xml_escape_special_chars() {
        assert_eq!(
            xml_escape("/Applications/A & B <C> \"D\" 'E'.app/BatteryDock"),
            "/Applications/A &amp; B &lt;C&gt; &quot;D&quot; &apos;E&apos;.app/BatteryDock"
        );
        assert_eq!(xml_escape("/usr/local/bin/battery-dock"), "/usr/local/bin/battery-dock");
    }

    #[test]
    fn test_build_notification_osascript_args_prevents_injection() {
        let payload_title = r#"Headset" & (do shell script "id") & ""#;
        let payload_msg = "Low\0 battery \"$(rm -rf /)\"";
        let args = build_notification_osascript_args(payload_title, payload_msg);

        assert_eq!(
            args,
            vec![
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                "--",
                r#"Headset" & (do shell script "id") & ""#,
                "Low battery \"$(rm -rf /)\"",
            ]
        );
        let sep_idx = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(sep_idx, 6);
        assert_eq!(args.len(), 9);
        assert!(args[..sep_idx].iter().all(|a| !a.contains("do shell script")));
        assert!(args[sep_idx + 1..].iter().all(|a| !a.contains('\0')));
    }

    #[test]
    fn test_build_notification_osascript_args_handles_leading_dash() {
        let args = build_notification_osascript_args("-e", "-n message");
        assert_eq!(args[6], "--");
        assert_eq!(args[7], "-e");
        assert_eq!(args[8], "-n message");
    }
}
