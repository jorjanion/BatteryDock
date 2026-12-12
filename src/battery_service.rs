use crate::config::AppConfig;
use crate::notifications::NotificationManager;
use batterydock_core::{
    build_hardware_diagnostics_report_with_meta, BatteryEngine, BatteryHistoryStore, DeviceBattery,
    EngineConfig,
};
use std::time::Duration;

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

    BatteryEngine::start_with_hook(engine_cfg, move |ctx| {
        if let Some(fresh_cfg) = AppConfig::try_load() {
            *ctx.poll_interval = Duration::from_secs(fresh_cfg.poll_interval_secs.max(1));
            cfg_cache = fresh_cfg;
        }

        apply_custom_device_names(ctx.devices, &cfg_cache);

        if enable_notifications {
            notification_mgr.check_and_notify(ctx.devices, &cfg_cache);
        }
    })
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
}
