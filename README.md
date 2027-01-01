<div align="center">

<img src="images/Icon.png" alt="RustCoreWatch Logo" width="88" />

# RustCoreWatch

**Native Windows 10/11 telemetry dashboard, thermal & fan control lab, standalone hardware RGB studio, always-on-top Micro-HUD, gaming workbench, Android Phone Link, and plugin SDK.**

Built in **native Rust**, **Tauri v2**, **WebView2**, and direct **Win32 / PawnIO SMN+MSR+SMBus / USB HID / NVML / NVAPI / WinHTTP / DPAPI** APIs — zero PowerShell host required, zero background console window.

[![Latest Release](https://img.shields.io/github/v/release/jonathan820612/RustCoreWatch-Host-Engine?style=flat-square&color=3b82f6)](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases)
[![Website](https://img.shields.io/badge/Website-rustcorewatch.com-0ea5e9?style=flat-square)](https://rustcorewatch.com)
[![Engine](https://img.shields.io/badge/Engine-Rust%20%2B%20Tauri%20v2-DEA584?style=flat-square)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(x64)-0078D6?style=flat-square)](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases)
[![Wiki](https://img.shields.io/badge/Docs-Official%20Wiki-2ea44f?style=flat-square)](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki)
[![Support RustCoreWatch on Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20the%20developer-FF6433?style=flat-square&logo=kofi&logoColor=white)](https://ko-fi.com/rustcorewatch)

<br />

<a href="images/dashboard-cover.jpg">
  <img src="images/dashboard-cover.jpg" alt="RustCoreWatch Live Dashboard — Blossom Pulse Theme" width="760" />
</a>

<p><sub><b>Default Theme:</b> Blossom Pulse &nbsp;·&nbsp; Click any alternate theme or Theme Studio preview below to view full size</sub></p>

<table>
  <tr>
    <td align="center" width="33%">
      <a href="images/showcase/theme-cyberpunk-neon.png">
        <img src="images/showcase/theme-cyberpunk-neon.png" alt="Cyberpunk Neon Theme" width="240" />
      </a><br />
      <sub><b>Cyberpunk Neon</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/theme-amber-forge.png">
        <img src="images/showcase/theme-amber-forge.png" alt="Amber Forge Theme" width="240" />
      </a><br />
      <sub><b>Amber Forge</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/theme-studio-emerald-matrix.png">
        <img src="images/showcase/theme-studio-emerald-matrix.png" alt="Emerald Matrix Theme Studio" width="240" />
      </a><br />
      <sub><b>Emerald Matrix + Theme Studio</b></sub>
    </td>
  </tr>
</table>

</div>

> [!IMPORTANT]
> **RustCoreWatch is the active flagship edition.**  
> The legacy PowerShell + WinForms edition reached **End-of-Life at [`v0.9.3`](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/tag/v0.9.3)** and is archived under [`legacy-powershell/`](legacy-powershell/) (bug fixes only).

---

Hello and thanks for checking out my project! My name is Jonathan.  
RustCoreWatch is built to be **modular**: pick only the modules you want during installation, hide anything you don't need later, or extend it with your own scripts and `.rs` plugins via the built-in Plugin SDK. If something is broken, please open an issue—I fix bugs quickly and welcome feedback from every kind of user.

If RustCoreWatch helps you, please consider supporting development on [Ko-fi](https://ko-fi.com/rustcorewatch).

---

## Download & Install

- **Official Website**: [**rustcorewatch.com**](https://rustcorewatch.com) (auto-synced downloads, SHA-256 verification, and Interactive Builder guide).
- **Windows 10 / 11 Installer (Recommended)**: Download `RustCoreWatch-*-Setup.exe` from [**GitHub Releases**](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/latest) (modular dark/light installer).
- **Portable ZIP**: Download `RustCoreWatch-*-Portable.zip` from [**GitHub Releases**](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/latest) — unzip and run `RustCoreWatch.exe`.
- **WinGet**: `winget install CoreWatch.RustCoreWatch` *(or `winget install rustcorewatch` — run `winget source update` if needed; local manifest in [`manifests/winget/`](manifests/winget/))*.

> [!TIP]
> **SHA-256 & Signature Verification:** See the **[Building, Signing & Verification Wiki](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Building-and-Verification)** for release checksum verification, Authenticode publisher details, and Defender audit info.

---

## What's New in `v2.4.6`

- **🕸️ CoreWatch LAN Mesh Fixes**: Fixed **Timed Shutdown** inputs losing focus every 3 seconds during background polling (now updates peer cards in place), added compact input sizing with `Enter`/`Escape` shortcuts, fixed the `appendMeshConsole` crash in **Push Update to All** fleet rollouts and empty-peer chat, and paused LAN Mesh polling when viewing other Homelab sub-tabs.
- **🛡️ Streamer Mode Privacy Hardening**: Hardened boot-time host/domain/username capture, redacted local LAN domains (`*.home`/`*.local`/`*.lan`/`*.internal`) & phone numbers, masked **Wi-Fi Analyzer** SSIDs/BSSIDs, censored LAN Mesh chat & Phone Link SMS toasts synchronously, scrubbed tooltips, and locked/re-hid `[data-toggle-secret]` fields while Streamer Mode is active.
- **📦 App Center & Native Windows Update Inspector**: Added unified **WinGet + Chocolatey + Scoop** update scanning and upgrades, fixed Scoop under Restricted PowerShell policies, fixed `#apps-select-all` with active filters, and added a native read-only **Windows Update Inspector** (WUA COM pending updates, deduplicated Defender intelligence status, OS/driver history, and pending reboot reasons).
- **🔒 Dashboard Secure Boot Fix**: Bound `secureBoot` to `#lblSecureBoot` in **System Identity** so active Secure Boot status displays properly instead of `--`.
- **🖼️ Showcase & Documentation Refresh**: Added fresh 16:9 widescreen theme previews (**Cyberpunk Neon**, **Amber Forge**, **Emerald Matrix + Theme Studio**) and 20 module screenshots synced across GitHub, the Wiki, and **[rustcorewatch.com](https://rustcorewatch.com)**.

### Previous Highlights (`v2.4.5`)

- **🧱 OPNsense 26.x Compatibility & Full Homelab CRUD**: Updated OPNsense service listing (`POST /core/service/search` + `GET` fallback) and DHCP leases (**Dnsmasq** → **Kea v4** → **ISC DHCPv4**), surfaced inline `HTTP 403` ACL errors, updated Setup Guide privileges, and added **Edit / Key** & **Remove** controls across **OPNsense**, **Proxmox VE**, and **TrueNAS**.
- **🕸️ LAN Mesh Direct Update Push, Fleet Rollout & Timed Shutdown Clock Mode**: Encrypted, SHA-256-verified `RustCoreWatch-Setup.exe` push over paired LAN Mesh (`Workspace`-gated) with a 5-second cancellable auto-close/install/relaunch banner, sequential **Push Update to All** fleet rollout, and clock-time scheduling for Timed Shutdown.
- **🪟 Windows System (Reversible OS Preferences)**: New **System → Windows System** module for build-aware privacy, lockout safety, Explorer/taskbar UX, and power tweaks with automatic Before/After rollback snapshots and JSON preset Export/Import.
- **🎮 Gaming Library (Multi-Store)**: Separate provider tabs for **Steam**, **Epic Games**, **GOG**, **EA**, and **Ubisoft** with custom directory detection and 1-click **Open `<Launcher>`** buttons.
- **🎥 Creator Studio Webcam Control, Battery Sleep Analyzer & Peripheral Recovery**: Native camera controls with automatic unsupported-property disabling, native Rust standby drain / wake-source analyzer, and native Win32 Printer Queue/Spooler + Audio/Bluetooth recovery.
- **📱 Phone Link Phase 2 & Exit Reliability**: SMS/notification/clipboard sync, hard ADB timeouts, and a 4-second safe-exit watchdog.
- **🎨 UI, Palette, Thermal, Updater & Website Polish**: Sidebar sort modes (**Categories A–Z / Alphabetical / Most Used**) + highlighted Pinned divider, streamlined Network sidebar + **Hosts File**, standardized green/red status pills, aligned Command Palette tags, toast-to-console mirroring, secret Show/Hide toggles, Builder %/ETA bar, Thermal Lab RPM & Night Light fixes, canonical `RustCoreWatch-Host-Engine` auto-updater fix, MIT `LICENSE`, WinGet `1.28.0` manifests, and **[rustcorewatch.com](https://rustcorewatch.com)**.

### Previous Highlights (`v2.4.0-beta.7`)

- **⌨️ Input & HID Lab — Full Keyboard Hotkey Lock**: Deactivates all app, WebView2 browser accelerator (`ICoreWebView2Settings3`), and Win32 keyboard hotkeys (`RIDEV_NOHOTKEYS`, `Alt+Space` / `SC_KEYMENU`, Blackbox `Ctrl+Shift+F9`, and capture-phase JS `keydown`/`keyup`/`keypress` + keyboard-only `contextmenu`) while testing on the ANSI Keyboard tab with **Key Lock** enabled — while keeping all mouse controls active.
- **📦 App Center — Bulk Uninstall, Leftovers, Bundles, Orphaned Apps & Chocolatey Dedup**: Added multi-select sequential **Bulk Uninstall**, post-uninstall **Leftover Folder Scanner** (`AppData`/`ProgramData`/`Program Files` → Recycle Bin), **👻 Orphaned** registry entry detection & cleanup, **Package Bundle (`.json`)** Export/Import, Chocolatey meta/companion package deduplication (collapsing `.install`/`-client` + Windows Registry entries into one row with clean `choco uninstall -y -x`), and **WinGet-first** smart installs with Chocolatey/Scoop fallback.
- **📊 Pro Processes Workbench (`Tasks & Ports`)**: Added a collapsible live **CPU / GPU / RAM** telemetry graph + per-core/CCD utilization bars, **`All Processes` / `Active Processes`** filter tabs, real process icons, **Priority / Affinity / I/O Priority / Threads / Status** columns, right-click persistent rules (respecting Anti-Cheat Safe Mode), and a live bottom summary bar.
- **💿 Disk Partitioner Pro Upgrades**: Added **Pending Operations Queue & Visual Preview** (Shrink/Create/Format/Set Letter + Undo/Discard/Apply All), **Interactive Resize Slider & 1-Click Split Partition Wizard**, lossless **MBR → GPT (`mbr2gpt`)** pre-flight & converter, **Partition Table `.json` Backup**, **Volume Health (`Repair-Volume`)** & 4K alignment indicator, **🔒 BitLocker** badges, **Virtual Disk (`.vhdx`)** Create/Mount/Detach, and a resizable/maximizable modal.
- **🕸️ CoreWatch LAN Mesh — Pending Shutdown Banner & Cancellation**: Added a live countdown banner on the target PC for scheduled/remote shutdowns with 1-click **Cancel Shutdown**, live peer status sync, and OPNsense refinements.
- **⚡ Dashboard — Ultimate Performance Power Plan & Logged-In Users**: Added duplicate-free Windows **Ultimate Performance** power plan provisioning/selection and **Logged-In Users** tracking in **System Identity**.
- **🛠️ Custom Installer Builder Polish**: Updated Inno Setup 6.7+ version checks, automatic light/dark wizard artwork generation, Unicode status indicators, and refreshed Builder screenshot & docs.

### Previous Highlights (`v2.4.0-beta.6`)

- **🕸️ CoreWatch LAN Mesh Remote & Timed Shutdown**: Added **⏻ Shutdown** (5s graceful) and **⏱️ Timed Shutdown** (`1–1440` minutes) on paired LAN Mesh peer cards, enforced by per-peer **Workspace** permissions and logged in the LAN Mesh Audit Log.
- **📸 Snapshots & Diff Auto-Snapshot & Timeline Fix**: Added a persisted **⏱️ Auto-Snapshot** schedule (*6h / 12h / 24h / 3d / Weekly* + auto-retention) and fixed the **System Change Timeline** so cards expand cleanly with zero nested scrollbars.
- **🕹️ Input & HID Lab + Bluetooth Devices Battery Fixes**: Restored PlayStation / Raw HID controller recognition, added live **DualShock 4** (Bluetooth extended report wake) & **DualSense** HID battery + charging parsing, added fresh 30s Bluetooth battery polling, and ensured every Bluetooth card shows battery status.
- **📚 First-Time Build & Custom Installer Docs**: Added zero-assumption `winget` prerequisites, a 5-step **Interactive Custom Installer Builder** walkthrough, and clear `Build-Beta.ps1` / `-SkipInstaller` documentation.

### Previous Highlights (`v2.4.0-beta.5`)

- **🛠️ Interactive Custom Installer Builder (`build\Launch-CustomBuilder.cmd`)**: Self-contained dark WPF GUI to visually pick and choose any of the 33 modules, apply 1-click role presets, import/export **`RCW1-` Stack Codes**, choose **Baked (Selected Only)** vs. **Custom Preset (All Optional)** mode, toggle companion tools (`corewatch-agent.exe`, Sensor Helper, PawnIO) and default Administrator launch, and stream live `cargo` + Inno Setup build logs directly in the builder window.
- **🧱 OPNsense Router Workspace & WireGuard Homelab (`src/opnsense.rs`)**: Native OPNsense REST API integration (`key:secret` encrypted via Windows DPAPI) with **Wake-on-LAN** hosts, **WireGuard** tunnel & peer handshake status, **DHCP / Kea leases** with 1-click Wake, **Service Control** (start/stop/restart), and **Firmware Check** — plus LAN Mesh `100.64.0.0/10` VPN subnet support and `WakeViaRelay`.
- **🟠 Proxmox VE Host Power & Wake-on-LAN**: Added **`⚡ Wake`**, **`↻ Restart`**, and **`⏻ Shutdown`** directly to the Proxmox VE toolbar and Host Nodes cards, with automatic LAN ARP MAC learning, right-click MAC editing, dual-path WoL (local UDP broadcast + automatic OPNsense WoL relay over WireGuard), and Proxmox cluster node wake (`POST /nodes/{node}/wakeonlan`).
- **🧠 Always-On Standard Memory Optimization**: Baked zero-downside WebView2/V8/icon-cache optimizations, automatic focus/tray memory target trimming + working-set trim, and always-on inactive-tab DOM eviction directly into Standard mode while keeping GPU compositing enabled (replaced the restart-required Low-Memory toggle; `--disable-gpu` remains available as a CLI troubleshooting flag).
- **🛡️ Startup Hardware Stability, Contextual Bluetooth Battery & Card Resize UX**: Added Ring-0 PCI/SMBus startup lockup protections (`hw_sensors`, `rgb_smbus`), moved Bluetooth device battery indicators into **Input & HID Lab** and **Bluetooth Devices**, streamlined **Battery & Power**, and added right-click reverse sizing on Dashboard card resize buttons (`18px × 18px` matched to collapse/expand).

### Previous Highlights (`v2.4.0-beta.4`)

- **🗺️ Interactive Motherboard Blueprint (Optional Module)**: Customizable, drag-and-snap SVG PCB layout mapper (`%LOCALAPPDATA%\CoreWatch\board-layouts\`) with drag-to-resize components, right-click vertical text rotation, color coding, structured Connector Spec dropdowns, live SuperIO Fan / AIO Pump binding, and custom CPU/GPU/RAM/NVMe Telemetry Source binding.
- **🕸️ CoreWatch LAN Mesh (Phase 1 & 2)**: Opt-in private-LAN peer discovery (`OFF` by default), 6-digit PIN pairing (`HMAC-SHA256` + DPAPI keys), per-peer permissions, Room-Wide RGB & Profile Sync, encrypted LAN Quick-Drop, remote UltimaDiagX pulls, external KVM/remote launchers (**RDP / SSH / Deskflow / RustDesk / Moonlight**), Activity Console, and Windows Prerequisites guide.
- **💧 Manual AIO Pump Header Override**: Explicitly mark any SuperIO header (`CPU_OPT`, `SYS_FAN`, etc.) as your AIO pump in Thermal & Cooling Lab.
- **📋 Jira Manager Overhaul**: Quick JQL presets, Rich Issue Detail Inspector, **Subtask creation**, **Attachment upload & viewer**, **Assign to Me**, linked issues, and Activity/History tabs.
- **📡 Per-App Network Traffic & Firewall Blocker**: Live per-app Rx/Tx Mbps monitoring, remote endpoints, per-process **Watch** event stream, and 1-click **Windows Firewall Block / Unblock**.
- **📦 Batch Upgrade Progress & WriteWatch / Sharing Upgrades**: Real-time per-package WinGet batch upgrade progress, WriteWatch per-process **Deep Watch**, Sharing Center **SMB Permissions**, and GPU driver check fixes.
- **🔔 Expanded Smart Alerts & Watchdog (26 Metrics + Presets)**: Added WriteWatch SSD burn/write rate, system & per-app network Mbps, Anti-Cheat-safe process running/stopped watchdogs, Windows uptime reminders, GPU power/VRAM, fan RPM floor, NVMe temp, per-drive targets, laptop/controller battery, pending reboot, UltimaDiagX errors, Anti-Cheat Safe Mode alerts, native TCP ping latency, and Homelab offline triggers — all zero-idle gated.
- **🧩 In-App Module Hub & Unified Setup Wizard**: Hardware-aware `★ Recommended` badges, clickable Module Detail Popups, Safe Ephemeral Quick Run, 1-click Role Bundles, Hide/Show/Uninstall, and Shareable Stack Codes (`RCW1-...`).
- **🐙 GitHub Manager Per-Project Custom Build Buttons**: Configure per-repo build scripts or compilers (`pwsh`, `cmd`, `cargo`, `dotnet`, `npm`, `CMake`, `Make`, custom `.exe`) and launch builds visibly in Windows Terminal.
- **🌐 Proxmox VE Homelab Monitoring & VM/LXC Control**: Native HTTPS monitoring (`PVEAPIToken` encrypted with Windows DPAPI) and 1-click VM/LXC Start, Shutdown, Reboot, and Stop controls.
- **📅 Header Clock Calendar & Clickable UltimaDiagX Timeline**: Left-click the header clock for a Calendar popover (right-click toggles 12h/24h), and click any UltimaDiagX histogram bar to filter and inspect events in that time bucket.
- **🛡️ Anti-Cheat Safe by Design (`v2.4.0-beta.2+`)**: Automatic **Anti-Cheat Safe Mode** for **Riot Vanguard / EAC / BattlEye / EA Javelin / FACEIT / ACE**, zero-injection ETW Micro-HUD FPS, and build-time `Test-AntiCheatAudit.ps1` verification.

> [!NOTE]
> **🛡️ Anti-Cheat Safe by Design:** RustCoreWatch uses zero DLL injection, zero game memory hooks, and ETW-based Micro-HUD FPS (`Microsoft-Windows-DXGI`). See the **[Anti-Cheat Safety & Guardrails Wiki](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)** for PawnIO vs. legacy WinRing0 and ViGEmBus guidance.

For full changelogs (`v2.4.6` → `v2.2`), see **[Release Notes](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Release-Notes)**.

---

## Module Screenshots

<table>
  <tr>
    <td align="center" width="33%">
      <a href="images/showcase/rgb-studio.png">
        <img src="images/showcase/rgb-studio.png" alt="RGB Lighting Studio" width="280" />
      </a><br />
      <sub><b>RGB Lighting Studio</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/lan-mesh.png">
        <img src="images/showcase/lan-mesh.png" alt="CoreWatch LAN Mesh &amp; Homelab" width="280" />
      </a><br />
      <sub><b>CoreWatch LAN Mesh &amp; Homelab</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/disk-map.png">
        <img src="images/showcase/disk-map.png" alt="Disk Map &amp; Storage Inspector" width="280" />
      </a><br />
      <sub><b>Disk Map &amp; Storage Inspector</b></sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="images/showcase/ultimadiagx.png">
        <img src="images/showcase/ultimadiagx.png" alt="UltimaDiagX — Crash &amp; Event Logs" width="280" />
      </a><br />
      <sub><b>UltimaDiagX (Crash &amp; Event Logs)</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/input-and-hid-lab.png">
        <img src="images/showcase/input-and-hid-lab.png" alt="Input &amp; HID Diagnostics Lab" width="280" />
      </a><br />
      <sub><b>Input &amp; HID Diagnostics Lab</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/app-center.png">
        <img src="images/showcase/app-center.png" alt="App Center — Installed Apps" width="280" />
      </a><br />
      <sub><b>App Center (Installed Apps)</b></sub>
    </td>
  </tr>
</table>

<details>
  <summary><b>View 14 more module screenshots</b> (Tasks &amp; Ports, Windows System, Snapshots &amp; Diff, SSD Write Monitor, Wi-Fi Analyzer, Startup Apps, Install Catalog, Gaming Library, Network Suite, Bluetooth Devices, File Organizer, Jira)</summary>
  <br />
  <table>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/tasks-and-ports.png">
          <img src="images/showcase/tasks-and-ports.png" alt="Tasks, Services &amp; Open Ports Inspector" width="420" />
        </a><br />
        <sub><b>Tasks, Services &amp; Open Ports Inspector</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/windows-system.png">
          <img src="images/showcase/windows-system.png" alt="Windows System — Reversible OS Preferences" width="420" />
        </a><br />
        <sub><b>Windows System — Reversible OS Preferences</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/snapshots-diff.png">
          <img src="images/showcase/snapshots-diff.png" alt="System Snapshots &amp; Diff" width="420" />
        </a><br />
        <sub><b>System Snapshots &amp; Diff</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/write-watch.png">
          <img src="images/showcase/write-watch.png" alt="SSD Write Monitor (WriteWatch)" width="420" />
        </a><br />
        <sub><b>SSD Write Monitor (WriteWatch)</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/wifi-analyzer.png">
          <img src="images/showcase/wifi-analyzer.png" alt="Wi-Fi Analyzer (Native Win32 WLAN)" width="420" />
        </a><br />
        <sub><b>Wi-Fi Analyzer (Native Win32 WLAN)</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/startup-apps.png">
          <img src="images/showcase/startup-apps.png" alt="Startup Apps Manager" width="420" />
        </a><br />
        <sub><b>Startup Apps Manager</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/app-center-install-catalog.png">
          <img src="images/showcase/app-center-install-catalog.png" alt="App Center — Curated Install Catalog" width="420" />
        </a><br />
        <sub><b>App Center — Curated Install Catalog</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/gaming-library.png">
          <img src="images/showcase/gaming-library.png" alt="Gaming Library — Multi-Store" width="420" />
        </a><br />
        <sub><b>Gaming Library — Multi-Store</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/network-diagnostics.png">
          <img src="images/showcase/network-diagnostics.png" alt="Network Diagnostics &amp; Dropout Recorder" width="420" />
        </a><br />
        <sub><b>Network Diagnostics &amp; Dropout Recorder</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/network-adapters.png">
          <img src="images/showcase/network-adapters.png" alt="Network Adapters &amp; DNS" width="420" />
        </a><br />
        <sub><b>Network Adapters &amp; DNS</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/network-traffic-firewall.png">
          <img src="images/showcase/network-traffic-firewall.png" alt="Network Traffic &amp; Firewall Blocker" width="420" />
        </a><br />
        <sub><b>Network Traffic &amp; Firewall Blocker</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/bluetooth-devices.png">
          <img src="images/showcase/bluetooth-devices.png" alt="Bluetooth Devices &amp; Battery" width="420" />
        </a><br />
        <sub><b>Bluetooth Devices &amp; Battery</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/file-organizer.png">
          <img src="images/showcase/file-organizer.png" alt="File Organizer" width="420" />
        </a><br />
        <sub><b>File Organizer</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/jira-manager.png">
          <img src="images/showcase/jira-manager.png" alt="Jira Manager" width="420" />
        </a><br />
        <sub><b>Jira Manager</b></sub>
      </td>
    </tr>
  </table>
</details>

---

## Module Screenshots

<table>
  <tr>
    <td align="center" width="33%">
      <a href="images/showcase/rgb-studio.png">
        <img src="images/showcase/rgb-studio.png" alt="RGB Lighting Studio" width="280" />
      </a><br />
      <sub><b>RGB Lighting Studio</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/lan-mesh.png">
        <img src="images/showcase/lan-mesh.png" alt="CoreWatch LAN Mesh &amp; Homelab" width="280" />
      </a><br />
      <sub><b>CoreWatch LAN Mesh &amp; Homelab</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/disk-map.png">
        <img src="images/showcase/disk-map.png" alt="Disk Map &amp; Storage Inspector" width="280" />
      </a><br />
      <sub><b>Disk Map &amp; Storage Inspector</b></sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="images/showcase/ultimadiagx.png">
        <img src="images/showcase/ultimadiagx.png" alt="UltimaDiagX — Crash &amp; Event Logs" width="280" />
      </a><br />
      <sub><b>UltimaDiagX (Crash &amp; Event Logs)</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/input-and-hid-lab.png">
        <img src="images/showcase/input-and-hid-lab.png" alt="Input &amp; HID Diagnostics Lab" width="280" />
      </a><br />
      <sub><b>Input &amp; HID Diagnostics Lab</b></sub>
    </td>
    <td align="center" width="33%">
      <a href="images/showcase/app-center.png">
        <img src="images/showcase/app-center.png" alt="App Center — Installed Apps" width="280" />
      </a><br />
      <sub><b>App Center (Installed Apps)</b></sub>
    </td>
  </tr>
</table>

<details>
  <summary><b>View 14 more module screenshots</b> (Tasks &amp; Ports, Windows System, Snapshots &amp; Diff, SSD Write Monitor, Wi-Fi Analyzer, Startup Apps, Install Catalog, Gaming Library, Network Suite, Bluetooth Devices, File Organizer, Jira)</summary>
  <br />
  <table>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/tasks-and-ports.png">
          <img src="images/showcase/tasks-and-ports.png" alt="Tasks, Services &amp; Open Ports Inspector" width="420" />
        </a><br />
        <sub><b>Tasks, Services &amp; Open Ports Inspector</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/windows-system.png">
          <img src="images/showcase/windows-system.png" alt="Windows System — Reversible OS Preferences" width="420" />
        </a><br />
        <sub><b>Windows System — Reversible OS Preferences</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/snapshots-diff.png">
          <img src="images/showcase/snapshots-diff.png" alt="System Snapshots &amp; Diff" width="420" />
        </a><br />
        <sub><b>System Snapshots &amp; Diff</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/write-watch.png">
          <img src="images/showcase/write-watch.png" alt="SSD Write Monitor (WriteWatch)" width="420" />
        </a><br />
        <sub><b>SSD Write Monitor (WriteWatch)</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/wifi-analyzer.png">
          <img src="images/showcase/wifi-analyzer.png" alt="Wi-Fi Analyzer (Native Win32 WLAN)" width="420" />
        </a><br />
        <sub><b>Wi-Fi Analyzer (Native Win32 WLAN)</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/startup-apps.png">
          <img src="images/showcase/startup-apps.png" alt="Startup Apps Manager" width="420" />
        </a><br />
        <sub><b>Startup Apps Manager</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/app-center-install-catalog.png">
          <img src="images/showcase/app-center-install-catalog.png" alt="App Center — Curated Install Catalog" width="420" />
        </a><br />
        <sub><b>App Center — Curated Install Catalog</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/gaming-library.png">
          <img src="images/showcase/gaming-library.png" alt="Gaming Library — Multi-Store" width="420" />
        </a><br />
        <sub><b>Gaming Library — Multi-Store</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/network-diagnostics.png">
          <img src="images/showcase/network-diagnostics.png" alt="Network Diagnostics &amp; Dropout Recorder" width="420" />
        </a><br />
        <sub><b>Network Diagnostics &amp; Dropout Recorder</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/network-adapters.png">
          <img src="images/showcase/network-adapters.png" alt="Network Adapters &amp; DNS" width="420" />
        </a><br />
        <sub><b>Network Adapters &amp; DNS</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/network-traffic-firewall.png">
          <img src="images/showcase/network-traffic-firewall.png" alt="Network Traffic &amp; Firewall Blocker" width="420" />
        </a><br />
        <sub><b>Network Traffic &amp; Firewall Blocker</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/bluetooth-devices.png">
          <img src="images/showcase/bluetooth-devices.png" alt="Bluetooth Devices &amp; Battery" width="420" />
        </a><br />
        <sub><b>Bluetooth Devices &amp; Battery</b></sub>
      </td>
    </tr>
    <tr>
      <td align="center" width="50%">
        <a href="images/showcase/file-organizer.png">
          <img src="images/showcase/file-organizer.png" alt="File Organizer" width="420" />
        </a><br />
        <sub><b>File Organizer</b></sub>
      </td>
      <td align="center" width="50%">
        <a href="images/showcase/jira-manager.png">
          <img src="images/showcase/jira-manager.png" alt="Jira Manager" width="420" />
        </a><br />
        <sub><b>Jira Manager</b></sub>
      </td>
    </tr>
  </table>
</details>

---

## Core Modules & Documentation Wiki

Every module in RustCoreWatch has a dedicated guide in the **[Official Wiki](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki)** (`docs/wiki/`):

| Category | Modules & Wiki Guides |
| --- | --- |
| **Core Telemetry** | [📟 Dashboard](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Dashboard) · [🧩 Modules Hub](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Modules-Hub) · [🩺 Quick Health Check](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Quick-Health-Check) · [📡 Network & Diagnostics](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Network) · [🧭 Tasks & Ports](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Tasks-and-Ports) · [🩺 UltimaDiagX](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/UltimaDiagX) |
| **🎮 Gaming** | [🎲 Gaming Library](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Steam-Profile-and-Library) · [🎮 Game Profiles](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Game-Profiles) · [📊 Capture & Compare](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Gaming-Capture-and-Compare) · [🕹️ Input & HID Lab](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Gamepad-and-Controller-Lab) · [📡 Bluetooth Devices](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Gaming-and-Wireless-Devices) · [🌈 RGB Lighting Studio](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/RGB-Lighting-Studio) · [🛡️ Anti-Cheat Safety](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety) |
| **🛡️ Ops & Guard** | [📱 Phone Link (Android Hub)](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Phone-Link) · [🔔 Smart Alerts](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Smart-Alerts) · [📸 Snapshots & Diff](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/System-Snapshots-and-Diff) · [💾 Backup & Sync](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Backup-and-Folder-Sync) · [🔋 Battery](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Battery-and-Peripherals) · [🛡️ Security & Repair](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Security-and-Repair) |
| **🧰 System** | [🌡️ Thermal & Cooling Lab](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Thermal-and-Cooling-Lab) · [🗺️ Motherboard Blueprint](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Motherboard-Blueprint) · [📦 App & Install Center](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/App-Center) · [🗺️ Disk Map & Partitioner](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Disk-Map) · [✍️ SSD Write Monitor](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/WriteWatch) · [🪟 Windows System](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Home) · [⚡ Profiles & Scenes](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/System-Profiles-and-Modes) · [🚀 Startup](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Startup-Apps) · [🧩 Devices & Drivers](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Devices-and-Drivers) |
| **💻 Dev & SDK** | [🐙 GitHub](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/GitHub-Manager) · [📋 Jira](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Jira-Manager) · [🐧 WSL](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/WSL-Manager) · [🐳 Docker](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Docker-and-Dev-Services) · [🔐 SSH](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/SSH-and-Certificates) · [🌐 Homelab](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Multi-PC-Homelab) · [🕸️ LAN Mesh](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/CoreWatch-LAN-Mesh) · [🧩 Plugins & SDK](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Plugins-and-Extension-SDK) |

---

## Building from Source & Custom Installer Builder

**First-time prerequisites (install once on Windows 10/11):**
`winget install Git.Git` · `winget install Rustlang.Rustup` · `winget install Microsoft.VisualStudio.2022.BuildTools` *(check **Desktop development with C++**)* · `winget install JRSoftware.InnoSetup` *(for `Setup.exe`)*

### Option 1 — Interactive Custom Installer Builder (Recommended)
Build a tailored `Setup.exe` containing only the modules, presets, companion tools, and defaults you want:
1. **Clone or Download** this repository (`git clone https://github.com/jonathan820612/RustCoreWatch-Host-Engine.git` or **Code → Download ZIP**).
2. Open the `build\` folder and **double-click [`Launch-CustomBuilder.cmd`](build/Launch-CustomBuilder.cmd)** *(or run `.\build\Launch-CustomBuilder.cmd`)*.
3. Pick your **Presets**, individual **Modules**, or paste an **`RCW1-` Stack Code**, choose **Baked** vs. **Custom Preset**, and click **Build Custom Installer**.
4. Find your finished `RustCoreWatch-<version>-<Tag>-Setup.exe` and `SHA256SUMS.txt` in `dist\custom\`.

<p align="center">
  <img src="images/custom-installer-builder.png" alt="RustCoreWatch Interactive Custom Installer Builder" width="880" />
</p>

### Option 2 — Full Release / Verification Pipeline
```powershell
# Full build: Anti-Cheat Audit + Clippy + Unit Tests + Release .exe + Portable .zip + Setup.exe Installer + Defender Audit
# (Requires Inno Setup 6 — outputs to dist\dev\)
.\build\Build-Beta.ps1

# Same full build & audits, but skips creating Setup.exe (use if you only want the Portable .zip/.exe or don't have Inno Setup 6)
.\build\Build-Beta.ps1 -SkipInstaller
```

- **[Step-by-Step Building, Signing & Verification Guide](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Building-and-Verification)** — Full first-time walkthrough, troubleshooting, CLI flags & SHA-256 verification
- **[Wiki Home](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki)** — Full module-by-module documentation (`docs/wiki/`)
- **[Plugin SDK Guide](docs/PLUGIN-SDK.md)** — Build custom PowerShell, Python, Node, or auto-compiled Rust `.rs` plugins
- **[Roadmap](ROADMAP.md)** · **[Security Policy](SECURITY.md)** · **[Privacy Policy](PRIVACY.md)** · **[Windows CI](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/actions/workflows/windows.yml)**

---

## Support & Funding Goals

**RustCoreWatch** is free, open-source, and 100% local-first — no subscriptions, no paywalled features, no accounts, and no telemetry. Every user gets the same level of help and bug fixes regardless of whether they donate.

If RustCoreWatch replaced a stack of heavy vendor utilities or helped you track down a PC issue, you can support ongoing development on Ko-fi:

[![Support RustCoreWatch on Ko-fi](https://img.shields.io/badge/Support%20on-Ko--fi-FF5E5B?style=for-the-badge&logo=ko-fi&logoColor=white)](https://ko-fi.com/rustcorewatch)

### Current Funding Milestones

| Goal | Target | What It Unlocks |
| --- | --- | --- |
| **1. Trusted Code Signing Certificate** | `$350 / yr` | Digitally sign `RustCoreWatch.exe` and the Setup installer with a trusted Windows Authenticode certificate to eliminate Windows SmartScreen "Unknown Publisher" warnings. |
| **2. Hardware & Bus Test Bench** | `$500` | Dedicated test hardware (SuperIO motherboards, AIO coolers, USB HID RGB controllers, and RAM kits) to expand native hardware support without requiring vendor suites or OpenRGB. |
| **3. Build & Release Infrastructure** | `$15 / mo` | Faster automated Windows CI builds, signed release pipelines, and standalone module editions for `v3.0`. |

### Supporter Levels
*TBD — Any contribution (one-time or monthly) goes directly toward the milestones above, and supporters can optionally be thanked by name in the repository credits.*

### Other Ways to Help (Free!)
- ⭐ **Star the repository** so more Windows & Rust users discover it.
- 🐛 **Report bugs & hardware sensor layouts** (SuperIO chips, RGB VID/PIDs, AIO controllers) via [GitHub Issues](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/issues).
- 🔀 **Share it** with friends who are tired of heavy RGB, fan, and monitoring suites.
