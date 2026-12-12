//! AJAZZ / NearLink (SparkLink) HID battery collector (`VID_7768`, `UsagePage=0xFFB2`).
//!
//! Unlike polled vendor protocols, NearLink receivers (e.g. `0x642D` for AJAZZ AJ179 NL-L)
//! and wired USB connections (e.g. `0x6D2D`) autonomously push 64-byte HID Input Reports on
//! `UsagePage=0xFFB2, Usage=0x0001` (Report ID `0x06`) roughly every 10 seconds and on state
//! transitions:
//! - Battery event: `[0x06, 0xFA, 0x03, 0x00, 0x00, 0x03, <percent 0..=100>, <charging 0|1>, ...]`
//! - Link status:   `[0x06, 0xFA, 0x02, 0x00, 0x00, 0x01, <connected 0|1>, ...]`
//!
//! Because reports are pushed passively rather than queried on demand, [`NearlinkCollector`]
//! keeps a lightweight background reader thread per connected `0xFFB2` interface and surfaces
//! the latest reading on each `poll_devices()` call.

use super::{with_hid_api, BatteryCollector, BatterySource, DeviceBattery, DeviceType};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

pub const NEARLINK_VID: u16 = 0x7768;
pub const NEARLINK_USAGE_PAGE: u16 = 0xFFB2;
pub const NEARLINK_USAGE: u16 = 0x0001;
pub const REPORT_ID: u8 = 0x06;

const EVENT_MARKER: u8 = 0xFA;
const EVENT_LINK_STATUS: u8 = 0x02;
const EVENT_BATTERY: u8 = 0x03;
const REPORT_LEN: usize = 64;
const READ_TIMEOUT_MS: i32 = 500;

/// Decoded event from a NearLink `0xFFB2` input report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearlinkEvent {
    Battery { percentage: u8, is_charging: bool },
    LinkStatus { connected: bool },
}

/// Parses a 64-byte NearLink HID input report (`Report ID 0x06`, `0xFA` event marker).
pub fn parse_nearlink_report(buf: &[u8]) -> Option<NearlinkEvent> {
    if buf.len() < 7 || buf[0] != REPORT_ID || buf[1] != EVENT_MARKER {
        return None;
    }

    match buf[2] {
        EVENT_BATTERY if buf.len() >= 8 && buf[5] >= 2 => {
            let percentage = buf[6];
            if percentage > 100 {
                return None;
            }
            let is_charging = buf[7] != 0;
            Some(NearlinkEvent::Battery {
                percentage,
                is_charging,
            })
        }
        EVENT_LINK_STATUS if buf[5] >= 1 => Some(NearlinkEvent::LinkStatus {
            connected: buf[6] != 0,
        }),
        _ => None,
    }
}

/// Maps paired wireless (`0x64xx`) and wired (`0x6Dxx`) PIDs to a single canonical ID
/// so switching between dongle and USB cable keeps one continuous device entry.
pub fn canonical_device_id(pid: u16) -> String {
    let high = pid & 0xFF00;
    if high == 0x6400 || high == 0x6D00 {
        format!("nearlink_{:04x}_{:02x}", NEARLINK_VID, pid & 0x00FF)
    } else {
        format!("nearlink_{:04x}_{:04x}", NEARLINK_VID, pid)
    }
}

/// Resolves a human-friendly device name for known `VID_7768` NearLink PIDs.
pub fn resolve_nearlink_name(pid: u16, product_string: Option<&str>) -> String {
    match pid {
        0x642D | 0x6D2D => "AJAZZ AJ179 NL".to_string(),
        0x6426 | 0x6D26 => "AJAZZ AJ159 NL".to_string(),
        _ => {
            if let Some(s) = product_string {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
            format!("AJAZZ NearLink Mouse ({:04x})", pid)
        }
    }
}

#[derive(Debug, Clone)]
struct NearlinkReading {
    pid: u16,
    name: String,
    percentage: Option<u8>,
    is_charging: bool,
    is_online: bool,
    last_event: Option<Instant>,
}

struct ActiveReader {
    state: Arc<Mutex<NearlinkReading>>,
    running: Arc<AtomicBool>,
    reader_alive: Arc<AtomicBool>,
}

impl Drop for ActiveReader {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}

/// Collector for AJAZZ / NearLink (`VID_7768`) wireless receivers and wired USB mice.
pub struct NearlinkCollector {
    readers: Mutex<HashMap<String, ActiveReader>>,
}

impl NearlinkCollector {
    pub fn new() -> Self {
        Self {
            readers: Mutex::new(HashMap::new()),
        }
    }
}

impl Default for NearlinkCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn is_wired_pid(pid: u16) -> bool {
    (pid & 0xFF00) == 0x6D00
}

/// Filters online readings and deduplicates paired wireless/wired entries by canonical ID.
fn build_devices_from_readings(readings: &[NearlinkReading]) -> Vec<DeviceBattery> {
    let mut best_by_id: HashMap<String, (&NearlinkReading, u8)> = HashMap::new();

    for reading in readings {
        if !reading.is_online {
            continue;
        }
        let Some(percentage) = reading.percentage else {
            continue;
        };

        let id = canonical_device_id(reading.pid);
        let replace = match best_by_id.get(&id) {
            None => true,
            Some((existing, _)) => match (reading.last_event, existing.last_event) {
                (Some(new_ts), Some(old_ts)) if new_ts != old_ts => new_ts > old_ts,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                _ => is_wired_pid(reading.pid) && !is_wired_pid(existing.pid),
            },
        };

        if replace {
            best_by_id.insert(id, (reading, percentage));
        }
    }

    let mut devices: Vec<DeviceBattery> = best_by_id
        .into_iter()
        .map(|(id, (reading, percentage))| {
            DeviceBattery::new(
                id,
                reading.name.clone(),
                DeviceType::Mouse,
                percentage,
                reading.is_charging,
                true,
                BatterySource::NearlinkHid,
            )
        })
        .collect();

    devices.sort_by(|a, b| a.id.cmp(&b.id));
    devices
}

impl BatteryCollector for NearlinkCollector {
    fn poll_devices(&self) -> Vec<DeviceBattery> {
        let active_paths: HashSet<String> = {
            let Ok(guard) = self.readers.lock() else {
                return Vec::new();
            };
            guard
                .iter()
                .filter(|(_, reader)| reader.reader_alive.load(Ordering::Acquire))
                .map(|(path, _)| path.clone())
                .collect()
        };

        let discovered = with_hid_api(move |api| {
            let mut present_paths = HashSet::new();
            let mut newly_opened = Vec::new();

            for info in api.device_list() {
                if info.vendor_id() != NEARLINK_VID || info.usage_page() != NEARLINK_USAGE_PAGE {
                    continue;
                }
                if info.usage() != NEARLINK_USAGE && info.usage() != 0 {
                    continue;
                }

                let path_str = info.path().to_string_lossy().into_owned();
                if !present_paths.insert(path_str.clone()) {
                    continue;
                }

                if !active_paths.contains(&path_str) {
                    if let Ok(device) = api.open_path(info.path()) {
                        let pid = info.product_id();
                        let name = resolve_nearlink_name(pid, info.product_string());
                        newly_opened.push((path_str, pid, name, device));
                    }
                }
            }

            (present_paths, newly_opened)
        });

        let Some((present_paths, newly_opened)) = discovered else {
            return Vec::new();
        };

        let snapshot: Vec<NearlinkReading> = {
            let Ok(mut guard) = self.readers.lock() else {
                return Vec::new();
            };

            guard.retain(|path, _| present_paths.contains(path));

            for (path_str, pid, name, device) in newly_opened {
                let state = Arc::new(Mutex::new(NearlinkReading {
                    pid,
                    name,
                    percentage: None,
                    is_charging: false,
                    is_online: true,
                    last_event: None,
                }));
                let running = Arc::new(AtomicBool::new(true));
                let reader_alive = Arc::new(AtomicBool::new(true));

                let thread_state = Arc::clone(&state);
                let thread_running = Arc::clone(&running);
                let thread_alive = Arc::clone(&reader_alive);

                if thread::Builder::new()
                    .name("nearlink-hid-reader".to_string())
                    .spawn(move || {
                        let mut buf = [0u8; REPORT_LEN];
                        while thread_running.load(Ordering::Acquire) {
                            match device.read_timeout(&mut buf, READ_TIMEOUT_MS) {
                                Ok(0) => continue,
                                Ok(n) => {
                                    if let Some(event) = parse_nearlink_report(&buf[..n]) {
                                        if let Ok(mut reading) = thread_state.lock() {
                                            let now = Instant::now();
                                            match event {
                                                NearlinkEvent::Battery {
                                                    percentage,
                                                    is_charging,
                                                } => {
                                                    reading.percentage = Some(percentage);
                                                    reading.is_charging = is_charging;
                                                    reading.is_online = true;
                                                    reading.last_event = Some(now);
                                                }
                                                NearlinkEvent::LinkStatus { connected } => {
                                                    reading.is_online = connected;
                                                    if !connected {
                                                        reading.is_charging = false;
                                                    }
                                                    reading.last_event = Some(now);
                                                }
                                            }
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        thread_alive.store(false, Ordering::Release);
                    })
                    .is_ok()
                {
                    guard.insert(
                        path_str,
                        ActiveReader {
                            state,
                            running,
                            reader_alive,
                        },
                    );
                }
            }

            guard
                .values()
                .filter_map(|reader| reader.state.lock().ok().map(|s| s.clone()))
                .collect()
        };

        build_devices_from_readings(&snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_parse_captured_battery_discharging() {
        let mut frame = [0u8; REPORT_LEN];
        frame[..8].copy_from_slice(&[0x06, 0xFA, 0x03, 0x00, 0x00, 0x03, 0x5A, 0x00]);
        assert_eq!(
            parse_nearlink_report(&frame),
            Some(NearlinkEvent::Battery {
                percentage: 90,
                is_charging: false,
            })
        );
    }

    #[test]
    fn test_parse_captured_battery_charging() {
        let mut frame = [0u8; REPORT_LEN];
        frame[..8].copy_from_slice(&[0x06, 0xFA, 0x03, 0x00, 0x00, 0x03, 0x5A, 0x01]);
        assert_eq!(
            parse_nearlink_report(&frame),
            Some(NearlinkEvent::Battery {
                percentage: 90,
                is_charging: true,
            })
        );
    }

    #[test]
    fn test_parse_captured_link_status() {
        let mut disconnected = [0u8; REPORT_LEN];
        disconnected[..7].copy_from_slice(&[0x06, 0xFA, 0x02, 0x00, 0x00, 0x01, 0x00]);
        assert_eq!(
            parse_nearlink_report(&disconnected),
            Some(NearlinkEvent::LinkStatus { connected: false })
        );

        let mut connected = [0u8; REPORT_LEN];
        connected[..7].copy_from_slice(&[0x06, 0xFA, 0x02, 0x00, 0x00, 0x01, 0x01]);
        assert_eq!(
            parse_nearlink_report(&connected),
            Some(NearlinkEvent::LinkStatus { connected: true })
        );
    }

    #[test]
    fn test_parse_invalid_frames() {
        // Wrong report ID
        assert_eq!(
            parse_nearlink_report(&[0x05, 0xFA, 0x03, 0x00, 0x00, 0x03, 0x5A, 0x00]),
            None
        );
        // Wrong marker
        assert_eq!(
            parse_nearlink_report(&[0x06, 0xFB, 0x03, 0x00, 0x00, 0x03, 0x5A, 0x00]),
            None
        );
        // Out-of-range battery percentage (101 / 255)
        assert_eq!(
            parse_nearlink_report(&[0x06, 0xFA, 0x03, 0x00, 0x00, 0x03, 101, 0x00]),
            None
        );
        assert_eq!(
            parse_nearlink_report(&[0x06, 0xFA, 0x03, 0x00, 0x00, 0x03, 0xFF, 0x00]),
            None
        );
        // Truncated buffer
        assert_eq!(
            parse_nearlink_report(&[0x06, 0xFA, 0x03, 0x00, 0x00, 0x03, 0x5A]),
            None
        );
        // Unknown event type
        assert_eq!(
            parse_nearlink_report(&[0x06, 0xFA, 0x99, 0x00, 0x00, 0x03, 0x5A, 0x00]),
            None
        );
    }

    #[test]
    fn test_canonical_device_id() {
        assert_eq!(canonical_device_id(0x642D), "nearlink_7768_2d");
        assert_eq!(canonical_device_id(0x6D2D), "nearlink_7768_2d");
        assert_eq!(canonical_device_id(0x6426), "nearlink_7768_26");
        assert_eq!(canonical_device_id(0x6D26), "nearlink_7768_26");
        assert_eq!(canonical_device_id(0x1234), "nearlink_7768_1234");
    }

    #[test]
    fn test_resolve_nearlink_name() {
        assert_eq!(resolve_nearlink_name(0x642D, None), "AJAZZ AJ179 NL");
        assert_eq!(
            resolve_nearlink_name(0x6D2D, Some("AJAZZ NearLink")),
            "AJAZZ AJ179 NL"
        );
        assert_eq!(resolve_nearlink_name(0x6426, None), "AJAZZ AJ159 NL");
        assert_eq!(
            resolve_nearlink_name(0x6D99, Some("  Custom NearLink Mouse  ")),
            "Custom NearLink Mouse"
        );
        assert_eq!(
            resolve_nearlink_name(0x6D99, Some("   ")),
            "AJAZZ NearLink Mouse (6d99)"
        );
    }

    #[test]
    fn test_build_devices_transition_wireless_to_wired() {
        let now = Instant::now();
        let readings = vec![
            NearlinkReading {
                pid: 0x642D,
                name: "AJAZZ AJ179 NL".to_string(),
                percentage: Some(90),
                is_charging: false,
                is_online: false,
                last_event: Some(now),
            },
            NearlinkReading {
                pid: 0x6D2D,
                name: "AJAZZ AJ179 NL".to_string(),
                percentage: Some(90),
                is_charging: true,
                is_online: true,
                last_event: Some(now + Duration::from_millis(150)),
            },
        ];

        let devices = build_devices_from_readings(&readings);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id, "nearlink_7768_2d");
        assert_eq!(devices[0].percentage, 90);
        assert!(devices[0].is_charging);
        assert_eq!(devices[0].source, BatterySource::NearlinkHid);
        assert_eq!(devices[0].device_type, DeviceType::Mouse);
    }

    #[test]
    fn test_build_devices_tie_prefers_wired_and_filters_offline() {
        let now = Instant::now();
        let both_online_same_ts = vec![
            NearlinkReading {
                pid: 0x642D,
                name: "AJAZZ AJ179 NL".to_string(),
                percentage: Some(85),
                is_charging: false,
                is_online: true,
                last_event: Some(now),
            },
            NearlinkReading {
                pid: 0x6D2D,
                name: "AJAZZ AJ179 NL".to_string(),
                percentage: Some(86),
                is_charging: true,
                is_online: true,
                last_event: Some(now),
            },
        ];
        let devices = build_devices_from_readings(&both_online_same_ts);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].percentage, 86);
        assert!(devices[0].is_charging);

        let offline_only = vec![NearlinkReading {
            pid: 0x642D,
            name: "AJAZZ AJ179 NL".to_string(),
            percentage: Some(85),
            is_charging: false,
            is_online: false,
            last_event: Some(now),
        }];
        assert!(build_devices_from_readings(&offline_only).is_empty());
    }
}
