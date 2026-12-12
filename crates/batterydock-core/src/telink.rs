//! Telink 2.4 GHz wireless mouse receivers (`248A:FA02`, e.g. SVEN RX-G980W, Niceboy MW400).
//!
//! These receivers expose their vendor command channel on interface 0 under
//! `Usage Page 0x0001 / Usage 0x0000` with 33-byte interrupt IN and OUT reports
//! (Report ID `0x05`).
//!
//! ```text
//! request:  [0]=0x05 [1]=0x24 [2]=0xFA [3]=0x48 [4..32]=0x00
//! reply:    [0]=0x05 [1]=seq/echo [2]=0xFA [3]=0x48 [4..5]=raw_le [6]=charging
//! ```
//!
//! Battery millivolts are decoded as `raw * 990 / 240` and mapped through the
//! firmware's 10%-step voltage table. When the mouse is asleep or powered off,
//! the receiver answers with zeros in `[4..7]`.

use super::{with_hid_api, BatteryCollector, BatterySource, DeviceBattery, DeviceType};
use hidapi::HidDevice;
use std::time::{Duration, Instant};

pub const TELINK_VID: u16 = 0x248A;
pub const TELINK_PIDS: [u16; 1] = [0xFA02];

const TELINK_USAGE_PAGE: u16 = 0x0001;
const TELINK_USAGE: u16 = 0x0000;
const REPORT_ID: u8 = 0x05;
const FRAME_LEN: usize = 33;
const CMD_QUERY: [u8; 3] = [0x24, 0xFA, 0x48];
const REPLY_TIMEOUT_MS: u64 = 500;

pub struct TelinkCollector;

impl TelinkCollector {
    pub fn new() -> Self {
        Self
    }
}

impl Default for TelinkCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Builds the 33-byte interrupt OUT query `[0x05, 0x24, 0xFA, 0x48, 0, ...]`.
pub fn build_battery_query() -> [u8; FRAME_LEN] {
    let mut buf = [0u8; FRAME_LEN];
    buf[0] = REPORT_ID;
    buf[1..4].copy_from_slice(&CMD_QUERY);
    buf
}

/// Maps battery voltage in millivolts to the Telink firmware's 10% step table.
pub fn millivolts_to_percentage(mv: u16) -> u8 {
    const TABLE: &[(u16, u8)] = &[
        (4200, 100),
        (4100, 90),
        (4000, 80),
        (3900, 70),
        (3800, 60),
        (3700, 50),
        (3500, 40),
        (3400, 30),
        (3200, 20),
    ];
    for &(threshold, pct) in TABLE {
        if mv >= threshold {
            return pct;
        }
    }
    10
}

/// Decodes a Telink `0x05 / 24 FA 48` reply into `(percentage, is_charging, millivolts)`.
pub fn parse_battery_reply(frame: &[u8]) -> Option<(u8, bool, u16)> {
    if frame.len() < 7 || frame[0] != REPORT_ID || frame[2] != 0xFA || frame[3] != 0x48 {
        return None;
    }
    if (frame[4] | frame[5] | frame[6]) == 0 {
        return None;
    }

    let raw = u16::from_le_bytes([frame[4], frame[5]]);
    if raw == 0 {
        return None;
    }

    let mv = ((raw as u32 * 990) / 240) as u16;
    if mv > 6000 {
        return None;
    }

    let charging = frame[6] != 0;
    Some((millivolts_to_percentage(mv), charging, mv))
}

/// Resolves a human-friendly device name, filtering out generic Telink receiver strings.
pub fn resolve_telink_name(pid: u16, product_string: Option<&str>) -> String {
    if let Some(s) = product_string {
        let trimmed = s.trim();
        let lower = trimmed.to_ascii_lowercase();
        let is_generic = trimmed.is_empty()
            || lower == "wireless receiver"
            || lower == "2.4g wireless receiver"
            || lower == "telink"
            || lower == "usb receiver";
        if !is_generic {
            let cleaned = trimmed
                .replace(" Receiver", "")
                .replace(" Dongle", "")
                .trim()
                .to_string();
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }

    match pid {
        0xFA02 => "Telink Wireless Mouse".to_string(),
        _ => format!("Telink Wireless Mouse ({:04x})", pid),
    }
}

fn drain(device: &HidDevice) {
    let mut buf = [0u8; FRAME_LEN];
    for _ in 0..32 {
        match device.read_timeout(&mut buf, 5) {
            Ok(n) if n > 0 => continue,
            _ => break,
        }
    }
}

/// Sends the battery query and waits for the matching `0x05 / .. FA 48` reply.
pub fn read_telink_battery(device: &HidDevice) -> Option<(u8, bool)> {
    drain(device);

    if device.write(&build_battery_query()).is_err() {
        return None;
    }

    let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
    let mut buf = [0u8; FRAME_LEN];
    while Instant::now() < deadline {
        let Ok(n) = device.read_timeout(&mut buf, 50) else {
            break;
        };
        if n == 0 {
            continue;
        }
        if n >= 7 && buf[0] == REPORT_ID && buf[2] == 0xFA && buf[3] == 0x48 {
            return parse_battery_reply(&buf[..n]).map(|(pct, chg, _mv)| (pct, chg));
        }
    }

    None
}

impl BatteryCollector for TelinkCollector {
    fn poll_devices(&self) -> Vec<DeviceBattery> {
        with_hid_api(move |api| {
            let mut devices = Vec::new();
            let mut seen_ids = std::collections::HashSet::new();

            for dev_info in api.device_list() {
                if dev_info.vendor_id() != TELINK_VID
                    || !TELINK_PIDS.contains(&dev_info.product_id())
                    || dev_info.usage_page() != TELINK_USAGE_PAGE
                    || dev_info.usage() != TELINK_USAGE
                    || !(dev_info.interface_number() == 0 || dev_info.interface_number() == -1)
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
                let id = format!("telink_{:04x}_{}", pid, serial);

                if seen_ids.contains(&id) {
                    continue;
                }

                let Ok(device) = dev_info.open_device(api) else {
                    continue;
                };

                let Some((percentage, is_charging)) = read_telink_battery(&device) else {
                    continue;
                };

                seen_ids.insert(id.clone());
                devices.push(DeviceBattery::new(
                    id,
                    resolve_telink_name(pid, dev_info.product_string()),
                    DeviceType::Mouse,
                    percentage,
                    is_charging,
                    true,
                    BatterySource::TelinkHid,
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
    fn test_build_battery_query() {
        let q = build_battery_query();
        assert_eq!(q.len(), FRAME_LEN);
        assert_eq!(&q[..4], &[0x05, 0x24, 0xFA, 0x48]);
        assert!(q[4..].iter().all(|&b| b == 0));
    }

    #[test]
    fn test_parse_live_sven_rx_g980w_replies() {
        // Captured from sven.pcapng (Issue #8) while SVEN software reported 40%, not charging.
        let mut frame1 = [0u8; FRAME_LEN];
        frame1[..11].copy_from_slice(&[
            0x05, 0xDF, 0xFA, 0x48, 0x74, 0x03, 0x00, 0x00, 0x01, 0xFB, 0x07,
        ]);
        assert_eq!(parse_battery_reply(&frame1), Some((40, false, 3646)));

        let mut frame2 = [0u8; FRAME_LEN];
        frame2[..11].copy_from_slice(&[
            0x05, 0xD0, 0xFA, 0x48, 0x71, 0x03, 0x00, 0x00, 0x01, 0xFB, 0x07,
        ]);
        assert_eq!(parse_battery_reply(&frame2), Some((40, false, 3634)));
    }

    #[test]
    fn test_parse_live_mw400_reply() {
        let mut frame = [0u8; FRAME_LEN];
        frame[..7].copy_from_slice(&[0x05, 0x49, 0xFA, 0x48, 0xEA, 0x03, 0x00]);
        assert_eq!(parse_battery_reply(&frame), Some((90, false, 4133)));
    }

    #[test]
    fn test_parse_charging_reply() {
        let mut frame = [0u8; FRAME_LEN];
        frame[..7].copy_from_slice(&[0x05, 0x49, 0xFA, 0x48, 0xEA, 0x03, 0x01]);
        assert_eq!(parse_battery_reply(&frame), Some((90, true, 4133)));
    }

    #[test]
    fn test_parse_rejects_asleep_or_off_zero_reply() {
        let mut frame = [0u8; FRAME_LEN];
        frame[..7].copy_from_slice(&[0x05, 0x00, 0xFA, 0x48, 0x00, 0x00, 0x00]);
        assert_eq!(parse_battery_reply(&frame), None);
    }

    #[test]
    fn test_parse_rejects_foreign_report_id_and_command() {
        let mut wrong_report = [0u8; FRAME_LEN];
        wrong_report[..7].copy_from_slice(&[0x01, 0xDF, 0xFA, 0x48, 0x74, 0x03, 0x00]);
        assert_eq!(parse_battery_reply(&wrong_report), None);

        let mut wrong_magic = [0u8; FRAME_LEN];
        wrong_magic[..7].copy_from_slice(&[0x05, 0xDF, 0xFB, 0x48, 0x74, 0x03, 0x00]);
        assert_eq!(parse_battery_reply(&wrong_magic), None);

        let mut wrong_cmd = [0u8; FRAME_LEN];
        wrong_cmd[..7].copy_from_slice(&[0x05, 0xDF, 0xFA, 0x49, 0x74, 0x03, 0x00]);
        assert_eq!(parse_battery_reply(&wrong_cmd), None);

        let short = [0x05, 0xDF, 0xFA, 0x48, 0x74, 0x03];
        assert_eq!(parse_battery_reply(&short), None);

        // Unreasonably high voltage (> 6000 mV) must be rejected.
        let mut bogus_mv = [0u8; FRAME_LEN];
        bogus_mv[..7].copy_from_slice(&[0x05, 0xDF, 0xFA, 0x48, 0xFF, 0x0F, 0x00]);
        assert_eq!(parse_battery_reply(&bogus_mv), None);
    }

    #[test]
    fn test_millivolts_to_percentage_table() {
        assert_eq!(millivolts_to_percentage(4200), 100);
        assert_eq!(millivolts_to_percentage(4100), 90);
        assert_eq!(millivolts_to_percentage(4000), 80);
        assert_eq!(millivolts_to_percentage(3900), 70);
        assert_eq!(millivolts_to_percentage(3800), 60);
        assert_eq!(millivolts_to_percentage(3700), 50);
        assert_eq!(millivolts_to_percentage(3500), 40);
        assert_eq!(millivolts_to_percentage(3400), 30);
        assert_eq!(millivolts_to_percentage(3200), 20);
        assert_eq!(millivolts_to_percentage(3199), 10);
    }

    #[test]
    fn test_resolve_telink_name() {
        assert_eq!(
            resolve_telink_name(0xFA02, Some("Wireless Receiver")),
            "Telink Wireless Mouse"
        );
        assert_eq!(
            resolve_telink_name(0xFA02, None),
            "Telink Wireless Mouse"
        );
        assert_eq!(
            resolve_telink_name(0xFA02, Some("SVEN RX-G980W Dongle")),
            "SVEN RX-G980W"
        );
    }
}
