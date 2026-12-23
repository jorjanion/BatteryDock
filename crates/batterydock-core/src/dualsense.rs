use super::{with_hid_api, BatteryCollector, BatterySource, DeviceBattery, DeviceType};
use std::time::{Duration, Instant};

const SONY_VID: u16 = 0x054C;
const PID_DUALSENSE: u16 = 0x0CE6;
const PID_DUALSENSE_EDGE: u16 = 0x0DF2;
const PID_DS4_V1: u16 = 0x05C4;
const PID_DS4_V2: u16 = 0x09CC;
const PID_DS4_DONGLE: u16 = 0x0BA0;

const SONY_USB_INPUT_REPORT_MAX_LEN: usize = 64;
const SONY_BT_FEATURE_REPORT_CALIBRATION: u8 = 0x05;
const SONY_BT_FEATURE_REPORT_CALIBRATION_SIZE: usize = 41;
const DS4_FEATURE_REPORT_CALIBRATION_FALLBACK: u8 = 0x02;
const DS4_FEATURE_REPORT_CALIBRATION_FALLBACK_SIZE: usize = 37;

pub struct DualSenseCollector;

impl DualSenseCollector {
    pub fn new() -> Self {
        Self
    }
}

impl Default for DualSenseCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn is_bluetooth_sony_device(dev_info: &hidapi::DeviceInfo) -> bool {
    if dev_info.product_id() == PID_DS4_DONGLE {
        return false;
    }
    match dev_info.bus_type() {
        hidapi::BusType::Bluetooth => true,
        hidapi::BusType::Usb => false,
        _ => {
            let path = dev_info.path().to_string_lossy().to_ascii_lowercase();
            path.contains("{00001124-") || path.contains("bthenum") || path.contains("bthle")
        }
    }
}

fn decode_dualsense_battery_byte(bat_byte: u8) -> Option<(u8, bool)> {
    let level = bat_byte & 0x0F;
    let charge_state = (bat_byte >> 4) & 0x0F;
    match charge_state {
        // Discharging
        0x0 => Some((level.saturating_mul(10).saturating_add(5).min(100), false)),
        // Charging
        0x1 => Some((level.saturating_mul(10).saturating_add(5).min(100), true)),
        // Full
        0x2 => Some((100, true)),
        // Voltage/temperature/charging faults (e.g. 0xA, 0xB, 0xF) or unknown states
        _ => None,
    }
}

fn decode_dualshock4_battery_byte(bat_byte: u8) -> Option<(u8, bool)> {
    let level = bat_byte & 0x0F;
    let cable_connected = (bat_byte & 0x10) != 0;
    if cable_connected {
        match level {
            0..=9 => Some((level.saturating_mul(10).saturating_add(5).min(100), true)),
            10 => Some((100, true)),
            11 => Some((100, false)),
            _ => None,
        }
    } else if level <= 10 {
        Some((level.saturating_mul(10).saturating_add(5).min(100), false))
    } else {
        None
    }
}

/// Parses DualSense (USB `0x01` / BT `0x31`) or DualShock 4 (USB `0x01` / BT `0x11`) HID input reports
/// using transport-aware rules so Bluetooth legacy `0x01` reports (zero-padded by Windows to 78 bytes)
/// are never misinterpreted as USB battery reports.
pub fn parse_sony_battery_report_for_transport(
    buf: &[u8],
    is_dualsense: bool,
    is_bluetooth: bool,
) -> Option<(u8, bool)> {
    if buf.is_empty() {
        return None;
    }

    if is_dualsense {
        if !is_bluetooth && buf[0] == 0x01 && (54..=SONY_USB_INPUT_REPORT_MAX_LEN).contains(&buf.len())
        {
            // USB DualSense report
            decode_dualsense_battery_byte(buf[53])
        } else if buf[0] == 0x31 && buf.len() >= 55 {
            // Bluetooth DualSense report
            decode_dualsense_battery_byte(buf[54])
        } else {
            None
        }
    } else if !is_bluetooth
        && buf[0] == 0x01
        && (31..=SONY_USB_INPUT_REPORT_MAX_LEN).contains(&buf.len())
    {
        // USB DualShock 4 report
        decode_dualshock4_battery_byte(buf[30])
    } else if buf[0] == 0x11 && buf.len() >= 33 {
        // Bluetooth DualShock 4 report (2-byte BT header precedes payload)
        decode_dualshock4_battery_byte(buf[32])
    } else {
        None
    }
}

/// Parses DualSense (USB `0x01` / BT `0x31`) or DualShock 4 (USB `0x01` / BT `0x11`) HID input reports.
pub fn parse_sony_battery_report(buf: &[u8], is_dualsense: bool) -> Option<(u8, bool)> {
    parse_sony_battery_report_for_transport(buf, is_dualsense, false)
}

fn enable_bluetooth_extended_reports(device: &hidapi::HidDevice, is_dualsense: bool) {
    let mut feat_05 = [0u8; SONY_BT_FEATURE_REPORT_CALIBRATION_SIZE];
    feat_05[0] = SONY_BT_FEATURE_REPORT_CALIBRATION;
    let res = device.get_feature_report(&mut feat_05);
    if !is_dualsense && res.is_err() {
        let mut feat_02 = [0u8; DS4_FEATURE_REPORT_CALIBRATION_FALLBACK_SIZE];
        feat_02[0] = DS4_FEATURE_REPORT_CALIBRATION_FALLBACK;
        let _ = device.get_feature_report(&mut feat_02);
    }
}

fn read_sony_battery_report(
    device: &hidapi::HidDevice,
    is_dualsense: bool,
    is_bluetooth: bool,
) -> Option<(u8, bool)> {
    let mut buf = [0u8; 78];
    let first_read = device.read_timeout(&mut buf, 50).ok()?;

    if let Some(parsed) =
        parse_sony_battery_report_for_transport(&buf[..first_read], is_dualsense, is_bluetooth)
    {
        return Some(parsed);
    }

    let looks_like_legacy_bt_01 = first_read > 0
        && buf[0] == 0x01
        && !(31..=SONY_USB_INPUT_REPORT_MAX_LEN).contains(&first_read);

    if is_bluetooth || looks_like_legacy_bt_01 {
        enable_bluetooth_extended_reports(device, is_dualsense);
        let deadline = Instant::now() + Duration::from_millis(250);
        for _ in 0..32 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let timeout_ms = remaining.as_millis().min(30) as i32;
            match device.read_timeout(&mut buf, timeout_ms) {
                Ok(n) if n > 0 => {
                    if let Some(parsed) =
                        parse_sony_battery_report_for_transport(&buf[..n], is_dualsense, true)
                    {
                        return Some(parsed);
                    }
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
    }

    None
}

impl BatteryCollector for DualSenseCollector {
    fn poll_devices(&self) -> Vec<DeviceBattery> {
        with_hid_api(move |api| {
            let mut devices = Vec::new();
            let mut seen_ids = std::collections::HashSet::new();
            for dev_info in api.device_list() {
                if dev_info.vendor_id() == SONY_VID {
                    let pid = dev_info.product_id();
                    let is_dualsense = pid == PID_DUALSENSE || pid == PID_DUALSENSE_EDGE;
                    let is_dualshock4 =
                        pid == PID_DS4_V1 || pid == PID_DS4_V2 || pid == PID_DS4_DONGLE;

                    if !is_dualsense && !is_dualshock4 {
                        continue;
                    }

                    let serial = dev_info
                        .serial_number()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| dev_info.path().to_string_lossy().to_string());
                    let id = format!("sony_{:04x}_{}", pid, serial);
                    if seen_ids.contains(&id) {
                        continue;
                    }

                    let is_bluetooth = is_bluetooth_sony_device(dev_info);

                    if let Ok(device) = dev_info.open_device(api) {
                        if let Some((percentage, is_charging)) =
                            read_sony_battery_report(&device, is_dualsense, is_bluetooth)
                        {
                            let name = match pid {
                                PID_DUALSENSE_EDGE => {
                                    "PlayStation DualSense Edge Wireless Controller".to_string()
                                }
                                PID_DUALSENSE => {
                                    "PlayStation DualSense Wireless Controller".to_string()
                                }
                                PID_DS4_DONGLE => {
                                    "PlayStation DualShock 4 Wireless Adapter".to_string()
                                }
                                _ => "PlayStation DualShock 4 Controller".to_string(),
                            };

                            seen_ids.insert(id.clone());
                            devices.push(DeviceBattery::new(
                                id,
                                name,
                                DeviceType::Gamepad,
                                percentage,
                                is_charging,
                                true,
                                BatterySource::DualSenseHid,
                            ));
                        }
                    }
                }
            }
            devices
        })
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sony_battery_report_usb_and_bluetooth() {
        // DualSense USB charging at level 6 -> 65%, charging
        let mut ds_usb = [0u8; 64];
        ds_usb[0] = 0x01;
        ds_usb[53] = 0x16;
        assert_eq!(parse_sony_battery_report(&ds_usb, true), Some((65, true)));
        assert_eq!(
            parse_sony_battery_report_for_transport(&ds_usb, true, false),
            Some((65, true))
        );

        // DualSense USB full -> 100%, charging
        ds_usb[53] = 0x20;
        assert_eq!(parse_sony_battery_report(&ds_usb, true), Some((100, true)));

        // DualSense USB low discharging (level 0 = 0-9%) -> 5%, discharging
        ds_usb[53] = 0x00;
        assert_eq!(parse_sony_battery_report(&ds_usb, true), Some((5, false)));

        // DualSense USB fault states -> None
        ds_usb[53] = 0xA0;
        assert_eq!(parse_sony_battery_report(&ds_usb, true), None);
        ds_usb[53] = 0xF0;
        assert_eq!(parse_sony_battery_report(&ds_usb, true), None);

        // DualSense BT discharging at level 8 -> 85%
        let mut ds_bt = [0u8; 78];
        ds_bt[0] = 0x31;
        ds_bt[54] = 0x08;
        assert_eq!(parse_sony_battery_report(&ds_bt, true), Some((85, false)));
        assert_eq!(
            parse_sony_battery_report_for_transport(&ds_bt, true, true),
            Some((85, false))
        );

        // DualSense BT full -> 100%, charging
        ds_bt[54] = 0x28;
        assert_eq!(
            parse_sony_battery_report_for_transport(&ds_bt, true, true),
            Some((100, true))
        );

        // DualShock 4 USB charging at level 7 -> 75%
        let mut ds4_usb = [0u8; 64];
        ds4_usb[0] = 0x01;
        ds4_usb[30] = 0x17;
        assert_eq!(parse_sony_battery_report(&ds4_usb, false), Some((75, true)));

        // DualShock 4 BT charging at level 9 -> 95%
        let mut ds4_bt = [0u8; 78];
        ds4_bt[0] = 0x11;
        ds4_bt[32] = 0x19;
        assert_eq!(parse_sony_battery_report(&ds4_bt, false), Some((95, true)));
        assert_eq!(
            parse_sony_battery_report_for_transport(&ds4_bt, false, true),
            Some((95, true))
        );

        // DualShock 4 full states (0x1A plugged in full, 0x1B full not charging)
        ds4_bt[32] = 0x1A;
        assert_eq!(
            parse_sony_battery_report_for_transport(&ds4_bt, false, true),
            Some((100, true))
        );
        ds4_bt[32] = 0x1B;
        assert_eq!(
            parse_sony_battery_report_for_transport(&ds4_bt, false, true),
            Some((100, false))
        );

        // Unknown / short report must return None
        let unknown = [0x99u8; 40];
        assert_eq!(parse_sony_battery_report(&unknown, true), None);
    }

    #[test]
    fn test_rejects_bluetooth_legacy_01_reports() {
        // Exact 78-byte zero-padded Windows BT legacy 0x01 report from DualSense
        let mut bt_legacy_01 = [0u8; 78];
        bt_legacy_01[0..8].copy_from_slice(&[0x01, 0x77, 0x7E, 0x79, 0x7F, 0x08, 0x00, 0x14]);
        assert_eq!(parse_sony_battery_report(&bt_legacy_01, true), None);
        assert_eq!(
            parse_sony_battery_report_for_transport(&bt_legacy_01, true, true),
            None
        );

        // Also rejected for DualShock 4
        assert_eq!(parse_sony_battery_report(&bt_legacy_01, false), None);
        assert_eq!(
            parse_sony_battery_report_for_transport(&bt_legacy_01, false, true),
            None
        );

        // 64-byte 0x01 report must be rejected when transport is Bluetooth
        let mut bt_01_64 = [0u8; 64];
        bt_01_64[0] = 0x01;
        bt_01_64[53] = 0x00;
        assert_eq!(
            parse_sony_battery_report_for_transport(&bt_01_64, true, true),
            None
        );
        assert_eq!(
            parse_sony_battery_report_for_transport(&bt_01_64, false, true),
            None
        );

        // 10-byte unpadded legacy 0x01 report must return None
        let short_01 = [0x01, 0x77, 0x7E, 0x79, 0x7F, 0x08, 0x00, 0x14, 0x00, 0x00];
        assert_eq!(parse_sony_battery_report(&short_01, true), None);
        assert_eq!(parse_sony_battery_report(&short_01, false), None);
    }

    #[test]
    fn test_dualsense_collector_creation() {
        let collector = DualSenseCollector::new();
        let _ = collector.poll_devices();
    }
}
