use crate::DeviceBattery;
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Generates an anonymized Markdown hardware diagnostic report (detected devices,
/// USB-HID VID/PID/UsagePage table, and Bluetooth PnP battery nodes) using the
/// crate name and version as metadata.
pub fn build_hardware_diagnostics_report(detected_devices: &[DeviceBattery]) -> String {
    build_hardware_diagnostics_report_with_meta(
        detected_devices,
        "batterydock-core",
        env!("CARGO_PKG_VERSION"),
    )
}

/// Generates an anonymized Markdown hardware diagnostic report (detected devices,
/// USB-HID VID/PID/UsagePage table, and Bluetooth PnP battery nodes) with caller-supplied
/// application name and version metadata.
pub fn build_hardware_diagnostics_report_with_meta(
    detected_devices: &[DeviceBattery],
    app_name: &str,
    app_version: &str,
) -> String {
    let mut out = String::with_capacity(2048);

    let _ = writeln!(out, "### {app_name} Hardware Diagnostics");
    let _ = writeln!(out, "- **App Version:** v{app_version}");
    let _ = writeln!(out, "- **OS:** {}", std::env::consts::OS);
    let _ = writeln!(out);

    let _ = writeln!(
        out,
        "#### 1. Detected Battery Devices ({})",
        detected_devices.len()
    );
    if detected_devices.is_empty() {
        let _ = writeln!(out, "- *(none)*");
    } else {
        for dev in detected_devices {
            let _ = writeln!(
                out,
                "- `{}` | type={:?} | source={} | battery={}% | charging={} | asleep={}",
                dev.name,
                dev.device_type,
                dev.source.display_name(),
                dev.percentage,
                dev.is_charging,
                dev.is_asleep
            );
        }
    }
    let _ = writeln!(out);

    // 2. USB-HID enumeration (deduplicated by VID/PID/UsagePage/Usage, no serial numbers)
    let _ = writeln!(out, "#### 2. USB-HID Interfaces (Anonymized)");
    if let Some(hid_section) = super::with_hid_api(move |api| {
        let mut sec = String::new();
        let mut entries: BTreeSet<(u16, u16, u16, u16, String, String)> = BTreeSet::new();
        for info in api.device_list() {
            let mfg = info
                .manufacturer_string()
                .unwrap_or("")
                .trim()
                .to_string();
            let prod = info.product_string().unwrap_or("").trim().to_string();
            entries.insert((
                info.vendor_id(),
                info.product_id(),
                info.usage_page(),
                info.usage(),
                mfg,
                prod,
            ));
        }
        if entries.is_empty() {
            let _ = writeln!(sec, "- *(no HID devices found)*");
        } else {
            let _ = writeln!(sec, "```text");
            for (vid, pid, up, u, mfg, prod) in entries {
                let label = match (mfg.is_empty(), prod.is_empty()) {
                    (false, false) => format!("{mfg} - {prod}"),
                    (false, true) => mfg,
                    (true, false) => prod,
                    (true, true) => "(unnamed)".to_string(),
                };
                let _ = writeln!(
                    sec,
                    "VID_{vid:04X} PID_{pid:04X} | UsagePage=0x{up:04X} Usage=0x{u:04X} | {label}"
                );
            }
            let _ = writeln!(sec, "```");
        }
        sec
    }) {
        out.push_str(&hid_section);
    } else {
        let _ = writeln!(out, "- *(HID enumeration unavailable)*");
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "#### 3. Bluetooth & PnP Battery Nodes");
    let bt_lines = collect_bluetooth_diagnostic_lines();
    if bt_lines.is_empty() {
        let _ = writeln!(out, "- *(no Bluetooth battery nodes reported)*");
    } else {
        let _ = writeln!(out, "```text");
        for line in bt_lines {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "```");
    }

    out
}

#[cfg(windows)]
fn collect_bluetooth_diagnostic_lines() -> Vec<String> {
    use crate::bluetooth::{make_hstring_iterable, DEVPKEY_BLUETOOTH_BATTERY};
    use windows::core::{Interface, HSTRING};
    use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
    use windows::Foundation::IPropertyValue;

    let mut lines = Vec::new();
    let aqs = HSTRING::from("System.Devices.Present:=System.StructuredQueryType.Boolean#True");
    let props_req = make_hstring_iterable(&[
        DEVPKEY_BLUETOOTH_BATTERY,
        "System.Devices.BatteryLife",
        "System.Devices.DeviceInstanceId",
    ]);
    let Ok(op) = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &aqs,
        &props_req,
        DeviceInformationKind::Device,
    ) else {
        return lines;
    };
    let Ok(results) = op.get() else {
        return lines;
    };

    for dev in results {
        let name = dev.Name().map(|h| h.to_string()).unwrap_or_default();
        let id = dev.Id().map(|h| h.to_string()).unwrap_or_default();
        if !crate::bluetooth::is_bluetooth_pnp_instance_id(&id) {
            continue;
        }
        let Ok(props) = dev.Properties() else {
            continue;
        };
        let read_batt = |key: &str| {
            props
                .Lookup(&HSTRING::from(key))
                .ok()
                .and_then(|v| v.cast::<IPropertyValue>().ok())
                .and_then(|pv| {
                    pv.GetUInt8()
                        .ok()
                        .or_else(|| pv.GetUInt32().ok().map(|x| x as u8))
                })
        };
        let Some(pct) = read_batt(DEVPKEY_BLUETOOTH_BATTERY)
            .or_else(|| read_batt("System.Devices.BatteryLife"))
        else {
            continue;
        };

        // Redact trailing hardware instance/MAC segment after the second backslash for privacy
        let safe_id = redact_instance_id(&id);
        lines.push(format!("{safe_id} | {name} | battery={pct}%"));
    }

    lines
}

#[cfg(not(windows))]
fn collect_bluetooth_diagnostic_lines() -> Vec<String> {
    Vec::new()
}

fn is_hex_slice(bytes: &[u8]) -> bool {
    bytes.iter().all(|b| b.is_ascii_hexdigit())
}

/// Returns the byte length of a standard UUID starting at `bytes[0..]`
/// (either braced `{8-4-4-4-12}` = 38 bytes or unbraced `8-4-4-4-12` = 36 bytes).
fn match_uuid_prefix(bytes: &[u8]) -> Option<usize> {
    let (inner, total_len) = if bytes.first() == Some(&b'{') {
        if bytes.len() < 38 || bytes[37] != b'}' {
            return None;
        }
        (&bytes[1..37], 38)
    } else if bytes.len() >= 36 {
        (&bytes[..36], 36)
    } else {
        return None;
    };

    let valid_hyphens =
        inner[8] == b'-' && inner[13] == b'-' && inner[18] == b'-' && inner[23] == b'-';
    if valid_hyphens
        && is_hex_slice(&inner[0..8])
        && is_hex_slice(&inner[9..13])
        && is_hex_slice(&inner[14..18])
        && is_hex_slice(&inner[19..23])
        && is_hex_slice(&inner[24..36])
    {
        Some(total_len)
    } else {
        None
    }
}

/// Matches a 6-byte colon- or hyphen-separated MAC address (`XX:XX:XX:XX:XX:XX` or `XX-XX-XX-XX-XX-XX`)
/// starting at `bytes[i..]`.
fn is_delimited_mac_at(bytes: &[u8], i: usize) -> bool {
    if i + 17 > bytes.len() {
        return false;
    }
    let sep = bytes[i + 2];
    if sep != b':' && sep != b'-' {
        return false;
    }
    if i > 0 && bytes[i - 1] == sep {
        return false;
    }
    if i + 17 < bytes.len() {
        let next = bytes[i + 17];
        if next == sep || next.is_ascii_hexdigit() {
            return false;
        }
    }
    for group in 0..6 {
        let base = i + group * 3;
        if !bytes[base].is_ascii_hexdigit() || !bytes[base + 1].is_ascii_hexdigit() {
            return false;
        }
        if group < 5 && bytes[base + 2] != sep {
            return false;
        }
    }
    true
}

/// Returns true if `bytes[..i]` ends with a recognized Bluetooth prefix that is immediately
/// followed by a MAC address with no separator (e.g. `BluetoothLEAABBCCDDEEFF`).
fn ends_with_bluetooth_prefix(bytes: &[u8], i: usize) -> bool {
    let prefix = &bytes[..i];
    for candidate in [b"bluetoothle".as_slice(), b"bluetooth".as_slice()] {
        if prefix.len() >= candidate.len()
            && prefix[prefix.len() - candidate.len()..].eq_ignore_ascii_case(candidate)
        {
            return true;
        }
    }
    false
}

/// Matches a contiguous 12-hex-digit MAC address starting at `bytes[i..]` after start-of-string,
/// a common PnP/AEP separator (`_`, `&`, `:`, `-`, `#`), or a `Bluetooth`/`BluetoothLE` prefix.
fn is_contiguous_mac_at(bytes: &[u8], i: usize) -> bool {
    if i + 12 > bytes.len() {
        return false;
    }
    let valid_before = if i == 0 {
        true
    } else {
        matches!(bytes[i - 1], b'_' | b'&' | b':' | b'-' | b'#')
            || ends_with_bluetooth_prefix(bytes, i)
    };
    if !valid_before {
        return false;
    }
    if i + 12 < bytes.len() && bytes[i + 12].is_ascii_hexdigit() {
        return false;
    }
    is_hex_slice(&bytes[i..i + 12])
}

fn redact_mac_patterns(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = String::with_capacity(segment.len());
    let mut i = 0usize;

    while i < bytes.len() {
        // Preserve standard UUIDs verbatim so their trailing 12-hex node group is not redacted.
        let before_is_non_hex = i == 0 || !bytes[i - 1].is_ascii_hexdigit();
        if bytes[i] == b'{' || before_is_non_hex {
            if let Some(uuid_len) = match_uuid_prefix(&bytes[i..]) {
                out.push_str(&segment[i..i + uuid_len]);
                i += uuid_len;
                continue;
            }
        }

        if is_delimited_mac_at(bytes, i) {
            out.push_str("<redacted>");
            i += 17;
            continue;
        }

        if is_contiguous_mac_at(bytes, i) {
            out.push_str("<redacted>");
            i += 12;
            continue;
        }

        let ch = segment[i..].chars().next().expect("valid UTF-8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

pub fn redact_instance_id(instance_id: &str) -> String {
    let mut parts = instance_id.split('\\');
    match (parts.next(), parts.next()) {
        (Some(p1), Some(p2)) => {
            format!(
                "{}\\{}\\<redacted>",
                redact_mac_patterns(p1),
                redact_mac_patterns(p2)
            )
        }
        _ => redact_mac_patterns(instance_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BatterySource, DeviceType};

    #[test]
    fn test_redact_instance_id_hides_mac_suffix() {
        let raw = "BTHENUM\\{0000111E-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0EAF\\A&31DAB596&0&00A41C94297E_C00000000";
        let redacted = redact_instance_id(raw);
        assert_eq!(
            redacted,
            "BTHENUM\\{0000111E-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0EAF\\<redacted>"
        );
        assert!(!redacted.contains("00A41C94297E"));
    }

    #[test]
    fn test_redact_instance_id_hides_bthle_dev_mac() {
        let raw = "BTHLE\\Dev_AABBCCDDEEFF\\7&123456&0&AABBCCDDEEFF";
        let redacted = redact_instance_id(raw);
        assert_eq!(redacted, "BTHLE\\Dev_<redacted>\\<redacted>");
        assert!(!redacted.to_ascii_uppercase().contains("AABBCCDDEEFF"));
    }

    #[test]
    fn test_redact_instance_id_hides_bluetooth_le_aep_macs() {
        let colon = "BluetoothLE#BluetoothLEaa:bb:cc:dd:ee:ff-11:22:33:44:55:66";
        let redacted_colon = redact_instance_id(colon);
        assert_eq!(redacted_colon, "BluetoothLE#BluetoothLE<redacted>-<redacted>");
        assert!(!redacted_colon.contains("aa:bb:cc:dd:ee:ff"));
        assert!(!redacted_colon.contains("11:22:33:44:55:66"));

        let hyphen = "BluetoothLE#BluetoothLEAA-BB-CC-DD-EE-FF";
        let redacted_hyphen = redact_instance_id(hyphen);
        assert_eq!(redacted_hyphen, "BluetoothLE#BluetoothLE<redacted>");
        assert!(!redacted_hyphen.contains("AA-BB-CC-DD-EE-FF"));

        let contiguous = "BluetoothLE#BluetoothLEaabbccddeeff-112233445566";
        let redacted_contig = redact_instance_id(contiguous);
        assert_eq!(redacted_contig, "BluetoothLE#BluetoothLE<redacted>-<redacted>");
        assert!(!redacted_contig.contains("aabbccddeeff"));
        assert!(!redacted_contig.contains("112233445566"));
    }

    #[test]
    fn test_redact_instance_id_preserves_uuid_and_vid_pid() {
        let raw = "BTHLEDevice\\{0000180F-0000-1000-8000-00805F9B34FB}_Dev_VID&02045E_PID&0B13_REV&0509_AABBCCDDEEFF\\8&1234567&0&0011";
        let redacted = redact_instance_id(raw);
        assert_eq!(
            redacted,
            "BTHLEDevice\\{0000180F-0000-1000-8000-00805F9B34FB}_Dev_VID&02045E_PID&0B13_REV&0509_<redacted>\\<redacted>"
        );
        assert!(redacted.contains("{0000180F-0000-1000-8000-00805F9B34FB}"));
        assert!(redacted.contains("VID&02045E"));
        assert!(redacted.contains("PID&0B13"));
        assert!(!redacted.contains("AABBCCDDEEFF"));

        let unbraced = "0000111E-0000-1000-8000-00805F9B34FB_VID&0002054C_PID&0EAF";
        assert_eq!(redact_instance_id(unbraced), unbraced);
    }

    #[test]
    fn test_redact_instance_id_does_not_truncate_longer_hex_or_delimited_chains() {
        let longer_hex = "USB\\VID_046D_PID_C53F_0123456789ABCDEF\\serial";
        assert_eq!(
            redact_instance_id(longer_hex),
            "USB\\VID_046D_PID_C53F_0123456789ABCDEF\\<redacted>"
        );
    }

    #[test]
    fn test_build_hardware_diagnostics_report_contains_sections() {
        let dev = DeviceBattery::new(
            "dev_1",
            "Test Headset",
            DeviceType::Headset,
            72,
            false,
            true,
            BatterySource::LogitechHidpp,
        );
        let core_report = build_hardware_diagnostics_report(std::slice::from_ref(&dev));
        assert!(core_report.contains("### batterydock-core Hardware Diagnostics"));
        assert!(core_report.contains("Test Headset"));
        assert!(core_report.contains("battery=72%"));
        assert!(core_report.contains("#### 2. USB-HID Interfaces"));
        assert!(core_report.contains("#### 3. Bluetooth & PnP Battery Nodes"));

        let app_report = build_hardware_diagnostics_report_with_meta(&[dev], "BatteryDock", "1.3.0");
        assert!(app_report.contains("### BatteryDock Hardware Diagnostics"));
        assert!(app_report.contains("- **App Version:** v1.3.0"));
    }
}
