//! Logitech G435 LIGHTSPEED USB dongle battery collector.
//!
//! Unlike mainstream Logitech G peripherals, the G435 LIGHTSPEED receiver does not implement
//! Logitech's HID++ protocol and is not supported by G HUB. Both known dongle hardware revisions
//! wrap the same Airoha/Audiowise `"PA"` / `"PI"` radio command layer behind different USB bridges:
//!
//! - `046D:0ADF` (newer revision, Holtek bridge): vendor HID collection `0xFF00`, 64-byte reports
//!   framed with CRC-16/XMODEM (no report ID / report ID `0x00`). Switches briefly to remote mode
//!   (`0xE1 0x01`), queries OTA battery voltage (`0x0031`), and restores local mode (`0xE1 0x00`).
//! - `046D:0ACB` (original revision, Realtek bridge): vendor HID collection `0xFFC0`, report ID
//!   `0x06`. Commands travel through the Realtek bridge "bootloader" mode and replies are polled
//!   via `GET_FEATURE`. Because entering bootloader mode briefly stops audio/mic (~0.6s), polls
//!   on `0ACB` are throttled to 10 minutes and deferred while audio playback is active (capped at
//!   30 minutes).

use super::intelligence::is_audio_playback_active;
use super::{with_hid_api, BatteryCollector, BatterySource, DeviceBattery, DeviceType};
use hidapi::HidDevice;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const LOGITECH_VID: u16 = 0x046D;
pub const G435_PID_REALTEK: u16 = 0x0ACB;
pub const G435_PID_HOLTEK: u16 = 0x0ADF;

const USAGE_PAGE_REALTEK: u16 = 0xFFC0;
const USAGE_PAGE_HOLTEK: u16 = 0xFF00;

/// Command categories (byte 2 of a `"PA"` radio command).
const CAT_OTA: u8 = 0x06;
const CAT_WIRELESS: u8 = 0x0E;

/// OTA command `GET_BATTERY` (`0x0031`), returning millivolts as little-endian `u16`.
const OTA_GET_BATTERY: [u8; 2] = [0x00, 0x31];
const REMOTE_GET_MODE: u8 = 0xE0;
const REMOTE_SET_MODE: u8 = 0xE1;
const REMOTE_GET_CONNECT_STATUS_ACB: u8 = 0xE3;
const LQ_GET_CONNECT_STATUS_ADF: u8 = 0xE6;

/// Plausible Li-Po resting/charging cell voltage bounds in millivolts.
const MIN_BATTERY_MV: u16 = 2500;
const MAX_BATTERY_MV: u16 = 4600;

/// Polling cadence and deferral intervals.
const ADF_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const ACB_REFRESH_INTERVAL: Duration = Duration::from_secs(600);
const ACB_MAX_DEFER_INTERVAL: Duration = Duration::from_secs(1800);
const RETRY_WHEN_OFF_INTERVAL: Duration = Duration::from_secs(60);
const MAX_CONSECUTIVE_NOREPLY: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum G435ReadOutcome {
    BatteryMv(u16),
    HeadsetOff,
    NoReply,
}

#[derive(Debug, Clone)]
struct CachedDongleState {
    last_attempt: Instant,
    last_success: Option<(Instant, u8)>,
    consecutive_noreply: u8,
}

pub struct LogitechG435Collector {
    cache: Mutex<HashMap<String, CachedDongleState>>,
}

impl LogitechG435Collector {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }
}

impl Default for LogitechG435Collector {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns `true` for the two known Logitech G435 LIGHTSPEED dongle PIDs.
pub fn is_g435_dongle_pid(pid: u16) -> bool {
    matches!(pid, G435_PID_REALTEK | G435_PID_HOLTEK)
}

/// Builds a `"PA"` radio command frame: `['P', 'A', category, seq, len, payload...]`.
pub fn pa_command(category: u8, seq: u8, len: u8, payload: &[u8]) -> Vec<u8> {
    let mut cmd = Vec::with_capacity(5 + payload.len());
    cmd.extend_from_slice(&[0x50, 0x41, category, seq, len]);
    cmd.extend_from_slice(payload);
    cmd
}

/// Computes CRC-16/XMODEM (polynomial `0x1021`, initial value `0x0000`).
pub fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if (crc & 0x8000) != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Builds a 65-byte output report (report ID `0x00` + 64-byte Holtek bridge frame) for `046D:0ADF`.
///
/// Layout: `[0x00, hid_cmd, len, crc_lo, crc_hi, data..., 0...]`.
/// CRC-16/XMODEM is calculated over the entire packet with the CRC field zeroed.
pub fn adf_build_report(hid_cmd: u8, data: &[u8]) -> Option<[u8; 65]> {
    if data.len() > 60 {
        return None;
    }
    let mut pkt = [0u8; 65];
    pkt[0] = 0x00;
    pkt[1] = hid_cmd;
    pkt[2] = data.len() as u8;
    pkt[5..5 + data.len()].copy_from_slice(data);
    let crc = crc16_xmodem(&pkt);
    pkt[3] = (crc & 0xFF) as u8;
    pkt[4] = (crc >> 8) as u8;
    Some(pkt)
}

/// Parsed `"PI"` frame emitted by the `046D:0ADF` Holtek bridge input reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiFrame {
    pub typ: u8,
    pub seq: u8,
    pub payload: Vec<u8>,
}

/// Extracts all `"PI"` frames from a `046D:0ADF` 64-byte (or report-ID-prefixed 65-byte) input report.
pub fn adf_parse_input_report(report: &[u8]) -> Vec<PiFrame> {
    if report.len() < 2 {
        return Vec::new();
    }
    // Windows hidapi omits Report ID 0 on interrupt reads, while some backends keep a leading 0x00.
    let slice = if report[0] == 0x00
        && report.len() >= 4
        && report[1] > 0
        && &report[2..4] == b"PI"
    {
        &report[1..]
    } else {
        report
    };

    let size = (slice[0] as usize).min(slice.len().saturating_sub(1));
    let data = &slice[1..1 + size];
    let mut frames = Vec::new();
    let mut i = 0usize;

    while i + 10 <= data.len() && &data[i..i + 2] == b"PI" {
        let typ = data[i + 2];
        let seq = data[i + 3];
        let len = u16::from_le_bytes([data[i + 8], data[i + 9]]) as usize;
        let payload_start = i + 10;
        let payload_end = payload_start.saturating_add(len).min(data.len());
        frames.push(PiFrame {
            typ,
            seq,
            payload: data[payload_start..payload_end].to_vec(),
        });
        i = payload_start.saturating_add(len);
    }

    frames
}

/// Parses a link-layer (`0x0E`) reply payload from a `046D:0ADF` `"PI"` frame.
pub fn parse_adf_lq_reply(frame: &PiFrame, cmd_id: u8) -> Option<u8> {
    if frame.payload.len() >= 2 && frame.payload[0] == cmd_id {
        Some(frame.payload[1])
    } else {
        None
    }
}

/// Parses an OTA (`0x06`) reply payload from a `046D:0ADF` `"PI"` frame.
pub fn parse_adf_ota_reply(frame: &PiFrame, expected_seq: u8) -> Option<u16> {
    let p = &frame.payload;
    if p.len() >= 5
        && p[0] == CAT_OTA
        && (p[1] & 0x80) != 0
        && (p[1] & 0x7F) == (expected_seq & 0x7F)
        && p[2] == 0x00
    {
        Some(u16::from_le_bytes([p[3], p[4]]))
    } else {
        None
    }
}

/// Finds a raw `GET_BATTERY` reply (`07 00 06 <seq|0x80> 00 mv_lo mv_hi`) inside a buffer.
pub fn parse_battery_raw(buf: &[u8]) -> Option<u16> {
    buf.windows(7).find_map(|w| {
        (w[0] == 0x07 && w[1] == 0x00 && w[2] == CAT_OTA && (w[3] & 0x80) != 0 && w[4] == 0x00)
            .then(|| u16::from_le_bytes([w[5], w[6]]))
    })
}

/// Validates that a raw `GET_BATTERY` reading falls within a plausible Li-Po cell voltage range.
pub fn is_valid_battery_mv(mv: u16) -> bool {
    (MIN_BATTERY_MV..=MAX_BATTERY_MV).contains(&mv)
}

/// Finds a plausible headset battery voltage (mV) in a raw reply buffer.
pub fn parse_battery_mv(buf: &[u8]) -> Option<u16> {
    parse_battery_raw(buf).filter(|&mv| is_valid_battery_mv(mv))
}

/// Finds a wireless-category (`0x0E`) get reply (`02 00 <cmd> <value>`) inside a raw buffer.
pub fn parse_remote_value(buf: &[u8], cmd: u8) -> Option<u8> {
    buf.windows(4)
        .find(|w| w[0] == 0x02 && w[1] == 0x00 && w[2] == cmd)
        .map(|w| w[3])
}

/// Estimates Li-Po state of charge (0..=100%) from resting cell voltage in millivolts.
pub fn millivolts_to_percent(mv: u16) -> u8 {
    const CURVE: [(u16, u8); 16] = [
        (4200, 100),
        (4150, 95),
        (4100, 90),
        (4050, 85),
        (4000, 80),
        (3950, 75),
        (3900, 70),
        (3850, 62),
        (3800, 55),
        (3750, 45),
        (3700, 35),
        (3650, 25),
        (3600, 15),
        (3550, 10),
        (3500, 5),
        (3400, 0),
    ];
    if mv >= CURVE[0].0 {
        return 100;
    }
    for pair in CURVE.windows(2) {
        let ((hi_mv, hi_pct), (lo_mv, lo_pct)) = (pair[0], pair[1]);
        if mv >= lo_mv {
            let t = f32::from(mv - lo_mv) / f32::from(hi_mv - lo_mv);
            return (f32::from(lo_pct) + t * f32::from(hi_pct - lo_pct)).round() as u8;
        }
    }
    0
}

/// Resolves a clean display name for a Logitech G435 receiver.
pub fn resolve_g435_name(product_string: Option<&str>) -> String {
    if let Some(raw) = product_string {
        let cleaned = raw
            .trim()
            .replace(" Dongle", "")
            .replace(" Receiver", "")
            .replace(" Transceiver", "");
        let cleaned = cleaned.trim();
        if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case("logitech") {
            return if cleaned.to_ascii_lowercase().contains("logitech") {
                cleaned.to_string()
            } else {
                format!("Logitech {cleaned}")
            };
        }
    }
    "Logitech G435".to_string()
}

/// Decides whether the collector should perform a live HID query now, or reuse cached state.
fn should_query_hardware(
    pid: u16,
    state: Option<&CachedDongleState>,
    now: Instant,
    audio_active: bool,
) -> bool {
    let Some(st) = state else {
        // First time seeing this dongle: query right away.
        return true;
    };

    let since_attempt = now.saturating_duration_since(st.last_attempt);
    let Some((ok_at, _pct)) = st.last_success else {
        // Headset was off or unreachable on the previous attempt: back off so we don't spam USB.
        return since_attempt >= RETRY_WHEN_OFF_INTERVAL;
    };

    match pid {
        G435_PID_HOLTEK => since_attempt >= ADF_REFRESH_INTERVAL,
        G435_PID_REALTEK => {
            if since_attempt < RETRY_WHEN_OFF_INTERVAL {
                return false;
            }
            let since_success = now.saturating_duration_since(ok_at);
            if since_success >= ACB_MAX_DEFER_INTERVAL {
                true
            } else if since_success >= ACB_REFRESH_INTERVAL {
                !audio_active
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Updates cached state after a live hardware read and returns the percentage to report, if any.
fn apply_read_outcome(
    state: Option<&CachedDongleState>,
    outcome: G435ReadOutcome,
    now: Instant,
) -> (CachedDongleState, Option<u8>) {
    match outcome {
        G435ReadOutcome::BatteryMv(mv) => {
            let pct = millivolts_to_percent(mv);
            let next = CachedDongleState {
                last_attempt: now,
                last_success: Some((now, pct)),
                consecutive_noreply: 0,
            };
            (next, Some(pct))
        }
        G435ReadOutcome::HeadsetOff => {
            let next = CachedDongleState {
                last_attempt: now,
                last_success: None,
                consecutive_noreply: 0,
            };
            (next, None)
        }
        G435ReadOutcome::NoReply => {
            let prev_failures = state.map_or(0, |s| s.consecutive_noreply);
            let failures = prev_failures.saturating_add(1);
            let retained = if failures < MAX_CONSECUTIVE_NOREPLY {
                state.and_then(|s| s.last_success)
            } else {
                None
            };
            let pct = retained.map(|(_, p)| p);
            let next = CachedDongleState {
                last_attempt: now,
                last_success: retained,
                consecutive_noreply: failures,
            };
            (next, pct)
        }
    }
}

mod realtek_acb {
    use super::*;

    const REPORT_ID: u8 = 0x06;
    const FEATURE_LEN: usize = 64;
    const OUTPUT_LEN: usize = 515;
    const ACK_OK: u8 = 0x5A;
    const ACK_ALREADY: u8 = 0xFE;

    const ENTER_BOOTLOADER: [u8; 2] = [0x01, 0x03];
    const EXIT_BOOTLOADER: [u8; 2] = [0x08, 0x03];
    const SEND_COMMAND: [u8; 2] = [0x04, 0x03];

    struct BootloaderSession<'a> {
        dev: &'a HidDevice,
        seq: u8,
    }

    impl Drop for BootloaderSession<'_> {
        fn drop(&mut self) {
            let _ = bridge(self.dev, &EXIT_BOOTLOADER, &[]);
        }
    }

    impl BootloaderSession<'_> {
        fn query<T>(
            &mut self,
            category: u8,
            len: u8,
            payload: &[u8],
            parse: impl Fn(&[u8]) -> Option<T>,
        ) -> Option<T> {
            let cmd = pa_command(category, self.seq, len, payload);
            self.seq = self.seq % 127 + 1;

            let mut msg = Vec::with_capacity(2 + cmd.len());
            msg.extend_from_slice(&(cmd.len() as u16).to_le_bytes());
            msg.extend_from_slice(&cmd);
            bridge(self.dev, &SEND_COMMAND, &msg)?;

            let deadline = Instant::now() + Duration::from_millis(1200);
            while Instant::now() < deadline {
                let mut buf = [0u8; FEATURE_LEN];
                buf[0] = REPORT_ID;
                let Ok(n) = self.dev.get_feature_report(&mut buf) else {
                    return None;
                };
                let slice = &buf[..n];
                if slice.get(1).is_some_and(|&b| b != 0xFF) {
                    if let Some(v) = parse(slice) {
                        return Some(v);
                    }
                    continue;
                }
                sleep(Duration::from_millis(30));
            }
            None
        }

        fn battery_raw(&mut self) -> Option<u16> {
            self.query(CAT_OTA, 1, &OTA_GET_BATTERY, parse_battery_raw)
        }
    }

    fn bridge(dev: &HidDevice, op: &[u8; 2], body: &[u8]) -> Option<u8> {
        if 3 + body.len() > OUTPUT_LEN {
            return None;
        }
        let mut report = [0u8; OUTPUT_LEN];
        report[0] = REPORT_ID;
        report[1..3].copy_from_slice(op);
        report[3..3 + body.len()].copy_from_slice(body);

        // On Windows, hidapi 2.6's send_output_report() uses the feature report buffer length
        // (64 bytes) and fails with ERROR_INVALID_PARAMETER for this 515-byte report. write()
        // sends the full output report cleanly.
        #[cfg(windows)]
        let write_ok = dev.write(&report).is_ok();
        #[cfg(not(windows))]
        let write_ok = dev.send_output_report(&report).is_ok();

        if !write_ok {
            return None;
        }

        let deadline = Instant::now() + Duration::from_millis(800);
        let mut buf = [0u8; 64];
        while Instant::now() < deadline {
            let Ok(n) = dev.read_timeout(&mut buf, 100) else {
                return None;
            };
            if n >= 2 && buf[0] == REPORT_ID {
                return Some(buf[1]);
            }
        }
        None
    }

    fn drain(dev: &HidDevice) {
        for _ in 0..16 {
            let mut buf = [0u8; FEATURE_LEN];
            buf[0] = REPORT_ID;
            match dev.get_feature_report(&mut buf) {
                Ok(n) if n >= 2 && buf[1] != 0xFF => continue,
                _ => break,
            }
        }
    }

    pub fn read(dev: &HidDevice) -> G435ReadOutcome {
        let Some(ack) = bridge(dev, &ENTER_BOOTLOADER, &[]) else {
            return G435ReadOutcome::NoReply;
        };
        if ack != ACK_OK && ack != ACK_ALREADY {
            // Still ensure bootloader exit via session guard even on unexpected ACK.
            let _guard = BootloaderSession { dev, seq: 1 };
            return G435ReadOutcome::NoReply;
        }
        let mut session = BootloaderSession { dev, seq: 1 };
        drain(dev);

        // Always query connection status before GET_BATTERY (sending GET_BATTERY first can leave
        // the Realtek bridge unresponsive until replugged).
        let connected = session.query(
            CAT_WIRELESS,
            1,
            &[REMOTE_GET_CONNECT_STATUS_ACB],
            |b| parse_remote_value(b, REMOTE_GET_CONNECT_STATUS_ACB),
        );
        if connected == Some(0) {
            return G435ReadOutcome::HeadsetOff;
        }

        let raw = session.battery_raw();
        if let Some(mv) = raw.filter(|&mv| is_valid_battery_mv(mv)) {
            return G435ReadOutcome::BatteryMv(mv);
        }

        // Remote mode 1 routes OTA commands to the headset; switch and retry once.
        let _ = session.query(CAT_WIRELESS, 2, &[REMOTE_SET_MODE, 0x01], |_| Some(()));
        match session.battery_raw().filter(|&mv| is_valid_battery_mv(mv)) {
            Some(mv) => G435ReadOutcome::BatteryMv(mv),
            None => G435ReadOutcome::NoReply,
        }
    }
}

mod holtek_adf {
    use super::*;

    const HID_CMD_AW_WRITE: u8 = 0x80;
    const HID_CMD_POWER_SAVING: u8 = 0x85;

    struct AdfClient<'a> {
        dev: &'a HidDevice,
        seq: u8,
    }

    impl AdfClient<'_> {
        fn drain(&self) {
            let mut buf = [0u8; 65];
            for _ in 0..16 {
                match self.dev.read_timeout(&mut buf, 5) {
                    Ok(n) if n > 0 => continue,
                    _ => break,
                }
            }
        }

        fn hid_command(&self, hid_cmd: u8, data: &[u8], check_ack: bool) -> bool {
            let Some(pkt) = adf_build_report(hid_cmd, data) else {
                return false;
            };
            if self.dev.write(&pkt).is_err() {
                return false;
            }
            sleep(Duration::from_millis(10));
            let mut reply = [0u8; 65];
            reply[0] = 0x00;
            match self.dev.get_input_report(&mut reply) {
                Ok(n) => {
                    if !check_ack {
                        return true;
                    }
                    let slice = &reply[..n];
                    slice.get(1) == Some(&b'O') || slice.first() == Some(&b'O')
                }
                Err(_) => !check_ack,
            }
        }

        fn send_aw(&mut self, category: u8, len: u8, payload: &[u8]) -> Option<u8> {
            self.seq = self.seq % 127 + 1;
            let sent_seq = self.seq;
            let cmd = pa_command(category, sent_seq, len, payload);
            if !self.hid_command(HID_CMD_AW_WRITE, &cmd, true) {
                return None;
            }
            Some(sent_seq)
        }

        fn wait_for<T>(
            &self,
            timeout: Duration,
            mut matcher: impl FnMut(&[u8], &[PiFrame]) -> Option<T>,
        ) -> Option<T> {
            let deadline = Instant::now() + timeout;
            let mut buf = [0u8; 65];
            while Instant::now() < deadline {
                let Ok(n) = self.dev.read_timeout(&mut buf, 80) else {
                    return None;
                };
                if n == 0 {
                    continue;
                }
                let raw = &buf[..n];
                let frames = adf_parse_input_report(raw);
                if let Some(val) = matcher(raw, &frames) {
                    return Some(val);
                }
            }
            None
        }

        fn lq_get(&mut self, cmd_id: u8) -> Option<u8> {
            self.send_aw(CAT_WIRELESS, 1, &[cmd_id])?;
            self.wait_for(Duration::from_millis(600), |raw, frames| {
                frames
                    .iter()
                    .find_map(|f| parse_adf_lq_reply(f, cmd_id))
                    .or_else(|| parse_remote_value(raw, cmd_id))
            })
        }

        fn set_remote(&mut self, remote: bool) -> bool {
            let target = u8::from(remote);
            if self
                .send_aw(CAT_WIRELESS, 2, &[REMOTE_SET_MODE, target])
                .is_none()
            {
                return false;
            }
            self.lq_get(REMOTE_GET_MODE) == Some(target)
        }
    }

    pub fn read(dev: &HidDevice) -> G435ReadOutcome {
        let mut client = AdfClient { dev, seq: 0 };
        client.drain();

        // Official Logitech update utility disables Holtek bridge power saving on connect.
        let _ = client.hid_command(HID_CMD_POWER_SAVING, &[0x01], false);

        // Bit 0x08 indicates the headset is linked to the receiver.
        if let Some(status) = client.lq_get(LQ_GET_CONNECT_STATUS_ADF) {
            if (status & 0x08) == 0 {
                return G435ReadOutcome::HeadsetOff;
            }
        }

        let was_remote = client.lq_get(REMOTE_GET_MODE) == Some(1);
        let switched_remote = if !was_remote {
            if !client.set_remote(true) {
                return G435ReadOutcome::NoReply;
            }
            true
        } else {
            false
        };

        let outcome = match client.send_aw(CAT_OTA, 1, &OTA_GET_BATTERY) {
            Some(sent_seq) => {
                let mv_opt = client.wait_for(Duration::from_millis(1000), |raw, frames| {
                    frames
                        .iter()
                        .find_map(|f| parse_adf_ota_reply(f, sent_seq))
                        .filter(|&mv| is_valid_battery_mv(mv))
                        .or_else(|| parse_battery_mv(raw))
                });
                match mv_opt {
                    Some(mv) => G435ReadOutcome::BatteryMv(mv),
                    None => G435ReadOutcome::NoReply,
                }
            }
            None => G435ReadOutcome::NoReply,
        };

        if switched_remote {
            let _ = client.set_remote(false);
        }

        outcome
    }
}

struct DongleCandidate {
    id: String,
    pid: u16,
    name: String,
    path: std::ffi::CString,
}

impl BatteryCollector for LogitechG435Collector {
    fn poll_devices(&self) -> Vec<DeviceBattery> {
        let now = Instant::now();

        let candidates: Vec<DongleCandidate> = with_hid_api(|api| {
            let mut best_by_id: HashMap<String, (bool, DongleCandidate)> = HashMap::new();

            for dev_info in api.device_list() {
                if dev_info.vendor_id() != LOGITECH_VID {
                    continue;
                }
                let pid = dev_info.product_id();
                let expected_up = match pid {
                    G435_PID_REALTEK => USAGE_PAGE_REALTEK,
                    G435_PID_HOLTEK => USAGE_PAGE_HOLTEK,
                    _ => continue,
                };

                // On Windows each HID top-level collection is a separate path; only the vendor
                // collection carries the bridge protocol. On Linux hidraw exposes one node so
                // usage_page can be 0; prefer an exact usage_page match.
                let exact_match = dev_info.usage_page() == expected_up;
                #[cfg(windows)]
                if !exact_match {
                    continue;
                }

                let serial = dev_info
                    .serial_number()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| dev_info.path().to_string_lossy().to_string());

                let id = format!("logi_g435_{:04x}_{}", pid, serial);
                let name = resolve_g435_name(dev_info.product_string());
                let path = dev_info.path().to_owned();

                match best_by_id.get(&id) {
                    Some((true, _)) => continue,
                    Some((false, _)) if !exact_match => continue,
                    _ => {
                        best_by_id.insert(
                            id.clone(),
                            (exact_match, DongleCandidate { id, pid, name, path }),
                        );
                    }
                }
            }

            best_by_id.into_values().map(|(_, c)| c).collect()
        })
        .unwrap_or_default();

        let present_ids: HashSet<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
        if let Ok(mut guard) = self.cache.lock() {
            guard.retain(|k, _| present_ids.contains(k.as_str()));
        }

        if candidates.is_empty() {
            return Vec::new();
        }

        let mut results = Vec::new();
        let mut audio_active_cached: Option<bool> = None;

        for cand in candidates {
            let prev_state = self
                .cache
                .lock()
                .ok()
                .and_then(|g| g.get(&cand.id).cloned());

            let audio_active = if cand.pid == G435_PID_REALTEK {
                *audio_active_cached
                    .get_or_insert_with(|| is_audio_playback_active().unwrap_or(false))
            } else {
                false
            };

            let pct_opt = if should_query_hardware(cand.pid, prev_state.as_ref(), now, audio_active)
            {
                let pid = cand.pid;
                let path = cand.path.clone();
                let outcome = with_hid_api(move |api| {
                    let Ok(dev) = api.open_path(&path) else {
                        return G435ReadOutcome::NoReply;
                    };
                    match pid {
                        G435_PID_REALTEK => realtek_acb::read(&dev),
                        G435_PID_HOLTEK => holtek_adf::read(&dev),
                        _ => G435ReadOutcome::NoReply,
                    }
                })
                .unwrap_or(G435ReadOutcome::NoReply);

                let after_now = Instant::now();
                let (next_state, pct) = apply_read_outcome(prev_state.as_ref(), outcome, after_now);
                if let Ok(mut guard) = self.cache.lock() {
                    guard.insert(cand.id.clone(), next_state);
                }
                pct
            } else {
                prev_state.and_then(|s| s.last_success.map(|(_, p)| p))
            };

            if let Some(percentage) = pct_opt {
                results.push(DeviceBattery::new(
                    cand.id,
                    cand.name,
                    DeviceType::Headset,
                    percentage,
                    false,
                    true,
                    BatterySource::LogitechHidpp,
                ));
            }
        }

        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_bytes(s: &str) -> Vec<u8> {
        let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..compact.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&compact[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn test_crc16_xmodem_reference_and_adf_report() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31C3);

        let pkt = adf_build_report(0x85, &[0x01]).expect("valid 0ADF report");
        assert_eq!(pkt[0], 0x00);
        assert_eq!(pkt[1], 0x85);
        assert_eq!(pkt[2], 0x01);
        assert_eq!(pkt[5], 0x01);

        let mut zeroed = pkt;
        zeroed[3] = 0;
        zeroed[4] = 0;
        let expected_crc = crc16_xmodem(&zeroed);
        assert_eq!(u16::from_le_bytes([pkt[3], pkt[4]]), expected_crc);

        assert!(adf_build_report(0x80, &[0u8; 61]).is_none());
    }

    #[test]
    fn test_parse_acb_battery_and_remote_replies() {
        // Captured 046D:0ACB Feature Report 6 reply (4146 mV).
        let buf = hex_bytes("06 50 49 01 c8 75 48 0d 00 07 00 06 82 00 32 10 00 00 ff ff ff");
        assert_eq!(parse_battery_mv(&buf), Some(4146));

        // Same reply in remote mode 0 returns garbage voltage (210 mV) and must be rejected.
        let bad = hex_bytes("06 50 49 01 c0 d6 43 00 00 07 00 06 82 00 d2 00 00 00 ff ff");
        assert_eq!(parse_battery_raw(&bad), Some(210));
        assert_eq!(parse_battery_mv(&bad), None);

        let mode_buf = hex_bytes("06 50 49 0e c7 00 00 00 00 02 00 e0 01 ff ff");
        assert_eq!(parse_remote_value(&mode_buf, REMOTE_GET_MODE), Some(1));

        let conn_buf = hex_bytes("06 50 49 0e c2 00 00 00 00 02 00 e3 01 ff ff");
        assert_eq!(
            parse_remote_value(&conn_buf, REMOTE_GET_CONNECT_STATUS_ACB),
            Some(1)
        );
    }

    #[test]
    fn test_parse_adf_input_reports() {
        // Captured 046D:0ADF mode reply containing two frames.
        let mut mode_rpt = hex_bytes(
            "19 50 49 01 c0 86 17 26 01 03 00 0e 82 00 \
             50 49 0e d6 00 00 00 00 02 00 e0 01",
        );
        mode_rpt.resize(64, 0);
        let frames = adf_parse_input_report(&mode_rpt);
        assert_eq!(frames.len(), 2);
        assert_eq!(parse_adf_lq_reply(&frames[0], REMOTE_GET_MODE), None);
        assert_eq!(parse_adf_lq_reply(&frames[1], REMOTE_GET_MODE), Some(1));

        // Captured 046D:0ADF battery reply (seq 3, 4203 mV).
        let mut bat_rpt = hex_bytes("11 50 49 01 d7 98 fb 36 00 07 00 06 83 00 6b 10 00 00");
        bat_rpt.resize(64, 0);
        let bat_frames = adf_parse_input_report(&bat_rpt);
        assert_eq!(bat_frames.len(), 1);
        assert_eq!(parse_adf_ota_reply(&bat_frames[0], 3), Some(4203));
        assert_eq!(parse_adf_ota_reply(&bat_frames[0], 4), None);

        // Also handle leading Report ID 0x00 if present.
        let mut prefixed = vec![0x00];
        prefixed.extend_from_slice(&bat_rpt);
        let prefixed_frames = adf_parse_input_report(&prefixed);
        assert_eq!(prefixed_frames.len(), 1);
        assert_eq!(parse_adf_ota_reply(&prefixed_frames[0], 3), Some(4203));
    }

    #[test]
    fn test_millivolts_to_percent_curve() {
        assert_eq!(millivolts_to_percent(4300), 100);
        assert_eq!(millivolts_to_percent(4200), 100);
        assert_eq!(millivolts_to_percent(4146), 95);
        assert_eq!(millivolts_to_percent(3725), 40);
        assert_eq!(millivolts_to_percent(3400), 0);
        assert_eq!(millivolts_to_percent(3200), 0);
    }

    #[test]
    fn test_resolve_g435_name() {
        assert_eq!(resolve_g435_name(None), "Logitech G435");
        assert_eq!(resolve_g435_name(Some("Logitech")), "Logitech G435");
        assert_eq!(
            resolve_g435_name(Some("G435 Wireless Gaming Headset")),
            "Logitech G435 Wireless Gaming Headset"
        );
        assert_eq!(
            resolve_g435_name(Some("Logitech G435 Dongle")),
            "Logitech G435"
        );
    }

    #[test]
    fn test_acb_throttling_defers_while_audio_active() {
        let t0 = Instant::now();
        // Initial poll always runs.
        assert!(should_query_hardware(G435_PID_REALTEK, None, t0, true));

        let (st, pct) = apply_read_outcome(None, G435ReadOutcome::BatteryMv(4000), t0);
        assert_eq!(pct, Some(80));

        // 5 minutes later: still within 10-minute cooldown.
        assert!(!should_query_hardware(
            G435_PID_REALTEK,
            Some(&st),
            t0 + Duration::from_secs(300),
            false
        ));

        // 11 minutes later with audio playing: defer to avoid audio cut.
        assert!(!should_query_hardware(
            G435_PID_REALTEK,
            Some(&st),
            t0 + Duration::from_secs(660),
            true
        ));

        // 11 minutes later with audio idle: allowed to refresh.
        assert!(should_query_hardware(
            G435_PID_REALTEK,
            Some(&st),
            t0 + Duration::from_secs(660),
            false
        ));

        // 31 minutes later even with audio active: forced refresh cap reached.
        assert!(should_query_hardware(
            G435_PID_REALTEK,
            Some(&st),
            t0 + Duration::from_secs(1860),
            true
        ));
    }

    #[test]
    fn test_adf_throttling_and_failure_retention() {
        let t0 = Instant::now();
        assert!(should_query_hardware(G435_PID_HOLTEK, None, t0, true));

        let (st1, pct1) = apply_read_outcome(None, G435ReadOutcome::BatteryMv(4100), t0);
        assert_eq!(pct1, Some(90));
        assert!(!should_query_hardware(
            G435_PID_HOLTEK,
            Some(&st1),
            t0 + Duration::from_secs(30),
            false
        ));
        assert!(should_query_hardware(
            G435_PID_HOLTEK,
            Some(&st1),
            t0 + Duration::from_secs(60),
            true
        ));

        // Single transient NoReply retains cached reading.
        let (st2, pct2) = apply_read_outcome(
            Some(&st1),
            G435ReadOutcome::NoReply,
            t0 + Duration::from_secs(60),
        );
        assert_eq!(pct2, Some(90));

        // Second consecutive NoReply clears cached reading.
        let (st3, pct3) = apply_read_outcome(
            Some(&st2),
            G435ReadOutcome::NoReply,
            t0 + Duration::from_secs(120),
        );
        assert_eq!(pct3, None);
        assert!(st3.last_success.is_none());

        // Explicit HeadsetOff clears immediately.
        let (_st4, pct4) = apply_read_outcome(
            Some(&st1),
            G435ReadOutcome::HeadsetOff,
            t0 + Duration::from_secs(60),
        );
        assert_eq!(pct4, None);
    }
}
