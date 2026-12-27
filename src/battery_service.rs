use crate::config::AppConfig;
use crate::notifications::NotificationManager;
use batterydock_core::{
    build_hardware_diagnostics_report_with_meta, BatteryEngine, BatteryHistoryStore,
    BatterySnapshot, DeviceBattery, EngineConfig,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static SNAPSHOT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
const REFRESH_SIGNAL_POLL_INTERVAL: Duration = Duration::from_millis(300);

fn atomic_write_bytes(path: &Path, ext: &str, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let seq = SNAPSHOT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_extension(format!("{ext}.{}.{seq}.tmp", std::process::id()));
    if fs::write(&tmp_path, bytes).is_ok() {
        if fs::rename(&tmp_path, path).is_ok() {
            return;
        }
        let _ = fs::remove_file(&tmp_path);
    }
    let _ = fs::write(path, bytes);
}

fn save_live_snapshot_to_path(snapshot: &BatterySnapshot, path: &Path) {
    if let Ok(json) = serde_json::to_vec(snapshot) {
        atomic_write_bytes(path, "json", &json);
    }
}

fn load_live_snapshot_from_path(
    path: &Path,
    now_secs: u64,
    max_age_secs: u64,
) -> Option<Vec<DeviceBattery>> {
    let bytes = fs::read(path).ok()?;
    let snapshot: BatterySnapshot = serde_json::from_slice(&bytes).ok()?;
    if now_secs.abs_diff(snapshot.timestamp_secs) > max_age_secs {
        return None;
    }
    Some(snapshot.devices)
}

/// Loads the latest live battery snapshot published by the main BatteryDock process
/// if it exists, parses cleanly, and is no older than `max_age_secs`.
pub fn load_live_snapshot(max_age_secs: u64) -> Option<Vec<DeviceBattery>> {
    let now_secs = BatteryHistoryStore::now_unix_secs();
    load_live_snapshot_from_path(&AppConfig::live_snapshot_path(), now_secs, max_age_secs)
}

fn signal_refresh_at_path(path: &Path) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    atomic_write_bytes(path, "signal", stamp.to_string().as_bytes());
}

/// Signals the main BatteryDock process to perform an immediate battery refresh.
pub fn signal_main_refresh() {
    signal_refresh_at_path(&AppConfig::refresh_signal_path());
}

fn read_signal_stamp(path: &Path) -> Option<(Option<SystemTime>, Vec<u8>)> {
    let mtime = fs::metadata(path).ok().and_then(|m| m.modified().ok());
    let contents = fs::read(path).ok()?;
    Some((mtime, contents))
}

fn spawn_refresh_signal_watcher(engine: BatteryEngine) {
    let signal_path = AppConfig::refresh_signal_path();
    let mut last_seen = read_signal_stamp(&signal_path);
    std::thread::Builder::new()
        .name("refresh-signal-watcher".to_string())
        .spawn(move || loop {
            std::thread::sleep(REFRESH_SIGNAL_POLL_INTERVAL);
            let current = read_signal_stamp(&signal_path);
            if current.is_some() && current != last_seen {
                last_seen = current;
                engine.trigger_refresh();
            }
        })
        .ok();
}

fn apply_custom_device_names(devices: &mut [DeviceBattery], config: &AppConfig) {
    for dev in devices.iter_mut() {
        if let Some(cfg) = config.device_configs.get(&dev.id) {
            if let Some(ref custom_name) = cfg.custom_name {
                if !custom_name.trim().is_empty() {
                    dev.name = custom_name.clone();
                }
            }
        }
    }
}

pub fn start_app_engine(
    initial_poll_interval: Duration,
    enable_notifications: bool,
) -> BatteryEngine {
    let engine_cfg = EngineConfig {
        poll_interval: initial_poll_interval.max(Duration::from_secs(1)),
        disconnect_debounce_polls: 3,
        enable_intelligence: true,
        history_path: enable_notifications.then(AppConfig::history_path),
    };

    let mut cfg_cache = AppConfig::try_load().unwrap_or_default();
    let mut notification_mgr = NotificationManager::new();
    let live_snapshot_path = enable_notifications.then(AppConfig::live_snapshot_path);

    let engine = BatteryEngine::start_with_hook(engine_cfg, move |ctx| {
        if let Some(fresh_cfg) = AppConfig::try_load() {
            *ctx.poll_interval = Duration::from_secs(fresh_cfg.poll_interval_secs.max(1));
            cfg_cache = fresh_cfg;
        }

        apply_custom_device_names(ctx.devices, &cfg_cache);

        if let Some(ref snapshot_path) = live_snapshot_path {
            let snapshot = BatterySnapshot {
                timestamp_secs: BatteryHistoryStore::now_unix_secs(),
                devices: ctx.devices.clone(),
            };
            save_live_snapshot_to_path(&snapshot, snapshot_path);
        }

        if enable_notifications {
            notification_mgr.check_and_notify(ctx.devices, &cfg_cache);
        }
    });

    if enable_notifications {
        spawn_refresh_signal_watcher(engine.clone());
    }

    engine
}

pub fn load_app_history() -> BatteryHistoryStore {
    BatteryHistoryStore::load_from_path(&AppConfig::history_path())
}

pub fn build_app_diagnostics_report(devices: &[DeviceBattery]) -> String {
    build_hardware_diagnostics_report_with_meta(devices, "BatteryDock", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeviceAlertConfig;
    use batterydock_core::{BatterySource, DeviceType};

    #[test]
    fn test_apply_custom_device_names_overrides_non_empty_custom_name() {
        let mut config = AppConfig::default();
        config.device_configs.insert(
            "mouse_1".to_string(),
            DeviceAlertConfig {
                custom_name: Some("Work Mouse".to_string()),
                ..Default::default()
            },
        );
        config.device_configs.insert(
            "headset_1".to_string(),
            DeviceAlertConfig {
                custom_name: Some("   ".to_string()),
                ..Default::default()
            },
        );

        let mut devices = vec![
            DeviceBattery::new(
                "mouse_1",
                "Original Mouse",
                DeviceType::Mouse,
                80,
                false,
                true,
                BatterySource::LogitechHidpp,
            ),
            DeviceBattery::new(
                "headset_1",
                "Original Headset",
                DeviceType::Headset,
                60,
                false,
                true,
                BatterySource::AudioHeadsetHid,
            ),
        ];

        apply_custom_device_names(&mut devices, &config);
        assert_eq!(devices[0].name, "Work Mouse");
        assert_eq!(devices[1].name, "Original Headset");
    }

    #[test]
    fn test_live_snapshot_atomic_save_load_and_staleness() {
        let dir = std::env::temp_dir().join(format!(
            "batterydock_live_snapshot_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("live_snapshot.json");

        let dev = DeviceBattery::new(
            "kbd_1",
            "Test Keyboard",
            DeviceType::Keyboard,
            77,
            true,
            true,
            BatterySource::SonixHfdHid,
        );
        let snap = BatterySnapshot {
            timestamp_secs: 1_000_000,
            devices: vec![dev.clone()],
        };
        save_live_snapshot_to_path(&snap, &path);

        // Fresh snapshot loads cleanly
        let loaded = load_live_snapshot_from_path(&path, 1_000_010, 15)
            .expect("Expected fresh snapshot to load");
        assert_eq!(loaded, vec![dev]);

        // Exact boundary still valid
        assert!(load_live_snapshot_from_path(&path, 1_000_015, 15).is_some());

        // Expired snapshot returns None
        assert!(load_live_snapshot_from_path(&path, 1_000_016, 15).is_none());

        // Far-future timestamp skew returns None
        assert!(load_live_snapshot_from_path(&path, 999_900, 15).is_none());

        // Corrupt JSON returns None
        fs::write(&path, "{not valid json").unwrap();
        assert!(load_live_snapshot_from_path(&path, 1_000_000, 15).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_refresh_signal_updates_stamp() {
        let dir = std::env::temp_dir().join(format!(
            "batterydock_refresh_sig_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("refresh.signal");

        assert!(read_signal_stamp(&path).is_none());
        signal_refresh_at_path(&path);
        let first = read_signal_stamp(&path).expect("Expected first signal");

        std::thread::sleep(Duration::from_millis(5));
        signal_refresh_at_path(&path);
        let second = read_signal_stamp(&path).expect("Expected second signal");
        assert_ne!(first, second);

        let _ = fs::remove_dir_all(&dir);
    }
}
