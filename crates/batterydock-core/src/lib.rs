use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceType {
    Headset,
    Mouse,
    Keyboard,
    Gamepad,
    VRHeadset,
    Wheel,
    Camera,
    Phone,
    Unknown,
}

impl DeviceType {
    pub fn display_name(&self) -> &'static str {
        match self {
            DeviceType::Headset => "Headset",
            DeviceType::Mouse => "Mouse",
            DeviceType::Keyboard => "Keyboard",
            DeviceType::Gamepad => "Gamepad",
            DeviceType::VRHeadset => "VR Headset",
            DeviceType::Wheel => "Racing Wheel",
            DeviceType::Camera => "Camera",
            DeviceType::Phone => "Phone",
            DeviceType::Unknown => "Peripheral",
        }
    }

    pub fn guess_from_name(name: &str) -> Self {
        let lower = name.to_lowercase();
        if lower.contains("headset")
            || lower.contains("headphone")
            || lower.contains("earbud")
            || lower.contains("buds")
            || lower.contains("airpod")
            || lower.contains("wh-")
            || lower.contains("wf-")
            || lower.contains("wi-")
            || lower.contains("bose")
            || lower.contains("quietcomfort")
            || lower.contains("sennheiser")
            || lower.contains("momentum")
            || lower.contains("hands-free")
            || lower.contains("jbl")
            || lower.contains("g733")
            || lower.contains("g935")
            || lower.contains("g533")
            || lower.contains("g535")
            || lower.contains("g435")
            || lower.contains("barracuda")
            || lower.contains("blackshark")
            || lower.contains("arctis")
            || lower.contains("cloud")
            || lower.contains("hs6")
            || lower.contains("dark project")
        {
            DeviceType::Headset
        } else if lower.contains("mouse")
            || lower.contains("ratón")
            || lower.contains("g pro")
            || lower.contains("superlight")
            || lower.contains("g502")
            || lower.contains("g305")
            || lower.contains("g703")
            || lower.contains("g903")
            || lower.contains("viper")
            || lower.contains("deathadder")
            || lower.contains("basilisk")
            || lower.contains("mx master")
            || lower.contains("mx anywhere")
        {
            DeviceType::Mouse
        } else if lower.contains("keyboard")
            || lower.contains("teclado")
            || lower.contains("g915")
            || lower.contains("keychron")
            || lower.contains("blackwidow")
            || lower.contains("huntsman")
            || lower.contains("apex")
            || lower.contains("type 68")
            || lower.contains("type 84")
            || lower.contains("alumix")
        {
            DeviceType::Keyboard
        } else if lower.contains("controller")
            || lower.contains("mando")
            || lower.contains("gamepad")
            || lower.contains("xbox")
            || lower.contains("dualsense")
            || lower.contains("dualshock")
            || lower.contains("playstation")
            || lower.contains("switch pro")
            || lower.contains("8bitdo")
        {
            DeviceType::Gamepad
        } else if lower.contains("vr")
            || lower.contains("quest")
            || lower.contains("index")
            || lower.contains("vive")
            || lower.contains("oculus")
        {
            DeviceType::VRHeadset
        } else if lower.contains("wheel")
            || lower.contains("volante")
            || lower.contains("g29")
            || lower.contains("g923")
            || lower.contains("g920")
            || lower.contains("t300")
            || lower.contains("fanatec")
        {
            DeviceType::Wheel
        } else if lower.contains("camera") || lower.contains("cámara") || lower.contains("webcam")
        {
            DeviceType::Camera
        } else if lower.contains("iphone")
            || lower.contains("phone")
            || lower.contains("smartphone")
            || lower.contains("samsung")
            || lower.contains("galaxy")
            || lower.contains("pixel")
            || lower.contains("xiaomi")
            || lower.contains("redmi")
            || lower.contains("poco")
            || lower.contains("oneplus")
            || lower.contains("huawei")
            || lower.contains("honor")
            || lower.contains("realme")
            || lower.contains("oppo")
            || lower.contains("vivo")
            || lower.contains("nothing")
            || lower.contains("motorola")
            || lower.contains("moto ")
            || lower.contains("xperia")
            || lower.contains("tecno")
            || lower.contains("infinix")
            || lower.contains("meizu")
            || lower.contains("zenfone")
            || lower.contains("телефон")
            || lower.contains("смартфон")
            || lower.contains("móvil")
            || lower.contains("teléfono")
        {
            DeviceType::Phone
        } else {
            DeviceType::Unknown
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatterySource {
    BluetoothGatt,
    WindowsPnp,
    LogitechHidpp,
    XInput,
    DualSenseHid,
    RazerHid,
    RazerPaHid,
    VxeAtkHid,
    AtkSplitHid,
    TelinkHid,
    SonixHfdHid,
    NearlinkHid,
    SteelSeriesHid,
    CorsairHid,
    GenericHid,
    NintendoHid,
    AudioHeadsetHid,
    AppleIokit,
}

impl BatterySource {
    pub fn display_name(&self) -> &'static str {
        match self {
            BatterySource::BluetoothGatt => "Bluetooth GATT",
            BatterySource::WindowsPnp => "Windows PNP",
            BatterySource::LogitechHidpp => "Logitech LIGHTSPEED / HID++",
            BatterySource::XInput => "Xbox Wireless / XInput",
            BatterySource::DualSenseHid => "PlayStation DualSense / DualShock",
            BatterySource::RazerHid => "Razer HyperSpeed Wireless",
            BatterySource::RazerPaHid => "Razer BlackShark Wireless (PA)",
            BatterySource::VxeAtkHid => "VXE / ATK Wireless Mouse",
            BatterySource::AtkSplitHid => "ATK Split-Channel Wireless Mouse",
            BatterySource::TelinkHid => "Telink 2.4 GHz Wireless",
            BatterySource::SonixHfdHid => "Sonix / HFD 2.4 GHz Keyboard",
            BatterySource::NearlinkHid => "NearLink Wireless",
            BatterySource::SteelSeriesHid => "SteelSeries Quantum Wireless",
            BatterySource::CorsairHid => "Corsair SLIPSTREAM",
            BatterySource::GenericHid => "Universal HID Battery",
            BatterySource::NintendoHid => "Nintendo Switch",
            BatterySource::AudioHeadsetHid => "Wireless Audio Headset",
            BatterySource::AppleIokit => "Apple IOKit / Bluetooth",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceBattery {
    pub id: String,
    pub name: String,
    pub device_type: DeviceType,
    pub percentage: u8,
    pub is_charging: bool,
    pub is_connected: bool,
    pub source: BatterySource,
    #[serde(default)]
    pub is_asleep: bool,
    #[serde(default)]
    pub estimated_minutes_left: Option<u32>,
}

impl DeviceBattery {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        device_type: DeviceType,
        percentage: u8,
        is_charging: bool,
        is_connected: bool,
        source: BatterySource,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            device_type,
            percentage,
            is_charging,
            is_connected,
            source,
            is_asleep: false,
            estimated_minutes_left: None,
        }
    }
}

/// Timestamped collection of detected peripheral battery readings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatterySnapshot {
    pub timestamp_secs: u64,
    pub devices: Vec<DeviceBattery>,
}

pub trait BatteryCollector: Send + Sync {
    fn poll_devices(&self) -> Vec<DeviceBattery>;
}

type HidJob = Box<dyn FnOnce(&hidapi::HidApi) + Send>;

static HID_WORKER_TX: std::sync::OnceLock<crossbeam_channel::Sender<HidJob>> =
    std::sync::OnceLock::new();

const HID_INIT_RETRY_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(5);
const HID_REFRESH_COOLDOWN: std::time::Duration = std::time::Duration::from_millis(500);

static HID_CACHE_INVALIDATED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Requests that the next `with_hid_api` invocation refresh the HID device list
/// regardless of the coalesce cooldown.
pub(crate) fn invalidate_hid_device_cache() {
    HID_CACHE_INVALIDATED.store(true, std::sync::atomic::Ordering::Release);
}

fn should_refresh_hid_cache(
    invalidated: bool,
    last_refresh: Option<std::time::Instant>,
    now: std::time::Instant,
    cooldown: std::time::Duration,
) -> bool {
    invalidated || last_refresh.is_none_or(|t| now.saturating_duration_since(t) >= cooldown)
}

/// Runs `f` on a single dedicated HID worker thread with a long-lived `HidApi` instance.
/// On macOS, `IOHIDManager` in `hidapi` must remain on the same OS thread and avoid
/// repeated `hid_init`/`hid_exit` cycles.
pub fn with_hid_api<R: Send + 'static>(
    f: impl FnOnce(&hidapi::HidApi) -> R + Send + 'static,
) -> Option<R> {
    let tx = HID_WORKER_TX.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::unbounded::<HidJob>();
        std::thread::Builder::new()
            .name("hid-worker".to_string())
            .spawn(move || {
                let mut api_opt = hidapi::HidApi::new().ok();
                let mut last_init_attempt = std::time::Instant::now();
                let mut last_refresh = api_opt.as_ref().map(|_| std::time::Instant::now());
                if api_opt.is_some() {
                    // HidApi::new() already performs an initial device enumeration.
                    HID_CACHE_INVALIDATED.store(false, std::sync::atomic::Ordering::Release);
                }
                while let Ok(job) = rx.recv() {
                    if api_opt.is_none() && last_init_attempt.elapsed() >= HID_INIT_RETRY_COOLDOWN {
                        last_init_attempt = std::time::Instant::now();
                        api_opt = hidapi::HidApi::new().ok();
                        if api_opt.is_some() {
                            last_refresh = Some(std::time::Instant::now());
                            HID_CACHE_INVALIDATED
                                .store(false, std::sync::atomic::Ordering::Release);
                        }
                    }
                    if let Some(ref mut api) = api_opt {
                        let invalidated =
                            HID_CACHE_INVALIDATED.swap(false, std::sync::atomic::Ordering::AcqRel);
                        let now = std::time::Instant::now();
                        if should_refresh_hid_cache(
                            invalidated,
                            last_refresh,
                            now,
                            HID_REFRESH_COOLDOWN,
                        ) {
                            let _ = api.refresh_devices();
                            last_refresh = Some(std::time::Instant::now());
                        }
                        job(api);
                    }
                }
            })
            .expect("Failed to spawn HID worker thread");
        tx
    });

    let (res_tx, res_rx) = crossbeam_channel::bounded(1);
    let job: HidJob = Box::new(move |api| {
        let _ = res_tx.send(f(api));
    });
    tx.send(job).ok()?;
    res_rx.recv().ok()
}

pub mod audio_headsets;
#[cfg(windows)]
pub mod bluetooth;
pub mod diagnostics;
pub mod dualsense;
pub mod engine;
pub mod generic_hid;
pub mod history;
pub mod intelligence;
pub mod logitech_g435;
pub mod logitech_hidpp;
pub mod macos_iokit;
pub mod nearlink;
pub mod nintendo;
pub mod razer;
pub mod razer_pa;
pub mod sonix_hfd;
pub mod telink;
pub mod vxe_atk;
#[cfg(windows)]
pub mod xinput;

pub use diagnostics::{
    build_hardware_diagnostics_report, build_hardware_diagnostics_report_with_meta,
    redact_instance_id,
};
pub use engine::{
    collect_devices, default_collectors, poll_once, BatteryEngine, EngineConfig, PollHookContext,
};
pub use history::{BatteryHistoryStore, BatteryPoint};
pub use intelligence::{
    get_system_idle_seconds, is_audio_playback_active, BatteryIntelligence, DeviceStateTracker,
    HistorySample,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_device_type_guess() {
        assert_eq!(
            DeviceType::guess_from_name("Logitech G733 Gaming Headset"),
            DeviceType::Headset
        );
        assert_eq!(
            DeviceType::guess_from_name("Xbox Wireless Controller"),
            DeviceType::Gamepad
        );
        assert_eq!(
            DeviceType::guess_from_name("Logitech G PRO X Superlight"),
            DeviceType::Mouse
        );
        assert_eq!(
            DeviceType::guess_from_name("Logitech G915 TKL Wireless Mechanical Keyboard"),
            DeviceType::Keyboard
        );
        assert_eq!(
            DeviceType::guess_from_name("Sony WH-1000XM5"),
            DeviceType::Headset
        );
        assert_eq!(
            DeviceType::guess_from_name("Sony WH-CH720N"),
            DeviceType::Headset
        );
        assert_eq!(
            DeviceType::guess_from_name("WH-CH720N Hands-Free AG"),
            DeviceType::Headset
        );
        assert_eq!(
            DeviceType::guess_from_name(
                "Sony Interactive Entertainment Wireless Controller (DualSense)"
            ),
            DeviceType::Gamepad
        );
        assert_eq!(
            DeviceType::guess_from_name("Meta Quest 3"),
            DeviceType::VRHeadset
        );
        assert_eq!(
            DeviceType::guess_from_name("HS6 PRO"),
            DeviceType::Headset
        );
        assert_eq!(
            DeviceType::guess_from_name("Type 68 Magnetic Pro WH 2.4G"),
            DeviceType::Keyboard
        );
        assert_eq!(
            DeviceType::guess_from_name("iPhone 15 Pro"),
            DeviceType::Phone
        );
        assert_eq!(
            DeviceType::guess_from_name("Samsung Galaxy S24"),
            DeviceType::Phone
        );
        assert_eq!(
            DeviceType::guess_from_name("Xiaomi 14"),
            DeviceType::Phone
        );
        assert_eq!(
            DeviceType::guess_from_name("Pixel 9"),
            DeviceType::Phone
        );
        assert_eq!(
            DeviceType::guess_from_name("Samsung Galaxy Buds2 Pro"),
            DeviceType::Headset
        );
        assert_eq!(DeviceType::Headset.display_name(), "Headset");
        assert_eq!(DeviceType::VRHeadset.display_name(), "VR Headset");
        assert_eq!(DeviceType::Phone.display_name(), "Phone");
        assert_eq!(DeviceType::Unknown.display_name(), "Peripheral");
    }

    #[test]
    fn test_battery_snapshot_serialization() {
        let snapshot = BatterySnapshot {
            timestamp_secs: 1_700_000_000,
            devices: vec![DeviceBattery::new(
                "mouse_1",
                "Test Mouse",
                DeviceType::Mouse,
                84,
                false,
                true,
                BatterySource::RazerHid,
            )],
        };
        let encoded = toml::to_string(&snapshot).expect("serialize snapshot");
        let decoded: BatterySnapshot = toml::from_str(&encoded).expect("deserialize snapshot");
        assert_eq!(decoded, snapshot);
    }

    #[test]
    fn test_should_refresh_hid_cache_coalesces_within_cooldown() {
        let base = std::time::Instant::now();
        let cooldown = std::time::Duration::from_millis(500);

        assert!(should_refresh_hid_cache(false, None, base, cooldown));
        assert!(!should_refresh_hid_cache(
            false,
            Some(base),
            base + std::time::Duration::from_millis(100),
            cooldown
        ));
        assert!(should_refresh_hid_cache(
            true,
            Some(base),
            base + std::time::Duration::from_millis(100),
            cooldown
        ));
        assert!(should_refresh_hid_cache(
            false,
            Some(base),
            base + std::time::Duration::from_millis(500),
            cooldown
        ));
    }
}
