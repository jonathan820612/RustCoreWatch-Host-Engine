# 🔔 Smart Alerts & Watchdog

![Smart Alerts & Watchdog Rules](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/smart-alerts.png)

Menu location: **`🛡️ Ops & Guard`** → **`🔔 Smart Alerts & Watchdog`** (or Header **`🔔`** Bell).

---

## Functions & Features
- **26 Watchdog Trigger Metrics across 6 Categories**:
  - **System & Thermals**: CPU Temp, GPU Temp, CPU Load %, RAM %, GPU Power Draw (W), GPU VRAM %, Fan / AIO Pump RPM Low.
  - **Storage & WriteWatch**: Drive Free Space % (global or per-drive target like `D:`), WriteWatch Disk Write Rate (MB/s, system-wide or per-process target), WriteWatch Projected Burn Rate (GB/day), NVMe / Storage Temp.
  - **Network & App Traffic**: Default Route Lost, Download/Upload Traffic (Mbps), App Network Traffic (Mbps, per-app or top consumer), TCP Ping Latency (ms), Homelab / Proxmox Node Offline.
  - **Apps & Processes**: App / Process Stopped (e.g. `obs64.exe`), App / Process Running (anti-cheat safe read-only process name enumeration).
  - **Power & Health**: System Uptime (hours), Laptop Battery Low %, Switched to Battery Power, Windows Pending Reboot, UltimaDiagX Critical/Error Events.
  - **Gaming & Anti-Cheat**: Anti-Cheat Safe Mode Active, Wireless Controller Battery Low %.
- **Zero-Idle & Safe Polling**: Probes such as WriteWatch, App Traffic, Battery, Gamepad Battery, Ping, and Homelab only run on throttled intervals when an armed rule actually uses them.
- **1-Click Preset Templates & Context-Aware Rule Builder**: Quickly add common rules (SSD burn, upload saturation, OBS stopped, 7-day uptime reboot reminder, low battery/controller, anti-cheat active, high ping) with automatic target/threshold fields.
- **Notification & Response Actions**:
  - Native Windows Toast notification with cooldown suppression
  - Optional **RGB Lighting Studio Flash** on critical threshold alerts
- **Background Tray Monitoring**: Evaluates enabled rules on a lightweight tick even when minimized to tray.
- **Global Mute**: 1-click mute toggle synced with the System Tray and **Automation Scenes**.
