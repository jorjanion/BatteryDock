use super::{BatterySource, DeviceBattery, DeviceType};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const POLL_SUSPEND_GAP: Duration = Duration::from_secs(300);

static DEVICE_ACTIVITY: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

/// Records that a peripheral with `device_id` reported live input/motion activity right now.
pub(crate) fn record_device_activity(device_id: &str) {
    record_device_activity_at(device_id, Instant::now());
}

fn record_device_activity_at(device_id: &str, now: Instant) {
    let map = DEVICE_ACTIVITY.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        guard.insert(device_id.to_string(), now);
    }
}

fn recent_device_activity_secs(device_id: &str, now: Instant) -> Option<u64> {
    let map = DEVICE_ACTIVITY.get()?;
    let guard = map.lock().ok()?;
    let last = *guard.get(device_id)?;
    Some(now.saturating_duration_since(last).as_secs())
}

#[derive(Debug, Clone)]
pub struct HistorySample {
    pub timestamp: Instant,
    pub percentage: u8,
    pub is_charging: bool,
}

#[derive(Debug, Clone, Copy)]
struct UpdateContext {
    now: Instant,
    percentage: u8,
    is_charging: bool,
    dev_type: DeviceType,
    source: BatterySource,
    system_idle_secs: u64,
    device_active: bool,
}

#[derive(Debug, Clone)]
pub struct DeviceStateTracker {
    pub samples: VecDeque<HistorySample>,
    pub last_active: Instant,
    pub last_percentage: u8,
    pub last_charging: bool,
    pub is_asleep: bool,
}

impl DeviceStateTracker {
    pub fn new(initial_pct: u8, initial_charging: bool) -> Self {
        Self::new_at(Instant::now(), initial_pct, initial_charging)
    }

    fn new_at(now: Instant, initial_pct: u8, initial_charging: bool) -> Self {
        let mut samples = VecDeque::new();
        samples.push_back(HistorySample {
            timestamp: now,
            percentage: initial_pct,
            is_charging: initial_charging,
        });
        Self {
            samples,
            last_active: now,
            last_percentage: initial_pct,
            last_charging: initial_charging,
            is_asleep: false,
        }
    }

    pub fn update(
        &mut self,
        percentage: u8,
        is_charging: bool,
        dev_type: DeviceType,
        source: BatterySource,
    ) {
        let system_idle_secs = get_system_idle_seconds().unwrap_or(0);
        self.update_with_context(
            UpdateContext {
                now: Instant::now(),
                percentage,
                is_charging,
                dev_type,
                source,
                system_idle_secs,
                device_active: false,
            },
            || is_audio_playback_active().unwrap_or(false),
        );
    }

    fn update_with_context(
        &mut self,
        ctx: UpdateContext,
        audio_playback_active: impl FnOnce() -> bool,
    ) {
        let UpdateContext {
            now,
            percentage,
            is_charging,
            dev_type,
            source,
            system_idle_secs,
            device_active,
        } = ctx;
        let was_asleep = self.is_asleep;
        let charging_changed = is_charging != self.last_charging;
        // 1. If battery percentage or charging status changed, or device is charging, it is active
        if percentage != self.last_percentage || charging_changed || is_charging {
            self.last_active = now;
            self.is_asleep = false;
        }
        // Reset estimation window when switching between charging and discharging
        if charging_changed {
            self.samples.clear();
        }

        // 2. Sleep detection heuristic
        if !is_charging {
            match dev_type {
                DeviceType::Mouse | DeviceType::Keyboard => {
                    if device_active || system_idle_secs < 120 {
                        // User was active in the last 2 minutes -> awake
                        self.last_active = now;
                        self.is_asleep = false;
                    } else if system_idle_secs >= 300
                        && now.duration_since(self.last_active) >= Duration::from_secs(300)
                    {
                        // System has been idle for >= 5 minutes without charging -> sleep mode
                        self.is_asleep = true;
                    }
                }
                DeviceType::Gamepad | DeviceType::Wheel | DeviceType::VRHeadset => {
                    // Gaming/immersion peripherals (gamepads, wheels, VR headsets) do not reset
                    // Windows GetLastInputInfo(), and many report battery in coarse steps.
                    // Keep awake while controller input/motion is reported, keyboard/mouse are
                    // active, or system audio (e.g. game/VR/cutscene) is playing.
                    if device_active || system_idle_secs < 120 || audio_playback_active() {
                        self.last_active = now;
                        self.is_asleep = false;
                    } else if is_bluetooth_source(source) {
                        // Connected Bluetooth peripherals disappear when powered off or disconnected.
                        self.last_active = now;
                        self.is_asleep = false;
                    } else if system_idle_secs >= 1200
                        && now.duration_since(self.last_active) >= Duration::from_secs(1200)
                    {
                        self.is_asleep = true;
                    }
                }
                _ if is_bluetooth_source(source) => {
                    // Connected Bluetooth devices disappear when powered off or disconnected.
                    // Never mark them asleep solely because quantized battery percentage hasn't changed.
                    self.last_active = now;
                    self.is_asleep = false;
                }
                DeviceType::Headset => {
                    // Non-Bluetooth headsets (e.g. 2.4 GHz USB dongles):
                    // Keep awake while the user is active (skipping audio COM check) or while audio is playing.
                    if system_idle_secs < 120 || audio_playback_active() {
                        self.last_active = now;
                        self.is_asleep = false;
                    } else if system_idle_secs >= 1200
                        && now.duration_since(self.last_active) >= Duration::from_secs(1200)
                    {
                        self.is_asleep = true;
                    }
                }
                _ => {
                    // Other non-Bluetooth peripherals (Camera, Phone, Unknown)
                    if system_idle_secs < 120 {
                        self.last_active = now;
                        self.is_asleep = false;
                    } else if system_idle_secs >= 1200
                        && now.duration_since(self.last_active) >= Duration::from_secs(1200)
                    {
                        self.is_asleep = true;
                    }
                }
            }
        }

        // Reset estimation window when waking from sleep so idle sleep duration does not
        // dilute the active discharge rate.
        if was_asleep && !self.is_asleep {
            self.samples.clear();
        }

        // 3. Record history sample while awake (skip while asleep so sleep intervals do not
        // stretch active discharge elapsed time).
        if !self.is_asleep {
            let should_record = self.samples.back().is_none_or(|last| {
                last.percentage != percentage
                    || last.is_charging != is_charging
                    || now.saturating_duration_since(last.timestamp) >= Duration::from_secs(30)
            });

            if should_record {
                self.samples.push_back(HistorySample {
                    timestamp: now,
                    percentage,
                    is_charging,
                });
            }

            // Keep maximum 2 hours of history (allows coarse quantized devices like DualSense
            // to capture multiple 10% transitions within the window).
            while let Some(front) = self.samples.front() {
                if now.saturating_duration_since(front.timestamp) > Duration::from_secs(7200)
                    && self.samples.len() > 1
                {
                    self.samples.pop_front();
                } else {
                    break;
                }
            }
        }

        self.last_percentage = percentage;
        self.last_charging = is_charging;
    }

    fn contiguous_samples(&self, is_charging: bool) -> impl Iterator<Item = &HistorySample> {
        let start_idx = self
            .samples
            .iter()
            .rposition(|s| s.is_charging != is_charging)
            .map_or(0, |idx| idx + 1);
        self.samples.iter().skip(start_idx)
    }

    fn empirical_rate_per_sec(&self, is_charging: bool) -> Option<(f64, bool)> {
        let mut iter = self.contiguous_samples(is_charging);
        let first = iter.next()?;
        let mut prev = first;
        let mut last = first;
        let mut transitions: usize = 0;
        let mut max_step: u8 = 0;
        let mut first_transition: Option<&HistorySample> = None;
        let mut last_transition: Option<&HistorySample> = None;

        for sample in iter {
            let step = if is_charging {
                sample.percentage.saturating_sub(prev.percentage)
            } else {
                prev.percentage.saturating_sub(sample.percentage)
            };
            if step > 0 {
                transitions += 1;
                max_step = max_step.max(step);
                if first_transition.is_none() {
                    first_transition = Some(sample);
                }
                last_transition = Some(sample);
            }
            prev = sample;
            last = sample;
        }

        // Quantized sensors (e.g. DualSense 10% steps, Nintendo 30%, Bluetooth 10%) only reveal
        // the arbitrary remaining slice of the initial bucket on their first transition.
        // Require at least two transitions and measure between the first and latest transition.
        let (start, end, is_quantized) = if max_step >= 5 {
            if transitions < 2 {
                return None;
            }
            (first_transition?, last_transition?, true)
        } else {
            (first, last, false)
        };

        let pct_delta = if is_charging {
            end.percentage.checked_sub(start.percentage)?
        } else {
            start.percentage.checked_sub(end.percentage)?
        };
        if pct_delta == 0 {
            return None;
        }

        let elapsed_secs = end.timestamp.saturating_duration_since(start.timestamp).as_secs();
        if elapsed_secs < 60 {
            return None;
        }

        let rate_per_sec = (pct_delta as f64) / (elapsed_secs as f64);
        if rate_per_sec <= 0.0 {
            return None;
        }

        let high_confidence = if is_quantized {
            elapsed_secs >= 300
        } else {
            pct_delta >= 2 && elapsed_secs >= 300
        };
        Some((rate_per_sec, high_confidence))
    }

    pub fn estimate_minutes(
        &self,
        percentage: u8,
        is_charging: bool,
        dev_type: DeviceType,
    ) -> Option<u32> {
        if is_charging {
            if percentage >= 100 {
                return Some(0);
            }
            let remaining_pct = (100 - percentage) as u32;

            // Check if we have empirical charging rate within the current charging session
            if let Some((rate_per_sec, _)) = self.empirical_rate_per_sec(true) {
                let secs_left = (remaining_pct as f64) / rate_per_sec;
                let mins = (secs_left / 60.0).round() as u32;
                return Some(mins.clamp(2, 360));
            }

            // Baseline charging rate: ~1.4 mins per 1%
            let baseline_mins = (remaining_pct * 7) / 5;
            Some(baseline_mins.clamp(2, 240))
        } else {
            if percentage == 0 {
                return Some(0);
            }

            // Check if we have empirical discharge rate within the current discharging session
            let empirical_rate = self.empirical_rate_per_sec(false).map(|(rate_per_sec, high_conf)| {
                let secs_left = (percentage as f64) / rate_per_sec;
                ((secs_left / 60.0).round() as u32, high_conf)
            });

            // Baseline hours per device category
            let baseline_hours = match dev_type {
                DeviceType::Mouse => 45,
                DeviceType::Keyboard => 60,
                DeviceType::Headset => 24,
                DeviceType::Gamepad => 12,
                DeviceType::VRHeadset => 3,
                DeviceType::Wheel => 20,
                DeviceType::Phone => 24,
                DeviceType::Camera | DeviceType::Unknown => 10,
            };
            let baseline_mins = (percentage as u32) * baseline_hours * 60 / 100;

            if let Some((emp_mins, high_confidence)) = empirical_rate {
                let (emp_w, base_w) = if high_confidence {
                    (0.85, 0.15)
                } else {
                    (0.7, 0.3)
                };
                let blended =
                    ((emp_mins as f64 * emp_w) + (baseline_mins as f64 * base_w)).round() as u32;
                Some(blended.clamp(5, 18_000))
            } else {
                Some(baseline_mins.max(5))
            }
        }
    }
}

#[derive(Default)]
pub struct BatteryIntelligence {
    trackers: HashMap<String, DeviceStateTracker>,
    last_poll: Option<Instant>,
}

impl BatteryIntelligence {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn process(&mut self, devices: &mut [DeviceBattery]) {
        let now = Instant::now();
        let system_idle_secs = get_system_idle_seconds().unwrap_or(0);
        self.process_at(devices, now, system_idle_secs, || {
            is_audio_playback_active().unwrap_or(false)
        });
    }

    fn process_at(
        &mut self,
        devices: &mut [DeviceBattery],
        now: Instant,
        system_idle_secs: u64,
        mut audio_playback_active: impl FnMut() -> bool,
    ) {
        // If there was a long gap between polls (e.g. OS sleep/hibernate), drop stale
        // session trackers so pre-suspend samples and sleep states do not poison estimates.
        if self
            .last_poll
            .is_some_and(|prev| now.saturating_duration_since(prev) > POLL_SUSPEND_GAP)
        {
            self.trackers.clear();
        }
        self.last_poll = Some(now);

        // Remove trackers for devices that disconnected (transient misses are already
        // debounced by BatteryEngine), so reconnecting starts a clean session.
        let present_ids: HashSet<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        self.trackers.retain(|id, _| present_ids.contains(id.as_str()));

        let mut cached_audio_active: Option<bool> = None;

        for dev in devices.iter_mut() {
            let tracker = self
                .trackers
                .entry(dev.id.clone())
                .or_insert_with(|| DeviceStateTracker::new_at(now, dev.percentage, dev.is_charging));
            let device_active =
                recent_device_activity_secs(&dev.id, now).is_some_and(|age| age < 120);

            tracker.update_with_context(
                UpdateContext {
                    now,
                    percentage: dev.percentage,
                    is_charging: dev.is_charging,
                    dev_type: dev.device_type,
                    source: dev.source,
                    system_idle_secs,
                    device_active,
                },
                || *cached_audio_active.get_or_insert_with(&mut audio_playback_active),
            );

            dev.is_asleep = tracker.is_asleep;
            dev.estimated_minutes_left =
                tracker.estimate_minutes(dev.percentage, dev.is_charging, dev.device_type);
        }
    }
}

fn is_bluetooth_source(source: BatterySource) -> bool {
    matches!(
        source,
        BatterySource::BluetoothGatt | BatterySource::WindowsPnp | BatterySource::AppleIokit
    )
}

#[cfg(windows)]
pub fn is_audio_playback_active() -> Option<bool> {
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    unsafe {
        let init_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = init_hr == S_OK || init_hr == S_FALSE;
        if !should_uninit && init_hr != RPC_E_CHANGED_MODE {
            return None;
        }

        let result = (|| -> windows::core::Result<bool> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let collection = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let count = collection.GetCount()?;
            for idx in 0..count {
                if let Ok(device) = collection.Item(idx) {
                    if let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                        if let Ok(peak) = meter.GetPeakValue() {
                            if peak > 0.0001 {
                                return Ok(true);
                            }
                        }
                    }
                }
            }
            Ok(false)
        })();

        if should_uninit {
            CoUninitialize();
        }

        result.ok()
    }
}

#[cfg(not(windows))]
pub fn is_audio_playback_active() -> Option<bool> {
    None
}

#[cfg(windows)]
pub fn get_system_idle_seconds() -> Option<u64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    extern "system" {
        fn GetTickCount() -> u32;
    }
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            let tick = GetTickCount();
            let elapsed_ms = tick.wrapping_sub(lii.dwTime);
            Some((elapsed_ms / 1000) as u64)
        } else {
            None
        }
    }
}

#[cfg(target_os = "macos")]
pub fn get_system_idle_seconds() -> Option<u64> {
    // kCGEventSourceStateCombinedSessionState = 0
    // kCGAnyInputEventType = !0u32 (0xFFFF_FFFF)
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
    }
    let secs = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
    if secs.is_finite() && secs >= 0.0 {
        Some(secs as u64)
    } else {
        None
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn get_system_idle_seconds() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_baseline_estimation() {
        let tracker = DeviceStateTracker::new(100, false);
        let mins = tracker.estimate_minutes(100, false, DeviceType::Mouse);
        assert_eq!(mins, Some(2700)); // 45 hours = 2700 minutes

        let mins_50 = tracker.estimate_minutes(50, false, DeviceType::Mouse);
        assert_eq!(mins_50, Some(1350)); // 22.5 hours
    }

    #[test]
    fn test_charging_estimation() {
        let tracker = DeviceStateTracker::new(50, true);
        let mins = tracker.estimate_minutes(50, true, DeviceType::Mouse);
        // (100 - 50) * 7 / 5 = 70 minutes
        assert_eq!(mins, Some(70));

        let full = tracker.estimate_minutes(100, true, DeviceType::Mouse);
        assert_eq!(full, Some(0));
    }

    #[test]
    fn test_bluetooth_headset_quantized_battery_stays_awake_over_20_mins() {
        for source in [BatterySource::BluetoothGatt, BatterySource::WindowsPnp] {
            let mut tracker = DeviceStateTracker::new(80, false);
            let start = tracker.last_active;

            // Active user, constant 80% for 10 minutes
            tracker.update_with_context(
                UpdateContext {
                    now: start + Duration::from_secs(600),
                    percentage: 80,
                    is_charging: false,
                    dev_type: DeviceType::Headset,
                    source,
                    system_idle_secs: 15,
                    device_active: false,
                },
                || false,
            );
            assert!(!tracker.is_asleep);

            // Idle user, constant 80% for 35 minutes (no audio check needed for BT)
            tracker.update_with_context(
                UpdateContext {
                    now: start + Duration::from_secs(2100),
                    percentage: 80,
                    is_charging: false,
                    dev_type: DeviceType::Headset,
                    source,
                    system_idle_secs: 1500,
                    device_active: false,
                },
                || false,
            );
            assert!(
                !tracker.is_asleep,
                "Connected Bluetooth headset ({source:?}) must not enter sleep mode on stagnant battery"
            );
        }
    }

    #[test]
    fn test_usb_dongle_headset_activity_and_audio_playback() {
        let mut tracker = DeviceStateTracker::new(80, false);
        let start = tracker.last_active;

        // User active -> stays awake even after >20 mins with same 80% battery, without calling audio check
        let mut audio_checked = false;
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(1500),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Headset,
                source: BatterySource::AudioHeadsetHid,
                system_idle_secs: 10,
                device_active: false,
            },
            || {
                audio_checked = true;
                false
            },
        );
        assert!(!audio_checked);
        assert!(!tracker.is_asleep);

        // User idle, but audio is playing -> stays awake
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3000),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Headset,
                source: BatterySource::AudioHeadsetHid,
                system_idle_secs: 1500,
                device_active: false,
            },
            || true,
        );
        assert!(!tracker.is_asleep);

        // Audio stops while user remains idle -> still awake before 20 minutes of silence
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3600),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Headset,
                source: BatterySource::AudioHeadsetHid,
                system_idle_secs: 2100,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);

        // 20 minutes after last audio playback while user is idle -> enters sleep mode
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(4200),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Headset,
                source: BatterySource::AudioHeadsetHid,
                system_idle_secs: 2700,
                device_active: false,
            },
            || false,
        );
        assert!(tracker.is_asleep);

        // Audio resumes -> immediately wakes up
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(4210),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Headset,
                source: BatterySource::AudioHeadsetHid,
                system_idle_secs: 2710,
                device_active: false,
            },
            || true,
        );
        assert!(!tracker.is_asleep);
    }

    #[test]
    fn test_non_bluetooth_non_input_device_does_not_sleep_when_user_active() {
        let mut tracker = DeviceStateTracker::new(70, false);
        let start = tracker.last_active;

        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(1800),
                percentage: 70,
                is_charging: false,
                dev_type: DeviceType::VRHeadset,
                source: BatterySource::GenericHid,
                system_idle_secs: 15,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);
    }

    #[test]
    fn test_input_peripheral_sleep_and_wake() {
        let mut tracker = DeviceStateTracker::new(60, false);
        let start = tracker.last_active;

        // Idle >= 5 mins without charging -> asleep
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(400),
                percentage: 60,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 300,
                device_active: false,
            },
            || false,
        );
        assert!(tracker.is_asleep);

        // User moves mouse -> wakes up
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(410),
                percentage: 60,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 10,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);

        // Charging while idle -> never sleeps
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(1000),
                percentage: 60,
                is_charging: true,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 500,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);
    }

    #[test]
    fn test_gamepad_stays_awake_while_playing_despite_keyboard_mouse_idle() {
        let mut tracker = DeviceStateTracker::new(85, false);
        let start = tracker.last_active;

        // Playing for 10 mins with controller activity, no keyboard/mouse input, no audio,
        // and quantized battery unchanged at 85% -> must stay awake without checking audio
        let mut audio_checked = false;
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(600),
                percentage: 85,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 600,
                device_active: true,
            },
            || {
                audio_checked = true;
                false
            },
        );
        assert!(!audio_checked);
        assert!(!tracker.is_asleep);

        // Cutscene for 25 mins (no controller input, no kb/mouse, game audio playing) -> stays awake
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(2100),
                percentage: 85,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 2100,
                device_active: false,
            },
            || true,
        );
        assert!(!tracker.is_asleep);

        // Audio stops and controller untouched for 10 mins -> still awake (< 20 min timeout)
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(2700),
                percentage: 85,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 2700,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);

        // Untouched for >= 20 mins with no audio and no kb/mouse -> enters sleep mode
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3300),
                percentage: 85,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 3300,
                device_active: false,
            },
            || false,
        );
        assert!(tracker.is_asleep);

        // User picks up controller / presses a button -> immediately wakes up
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3310),
                percentage: 85,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 3310,
                device_active: true,
            },
            || false,
        );
        assert!(!tracker.is_asleep);

        // Battery step drop (85% -> 75%) while system is idle resets activity timer and keeps awake
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(4600),
                percentage: 75,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 4600,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);
    }

    #[test]
    fn test_bluetooth_gamepad_stays_awake_on_stagnant_battery() {
        for source in [BatterySource::BluetoothGatt, BatterySource::WindowsPnp] {
            let mut tracker = DeviceStateTracker::new(75, false);
            let start = tracker.last_active;

            tracker.update_with_context(
                UpdateContext {
                    now: start + Duration::from_secs(2400),
                    percentage: 75,
                    is_charging: false,
                    dev_type: DeviceType::Gamepad,
                    source,
                    system_idle_secs: 2400,
                    device_active: false,
                },
                || false,
            );
            assert!(
                !tracker.is_asleep,
                "Connected Bluetooth gamepad ({source:?}) must not enter sleep mode on stagnant battery"
            );
        }
    }

    #[test]
    fn test_charging_transition_resets_estimation_window() {
        let mut tracker = DeviceStateTracker::new(80, false);
        let start = tracker.last_active;

        // Discharging for 10 minutes
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(600),
                percentage: 78,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );

        // Plug in charger at 78%, then charge in fine steps to 88% in 5 minutes (2%/min -> 12% left = 6 mins)
        for (offset_secs, pct) in [(660, 78), (720, 80), (780, 82), (840, 84), (900, 86), (960, 88)] {
            tracker.update_with_context(
                UpdateContext {
                    now: start + Duration::from_secs(offset_secs),
                    percentage: pct,
                    is_charging: true,
                    dev_type: DeviceType::Mouse,
                    source: BatterySource::LogitechHidpp,
                    system_idle_secs: 0,
                    device_active: false,
                },
                || false,
            );
        }
        assert_eq!(
            tracker.estimate_minutes(88, true, DeviceType::Mouse),
            Some(6)
        );

        // Unplug at 88%, then discharge to 86% in 10 minutes (0.2%/min)
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(1020),
                percentage: 88,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(1620),
                percentage: 86,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );
        // Should use post-unplug 2% / 10m empirical rate (430m), not pre-charge 80% sample
        let est = tracker
            .estimate_minutes(86, false, DeviceType::Mouse)
            .unwrap();
        assert!(est < 1000, "Expected post-unplug empirical rate, got {est}");
    }

    #[test]
    fn test_quantized_battery_waits_for_full_bucket_interval() {
        let mut tracker = DeviceStateTracker::new(85, false);
        let start = tracker.last_active;

        // First quantized 10% drop after only 5 minutes (arbitrary partial initial bucket)
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(300),
                percentage: 75,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 300,
                device_active: true,
            },
            || false,
        );
        // Must stay on smooth baseline (75% of 12h = 540 min) instead of plunging to ~113 min
        assert_eq!(
            tracker.estimate_minutes(75, false, DeviceType::Gamepad),
            Some(540)
        );

        // Second quantized 10% drop 40 minutes later (true bucket rate: 10% / 40 min -> 260 min for 65%)
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(2700),
                percentage: 65,
                is_charging: false,
                dev_type: DeviceType::Gamepad,
                source: BatterySource::DualSenseHid,
                system_idle_secs: 2700,
                device_active: true,
            },
            || false,
        );
        // Baseline for 65% of 12h = 468 min; empirical = 260 min; 0.85*260 + 0.15*468 = 291 min
        let est = tracker
            .estimate_minutes(65, false, DeviceType::Gamepad)
            .unwrap();
        assert!(
            (285..=298).contains(&est),
            "Expected ~291 min blended full-bucket estimate, got {est}"
        );
    }

    #[test]
    fn test_reconnect_and_os_suspend_reset_tracker_and_prune_old_samples() {
        let mut intel = BatteryIntelligence::new();
        let t0 = Instant::now();
        let make_pad = |pct: u8| {
            DeviceBattery::new(
                "test_reconnect_pad",
                "PlayStation DualSense Wireless Controller",
                DeviceType::Gamepad,
                pct,
                false,
                true,
                BatterySource::DualSenseHid,
            )
        };

        // Initial poll at 85%, then mark asleep via long idle ticks
        let mut devs = vec![make_pad(85)];
        intel.process_at(&mut devs, t0, 0, || false);
        assert!(!devs[0].is_asleep);

        // Simulate disconnect (empty device list)
        let mut empty = Vec::new();
        intel.process_at(&mut empty, t0 + Duration::from_secs(10), 10, || false);
        assert!(intel.trackers.is_empty());

        // Reconnect later while system is idle -> starts fresh awake session, not stale state
        let mut devs = vec![make_pad(85)];
        intel.process_at(&mut devs, t0 + Duration::from_secs(20), 1500, || false);
        assert!(!devs[0].is_asleep);

        // Simulate OS suspend/hibernate gap (> 5 min between polls) -> resets stale pre-sleep samples
        let mut devs = vec![make_pad(83)];
        intel.process_at(&mut devs, t0 + Duration::from_secs(14_400), 0, || false);
        assert_eq!(intel.trackers["test_reconnect_pad"].samples.len(), 1);
        assert!(!devs[0].is_asleep);

        // Sample pruning drops entries older than 2 hours even when samples.len() <= 10
        let mut tracker = DeviceStateTracker::new_at(t0, 80, false);
        tracker.update_with_context(
            UpdateContext {
                now: t0 + Duration::from_secs(8000),
                percentage: 78,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );
        assert_eq!(tracker.samples.len(), 1);
        assert_eq!(tracker.samples[0].percentage, 78);
    }

    #[test]
    fn test_sleep_duration_does_not_inflate_active_discharge_estimate() {
        let mut tracker = DeviceStateTracker::new(80, false);
        let start = tracker.last_active;

        // Device enters sleep after 5 minutes idle and stays asleep for 45 minutes
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(400),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 400,
                device_active: false,
            },
            || false,
        );
        assert!(tracker.is_asleep);
        let samples_at_sleep = tracker.samples.len();

        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3100),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 3100,
                device_active: false,
            },
            || false,
        );
        assert!(tracker.is_asleep);
        assert_eq!(tracker.samples.len(), samples_at_sleep);

        // Wakes up at t=3110s -> resets active window
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3110),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );
        assert!(!tracker.is_asleep);
        assert_eq!(tracker.samples.len(), 1);

        // Active for 15 minutes dropping 2% (80% -> 78%): true active rate = 2%/15m -> ~585m empirical
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(3560),
                percentage: 79,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );
        tracker.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(4010),
                percentage: 78,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::LogitechHidpp,
                system_idle_secs: 0,
                device_active: false,
            },
            || false,
        );
        // Empirical = 585 min, baseline (78% of 45h) = 2106 min -> blended ~813 min
        // Without sleep reset it would have been divided by ~67 min (> 2500 min)!
        let est = tracker
            .estimate_minutes(78, false, DeviceType::Mouse)
            .unwrap();
        assert!(
            est < 1000,
            "Sleep interval should not inflate active estimate, got {est}"
        );
    }

    #[test]
    fn test_wheel_and_vr_stay_awake_while_audio_is_playing() {
        for dev_type in [DeviceType::Wheel, DeviceType::VRHeadset] {
            let mut tracker = DeviceStateTracker::new(70, false);
            let start = tracker.last_active;

            // Playing in VR or racing with a wheel for 30 mins without touching kb/mouse
            tracker.update_with_context(
                UpdateContext {
                    now: start + Duration::from_secs(1800),
                    percentage: 70,
                    is_charging: false,
                    dev_type,
                    source: BatterySource::GenericHid,
                    system_idle_secs: 1800,
                    device_active: false,
                },
                || true,
            );
            assert!(
                !tracker.is_asleep,
                "{dev_type:?} must stay awake while game audio is playing"
            );

            // Audio stops and remains idle for 20+ mins -> sleeps
            tracker.update_with_context(
                UpdateContext {
                    now: start + Duration::from_secs(3100),
                    percentage: 70,
                    is_charging: false,
                    dev_type,
                    source: BatterySource::GenericHid,
                    system_idle_secs: 3100,
                    device_active: false,
                },
                || false,
            );
            assert!(tracker.is_asleep);
        }
    }

    #[test]
    fn test_apple_iokit_bluetooth_headset_stays_awake_while_mouse_sleeps() {
        // Connected AirPods / Bluetooth headset via AppleIokit stays awake on stagnant battery
        let mut airpods = DeviceStateTracker::new(80, false);
        let start = airpods.last_active;
        airpods.update_with_context(
            UpdateContext {
                now: start + Duration::from_secs(2400),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Headset,
                source: BatterySource::AppleIokit,
                system_idle_secs: 2400,
                device_active: false,
            },
            || false,
        );
        assert!(!airpods.is_asleep);

        // Magic Mouse via AppleIokit still enters sleep mode after 5 mins of real system idle
        let mut mouse = DeviceStateTracker::new(80, false);
        let mstart = mouse.last_active;
        mouse.update_with_context(
            UpdateContext {
                now: mstart + Duration::from_secs(400),
                percentage: 80,
                is_charging: false,
                dev_type: DeviceType::Mouse,
                source: BatterySource::AppleIokit,
                system_idle_secs: 400,
                device_active: false,
            },
            || false,
        );
        assert!(mouse.is_asleep);
    }

    #[test]
    fn test_device_activity_registry_tracks_age() {
        let id = "test_gamepad_activity_registry";
        let base = Instant::now();
        record_device_activity_at(id, base);
        assert_eq!(recent_device_activity_secs(id, base + Duration::from_secs(45)), Some(45));
        assert!(recent_device_activity_secs(id, base + Duration::from_secs(45)).is_some_and(|a| a < 120));
        assert!(!recent_device_activity_secs(id, base + Duration::from_secs(120)).is_some_and(|a| a < 120));
    }
}
