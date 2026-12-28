use super::audio_headsets::AudioHeadsetCollector;
#[cfg(windows)]
use super::bluetooth::BluetoothBatteryCollector;
use super::dualsense::DualSenseCollector;
use super::generic_hid::GenericHidCollector;
use super::history::BatteryHistoryStore;
use super::intelligence::BatteryIntelligence;
use super::logitech_g435::LogitechG435Collector;
use super::logitech_hidpp::LogitechHidppCollector;
#[cfg(target_os = "macos")]
use super::macos_iokit::AppleIokitCollector;
use super::nearlink::NearlinkCollector;
use super::nintendo::NintendoCollector;
use super::razer::RazerCollector;
use super::razer_pa::RazerPaCollector;
use super::sonix_hfd::SonixHfdCollector;
use super::telink::TelinkCollector;
use super::vxe_atk::{AtkSplitCollector, VxeAtkCollector};
#[cfg(windows)]
use super::xinput::XInputCollector;
use super::{BatteryCollector, BatterySnapshot, DeviceBattery};
use crossbeam_channel::{Receiver, Sender};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MIN_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Configuration options for [`BatteryEngine`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Interval between background polls (clamped to at least 1 second).
    pub poll_interval: Duration,
    /// Number of consecutive missed polls before a transient disappeared device is dropped.
    pub disconnect_debounce_polls: u8,
    /// Whether to estimate sleep state and remaining battery time.
    pub enable_intelligence: bool,
    /// Optional path to persist a 24h `BatteryHistoryStore` TOML file.
    pub history_path: Option<PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(4),
            disconnect_debounce_polls: 3,
            enable_intelligence: true,
            history_path: None,
        }
    }
}

/// Mutable context passed to the optional post-poll hook in [`BatteryEngine::start_with_hook`].
pub struct PollHookContext<'a> {
    pub devices: &'a mut Vec<DeviceBattery>,
    pub poll_interval: &'a mut Duration,
}

struct EngineLifecycle {
    is_running: AtomicBool,
    refresh_sender: Sender<()>,
}

impl Drop for EngineLifecycle {
    fn drop(&mut self) {
        self.is_running.store(false, Ordering::Release);
        let _ = self.refresh_sender.try_send(());
    }
}

/// Builds the default ordered list of platform hardware battery collectors.
pub fn default_collectors() -> Vec<Box<dyn BatteryCollector>> {
    vec![
        Box::new(LogitechHidppCollector::new()),
        // G435 LIGHTSPEED receivers (046D:0ACB / 046D:0ADF) do not speak HID++ and are
        // skipped by LogitechHidppCollector so they are handled via their dedicated bridge.
        Box::new(LogitechG435Collector::new()),
        Box::new(RazerCollector::new()),
        // Registered right after RazerCollector: RazerCollector gives up on these
        // receivers at send_feature_report(), so this collector gets the next look.
        // The PA family exposes no feature reports and needs its interrupt path.
        Box::new(RazerPaCollector::new()),
        // VXE/ATK mice expose no feature reports on their command channel, so the
        // query frame has to travel over interrupt writes.
        Box::new(VxeAtkCollector::new()),
        // Split-channel ATK receivers answer on a separate 0xFF01 collection, so the
        // interrupt-only collector above closes their command handle without a reply.
        Box::new(AtkSplitCollector::new()),
        Box::new(TelinkCollector::new()),
        Box::new(SonixHfdCollector::new()),
        Box::new(NearlinkCollector::new()),
        Box::new(GenericHidCollector::new()),
        Box::new(AudioHeadsetCollector::new()),
        #[cfg(windows)]
        Box::new(XInputCollector::new()),
        Box::new(DualSenseCollector::new()),
        Box::new(NintendoCollector::new()),
        #[cfg(windows)]
        Box::new(BluetoothBatteryCollector::new()),
        #[cfg(target_os = "macos")]
        Box::new(AppleIokitCollector::new()),
    ]
}

/// Polls all provided collectors and deduplicates detected devices by `id` in collector order.
pub fn collect_devices(collectors: &[Box<dyn BatteryCollector>]) -> Vec<DeviceBattery> {
    // Coalesce HID enumeration across all collectors in this poll cycle.
    super::invalidate_hid_device_cache();

    let mut all_devices: Vec<DeviceBattery> = Vec::new();
    let mut seen_ids = HashSet::new();

    for collector in collectors {
        let devices = collector.poll_devices();
        for dev in devices {
            if !seen_ids.contains(&dev.id) {
                seen_ids.insert(dev.id.clone());
                all_devices.push(dev);
            }
        }
    }
    all_devices
}

/// Performs a single synchronous poll across all default collectors and returns a timestamped snapshot.
pub fn poll_once() -> BatterySnapshot {
    let collectors = default_collectors();
    let devices = collect_devices(&collectors);
    BatterySnapshot {
        timestamp_secs: BatteryHistoryStore::now_unix_secs(),
        devices,
    }
}

/// Background peripheral battery polling engine.
///
/// Cloning `BatteryEngine` shares the underlying worker thread; the worker stops automatically
/// when the final clone is dropped.
#[derive(Clone)]
pub struct BatteryEngine {
    update_receiver: Receiver<Vec<DeviceBattery>>,
    refresh_sender: Sender<()>,
    poll_interval_ms: Arc<AtomicU64>,
    latest_snapshot: Arc<Mutex<BatterySnapshot>>,
    _lifecycle: Arc<EngineLifecycle>,
}

impl BatteryEngine {
    pub fn start(poll_interval: Duration) -> Self {
        Self::start_with_config(EngineConfig {
            poll_interval,
            ..Default::default()
        })
    }

    pub fn start_with_config(config: EngineConfig) -> Self {
        Self::start_with_hook(config, |_| {})
    }

    pub fn start_with_hook<F>(config: EngineConfig, on_poll: F) -> Self
    where
        F: FnMut(&mut PollHookContext<'_>) + Send + 'static,
    {
        Self::start_with_collectors_and_hook(default_collectors(), config, on_poll)
    }

    fn start_with_collectors_and_hook<F>(
        collectors: Vec<Box<dyn BatteryCollector>>,
        config: EngineConfig,
        mut on_poll: F,
    ) -> Self
    where
        F: FnMut(&mut PollHookContext<'_>) + Send + 'static,
    {
        let (update_sender, update_receiver) = crossbeam_channel::bounded(1);
        let (refresh_sender, refresh_receiver) = crossbeam_channel::bounded(1);
        let initial_interval = config.poll_interval.max(MIN_POLL_INTERVAL);
        let poll_interval_ms = Arc::new(AtomicU64::new(initial_interval.as_millis() as u64));
        let interval_clone = poll_interval_ms.clone();

        let latest_snapshot = Arc::new(Mutex::new(BatterySnapshot {
            timestamp_secs: 0,
            devices: Vec::new(),
        }));
        let latest_clone = latest_snapshot.clone();

        let lifecycle = Arc::new(EngineLifecycle {
            is_running: AtomicBool::new(true),
            refresh_sender: refresh_sender.clone(),
        });
        let lifecycle_clone = lifecycle.clone();
        let receiver_drain = update_receiver.clone();

        thread::spawn(move || {
            let mut intelligence = BatteryIntelligence::new();
            let mut history_store = config
                .history_path
                .as_deref()
                .map(BatteryHistoryStore::load_from_path);
            let mut device_cache: HashMap<String, (DeviceBattery, u8)> = HashMap::new();

            let mut poll_and_dispatch = || {
                let mut devices = collect_devices(&collectors);
                Self::apply_disconnect_debounce(
                    &mut devices,
                    &mut device_cache,
                    config.disconnect_debounce_polls,
                );

                if config.enable_intelligence {
                    intelligence.process(&mut devices);
                }

                let mut current_interval =
                    Duration::from_millis(interval_clone.load(Ordering::Relaxed).max(1000));
                {
                    let mut ctx = PollHookContext {
                        devices: &mut devices,
                        poll_interval: &mut current_interval,
                    };
                    on_poll(&mut ctx);
                }
                let clamped_interval = current_interval.max(MIN_POLL_INTERVAL);
                interval_clone.store(clamped_interval.as_millis() as u64, Ordering::Relaxed);

                let now_secs = BatteryHistoryStore::now_unix_secs();
                if let (Some(ref mut hist), Some(ref path)) =
                    (&mut history_store, &config.history_path)
                {
                    if hist.record_snapshot(&devices, now_secs) {
                        hist.save_to_path(path);
                    }
                }

                if let Ok(mut guard) = latest_clone.lock() {
                    *guard = BatterySnapshot {
                        timestamp_secs: now_secs,
                        devices: devices.clone(),
                    };
                }

                // Keep channel bounded to 1 latest snapshot even when consumers are idle
                while receiver_drain.try_recv().is_ok() {}
                let _ = update_sender.try_send(devices);
            };

            // Initial poll immediately
            poll_and_dispatch();

            while lifecycle_clone.is_running.load(Ordering::Acquire) {
                let wait_dur =
                    Duration::from_millis(interval_clone.load(Ordering::Relaxed).max(1000));
                // Wait for either the timer or a manual refresh / shutdown signal
                crossbeam_channel::select! {
                    recv(refresh_receiver) -> _ => {
                        if !lifecycle_clone.is_running.load(Ordering::Acquire) {
                            break;
                        }
                        poll_and_dispatch();
                    }
                    default(wait_dur) => {
                        if !lifecycle_clone.is_running.load(Ordering::Acquire) {
                            break;
                        }
                        poll_and_dispatch();
                    }
                }
            }
        });

        Self {
            update_receiver,
            refresh_sender,
            poll_interval_ms,
            latest_snapshot,
            _lifecycle: lifecycle,
        }
    }

    /// Keeps a recently-seen device visible for up to `max_consecutive_misses` missed polls
    /// so transient HID++/Bluetooth read timeouts do not cause UI flickering.
    fn apply_disconnect_debounce(
        devices: &mut Vec<DeviceBattery>,
        cache: &mut HashMap<String, (DeviceBattery, u8)>,
        max_consecutive_misses: u8,
    ) {
        if max_consecutive_misses == 0 {
            cache.clear();
            return;
        }

        let present_ids: HashSet<String> = devices.iter().map(|d| d.id.clone()).collect();

        for dev in devices.iter() {
            cache.insert(dev.id.clone(), (dev.clone(), 0));
        }

        let mut expired = Vec::new();
        for (id, (cached_dev, misses)) in cache.iter_mut() {
            if !present_ids.contains(id) {
                *misses = misses.saturating_add(1);
                if *misses <= max_consecutive_misses {
                    devices.push(cached_dev.clone());
                } else {
                    expired.push(id.clone());
                }
            }
        }
        for id in expired {
            cache.remove(&id);
        }
    }

    #[cfg(test)]
    fn execute_poll(
        collectors: &[Box<dyn BatteryCollector>],
        sender: &Sender<Vec<DeviceBattery>>,
        latest_devices: &Mutex<Vec<DeviceBattery>>,
    ) {
        let mut all_devices = collect_devices(collectors);
        let mut intel = BatteryIntelligence::new();
        intel.process(&mut all_devices);
        if let Ok(mut guard) = latest_devices.lock() {
            *guard = all_devices.clone();
        }
        let _ = sender.send(all_devices);
    }

    pub fn set_poll_interval(&self, interval: Duration) {
        let clamped = interval.max(MIN_POLL_INTERVAL);
        self.poll_interval_ms
            .store(clamped.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn receiver(&self) -> &Receiver<Vec<DeviceBattery>> {
        &self.update_receiver
    }

    pub fn latest_snapshot(&self) -> Vec<DeviceBattery> {
        self.latest_snapshot
            .lock()
            .map(|g| g.devices.clone())
            .unwrap_or_default()
    }

    pub fn latest_battery_snapshot(&self) -> BatterySnapshot {
        self.latest_snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or(BatterySnapshot {
                timestamp_secs: 0,
                devices: Vec::new(),
            })
    }

    pub fn trigger_refresh(&self) {
        let _ = self.refresh_sender.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_battery_engine_polls_devices() {
        let collectors: Vec<Box<dyn BatteryCollector>> = vec![
            Box::new(LogitechHidppCollector::new()),
            #[cfg(windows)]
            Box::new(XInputCollector::new()),
            Box::new(DualSenseCollector::new()),
            #[cfg(windows)]
            Box::new(BluetoothBatteryCollector::new()),
            #[cfg(target_os = "macos")]
            Box::new(AppleIokitCollector::new()),
        ];
        let (sender, receiver) = crossbeam_channel::unbounded();
        let latest = Mutex::new(Vec::new());
        BatteryEngine::execute_poll(&collectors, &sender, &latest);
        let devices = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("Failed to poll");
        assert_eq!(*latest.lock().unwrap(), devices);
        println!("=== Detected devices count: {} ===", devices.len());
        for d in &devices {
            println!(
                "Detected Device: {} ({}%) [charging: {}]",
                d.name, d.percentage, d.is_charging
            );
        }
    }

    #[test]
    fn test_disconnect_debounce_prevents_transient_flicker() {
        use crate::{BatterySource, DeviceType};

        let mut cache = HashMap::new();
        let dev = DeviceBattery::new(
            "logi_g733",
            "Logitech G733",
            DeviceType::Headset,
            80,
            false,
            true,
            BatterySource::LogitechHidpp,
        );

        let mut poll1 = vec![dev.clone()];
        BatteryEngine::apply_disconnect_debounce(&mut poll1, &mut cache, 3);
        assert_eq!(poll1.len(), 1);

        // 3 consecutive missed polls should retain the cached device
        for _ in 0..3 {
            let mut missed = Vec::new();
            BatteryEngine::apply_disconnect_debounce(&mut missed, &mut cache, 3);
            assert_eq!(missed.len(), 1);
        }

        // 4th consecutive missed poll expires the device
        let mut expired = Vec::new();
        BatteryEngine::apply_disconnect_debounce(&mut expired, &mut cache, 3);
        assert!(expired.is_empty());
    }

    #[test]
    fn test_engine_hook_runs_and_modifies_devices_and_interval() {
        use crate::{BatterySource, DeviceType};

        let cfg = EngineConfig {
            poll_interval: Duration::from_secs(30),
            disconnect_debounce_polls: 0,
            enable_intelligence: false,
            history_path: None,
        };
        let engine = BatteryEngine::start_with_collectors_and_hook(Vec::new(), cfg, |ctx| {
            ctx.devices.push(DeviceBattery::new(
                "hook_dev",
                "Hook Device",
                DeviceType::Mouse,
                91,
                false,
                true,
                BatterySource::GenericHid,
            ));
            *ctx.poll_interval = Duration::from_secs(12);
        });

        let devices = engine
            .receiver()
            .recv_timeout(Duration::from_secs(2))
            .expect("Expected initial poll snapshot");
        assert!(devices
            .iter()
            .any(|d| d.id == "hook_dev" && d.percentage == 91));
        assert_eq!(engine.poll_interval_ms.load(Ordering::Relaxed), 12_000);
        let snap = engine.latest_battery_snapshot();
        assert!(snap.timestamp_secs > 0);
        assert!(snap.devices.iter().any(|d| d.id == "hook_dev"));
    }
}
