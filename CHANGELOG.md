# Changelog

All notable changes to **BatteryDock** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [1.5.5] - 2026-12-28

BatteryDock 1.5.5 fixes PlayStation DualSense Bluetooth battery reading and false sleep mode while gaming, overhauls battery autonomy intelligence for quantized peripherals and sleep/reconnect sessions, adds native macOS idle detection, localizes Settings, tray menus, and notifications, hardens the auto-updater with SHA-256 verification, and improves polling performance.

### Fixed
- **PlayStation DualSense Bluetooth Battery & Extended Reports**: Unlock Bluetooth extended HID input reports (`0x31` for DualSense and `0x11` for DualShock 4) and reject zero-padded legacy `0x01` Bluetooth frames so controllers never misreport 0% battery.
- **Gamepad, Wheel & VR Sleep Mode While Playing**: Separated `Gamepad`, `Wheel`, and `VRHeadset` from keyboard/mouse idle timeouts (since controller input does not reset Windows `GetLastInputInfo()`), added live input and motion activity tracking for DualSense/DualShock 4 (buttons, sticks, triggers, touchpad, gyro, and accelerometer), Xbox (WinRT & XInput packet counters), and Nintendo Switch controllers, and kept them awake during active audio playback.
- **Battery Autonomy & Intelligence Accuracy**:
  - Reset estimation windows when switching between charging and discharging so prior sessions do not corrupt the new rate.
  - Wait for two full bucket transitions on coarse quantized batteries (such as DualSense 10% steps, Nintendo Switch, and Bluetooth headsets) instead of swinging wildly on the first partial step, with a 2-hour rolling window.
  - Reset trackers on device reconnect or OS sleep/hibernate wakeups and prune expired samples even when fewer than 10 samples were recorded.
  - Exclude sleep intervals from active discharge rate calculations so idle time does not inflate autonomy estimates.
- **macOS Idle Detection & `AppleIokit` Classification**: Implemented real macOS system idle detection via CoreGraphics (`CGEventSourceSecondsSinceLastEventType`) and classified `AppleIokit` as a Bluetooth source so AirPods and connected Bluetooth audio devices do not enter false sleep mode while Magic Mouse and Magic Keyboard sleep accurately.
- **Settings, System Tray & Notifications Localization**: Wired localized labels across Settings, the system tray menu (with live language switching), and low/critical battery alerts (also restoring the missing `%` sign). Fixed Settings autostart sync, live font reload, light theme contrast, tooltips, and debounced config saving, and added macOS system fallback fonts.
- **Security & Stability Hardening**: Hardened the auto-updater with strict JSON parsing, HTTPS/domain validation, SHA-256 verification against published `SHA256SUMS.txt`, and safer temporary files; hardened G HUB WebSocket frame decoding, Bluetooth MAC redaction across all PnP segments, macOS AppleScript/LaunchAgent escaping, and single-instance restart handling.

### Performance
- **Shared Live Snapshot for Settings**: Opening the Settings window now reads the live battery snapshot published by the main process instead of running a second hardware polling engine.
- **Lower Background Overhead**: Replaced periodic taskbar UIA thread creation with a persistent UIA worker thread, coalesced HID device refreshes per poll cycle, and cached macOS locale and theme detection.

---

## [1.5.4] - 2026-12-23

BatteryDock 1.5.4 fixes the keyboard icon top row at 16x16 so it matches the main window, and updates the main window header status color to reflect the full unified battery level scale.

### Fixed
- **Keyboard Icon Top Row at 16x16 (#12)**: Widened the keyboard frame and inter-key spacing so all four top-row keys stay cleanly separated and symmetric at both 16x16 (taskbar pill) and 18x18 (main window) (reported by @flou666).
- **Header Status Color Across All Battery Ranges (#12)**: Updated the main window header status indicator to track the full semantic battery level scale (green above 50%, lime between the low threshold and 50%, amber at or below low, red at or below critical) while ignoring charging devices (reported by @flou666).

---

## [1.5.3] - 2026-12-20

BatteryDock 1.5.3 replaces raw vector primitive icon drawing with a pixel-snapped 6x6 supersampled SDF icon renderer so all peripheral, gear, and refresh icons render sharply and identically across both the taskbar pill and the main window.

### Fixed
- **Crisp, Identical Icons Across Taskbar and Window (#12)**: Switched all device icons (`Keyboard`, `Phone`, `Mouse`, `Headset`, `Gamepad`, `VRHeadset`, `Wheel`, `Camera`, `Unknown`), the 8-tooth Settings gear icon, and the Refresh icon to cached pixel-snapped supersampled RGBA textures, eliminating subpixel key merging on the keyboard icon and uneven tooth rendering on the gear icon at 16x16 and 18x18 (reported by @flou666).

---

## [1.5.2] - 2026-12-19

BatteryDock 1.5.2 adds Bluetooth phone detection and iconography, redesigns the settings gear and keyboard icons, fixes scrollbar overlap and left taskbar alignment, unifies battery color tiers and notification settings, and refines Russian wording and autonomy estimates.

### Added
- **Bluetooth Phone Device Type & Icon (#12)**: Added `DeviceType::Phone` detection for common smartphone brands (while keeping earbuds classified as headsets), a crisp vector smartphone icon, a tray emoji, and localized labels across all 22 languages.

### Fixed
- **Settings Gear & Keyboard Icons (#12)**: Redesigned the Settings icon as a classic 8-tooth gear and unified the keyboard icon into a crisp 2-row layout matching across both the taskbar pill and main window.
- **Battery Level Color Consistency (#12)**: Shared a single battery color scale (green, lime, amber/yellow, red) and per-device thresholds across both the taskbar pill and main window.
- **Left Taskbar Alignment (#12)**: Aligned the `TaskbarLeft` pill flush with the left edge of the taskbar using a symmetric 12px scaled margin.
- **Scrollbar Overlap & Unified Notifications Card (#12)**: Pinned the top header outside the scroll area, reserved a dedicated gutter for the solid scrollbar so it never overlaps cards or buttons, and merged alert thresholds and notification controls into a single card.
- **Russian Localization (#12)**: Changed `Пороги уведомлений о заряде` to `Уведомления об уровне заряда` and shortened `Все устройства заряжены` to `Всё заряжено` to avoid repeating `устройства` on the same line (feedback by @flou666).
- **Battery Autonomy Estimates (#12)**: Tuned baseline category hours for more realistic remaining-time estimates and weighted empirical discharge readings higher once enough drop data is collected.

---

## [1.5.1] - 2026-12-18

BatteryDock 1.5.1 redesigns the Settings window header with corner refresh and settings icons, unifies Alerts and Customization into a single Settings view, adds a dynamic battery status indicator, redraws the keyboard icon, and fixes per-device settings expansion.

### Added / Changed
- **Unified Settings View & Corner Icon Buttons (#12)**: Combined Alerts & Audio and Customization into a single Settings view toggled by a minimalist gear icon button in the top-right header, paired with a circular two-arrow Refresh icon button.
- **Dynamic Battery Status Indicator (#12)**: The header status indicator now reflects connected device health in real time (green when charged, amber or red when any device is below its low or critical threshold, and gray when no devices are connected) across all 22 languages.
- **Redesigned Keyboard Icon (#12)**: Replaced the dotted keyboard icon with a crisp vector keyboard featuring rectangular keycaps and a wide spacebar.

### Fixed
- **Per-Device Settings Expansion (#12)**: Fixed collapsible per-device settings failing to expand when multiple devices are connected by assigning unique widget IDs per device.
- **Window Title (#12)**: Renamed the main window title from `BatteryDock Settings` to `BatteryDock` while keeping the hidden dock overlay window unambiguously identifiable.
- **Russian Localization (#12)**: Updated Russian UI strings (`Все устройства заряжены`, `Требуется подзарядка`, `Обновить список устройств`, `Настройка уведомлений и вида`, `Выйти`) based on feedback from @flou666.
- **Bluetooth Headset Sleep Detection**: Prevented false sleep state on quantized Bluetooth headsets and audio peripherals when battery readings remain unchanged during active use.

---

## [1.5.0] - 2026-12-14

BatteryDock 1.5.0 adds native 2.4 GHz battery support for IO by Red Square / Sonix HFD wireless keyboards and improves Russian UI translations and pluralization.

### Added
- **Sonix / HFD 2.4 GHz Wireless Keyboard Support (#11)**: Added `SonixHfdCollector` for `VID_0C45` wireless keyboard receivers (`0C45:FEFE` and `0C45:FDFD`, including the IO by Red Square Type 68 Magnetic Pro WH 2.4G, IO Type 68/84 Pro, and Alumix 104 WL) using 64-byte `GET_DEVICE_INFO` (`0x10`) HID queries on `UsagePage=0xFF60 / Usage=0x0061`, with charging state detection and `55 FC 06` sleep/link-lost handling.
- **Bluetooth Device Type Recognition (#11)**: Added name-based icon hints for Dark Project HS6 Pro headsets and IO / Red Square Type 68, Type 84, and Alumix keyboards when connected over Bluetooth.

### Fixed
- **Russian Localization & Pluralization (#11)**: Fixed Russian pluralization in the status header (`1 активное устройство`, `2/3/4 активных устройства`, `5+ активных устройств`), renamed the Customization tab from `Настройка` to `Персонализация`, removed redundant wording in remaining time (`Время работы:`), and polished minor wording and `ё` consistency (reported by @flou666).

---

## [1.4.0] - 2026-12-12

BatteryDock 1.4.0 adds native support for AJAZZ / NearLink wireless mice and extracts the peripheral battery engine into a reusable `batterydock-core` Rust crate.

### Added
- **AJAZZ / NearLink Wireless Mouse Support (#10)**: Added `NearlinkCollector` for `VID_7768` NearLink receivers and wired USB mode (including the AJAZZ AJ179 NL-L `642D`/`6D2D` and AJAZZ AJ159 NL `6426`/`6D26`), passively listening for autonomous 64-byte HID reports on `UsagePage=0xFFB2` (`06 FA 03` battery/charging and `06 FA 02` wireless link status) with unified canonical IDs across wireless and wired transitions (capture provided by @quehole).
- **Reusable `batterydock-core` Crate**: Extracted the cross-platform peripheral battery detection, polling engine, history store, and intelligence logic into the standalone `crates/batterydock-core` workspace crate.

---

## [1.3.0] - 2026-12-09

BatteryDock 1.3.0 adds native support for Telink 2.4 GHz wireless mice, introduces Slovak as the 22nd built-in language, and adds a quick language switcher directly in the system tray menu.

### Added
- **Telink 2.4 GHz Wireless Mouse Support (#8)**: Added `TelinkCollector` for Telink `248A:FA02` wireless mouse receivers (such as the SVEN RX-G980W and Niceboy MW400) using 33-byte HID report `0x05` queries (`24 FA 48`) with voltage-to-percentage decoding, charging detection, and sleep/off filtering.
- **Slovak Localization (22nd Language) (#5)**: Added full Slovak (`Slovenčina`) UI translation, Windows `sk-SK` (`0x041B`) and macOS `sk` auto-detection, and a complete Slovak README translation (contributed by @Swellzyo192).
- **System Tray Language Switcher (#5)**: Added a quick **Language** submenu in the system tray / macOS Menu Bar to switch languages live without opening Settings (contributed by @Swellzyo192).

---

## [1.2.0] - 2026-12-04

BatteryDock 1.2.0 expands native wireless peripheral support with new vendor HID collectors for Razer BlackShark V2 Pro headsets and VXE / ATK / Beken wireless mice.

### Added
- **Razer BlackShark V2 Pro Wireless Support (PA Protocol) (#3)**: Added a dedicated `RazerPaCollector` for BlackShark V2 Pro receivers (`1532:0555`, `1532:0556`, `1532:0583`) that communicate over 64-byte interrupt reports instead of standard Razer feature reports, with `PI` reply header validation and clean remote-mode teardown (contributed by @Swellzyo192).
- **VXE / ATK Wireless Mice & Split-Channel Receiver Support (#4)**: Added `VxeAtkCollector` for VXE / ATK wireless mice (`373b:1085`, `373b:f58a`, `373b:f58e`, `373b:10c9`) using 17-byte ATK/WE interrupt framing, plus `AtkSplitCollector` for Beken / Compx combo receivers (`25a7:fa7c`) that split commands (`0xFF02`) and replies (`0xFF01`) across two HID collections (contributed by @Swellzyo192).

---

## [1.1.1] - 2026-12-01

BatteryDock 1.1.1 fixes multi-monitor pill freezing during fullscreen gaming, improves `Win + D` visibility, filters disconnected Logitech G HUB devices, and upgrades the auto-updater and context menus.

### Added
- **Hourly Background Auto-Update & Silent Install**: When **Auto-Update** is enabled, BatteryDock now checks for new releases every 1 hour in the background (in addition to startup) and installs updates silently (`/VERYSILENT`) with automatic restart.
- **Version Header & "Check for Updates..." in Menus**: Added a disabled `BatteryDock v1.1.1` header at the top of the tray and dock context menus, along with a direct **Check for Updates...** action.

### Fixed
- **Multi-Monitor Pill Freeze During Fullscreen Gaming**: Keep the root event loop alive offscreen instead of `SW_HIDE` when **Show on all monitors** is enabled, so secondary monitor pills continue updating and responding to fullscreen changes while gaming on the primary display.
- **Show Desktop (`Win + D`) Taskbar Visibility**: Prevent stale `QUNS_RUNNING_D3D_FULL_SCREEN` or lowered background fullscreen windows below the taskbar from hiding the primary dock pill when the desktop or taskbar is focused.
- **Logitech G HUB Disconnected Devices**: Filter out `NOT_CONNECTED`, `DISCONNECTED`, `OFFLINE`, and `INACTIVE` devices reported by G HUB's WebSocket `/devices/list` so powered-off headsets (e.g., Logitech G733) disappear cleanly instead of showing stale cached percentages.

---

## [1.1.0] - 2026-11-29

BatteryDock 1.1.0 brings full **macOS (Apple Silicon & Intel)** support with a native Menu Bar mode and Apple IOKit battery polling, alongside major multi-monitor taskbar improvements and adaptive pill sizing on Windows.

### Added
- **macOS Support (Universal Binary: Apple Silicon & Intel)**:
  - **Native Menu Bar Mode**: Displays a battery icon and live percentage readout for up to 3 peripherals directly in the macOS Menu Bar, with the full device list and quick actions in the dropdown menu.
  - **Quiet Background Agent**: Runs cleanly in the background (`LSUIElement`) without cluttering the Dock, showing the BatteryDock icon in the Dock only while Settings is open.
  - **Optional Floating Pill on macOS**: Hidden by default on macOS in favor of the Menu Bar, with a toggle in **Settings > Dock Placement** to enable the floating pill if preferred.
  - **Apple IOKit Battery Collector**: Native battery detection for AirPods, Magic Mouse, Magic Keyboard, Magic Trackpad, and other Bluetooth peripherals via IOKit/IORegistry.
  - **Native CoreGraphics / AppKit Integration**: Per-monitor geometry, LaunchAgents autostart, macOS system theme & locale auto-detection, native notifications, and `.dmg` release packaging (`BatteryDock-macOS.dmg`).
- **Multi-Monitor Synchronized Pills (Windows)**: Render synchronized battery dock pills across all connected monitors with DWM blur-behind transparency.
- **Adaptive Compact Pill & Auto-Compact Toggle**: Automatically compacts the pill when taskbar space is crowded near the system tray (enabled by default, configurable in Settings).

### Improved
- **Logitech HID++ & macOS HID Stability**: Dedicated HidApi worker thread on macOS, support for HID++ `0x1001` / `0x1F20` battery features, increased HID++ read timeout, and transient poll-miss debouncing so devices do not flicker or drop briefly.
- **21 Localized READMEs**: Updated documentation and screenshots for both Windows and macOS across all 21 languages.

### Fixed
- **Secondary Monitor Visibility & Tray Detection (Windows)**: Fixed per-monitor visibility and tray detection for secondary taskbars instead of relying on the primary monitor's `Shell_TrayWnd` or global D3D fullscreen state.
- **Settings Window Icon**: Use the embedded BatteryDock icon for the standalone Settings window instead of the default `eframe` icon.
- **macOS Polish**: Clean native Menu Bar item labels without mismatched emojis and proper macOS autostart label in Settings.

---

## [1.0.0] - 2026-11-17

BatteryDock 1.0.0 is our first major milestone release. It brings a redesigned taskbar pill and Fluent settings dashboard, a massive expansion of native wireless hardware support, an optional gaming HUD overlay with global hotkeys, 24-hour battery trend sparklines, and full localization in 21 languages.

### Added
- **Major Hardware Expansion**: Native battery detection for Razer HyperSpeed mice and headsets, SteelSeries Arctis and Aerox, Corsair wireless receivers, Glorious mice, HyperX headsets, Astro Gaming headsets, Nintendo Switch Pro Controller and Joy-Con, Sony DualShock 4 wireless adapters, and Windows WinRT Xbox controller precision polling.
- **Classic Bluetooth HFP Headset Support**: Added direct `DEVPKEY_Bluetooth_Battery` querying on present Windows PnP device nodes so Classic Bluetooth Hands-Free headsets (such as Sony WH-CH720N, WH-1000XM series, and JBL Tune 770NC) report accurate battery levels immediately and stay visible alongside USB dongles (fixes #1).
- **Optional Gaming and Fullscreen HUD Overlay**: Disabled by default. Enable it in Settings to keep a compact, click-through (`MousePassthrough`) battery readout in any screen corner or custom X/Y coordinate while gaming in borderless or fullscreen mode, complete with a live preview toggle.
- **Configurable Global Overlay Hotkey**: Toggle the gaming HUD overlay on or off mid-game from any app using a customizable global keyboard shortcut (default `Alt + B`).
- **Four Pill Themes**: Choose between Liquid Glass (ultra-transparent), Dark (frosted acrylic), Light (frosted white acrylic), or System (automatically follows your Windows Dark/Light theme).
- **21 Built-In Languages with System Auto-Detection**: Full native localization for English, Spanish, French, German, Portuguese (Brazil), Italian, Dutch, Polish, Czech, Swedish, Russian, Ukrainian, Turkish, Arabic, Hindi, Indonesian, Vietnamese, Japanese, Korean, Simplified Chinese, and Traditional Chinese. Automatically matches your Windows UI language on startup (falling back to English) with native Windows font fallbacks for CJK, Arabic, Devanagari, and Cyrillic scripts.
- **24-Hour Battery History Sparklines**: Persistent per-device battery trend charts inside each Settings card so you can see how fast a peripheral drains over time.
- **100% Full-Charge Alert**: Optional desktop notification when a charging peripheral reaches 100%, so you can unplug without overcharging.
- **Device Reordering and Per-Device Controls**: Reorder peripherals on the taskbar pill with up/down buttons, assign custom nicknames, set custom low-battery thresholds, mute alerts, or hide individual devices from the pill.
- **One-Click Anonymized Hardware Diagnostics**: Copy an anonymized snapshot of connected HID, Bluetooth, and PnP hardware directly from Settings to make device support requests and bug reports effortless.

### Improved
- **Minimalist Pill and Redesigned Settings Window**: Removed the gear icon from the taskbar pill (left-click the pill directly to open Settings), organized Settings into three clean tabs (Peripherals, Alerts & Audio, Customization), equalized bento card widths, and pinned the Close Settings button to a dedicated bottom footer.
- **Smarter Fullscreen Video Detection**: Automatically hides the taskbar pill during fullscreen browser videos (such as YouTube) and media players when the gaming HUD overlay is off.
- **Unified Display Options**: Removed the redundant compact mode toggle and intrusive hover tooltip overlay in favor of a cleaner pill with a single percentage text toggle.

### Fixed
- **Bluetooth Hands-Free Battery Detection (#1)**: Resolved an issue where Classic Bluetooth headsets (such as Sony WH-CH720N and JBL Tune 770NC) were missed or disappeared because Windows exposes their battery via `DEVPKEY_Bluetooth_Battery` on PnP nodes rather than `System.Devices.BatteryLife`.
- **Missing Glyph Rendering**: Replaced raw emoji characters in UI labels with clean native icons and typography to prevent missing-glyph ("tofu") boxes across Windows configurations.

---

## [0.1.12] - 2026-11-16

### 🚀 Added
- **Automatic & Manual GitHub Updates**: BatteryDock now checks for new GitHub releases automatically in the background, with a "Check for updates" button in Settings and a toggle to enable/disable auto-updating.
- **Multilingual Support (Spanish & English)**: Complete Spanish localization for the Settings window, context menu, tooltips, and desktop notifications, with an in-app language selector.
- **Empty State Indicator**: When no wireless devices or gamepads are connected, the pill displays a clear *"No devices connected"* (*"No hay dispositivos conectados"*) prompt instead of disappearing or displaying a confusing placeholder.

### ⚡ Performance & Polish
- **Faster Default Polling (4 Seconds)**: Decreased default polling interval from 15s to 4s (`poll_interval_secs = 4`), delivering near-instant detection when plugging in or connecting peripherals with virtually 0.0% CPU overhead.

### 🐛 Fixed
- **Windows 11 Search & Taskbar Occlusion Bug**: Fixed an issue where opening the Start Menu, Windows Search (`Win + S`), or clicking the taskbar would cause BatteryDock to be occluded and hidden behind `Shell_TrayWnd`. Implemented Win32 owned-window binding (`GWLP_HWNDPARENT` set to `Shell_TrayWnd`) so the DWM compositing manager guarantees BatteryDock is always drawn in front of the taskbar.
- **Z-Order Self-Healing Engine**: Replaced destructive `HWND_NOTOPMOST` loops with an upward-scanning `GW_HWNDPREV` traversal to detect and instantly recover Z-order if shell flyouts or settings windows temporarily take focus.
- **Settings Launch Reliability**: Switched settings window launcher from shell verb execution to direct process spawning with automatic foreground activation if already running.

---

## [0.1.11] - 2026-11-11

### 🐛 Fixed
- **WinRT Bluetooth Queries**: Fixed device enumeration syntax for Bluetooth battery and connection state properties.
- **Background Alerts**: Guaranteed low and critical battery alerts fire even when the pill is temporarily hidden in fullscreen games.
- **DualSense HID**: Enhanced Sony DualSense battery and charging reporting over both USB and Bluetooth.

---

## [0.1.10] - 2026-11-10

### 🚀 Initial Public Release
- Ultra-lightweight native Rust battery capsule on the Windows taskbar.
- Direct hardware reading for Logitech HID++ 2.0, Windows Bluetooth / BLE GATT, XInput, and Sony DualSense.
- Per-Monitor DPI scaling and customizable audio/visual battery alerts.
