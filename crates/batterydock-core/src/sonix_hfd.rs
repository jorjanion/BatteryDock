//! Sonix / HFD 2.4 GHz wireless keyboard receivers (`0C45:FEFE`, `0C45:FDFD`, e.g.
//! IO by Red Square Type 68 Magnetic Pro WH 2.4G).
//!
//! These receivers expose their vendor command channel on `Usage Page 0xFF60 / Usage 0x0061`
//! with 64-byte interrupt IN and OUT reports (Report ID `0x00`).
//!
//! ```text
//! request:  [0]=0x00 (report id) [1]=0xAA [2]=0x10 (GET_DEVICE_INFO) [3]=0x30 (48) [7]=0x01 ...
//! reply:    [0]=0x55 [1]=0x10 ... [25]=battery_pct (0..=100) [26]=charge_status (0/1/2)
//! ```
//!
//! When the keyboard is asleep or out of range, the receiver may emit a `55 FC 06`
//! link-lost notification or omit a valid battery reading.

use super::{with_hid_api, BatteryCollector, BatterySource, DeviceBattery, DeviceType};
use hidapi::HidDevice;
use std::time::{Duration, Instant};

pub const SONIX_VID: u16 = 0x0C45;
pub const SONIX_HFD_PIDS: [u16; 2] = [0xFEFE, 0xFDFD];

const HFD_USAGE_PAGE: u16 = 0xFF60;
const HFD_USAGE: u16 = 0x0061;
const REPORT_SIZE: usize = 64;
const WRITE_LEN: usize = REPORT_SIZE + 1;
const REQ_HEADER: u8 = 0xAA;
const REPLY_HEADER: u8 = 0x55;
const CMD_GET_DEVICE_INFO: u8 = 0x10;
const CMD_EVENT: u8 = 0xFC;
const EVENT_LINK_LOST: u8 = 0x06;
const DEVICE_INFO_LEN: u8 = 48;
const REPLY_TIMEOUT_MS: u64 = 500;

pub struct SonixHfdCollector;

impl SonixHfdCollector {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SonixHfdCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn strip_report_id(raw: &[u8]) -> &[u8] {
    if raw.len() >= WRITE_LEN && raw[0] == 0x00 && raw[1] == REPLY_HEADER {
        &raw[1..]
    } else {
        raw
    }
}

/// Builds the 65-byte (Report ID `0x00` + 64-byte payload) `GET_DEVICE_INFO` query.
pub fn build_device_info_query() -> [u8; WRITE_LEN] {
    let mut buf = [0u8; WRITE_LEN];
    buf[0] = 0x00;
    buf[1] = REQ_HEADER;
    buf[2] = CMD_GET_DEVICE_INFO;
    buf[3] = DEVICE_INFO_LEN;
    buf[7] = 0x01;
    buf
}

/// Returns `true` when `raw` is a `55 FC 06` link-lost / sleeping notification.
pub fn is_link_lost_notification(raw: &[u8]) -> bool {
    let frame = strip_report_id(raw);
    frame.len() >= 3 && frame[0] == REPLY_HEADER && frame[1] == CMD_EVENT && frame[2] == EVENT_LINK_LOST
}

/// Decodes a Sonix/HFD `55 10` `GET_DEVICE_INFO` reply into `(percentage, is_charging)`.
pub fn parse_device_info_reply(raw: &[u8]) -> Option<(u8, bool)> {
    let frame = strip_report_id(raw);
    if frame.len() < 27 || frame[0] != REPLY_HEADER || frame[1] != CMD_GET_DEVICE_INFO {
        return None;
    }

    let battery = frame[25];
    let charge_status = frame[26];
    if battery > 100 || charge_status > 2 || (battery == 0 && charge_status == 0) {
        return None;
    }

    Some((battery, charge_status == 1))
}

/// Resolves a human-friendly device name, filtering out generic receiver strings.
pub fn resolve_sonix_name(pid: u16, product_string: Option<&str>) -> String {
    if let Some(s) = product_string {
        let trimmed = s.trim();
        let lower = trimmed.to_ascii_lowercase();
        let is_generic = trimmed.is_empty()
            || lower == "2.4g dongle"
            || lower == "usb receiver"
            || lower == "wireless receiver"
            || lower == "gaming keyboard";
        if !is_generic {
            let cleaned = trimmed
                .replace(" 2.4G", "")
                .replace(" Dongle", "")
                .replace(" Receiver", "")
                .trim()
                .to_string();
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }

    match pid {
        0xFEFE | 0xFDFD => "Sonix Wireless Keyboard".to_string(),
        _ => format!("Sonix Wireless Keyboard ({:04x})", pid),
    }
}

fn drain(device: &HidDevice) {
    let mut buf = [0u8; WRITE_LEN];
    for _ in 0..32 {
        match device.read_timeout(&mut buf, 5) {
            Ok(n) if n > 0 => continue,
            _ => break,
        }
    }
}

/// Sends `GET_DEVICE_INFO` (`0x10`) and waits for the matching `55 10` reply.
pub fn read_sonix_battery(device: &HidDevice) -> Option<(u8, bool)> {
    drain(device);

    device.write(&build_device_info_query()).ok()?;

    let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
    let mut buf = [0u8; WRITE_LEN];
    while Instant::now() < deadline {
        let Ok(n) = device.read_timeout(&mut buf, 50) else {
            break;
        };
        if n == 0 {
            continue;
        }
        if is_link_lost_notification(&buf[..n]) {
            return None;
        }
        if let Some(reading) = parse_device_info_reply(&buf[..n]) {
            return Some(reading);
        }
    }

    None
}

impl BatteryCollector for SonixHfdCollector {
    fn poll_devices(&self) -> Vec<DeviceBattery> {
        with_hid_api(move |api| {
            let mut devices = Vec::new();
            let mut seen_ids = std::collections::HashSet::new();

            for dev_info in api.device_list() {
                if dev_info.vendor_id() != SONIX_VID
                    || !SONIX_HFD_PIDS.contains(&dev_info.product_id())
                    || dev_info.usage_page() != HFD_USAGE_PAGE
                    || dev_info.usage() != HFD_USAGE
                {
                    continue;
                }

                let pid = dev_info.product_id();
                let serial = dev_info
                    .serial_number()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| dev_info.path().to_string_lossy().to_string());
                let id = format!("sonix_hfd_{:04x}_{}", pid, serial);

                if seen_ids.contains(&id) {
                    continue;
                }

                let Ok(device) = dev_info.open_device(api) else {
                    continue;
                };

                let Some((percentage, is_charging)) = read_sonix_battery(&device) else {
                    continue;
                };

                seen_ids.insert(id.clone());
                devices.push(DeviceBattery::new(
                    id,
                    resolve_sonix_name(pid, dev_info.product_string()),
                    DeviceType::Keyboard,
                    percentage,
                    is_charging,
                    true,
                    BatterySource::SonixHfdHid,
                ));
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
    fn test_build_device_info_query() {
        let q = build_device_info_query();
        assert_eq!(q.len(), WRITE_LEN);
        assert_eq!(&q[..8], &[0x00, 0xAA, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01]);
        assert!(q[8..].iter().all(|&b| b == 0));
    }

    #[test]
    fn test_parse_device_info_reply_64_and_65_bytes() {
        let mut frame64 = [0u8; REPORT_SIZE];
        frame64[0] = 0x55;
        frame64[1] = 0x10;
        frame64[25] = 85;
        frame64[26] = 0;
        assert_eq!(parse_device_info_reply(&frame64), Some((85, false)));

        let mut frame65 = [0u8; WRITE_LEN];
        frame65[0] = 0x00;
        frame65[1] = 0x55;
        frame65[2] = 0x10;
        frame65[26] = 42;
        frame65[27] = 1;
        assert_eq!(parse_device_info_reply(&frame65), Some((42, true)));

        frame64[25] = 100;
        frame64[26] = 2;
        assert_eq!(parse_device_info_reply(&frame64), Some((100, false)));
    }

    #[test]
    fn test_parse_device_info_rejects_invalid_and_empty_frames() {
        let mut frame = [0u8; REPORT_SIZE];
        frame[0] = 0x55;
        frame[1] = 0x10;

        // (0, 0) means no battery / offline reading
        assert_eq!(parse_device_info_reply(&frame), None);

        // Out-of-range percentage
        frame[25] = 101;
        frame[26] = 0;
        assert_eq!(parse_device_info_reply(&frame), None);

        // Out-of-range charge_status
        frame[25] = 50;
        frame[26] = 3;
        assert_eq!(parse_device_info_reply(&frame), None);

        // Wrong header
        frame[0] = 0xAA;
        frame[26] = 0;
        assert_eq!(parse_device_info_reply(&frame), None);
    }

    #[test]
    fn test_is_link_lost_notification() {
        let mut frame64 = [0u8; REPORT_SIZE];
        frame64[..3].copy_from_slice(&[0x55, 0xFC, 0x06]);
        assert!(is_link_lost_notification(&frame64));

        let mut frame65 = [0u8; WRITE_LEN];
        frame65[..4].copy_from_slice(&[0x00, 0x55, 0xFC, 0x06]);
        assert!(is_link_lost_notification(&frame65));

        frame64[2] = 0x05;
        assert!(!is_link_lost_notification(&frame64));
    }

    #[test]
    fn test_resolve_sonix_name() {
        assert_eq!(
            resolve_sonix_name(0xFEFE, Some("Type 68 Magnetic Pro WH 2.4G")),
            "Type 68 Magnetic Pro WH"
        );
        assert_eq!(
            resolve_sonix_name(0xFEFE, Some("2.4G Dongle")),
            "Sonix Wireless Keyboard"
        );
        assert_eq!(
            resolve_sonix_name(0xFDFD, None),
            "Sonix Wireless Keyboard"
        );
    }
}
