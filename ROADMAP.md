# RustCoreWatch Feature Roadmap

Active development lives on the **`dev-beta`** branch, with stable/latest releases merged into **`main`**.  
For all shipped features and past changelogs, see **[Release Notes](https://github.com/jonathan820612/CoreWatch-Host-Engine/wiki/Release-Notes)**.

### Core Product Guardrails
- **Live telemetry dashboard first**: Open directly into live telemetry and actionable engineering controls — never a consumer help-desk wizard.
- **Quiet by default**: Never push unsolicited toasts, update nags, or "clean your PC!" popups. Smart Alerts remain strictly opt-in.
- **Native Rust controls over OS shell-outs**: Build fast, reversible Win32 / Linux native engines rather than bouncing users into OS Settings or third-party cleaners.
- **Security & anti-bloat discipline**: Keep existing surfaces deep and cohesive, enforce strict Anti-Cheat Safe Mode guardrails, and always put security above functionality.

> [!IMPORTANT]
> **`🔐 Requires Signed Installer`**: Features marked with this badge elevate privileges, distribute multi-edition installers, or dynamically download and run external module binaries. They are gated behind **Authenticode Code Signing** so Windows SmartScreen, Microsoft Defender, and kernel anti-cheat systems can verify publisher trust cleanly before those features are shipped.

---

## 1. Security, Trust & Distribution

- [ ] **Authenticode Code Signing & Signed Installer** *(Foundational — unblocks all `🔐` items below)*
  - Sign `RustCoreWatch-Setup.exe`, `RustCoreWatch.exe`, Portable ZIP binaries, and MSIX packages via OV/EV or Azure Trusted Signing in GitHub Actions.
  - Submit signed releases to Microsoft Security Intelligence / SmartScreen reputation and enforce Authenticode publisher verification inside the in-app auto-updater.
- [ ] **Standard User Default + Signed On-Demand Elevated Helper** — **`🔐 Requires Signed Installer`**
  - Run the daily Dashboard at Standard User integrity (zero UAC prompt on boot, full accessibility/automation compatibility).
  - Delegate only admin-required operations (PawnIO die temps / SMBus RAM RGB, Firewall & Defender switches, service/adapter actions, Disk Partitioner) to a signed, publisher-verified on-demand elevated helper.
- [ ] **Official WinGet & Microsoft Store (MSIX) Publishing** — **`🔐 Requires Signed Installer`**
  - Publish signed releases to `microsoft/winget-pkgs` and Microsoft Store with automated SHA-256 + Authenticode verification.

---

## 2. Architecture, Modularity & Zero-Idle Efficiency

- [x] **Complete Strict Zero-Idle Loops** *(Implemented on `dev-beta` — `TelemetryHub`, `ThermalEngine`, `Auto-Snapshot` & `hud_fps` Condvar supervisors)*
  - RGB, `Game Capture & Compare`, `Auto-Snapshot`, Raw Input, `hud_fps`, and Gamepad threads stay completely parked (0 wakeups) unless an active game, effect, custom fan curve, bridge, schedule, or panel is armed.
- [ ] **Hero Standalone Editions (Single Smart Installer)** — **`🔐 Requires Signed Installer`**
  - Ship 5 chrome-free standalone editions (**CoreWatch RGB Studio**, **CoreWatch Thermal Lab**, **CoreWatch Input & HID Lab**, **CoreWatch Gaming Suite**, and **CoreWatch UltimaDiagX**) via `--standalone <id>` launch manifests from one signed installer.
  - Include per-edition Start Menu/tray branding and named hardware-bus mutexes (`Global\CoreWatch_RGB_Engine`, `Global\CoreWatch_Thermal_Engine`) for safe side-by-side coexistence.
- [ ] **On-Demand Binary Module Sidecars & Slim Workspace Crates** — **`🔐 Requires Signed Installer`**
  - Extract heavy optional modules into signed on-demand sidecar binaries / Cargo workspace crates (`3–4 MB` footprints) verified by SHA-256 + Authenticode publisher signature before execution, with automatic 60-second idle process sleep.

---

## 3. Gaming, Phone Link & Peripheral Expansion

- [x] **Multi-Store Game Library (Epic Games, GOG, EA, Ubisoft)** *(Implemented on `dev-beta`)*
  - Expand **Steam Profile & Library** and **Game Roulette** with local manifest detection and unified owned/installed tracking across additional PC game stores.
- [x] **Phone Link Phase 2 (SMS, Notifications & Clipboard Sync)** *(Implemented on `dev-beta`)*
  - Add SMS read/reply, Android notification mirroring, and secure local clipboard sync on top of the Phase 1 ADB + `scrcpy` Android Hub.

---

## 4. CoreWatch LAN Mesh (Multi-PC Discovery & Safe Control)

- [x] **Phase 1 — Opt-In LAN Discovery, 6-Digit PIN Pairing & Telemetry Wall** *(Implemented on `dev-beta`)*
  - Zero-config opt-in LAN auto-discovery (`OFF` by default, private LAN only), 6-digit PIN + target-PC confirmation pairing with DPAPI-pinned keys, unified multi-PC live telemetry wall, Cross-PC Watchdog alert forwarding, and 1-click **Wake-on-LAN / SSH / RDP** launchers.
- [x] **Phase 2 — Workspace & Room-Wide Controls** *(Implemented on `dev-beta`)*
  - Per-peer granular permission tiers with a visible active-peer banner & local audit log, **Room-Wide RGB & Profile/Scene Sync**, **Encrypted LAN Quick-Drop** (clipboard & file send to Downloads), remote **UltimaDiagX** crash-brief pull, and 1-click launchers for signed external KVM / remote-screen tools (**Deskflow / Input Leap**, **RustDesk**, **Moonlight / Sunshine**) — avoiding raw `SendInput` / RAT patterns inside `RustCoreWatch.exe`.
- [x] **Direct LAN Update Push & Multi-PC Fleet Rollout** *(Implemented on `dev-beta`)*
  - Encrypted, SHA-256-verified `RustCoreWatch-Setup.exe` push over paired LAN Mesh (`POST /mesh/update-offer`, `Workspace`-gated) with a 5-second cancellable auto-close/install/relaunch countdown and sequential **Push Update to All** rollout across eligible online peers.
- [ ] **Phase 3 — Remote Power & Fleet Maintenance** — **`🔐 Requires Signed Installer`**
  - Cancelable remote **Sleep / Lock / Restart** (15-second warning toast on the target PC), remote **WinGet / GPU Driver** update triggers, and unattended background peer service mode.

---

## 5. OS Controls & Hardware Recovery

- [x] **Native Reversible OS Preferences** *(Implemented on `dev-beta` — **Windows System**)*
  - Optional, build-aware Windows preferences panel (recommendations/offers, startup clutter, lockout safety, Explorer/taskbar UX, USB/power policies) implemented directly in Rust with automatic Before/After snapshot rollback and cross-PC JSON export/import.
- [x] **Native Sleep & Battery Drain Analyzer + Peripheral Recovery** *(Implemented on `dev-beta` — **Battery & Power** + **Devices & Drivers**)*
  - Parse standby discharge and wake-source telemetry natively in Rust from Windows Event Logs + `powercfg` (zero HTML report shell-outs), paired with native Win32 **Printer Queue** (`winspool.drv`), **Spooler**, and **Audio / Bluetooth Sink Recovery** controls.
- [ ] **Native DDC/CI Monitor Brightness, Contrast & Input Switcher**
  - Adjust hardware monitor brightness, contrast, and HDMI/DisplayPort inputs natively via Win32 `dxva2.dll` (`GetMonitorBrightness` / `SetMonitorBrightness` / `SetVCPFeature`) inside the Dashboard Display card and bind presets to **Profiles & Scenes**.
- [ ] **Thermal Lab Multi-Sensor "Mix" Curves (`Max` / `Avg` CPU + GPU)**
  - Combine multiple sensor inputs (`Max(CPU, GPU)` or `Avg(CPU, GPU)`) on chassis/radiator fan curves so fans stay quiet at idle and ramp automatically whenever either component heats up.

---

## 6. Power-User Utilities & Process Workbench

- [x] **🔓 File Locksmith ("Who's Locking This File?")** *(Implemented on `dev-beta`)*
  - Uses the native Win32 Restart Manager API (`RmStartSession` / `RmGetList`, zero kernel drivers) inside **Tasks & Ports** / **Disk Map** to show which processes lock a file or folder, with safe termination (protecting OS & anti-cheat processes).
- [x] **📦 App Center: Pin / Ignore Versions & Package Bundle Export/Import**
  - Let users **Pin** or **Skip Version** on noisy apps in Updates, and **Export / Import a Package Bundle (`.json`)** to 1-click reinstall their software stack on a fresh Windows setup.
- [x] **🗑️ App Center: Bulk Uninstall & Post-Uninstall Leftover Folder Scanner**
  - Multi-select checkboxes for sequential **Bulk Uninstall**, plus an optional post-uninstall scan of `AppData`, `ProgramData`, and `Program Files` for leftover app folders (sent safely to the **Recycle Bin** — zero snake-oil registry cleaners).
- [x] **🧹 Safe Disk & Cache Cleaner** *(Implemented on `dev-beta`)*
  - Dry-run preview of real GB-level caches (`%TEMP%`, Windows Update cache, crash minidumps, DirectX/NVIDIA/AMD shader caches, and Discord/Steam/VS Code caches) integrated with **Disk Map**.
- [x] **📝 Hosts File & Environment Variables (`PATH`) Editor** *(Implemented on `dev-beta`)*
  - Clean toggleable `hosts` file editor (with automatic backup) and User/System `PATH` inspector that highlights missing or duplicate directories.
- [x] **📊 Pro Processes Workbench (Process Lasso–Inspired)**
  - Collapsible top telemetry strip (**CPU / GPU / RAM** live timeline graph + per-core/CCD utilization bars), **`All Processes` / `Active Processes`** filter tabs, compact dense table with real process icons + **Priority / Affinity / I/O Priority / Threads / Status** columns + right-click persistent rules (respecting **Anti-Cheat Safe Mode**), and a live bottom summary bar.
- [ ] **Opt-In Background Stutter Guard (ProBalance-Style)**
  - Strictly opt-in, zero-idle when off, and anti-cheat-excluded dynamic priority restraint that temporarily lowers runaway background CPU hogs (`Normal` → `Below Normal`) during foreground apps/games and restores them when CPU bursts end.
- [ ] **Workspace Window Layout Snapshots**
  - Save and 1-click restore multi-monitor app window placements using native Win32 `EnumWindows` / `GetWindowPlacement` / `SetWindowPlacement`, linked to **Profiles & Scenes**.
- [x] **💿 Disk Partitioner Pro Upgrades**
  - **Pending Operations Queue & Visual Preview**: Queue multi-step partition edits (*Shrink*, *Create*, *Format*, *Set Letter*) with a live disk-bar layout preview, **Undo / Discard All**, and single-confirmation **Apply All** execution.
  - **Interactive Resize Slider & 1-Click Split Partition Wizard**: Visual min/max resize slider backed by `Get-PartitionSupportedSize` (showing used floor, new size, and freed space) plus a single-dialog shrink-and-create **Split Partition** workflow.
  - **Lossless MBR → GPT Pre-Flight & Converter (`mbr2gpt`)**: Run `mbr2gpt /validate` with a pass/fail readiness checklist before lossless conversion for UEFI / Secure Boot / Resizable BAR.
  - **Partition Table Backup & Layout Snapshot**: Export and compare disk GUID/signature, partition offsets, sizes, types, and labels as `.json` receipts before making destructive edits.
  - **Volume Health (`Repair-Volume`), 4K Alignment & Disk Map Jump**: Read-only online filesystem scan & spot-fix, SSD `Offset % 4096 == 0` alignment indicator, SMART health/temperature header badge, and 1-click jump into **Disk Map**.
  - **BitLocker Awareness & Virtual Disk (`.vhdx`) Mounting**: Clear 🔒 BitLocker encryption badges on encrypted volumes plus **Create / Mount / Detach `.vhdx`** virtual disks.

---

## 7. Cross-Platform Engine (Windows 10 & Linux)

- [ ] **`corewatch-platform` Trait Abstraction & First-Class Windows 10 (22H2+) Support** — **`🔐 Requires Signed Installer`** *(for signed Win10/Win11 installer & MSIX parity)*
  - Extract OS-specific Win32/WMI/COM code behind clean Rust traits (`PlatformTelemetry`, `PlatformSensors`, `PlatformNetwork`, `PlatformDevices`, `PlatformAudio`, `PlatformBluetooth`, `PlatformPower`, `PlatformStorage`, `PlatformPrivileges`) with a runtime OS-build capability matrix and Windows 10 + Windows 11 verification.
- [ ] **Native Linux Edition (`x86_64` & `ARM64`)**
  - **Telemetry & Cooling**: `/proc`, `/sys/class/hwmon` (CPU/GPU/NVMe sensors & PWM fan curves), DRM/`amdgpu`/NVML GPU telemetry, and `UPower`/sysfs battery health.
  - **Diagnostics & Networking**: `systemd`/`journald` log reader, `dmesg`/MCE analysis, `NetworkManager` (D-Bus)/`netlink`, PipeWire/PulseAudio audio switching, `BlueZ` pairing, and `evdev`/`uinput` Gamepad Lab + Game Profiles.
  - **Packaging & Security**: Native `.deb`, `.rpm`, `AppImage`, and `Flatpak` releases; unprivileged default with on-demand `polkit` (`pkexec`) and optional `udev` rules.
