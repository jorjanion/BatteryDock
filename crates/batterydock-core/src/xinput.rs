use super::intelligence::record_device_activity;
use super::{BatteryCollector, BatterySource, DeviceBattery, DeviceType};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows::Gaming::Input::Gamepad;
use windows::System::Power::BatteryStatus;
use windows::Win32::UI::Input::XboxController::{
    XInputGetBatteryInformation, XInputGetState, BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL_EMPTY,
    BATTERY_LEVEL_FULL, BATTERY_LEVEL_LOW, BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_ALKALINE,
    BATTERY_TYPE_DISCONNECTED, BATTERY_TYPE_NIMH, BATTERY_TYPE_WIRED, XINPUT_BATTERY_INFORMATION,
    XINPUT_STATE,
};

#[derive(Debug, Clone, Copy, PartialEq)]
struct WinrtGamepadInputState {
    buttons: u32,
    triggers: [f64; 2],
    sticks: [f64; 4],
}

impl WinrtGamepadInputState {
    fn has_activity(&self, prev: Option<&Self>) -> bool {
        if self.buttons != 0 {
            return true;
        }
        if self.triggers[0] > 0.08 || self.triggers[1] > 0.08 {
            return true;
        }
        if self.sticks.iter().any(|&v| v.abs() > 0.30) {
            return true;
        }
        if let Some(prev) = prev {
            if self.buttons != prev.buttons {
                return true;
            }
            if (self.triggers[0] - prev.triggers[0]).abs() > 0.06
                || (self.triggers[1] - prev.triggers[1]).abs() > 0.06
            {
                return true;
            }
            if self
                .sticks
                .iter()
                .zip(prev.sticks)
                .any(|(&a, b)| (a - b).abs() > 0.10)
            {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LegacyXInputSnapshot {
    packet_number: u32,
    buttons: u16,
    triggers: [u8; 2],
    sticks: [i16; 4],
}

impl LegacyXInputSnapshot {
    fn has_activity(&self, prev: Option<&Self>) -> bool {
        if self.buttons != 0 || self.triggers[0] > 20 || self.triggers[1] > 20 {
            return true;
        }
        if self
            .sticks
            .iter()
            .any(|&v| i32::from(v).unsigned_abs() > 10_000)
        {
            return true;
        }
        if let Some(prev) = prev {
            if self.packet_number != prev.packet_number {
                return true;
            }
        }
        false
    }
}

static LAST_WINRT_STATE: OnceLock<Mutex<HashMap<String, WinrtGamepadInputState>>> = OnceLock::new();
static LAST_XINPUT_STATE: OnceLock<Mutex<HashMap<String, LegacyXInputSnapshot>>> = OnceLock::new();

fn update_winrt_activity(id: &str, state: WinrtGamepadInputState) -> bool {
    let map = LAST_WINRT_STATE.get_or_init(|| Mutex::new(HashMap::new()));
    let prev = map
        .lock()
        .ok()
        .and_then(|mut guard| guard.insert(id.to_string(), state));
    state.has_activity(prev.as_ref())
}

fn update_legacy_xinput_activity(id: &str, state: LegacyXInputSnapshot) -> bool {
    let map = LAST_XINPUT_STATE.get_or_init(|| Mutex::new(HashMap::new()));
    let prev = map
        .lock()
        .ok()
        .and_then(|mut guard| guard.insert(id.to_string(), state));
    state.has_activity(prev.as_ref())
}

pub struct XInputCollector;

impl XInputCollector {
    pub fn new() -> Self {
        Self
    }

    /// Attempts to query Xbox gamepads via Windows.Gaming.Input (provides exact battery percentages
    /// for Xbox One, Xbox Series X/S, and Xbox Elite controllers over Bluetooth & Xbox Wireless Adapter).
    fn poll_winrt_gamepads(&self) -> Vec<DeviceBattery> {
        let mut devices = Vec::new();

        let Ok(gamepads) = Gamepad::Gamepads() else {
            return devices;
        };

        for (idx, gamepad) in gamepads.into_iter().enumerate() {
            let Ok(report) = gamepad.TryGetBatteryReport() else {
                continue;
            };

            let Ok(status) = report.Status() else {
                continue;
            };

            if status == BatteryStatus::NotPresent {
                continue;
            }

            let is_charging = status == BatteryStatus::Charging;

            let remaining = report
                .RemainingCapacityInMilliwattHours()
                .ok()
                .and_then(|r| r.Value().ok());
            let full = report
                .FullChargeCapacityInMilliwattHours()
                .ok()
                .and_then(|f| f.Value().ok());

            let percentage = if let (Some(rem), Some(f)) = (remaining, full) {
                if f > 0 {
                    ((rem as f32 / f as f32) * 100.0).clamp(0.0, 100.0).round() as u8
                } else {
                    100
                }
            } else {
                // If mWh capacity is omitted by firmware, map default charge level
                if is_charging {
                    95
                } else {
                    75
                }
            };

            let id = format!("xbox_winrt_{}", idx);
            if let Ok(reading) = gamepad.GetCurrentReading() {
                let state = WinrtGamepadInputState {
                    buttons: reading.Buttons.0,
                    triggers: [reading.LeftTrigger, reading.RightTrigger],
                    sticks: [
                        reading.LeftThumbstickX,
                        reading.LeftThumbstickY,
                        reading.RightThumbstickX,
                        reading.RightThumbstickY,
                    ],
                };
                if update_winrt_activity(&id, state) {
                    record_device_activity(&id);
                }
            }

            let name = if idx == 0 {
                "Xbox Wireless Controller".to_string()
            } else {
                format!("Xbox Wireless Controller #{}", idx + 1)
            };

            devices.push(DeviceBattery::new(
                id,
                name,
                DeviceType::Gamepad,
                percentage,
                is_charging,
                true,
                BatterySource::XInput,
            ));
        }

        devices
    }

    /// Fallback query via legacy Win32 XInputGetBatteryInformation (4 discrete levels).
    fn poll_legacy_xinput(&self) -> Vec<DeviceBattery> {
        let mut devices = Vec::new();

        for user_index in 0..4 {
            let mut info = XINPUT_BATTERY_INFORMATION::default();
            let result = unsafe {
                XInputGetBatteryInformation(user_index, BATTERY_DEVTYPE_GAMEPAD, &mut info)
            };

            if result == 0 {
                if info.BatteryType == BATTERY_TYPE_DISCONNECTED {
                    continue;
                }

                let is_wired = info.BatteryType == BATTERY_TYPE_WIRED;
                let (percentage, is_charging) = if is_wired {
                    (100, true)
                } else if info.BatteryType == BATTERY_TYPE_ALKALINE
                    || info.BatteryType == BATTERY_TYPE_NIMH
                    || info.BatteryType.0 == 0x04
                {
                    match info.BatteryLevel {
                        x if x == BATTERY_LEVEL_EMPTY => (10, false),
                        x if x == BATTERY_LEVEL_LOW => (30, false),
                        x if x == BATTERY_LEVEL_MEDIUM => (65, false),
                        x if x == BATTERY_LEVEL_FULL => (95, false),
                        _ => (50, false),
                    }
                } else {
                    continue;
                };

                let id = format!("xinput_pad_{}", user_index);
                let mut xstate = XINPUT_STATE::default();
                if unsafe { XInputGetState(user_index, &mut xstate) } == 0 {
                    let snap = LegacyXInputSnapshot {
                        packet_number: xstate.dwPacketNumber,
                        buttons: xstate.Gamepad.wButtons.0,
                        triggers: [xstate.Gamepad.bLeftTrigger, xstate.Gamepad.bRightTrigger],
                        sticks: [
                            xstate.Gamepad.sThumbLX,
                            xstate.Gamepad.sThumbLY,
                            xstate.Gamepad.sThumbRX,
                            xstate.Gamepad.sThumbRY,
                        ],
                    };
                    if update_legacy_xinput_activity(&id, snap) {
                        record_device_activity(&id);
                    }
                }

                let name = if user_index == 0 {
                    "Xbox Wireless Controller".to_string()
                } else {
                    format!("Xbox Wireless Controller #{}", user_index + 1)
                };

                devices.push(DeviceBattery::new(
                    id,
                    name,
                    DeviceType::Gamepad,
                    percentage,
                    is_charging,
                    true,
                    BatterySource::XInput,
                ));
            }
        }

        devices
    }
}

impl Default for XInputCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl BatteryCollector for XInputCollector {
    fn poll_devices(&self) -> Vec<DeviceBattery> {
        // Prefer modern Windows.Gaming.Input reports with exact milliwatt-hour precision
        let winrt_devs = self.poll_winrt_gamepads();
        if !winrt_devs.is_empty() {
            return winrt_devs;
        }

        // Fall back to legacy XInput for older controllers
        self.poll_legacy_xinput()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_xinput_activity_detection() {
        let idle_winrt = WinrtGamepadInputState {
            buttons: 0,
            triggers: [0.0, 0.0],
            sticks: [0.02, -0.03, 0.01, 0.0],
        };
        assert!(!idle_winrt.has_activity(None));
        assert!(!idle_winrt.has_activity(Some(&idle_winrt)));

        let moved_winrt = WinrtGamepadInputState {
            sticks: [0.20, -0.03, 0.01, 0.0],
            ..idle_winrt
        };
        assert!(moved_winrt.has_activity(Some(&idle_winrt)));

        let idle_legacy = LegacyXInputSnapshot {
            packet_number: 42,
            buttons: 0,
            triggers: [0, 0],
            sticks: [500, -400, 100, 0],
        };
        assert!(!idle_legacy.has_activity(None));
        assert!(!idle_legacy.has_activity(Some(&idle_legacy)));

        // Even if button was pressed & released between polls, dwPacketNumber increments
        let tapped_between_polls = LegacyXInputSnapshot {
            packet_number: 44,
            ..idle_legacy
        };
        assert!(tapped_between_polls.has_activity(Some(&idle_legacy)));
    }

    #[test]
    fn test_xinput_collector_creation() {
        let collector = XInputCollector::new();
        let _ = collector.poll_devices();
    }
}
