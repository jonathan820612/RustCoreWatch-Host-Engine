# Privacy Policy for RustCoreWatch

**Effective Date:** December 31, 2026  
**Publisher:** CoreWatch (`jonathan820612/RustCoreWatch-Host-Engine`)

## Summary

**RustCoreWatch is a local-first Windows desktop application.**

- We do **not** collect, store, sell, rent, or transmit your personal information or hardware telemetry.
- RustCoreWatch contains **no** analytics SDKs, **no** advertising trackers, **no** background crash-reporting servers, and **no** required user accounts or cloud sync.
- All system metrics, logs, configurations, and diagnostic reports remain **strictly on your device** unless you explicitly choose to export or share them.

---

## 1. Data Processed and Stored Locally

RustCoreWatch reads local hardware and operating-system telemetry (such as CPU, GPU, RAM, storage volumes, network interfaces, processes, Windows Event Logs, display settings, and optional hardware sensors/RGB/controller interfaces) strictly to display and manage your PC locally.

All persistent application data is stored locally on your machine under:

```text
%LOCALAPPDATA%\com.corewatch.rust.dashboard\
```

(And any user-selected export folder, defaulting to `%USERPROFILE%\Documents\CoreWatch Exports\`.)

This local data includes:

- **Application Preferences (`settings.json`)**: Layout, theme, wallpaper, Micro-HUD configuration, polling profile, privacy preferences, and dismissed UltimaDiagX event keys.
- **Local Telemetry History (`historian`)**: Stores hardware readings and timestamps locally for trend charts. Enabled by default with configurable **1, 7, or 30-day** retention. You can disable recording or delete all saved history at any time in **Settings → Privacy**.
- **User-Configured Module Data**: Rules, presets, and local snapshots you create (Smart Alerts, System Profiles & Automation Scenes, Thermal Lab curves/baselines, RGB Studio presets, System Snapshots, Windows System reversible rollback snapshots in `windows_system_backups.json`, Phone Link saved contacts in `phone_contacts.json`, Camera Control presets, Backup Sync jobs, File Organizer rules, Homelab node targets, LAN Mesh staged updates in `lan-updates\`, and local plugins).
- **Encrypted Credentials**: API tokens and peer keys saved for optional integrations (such as Jira Manager, Proxmox, OPNsense, TrueNAS, Home Assistant, OBS Studio, optional Steam Web API key, and LAN Mesh paired peer keys) are encrypted at rest using **Windows Data Protection API (DPAPI)** (`CryptProtectData`), bound to your local Windows user account. They are never transmitted anywhere except the specific server URL or paired private-LAN peer you configure.
- **Local Exports & Redaction**: Exports (such as UltimaDiagX Markdown reports or CSV history) are written to disk only when you explicitly request them. UltimaDiagX also provides a **Redacted Report Export** that masks your hostname, `\Users\<username>` paths, and non-loopback IPv4 addresses before sharing.
- **Streamer Mode**: Optional UI censoring masks sensitive local values (IP/MAC addresses, hostname, Wi-Fi SSID, paths) on the Dashboard and guards sensitive tabs during screen sharing or streaming.

---

## 2. Outbound Network Connections

RustCoreWatch does **not** phone home to any developer-operated server. Every outbound network connection in the application is either user-initiated or controllable in **Settings → Privacy**:

| Feature | Destination(s) | Default State | Purpose & Data Sent |
|---|---|---|---|
| **App Update Check** | `api.github.com/repos/jonathan820612/RustCoreWatch-Host-Engine/releases` and `github.com/.../releases/download/...` | Enabled *(toggleable in Settings → Privacy)* | Checks public GitHub Releases for newer versions. Downloads occur only when you initiate an update and are verified by SHA-256 checksum. |
| **Public IPv4 Lookup** | `api.ipify.org`, `ipv4.icanhazip.com`, `1.1.1.1/cdn-cgi/trace` | **Disabled by default** (`autoPublicIp: false`) | Returns your public IPv4 address only if enabled in **Settings → Privacy** or when you manually run a lookup/connection test. Each contacted service sees your public IP address. |
| **Connection Speed & Latency Test** | `1.1.1.1` (ICMP) & `speed.cloudflare.com` (HTTPS) | Manual only | Runs only when you click **Run connection test** to measure latency, jitter, packet loss, and download/upload throughput. |
| **App Manager & Update Center** | Windows Package Manager (`winget`) & `api.github.com/repos/PowerShell/PowerShell/releases` | Manual only | Checks for or installs packages and PowerShell 7 releases only when you trigger a scan or update. |
| **GitHub Manager** | `api.github.com` / Git remotes you configure | Manual only | Fetches release info or runs local Git operations only for repositories you open or sync. |
| **Jira Manager** | User-configured `https://` Jira server | Manual / opt-in | Connects directly to the Jira instance you specify using your locally DPAPI-encrypted credentials. |
| **Homelab & Fleet Monitor** | User-configured LAN/remote hosts (`corewatch-agent`, Proxmox, OPNsense, TrueNAS, Home Assistant, OBS Studio / studio lights, HTTP/ICMP/TCP) | Manual / opt-in | Polls or controls only the hosts, APIs, and ports you explicitly add using locally DPAPI-encrypted credentials where required. |
| **CoreWatch LAN Mesh** | Private LAN only (`UDP 9178` / `TCP 9179`) | **Disabled by default** | Opt-in peer discovery, 6-digit PIN pairing with DPAPI-pinned keys, and encrypted telemetry, chat, Quick-Drop, and SHA-256-verified update transfers strictly within your private LAN. |
| **Steam Profile & Game Library** | `api.steampowered.com` & Steam CDN | Manual / opt-in | Used only if you enter a Steam Web API key to display your profile, avatar, and Steam library. Epic Games, GOG, EA, and Ubisoft detection reads local manifests only. |
| **Phone Link (ADB & `scrcpy`)** | Local USB or user-initiated LAN Wireless ADB | Manual only | Reads Android notifications, SMS/MMS, contacts, clipboard, and screenshots locally on your PC without uploading any data to external or cloud services. |
| **External Log Sources** | User-configured HTTP/HTTPS log URLs | Manual / opt-in | Tails remote log URLs only if you explicitly register them in the Log Console Sources dialog. |
| **External Reference Links** | Vendor driver pages (NVIDIA, AMD, Intel, Realtek), ViGEmBus GitHub, RustCoreWatch GitHub, Ko-fi | Manual click only | Opens the link in your system's default web browser. |

Any third-party service you choose to contact (such as GitHub, Cloudflare, ipify, Atlassian Jira, or vendor websites) is governed by that provider's own privacy policy.

---

## 3. System Permissions & Hardware Interfaces

Depending on which optional modules you install or enable, RustCoreWatch uses official Windows APIs and optional signed drivers locally on your device:

- Standard Windows telemetry, network, display, audio, Bluetooth, and Event Log APIs (`Win32`, `WMI`, `IP Helper`, `SCM`, `Crypt32`, `Core Audio`).
- Optional **Micro-HUD FPS Counter**: Uses read-only Windows **ETW (`Microsoft-Windows-DXGI`)** or **DWM** compositor timing with **zero DLL injection** into games or other applications.
- Optional **Hardware Sensors, Thermal Lab, RGB Studio & Gamepad Lab**: Communicates locally with hardware via NVML, NVAPI, USB HID, Windows LampArray, optional signed **PawnIO** kernel modules, and optional signed **ViGEmBus**. No hardware readings leave your PC.
- Optional **Wi-Fi Analyzer & Windows Location Services**: Strictly opt-in — only scans nearby Wi-Fi SSIDs/BSSIDs and signal strength when the tab is open, can be disabled in **Modules**, never collects or transmits GPS location, and strictly respects Windows Location Services permissions.
- Optional **UVC Camera Control**: Uses native Windows DirectShow (`IAMVideoProcAmp` / `IAMCameraControl`) locally for camera picture controls with an OFF-by-default local preview (zero recording or network transmission).

---

## 4. Third-Party Plugins

RustCoreWatch includes an optional local **Plugins & Extension SDK** (`%LOCALAPPDATA%\com.corewatch.rust.dashboard\plugins\`). When you execute a plugin you installed, RustCoreWatch pipes a local JSON telemetry summary (hostname, CPU/RAM load, CPU/GPU temperatures) to that plugin's standard input (`stdin`). Third-party plugins are written and maintained by their respective authors — please review any third-party plugin before running it.

---

## 5. Your Controls & Deleting Your Data

You remain in full control of all local data:

- **Disable or clear history**: Open **Settings → Privacy** to turn off telemetry history recording, change retention (`1`, `7`, or `30` days), disable automatic update checks or public IP lookups, or click **Clear Telemetry History**.
- **Disable or uninstall modules**: Turn off or uninstall any optional module in **Settings → Modules** or during setup.
- **Inspect or delete all local data**: Click **Open Data Folder** in **Settings → Privacy**, or delete `%LOCALAPPDATA%\com.corewatch.rust.dashboard\` (and uninstall RustCoreWatch via Windows Settings) to remove all stored settings, history, and encrypted credentials completely.

---

## 6. Children's Privacy

RustCoreWatch does not knowingly collect personal information from anyone, including children under the age of 13.

---

## 7. Changes to This Policy

Because RustCoreWatch is open source, any updates to this Privacy Policy are published directly in this repository with a full Git revision history and an updated effective date at the top of this document.

---

## 8. Contact

If you have questions about this Privacy Policy or privacy-related concerns:

- **General questions / issues**: [GitHub Issues](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/issues)
- **Private security or privacy reports**: [GitHub Security Advisories](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/security/advisories/new) (see [SECURITY.md](SECURITY.md))
