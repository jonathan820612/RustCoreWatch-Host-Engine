# 📱 Phone Link (Android Hub)

![Phone Link (Android Hub)](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/phone-link.png)

**Location:** `Ops & Guard ▾ → Phone Link (Android Hub)` (`#tabPhoneLink`)

Phone Link Phase 1 connects your Android phone to RustCoreWatch over **USB** or **Wireless ADB** and launches high-FPS **`scrcpy`** screen mirroring—without requiring a Microsoft account or cloud relay.

---

## Prerequisites & 1-Click Setup

- **ADB (Android Platform-Tools)** and **`scrcpy`** are shown as clickable status pills (`ADB: ON/OFF`, `scrcpy: ON/OFF`) in the toolbar.
- If either pill is red (`OFF`), click it directly to download and install the official portable ZIP (Google Platform-Tools for `ADB` or Genymobile `scrcpy`) over HTTPS into `%LOCALAPPDATA%\com.corewatch.rust.dashboard\tools\` — works cleanly in both Standard User and Administrator mode.
- On your Android phone, enable **Settings → Developer Options → USB Debugging** (and **Wireless Debugging** for Wi-Fi pairing).

---

## Features (Phase 1)

- **Live Device Telemetry**: Model name, Android version, connection type (`USB` / `Wi-Fi ADB`), IP address, `/data` storage usage, battery %, temperature (°C), and charging state.
- **🖥️ Mirror Screen (`scrcpy`)**: Configurable **Stay Awake**, **Turn Phone Screen Off**, and **Max FPS** (`60`, `120`, `Unlimited`).
- **📶 Wireless ADB Pair & Connect**: Pair Android 11+ devices using the 6-digit Wireless Debugging code, or switch a USB-connected phone to Wi-Fi (`adb tcpip 5555`) with one click.
- **📸 Instant Screenshots**: Captures PNG screenshots directly to `%USERPROFILE%\Pictures\CoreWatch-Phone-*.png` and opens them.
- **📤 File Send & Remote Controls**: Push local files to `/sdcard/Download/` and send media/navigation keys (`Play/Pause`, `Prev`, `Next`, `Vol -/+`, `Wake`, `Home`, `Back`).
- **🪟 iPhone / Fallback**: Includes a quick shortcut to **Windows Phone Link** (`ms-phone:`).

> [!NOTE]
> **Planned Phase 2:** Two-way SMS inbox/composer, live desktop notifications, and shared clipboard via KDE Connect integration.
