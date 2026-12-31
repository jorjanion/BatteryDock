# Privacy Policy for BatteryDock

Last updated: December 31, 2026

BatteryDock is an open-source utility developed by `jorjanion` that displays battery levels for wireless peripherals directly on your Windows taskbar or macOS Menu Bar. It has no user accounts, no analytics, no telemetry, and no developer-operated servers.

## 1. Data Processed and Stored Locally

All device monitoring happens locally on your computer. BatteryDock communicates directly with connected peripherals through native OS APIs (HID, Bluetooth Classic/BLE, WinRT, XInput, and macOS IOKit).

BatteryDock stores the following files locally in your user profile:

- **Settings file (`config.toml`)**: stores application preferences such as theme, language, dock placement, alert thresholds, visibility toggles, hotkey bindings, custom display order, and user-defined custom nicknames for your peripherals.
- **Battery trend history (`history.toml`)**: stores timestamped local battery percentage samples so each device card can display a 24-hour charge and discharge sparkline and estimate remaining autonomy.

Storage locations:
- **Windows**: `%APPDATA%\jorjanion\BatteryDock\config\`
- **macOS**: `~/Library/Application Support/com.jorjanion.BatteryDock/`

## 2. Optional Hardware Diagnostics Export

BatteryDock includes a user-initiated **Copy Hardware Diagnostics** action (**Settings > Customization > Copy Hardware Diagnostics**). When you click it, the app generates a Markdown summary on your clipboard containing:

- App version and detected peripheral types, battery readings, and source protocols.
- USB/HID metadata (`VID`, `PID`, `UsagePage`) and redacted Bluetooth PnP node entries.

Serial numbers and MAC addresses are redacted from the generated report. Nothing is uploaded or transmitted automatically. You control whether to paste or share this report, for example when opening a public device support request on GitHub.

## 3. Optional Network Requests

When automatic updates are enabled (or when you click **Check for Updates Now**), BatteryDock sends an HTTPS request to the GitHub Releases API (`https://api.github.com/repos/jorjanion/BatteryDock/releases/latest`) to check for newer versions and, if you install an update, downloads the installer from GitHub Releases (`github.com/jorjanion/BatteryDock`). No peripheral data, nicknames, battery history, or personal identifiers are included in these requests. You can disable automatic update checks in Settings.

No other outbound network requests are made.

## 4. Retention and Deletion

- Local settings and battery history remain on your device until you change or delete them.
- You can remove or rename custom nicknames and adjust visible devices directly in Settings.
- To permanently delete all stored BatteryDock data, close the app and delete the configuration folder listed in Section 1 (and uninstall the app if desired).

## 5. User Controls

You can at any time:
- Disable automatic update checks in Settings.
- Disable startup launch on boot.
- Hide individual peripherals, clear custom nicknames, or mute alerts.
- Review and edit `config.toml` and `history.toml` directly as plain text.

## 6. Security

BatteryDock stores its configuration as plain TOML files inside your OS user profile directory, inheriting your operating system's standard user account permissions. Update downloads are restricted to HTTPS connections to GitHub Releases. The full source code is publicly auditable at `https://github.com/jorjanion/BatteryDock`.

## 7. Data Sharing and Transmission

BatteryDock does not sell, rent, share, or transmit your personal information, device list, nicknames, or battery history to the developer or any third party. The only external disclosure occurs if you manually share a diagnostics report (for example in a GitHub issue), or through GitHub's standard HTTPS handling when checking for updates.

## 8. Contact and Changes

Questions or privacy concerns can be submitted through the repository issue tracker at `https://github.com/jorjanion/BatteryDock/issues`. Changes to this policy will be published at this URL in the repository.
