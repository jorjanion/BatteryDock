# batterydock-core

Cross-platform peripheral battery detection and polling engine extracted from [BatteryDock](https://github.com/jorjanion/BatteryDock).

## Supported Protocols and Hardware

- **Logitech HID++** (LIGHTSPEED, Unifying, Bolt receivers and direct devices)
- **Razer** (HyperSpeed Wireless and BlackShark PA receivers)
- **VXE / ATK** (2.4 GHz and split-channel wireless mice)
- **Telink** 2.4 GHz wireless peripherals
- **AJAZZ / NearLink** (`VID_7768` wireless dongles and wired USB mode)
- **Bluetooth LE GATT & Windows PnP** (Windows)
- **Xbox / XInput & Windows.Gaming.Input** (Windows)
- **PlayStation DualSense / DualShock** over USB/Bluetooth HID
- **Nintendo Switch** Pro Controller / Joy-Con HID
- **Wireless Audio Headsets & Generic HID Power Page**
- **Apple IOKit / Bluetooth** (`ioreg` on macOS)

## Installation

Add `batterydock-core` to your `Cargo.toml`:

```toml
[dependencies]
batterydock-core = { git = "https://github.com/jorjanion/BatteryDock" }
```

Or once published to crates.io:

```toml
[dependencies]
batterydock-core = "0.1"
```

## Quick Start

### One-shot poll

```rust
use batterydock_core::poll_once;

fn main() {
    let snapshot = poll_once();
    for dev in snapshot.devices {
        println!(
            "{} ({:?}): {}% (charging: {})",
            dev.name, dev.device_type, dev.percentage, dev.is_charging
        );
    }
}
```

### Continuous background polling

```rust
use batterydock_core::BatteryEngine;
use std::time::Duration;

fn main() {
    let engine = BatteryEngine::start(Duration::from_secs(5));
    if let Ok(devices) = engine.receiver().recv_timeout(Duration::from_secs(5)) {
        for dev in devices {
            println!("{}: {}%", dev.name, dev.percentage);
        }
    }
}
```

## License

Licensed under the [MIT License](LICENSE).
