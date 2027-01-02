# Release Notes

---

## RustCoreWatch `v2.4.7` *(Latest Release)*

- **🕹️ Input & HID Lab — Weak Trigger Auto-Fix & ViGEmBus Virtual Bridge Reliability (`src/vigem.rs`, `src/gamepad.rs`, `ui/gamepad-lab.js`, `ui/gamepad-lab.css`, `ui/input-lab.js`)**:
  - Fixed a ViGEmBus virtual slot detection race where `IOCTL_XUSB_GET_USER_INDEX` returned stale `0` during `xusb22.sys` startup, falsely reporting a slot collision and immediately unplugging the virtual Xbox 360 controller even when a physical controller was connected.
  - Wired `plugin_x360()` to submit one neutral `XusbReport::default()` to wake Windows slot assignment, added `resolve_virtual_slot()` (with unit test coverage) to prefer newly appeared XInput slots, and polled up to 2 seconds while validating occupied/free slots up front.
  - Fixed **Auto-Fill from Measured Drift & Peaks** to automatically start the 250 Hz ViGEmBus Virtual Bridge when ViGEmBus is installed (or update live when running), guard against measuring the Virtual Bridge chip itself, restore `LT`/`RT Max` back to `100%` on a full squeeze, and avoid emitting a contradicting green toast if starting/updating the bridge fails.
  - Added clear green/amber visual feedback across trigger progress bars, the virtual controller SVG (`LT/RT % ✓`), the button matrix pills, and the Auto-Fill button (`✓ Auto-Fix Active (Slot N)`), plus clarified the ViGEmBus status pill (`Installed (Idle)` / `Bridge Active · Slot N` / `Not Installed`).
  - Fixed physical `sourceSlot` resolution in `buildCorrectionProfile()`, prevented W3C Gamepad slot collisions for the virtual bridge slot, persisted calibration/remap profiles in `localStorage` (`cw_gp_calibration_v1`) synced with active bridge state and `Reset Sliders`, and added an XInput vs. DirectInput registry calibration note for `VID_045E` Xbox controllers.
- **🔋 Battery & Power — KPI Card Crash Fix (`ui/modules-hub.js`)**:
  - Replaced undefined `kpiCard(...)` calls with `kpiChip(...)` in **Battery & Power** and **Sleep & Wake Drain Analysis** so telemetry KPIs render cleanly without `ReferenceError` failures.

---

## RustCoreWatch `v2.4.6`

- **🕸️ CoreWatch LAN Mesh — Timed Shutdown Stability, Fleet Update Crash Fix & Polling Polish (`ui/modules-hub.js`, `ui/modules-hub.css`)**:
  - Updated `renderLanMesh()` to refresh status pills, telemetry chips, and pending shutdown countdown rows **in place** during the 3-second background poll instead of tearing down peer cards, keeping **Timed Shutdown** number/clock inputs focused and preventing the Messenger peer dropdown from snapping shut (structural changes defer until editing finishes).
  - Added compact single-row Timed Shutdown input styling (`.mesh-timed-bar`, `.mesh-timed-input`) with `Enter` to schedule and `Escape` to close.
  - Fixed a `ReferenceError` (`appendMeshConsole`) that broke sequential **Push Update to All** fleet rollouts and empty-peer chat guards by routing through `logMeshEvent()` (with new `"warn"` styling).
  - Scoped LAN Mesh polling to pause when switching to other Homelab sub-tabs (Proxmox, TrueNAS, Home Assistant, OPNsense, Fleet) and added an in-flight overlap guard.
- **🛡️ Streamer Mode Privacy Hardening (`ui/streamer-privacy.js`, `ui/wifi-analyzer.js`, `ui/phone-link.js`, `ui/dashboard.js`, `ui/modules-hub.js`, `ui/index.html`, `ui/dashboard.css`)**:
  - Hardened boot-time host/domain/username capture, added local LAN domain (`*.home`/`*.local`/`*.lan`/`*.internal`) and phone number redaction, and added reversible `title` tooltip scrubbing.
  - Masked **Wi-Fi Analyzer** SSIDs/BSSIDs across the spectrum canvas, active card, table, and toasts; censored **LAN Mesh** chat and **Phone Link** SMS background notifications synchronously; and locked/re-hid `[data-toggle-secret]` fields whenever Streamer Mode is active.
- **📦 App Center — Multi-Manager Updates & Native Windows Update Inspector (`src/installed_apps.rs`, `src/update_center.rs`, `src/app_installer.rs`, `src/details.rs`, `ui/modules-hub.js`, `ui/index.html`)**:
  - Added unified **WinGet + Chocolatey + Scoop** update scanning and upgrades, fixed Scoop execution under Restricted PowerShell execution policies, fixed `#apps-select-all` to respect active filters, and added an unknown-version note plus 1-click PowerShell 7 upgrade action.
  - Replaced the external Windows Settings shortcut with a native read-only **Windows Update Inspector** (WUA COM pending updates, deduplicated Defender intelligence status, recent OS/driver history, pending reboot reasons, and on-demand `↻ Check Live`).
- **🔒 Dashboard — Secure Boot Indicator Fix (`ui/dashboard.js`)**:
  - Bound the `secureBoot` telemetry field to `#lblSecureBoot` in **System Identity** so active Secure Boot status displays accurately instead of `--`.
- **🖼️ Showcase & Documentation Refresh (`images/`, `README.md`, `docs/wiki/`)**:
  - Replaced outdated theme captures with fresh 16:9 widescreen screenshots (**Blossom Pulse**, **Cyberpunk Neon**, **Amber Forge**, **Emerald Matrix + Theme Studio**) and added 20 renamed module screenshots synced across GitHub, the Wiki, and **[rustcorewatch.com](https://rustcorewatch.com)**.

---

## RustCoreWatch `v2.4.5`

- **🧱 OPNsense 26.x Compatibility & Full Homelab CRUD (`src/opnsense.rs`, `ui/opnsense-manager.js`, `ui/index.html`, `ui/proxmox-manager.js`, `ui/truenas-manager.js`)**:
  - Updated OPNsense service listing to `POST /core/service/search` with grid payload + `GET` fallback, and DHCP lease lookup to fall through **Dnsmasq** → **Kea v4** → legacy **ISC DHCPv4**.
  - Surfaced inline `HTTP 403` ACL error messages directly in the Services & DHCP tables and updated the in-app **Setup Guide** with the required OPNsense 26.x API user privileges (`Status: Dashboard`, `Status: Services`, `Services: Wake on LAN`, `VPN: WireGuard`, and `Services: Dnsmasq DNS/DHCP` or `Services: DHCP: Kea(v4)`).
  - Added **Edit / Key** and **Remove** controls across **OPNsense**, **Proxmox VE**, and **TrueNAS** so stale or reset API credentials can be cleanly replaced without duplicate entries.
- **🕸️ CoreWatch LAN Mesh — Direct Update Push, Fleet Rollout & Timed Shutdown Clock Mode (`src/lan_mesh.rs`, `src/main.rs`, `build/RustCoreWatch.iss`, `ui/modules-hub.js`, `ui/dashboard.js`)**:
  - Added encrypted, SHA-256-verified `RustCoreWatch-Setup.exe` push over paired LAN Mesh (`POST /mesh/update-offer`, `Workspace`-gated) with a 5-second cancellable auto-close/install/relaunch countdown banner (`#meshUpdateBanner`) and sequential **Push Update to All** fleet rollout across eligible online peers.
  - Added a specific clock-time selector alongside minutes in **Timed Shutdown** (`src/lan_mesh.rs`, `ui/modules-hub.js`).
- **🪟 Windows System — Native Reversible OS Preferences (`ui/index.html`, `ui/modules-extra.js`)**:
  - Added a dedicated **Windows System** module under **System** with build-aware privacy, account lockout safety, Explorer/taskbar UX, and power tweaks, automatic Before/After rollback snapshots, and JSON preset Export/Import.
- **🎮 Gaming Library — Multi-Store Separation (`src/game_stores.rs`, `ui/game-stores.js`, `ui/game-stores.css`)**:
  - Expanded into **Gaming Library** with separate per-provider sections (**Steam**, **Epic Games**, **GOG**, **EA**, **Ubisoft**), dynamic multi-library + custom directory detection, and 1-click **Open `<Launcher>`** buttons while preserving the native **Steam Profile** implementation untouched.
- **🎥 Creator Studio — Native Webcam & Camera Control (`src/camera_control.rs`, `ui/creator-studio.js`, `ui/creator-studio.css`)**:
  - Added native camera picture, exposure, zoom, focus, and white-balance controls inside **Creator Studio** with automatic static/disabled states when a webcam property is unsupported by hardware.
- **🔋 Sleep & Battery Drain Analyzer + Peripheral Recovery (`src/battery.rs`, `src/peripheral_recovery.rs`, `ui/modules-hub.js`)**:
  - Added native Rust Event Log / `powercfg` standby drain and wake-source analysis in **Battery & Power**, plus native Win32 **Printer Queue / Spooler** and **Audio / Bluetooth Sink Recovery** controls in **Devices & Drivers**.
- **📱 Phone Link Phase 2 & Exit Reliability (`src/phone_link.rs`, `src/main.rs`, `ui/phone-link.js`, `ui/dashboard.js`)**:
  - Added SMS, notification mirroring, and clipboard sync, hard timeouts on ADB subprocesses to prevent exit hangs, and a 4-second safe-exit watchdog with fallback window close on `#exit`.
- **🎨 UI, Navigation, Palette, Thermal & Updater Polish**:
  - Added sidebar display selector (**Categories A–Z / Alphabetical / Most Used**) with a highlighted **Pinned / Favorites** divider; streamlined Network sidebar navigation with a dedicated **Hosts File** entry; unified green/red binary status pills and System ID privilege badges (Green = Administrator, Purple = Standard User); aligned Command Palette rows and category tags; mirrored all toast notifications to the **Log Profile Console**; added Show/Hide toggles on API token inputs; added percentage & ETA progress tracking to the **Interactive Custom Installer Builder**; fixed **Thermal Lab** fan RPM accuracy and **Night Light** toggling; and fixed the in-app auto-updater URL allowlist for the canonical `RustCoreWatch-Host-Engine` repository.
- **🌐 Official Website, Licensing & WinGet `1.28.0` Compliance**:
  - Launched **[https://rustcorewatch.com](https://rustcorewatch.com)** with auto-synced GitHub Releases, SHA-256 verification, and Interactive Builder commands.
  - Added root MIT `LICENSE`, refreshed `PRIVACY.md`, and upgraded WinGet manifests to schema `1.28.0`.

---

## RustCoreWatch `v2.4.0-beta.7`

- **⌨️ Input & HID Lab — Full Keyboard Hotkey Lock (`src/input_lab.rs`, `src/window_menu.rs`, `src/game_blackbox.rs`, `src/webview_mem.rs`, `src/main.rs`, `ui/input-lab.js`, `ui/dashboard.js`, `ui/index.html`)**:
  - Deactivates app, WebView2 browser accelerator (`ICoreWebView2Settings3::put_AreBrowserAcceleratorKeysEnabled`), and Win32 keyboard hotkeys (`RIDEV_NOHOTKEYS`, `WM_SYSCOMMAND`/`SC_KEYMENU`, Blackbox `Ctrl+Shift+F9`, and capture-phase JS `keydown`/`keyup`/`keypress` + keyboard-only `contextmenu`) while **Key Lock** is enabled on the **Keyboard (ANSI)** tab.
  - All mouse controls (clicking, right-click context menus, titlebar/system menu clicks, scroll, and DPI/trail testing) remain 100% active. Adds auto-blur on layout/toggle controls and the **Raw Input · Hotkeys Locked** badge.
- **📦 App Center — Bulk Uninstall, Leftover Scanner, Bundles, Orphaned Apps & Chocolatey Dedup (`src/installed_apps.rs`, `src/app_installer.rs`, `ui/modules-hub.js`, `ui/modules-extra.js`)**:
  - Added multi-select sequential **Bulk Uninstall**, post-uninstall **Leftover Folder Scanner** (`AppData`, `ProgramData`, and `Program Files` → Windows Recycle Bin), **👻 Orphaned** uninstall entry detection & cleanup, and **Package Bundle (`.json`)** Export/Import.
  - Deduplicated Chocolatey companion/internal packages (`.install`, `.portable`, `.commandline`, `.app`, `.installer`, `-client`, `.extension`) and merged Chocolatey entries into matching Windows Registry rows (preserving publisher, size, install path, and launch target, while keeping exact `choco_package` IDs for uninstall & export).
  - Updated the smart installer to prefer **WinGet → Chocolatey → Scoop** deterministically instead of comparing raw version strings (preventing Chocolatey revision-padded versions from overriding WinGet).
- **📊 Pro Processes Workbench (`src/tasks.rs`, `ui/tasks.js`, `ui/tasks.css`, `ui/index.html`)**:
  - Added a collapsible live **CPU / GPU / RAM** telemetry graph + per-core/CCD utilization bars, **`All Processes` / `Active Processes`** filter tabs, real process icons, **Priority / Affinity / I/O Priority / Threads / Status** columns, right-click persistent rules (respecting **Anti-Cheat Safe Mode**), and a live bottom summary bar.
- **💿 Disk Partitioner Pro Upgrades (`src/disk_partitioner.rs`, `ui/disk-partitioner.js`, `ui/index.html`)**:
  - Added **Pending Operations Queue & Visual Preview** (*Shrink*, *Create*, *Format*, *Set Letter* + Undo/Discard/Apply All), **Interactive Resize Slider & 1-Click Split Partition Wizard**, lossless **MBR → GPT (`mbr2gpt`)** pre-flight & converter, **Partition Table `.json` Backup**, **Volume Health (`Repair-Volume`)** & 4K SSD alignment indicator + Disk Map jump, **🔒 BitLocker** awareness, **Virtual Disk (`.vhdx`)** Create/Mount/Detach, and resizable/maximizable modal UX.
- **🕸️ CoreWatch LAN Mesh — Pending Shutdown Banner & Cancellation (`src/lan_mesh.rs`, `src/opnsense.rs`, `src/main.rs`, `ui/dashboard.js`, `ui/modules-hub.js`)**:
  - Added a live countdown banner on the target PC when a remote or timed shutdown is pending with 1-click **Cancel Shutdown**, fixed countdown formatting, and refined OPNsense integration.
- **⚡ Dashboard — Ultimate Performance Power Plan & Logged-In Users (`src/dashboard_actions.rs`, `src/details.rs`, `ui/dashboard.js`, `ui/dashboard-preferences.js`)**:
  - Added duplicate-free Windows **Ultimate Performance** power plan detection/provisioning and **Logged-In Users** tracking in **System Identity**.
- **🛠️ Custom Installer Builder & CI Polish (`build/Build-CustomInstaller.ps1`, `src/telemetry_hub.rs`, `docs/wiki/Building-and-Verification.md`)**:
  - Updated Inno Setup 6.7+ version checks, automatic light/dark wizard artwork generation, Unicode status indicators, refreshed Builder screenshot/docs, and cleared the `telemetry_hub.rs` Clippy lint.

---

## RustCoreWatch `v2.4.0-beta.6`

- **🕸️ CoreWatch LAN Mesh Remote Shutdown & Timed Shutdown (`src/lan_mesh.rs`, `src/main.rs`, `ui/modules-hub.js`)**:
  - Added **⏻ Shutdown** (immediate 5s graceful Windows shutdown) and **⏱️ Timed Shutdown** (specify a delay of `1–1440` minutes) directly on paired LAN Mesh peer cards.
  - Enforces the peer's **Workspace** permission (`allow_workspace` / `403 Forbidden`), logs every request and denial in the **LAN Mesh Audit Log**, and raises an alert on the target PC.
- **📸 Snapshots & Diff — Auto-Snapshot Schedule & Timeline Layout (`src/snapshots.rs`, `ui/index.html`, `ui/modules-hub.css`)**:
  - Added a persisted **⏱️ Auto-Snapshot** schedule right inside **Snapshots & Diff** (*Every 6h / 12h / Daily / Every 3 days / Weekly*, retention of *5 / 10 / 20 / 30* auto-snapshots without touching manual snapshots).
  - Removed per-card and nested scrollbars from the **System Change Timeline** so all cards expand naturally with wrapped correlation badges and only the main window scrolls.
- **🕹️ Input & HID Lab — Controller Recognition & Live PlayStation Battery (`src/input_lab.rs`, `src/gamepad.rs`, `ui/gamepad-lab.js`)**:
  - Fixed a `ReferenceError` in `buildUnifiedControllers()` that prevented PlayStation / Raw HID controllers from appearing.
  - Added live **DualShock 4** (including Bluetooth `HidD_GetFeature` `0x02` extended report activation) and **DualSense / DualSense Edge** battery percentage + charging state parsing.
- **📡 Bluetooth Devices — Live Battery Refresh on All Cards (`src/battery.rs`, `src/gamepad.rs`, `ui/gamepad-lab.js`)**:
  - Added `bluetooth_peripherals_fresh()` so **↻ Refresh** always reads live Windows PnP battery levels, expanded PnP matching to `HID\{00001124...` / `HID\BTHLE...`, added 30s auto-refresh while the tab is open, and ensured every Bluetooth device card displays a battery status row.
- **📚 Beginner-Friendly Build & Custom Installer Documentation (`README.md`, `docs/wiki/Building-and-Verification.md`)**:
  - Added step-by-step first-time setup instructions (`winget` prerequisites, `Launch-CustomBuilder.cmd` walkthrough, troubleshooting) and clarified `Build-Beta.ps1` with and without `-SkipInstaller`.

---

## RustCoreWatch `v2.4.0-beta.5`

- **🛠️ Interactive Custom Installer Builder (`build\Launch-CustomBuilder.cmd`)**:
  - Added a self-contained dark WPF GUI (`build\Build-CustomInstaller.ps1`) to pick and choose from all 33 catalog modules, apply 1-click role presets, import/export **`RCW1-` Stack Codes**, choose **Baked (Selected Only)** vs. **Custom Preset (All Optional)** mode, toggle companion tools (`corewatch-agent.exe`, Sensor Helper, PawnIO) and default Administrator launch, and stream live `cargo` + `ISCC.exe` build logs directly in the builder window (no second console window, always builds fresh binaries).
- **🧱 OPNsense Router Workspace & WireGuard VPN Support (`src/opnsense.rs`, `ui/opnsense-manager.js`)**:
  - Added a dedicated **🧱 OPNsense** Homelab subtab with DPAPI-encrypted `key:secret` API authentication, **Wake-on-LAN** host management & custom MAC wake, **WireGuard** instance/peer handshake status, **DHCP / Kea lease** browser with 1-click **⚡ Wake**, **Service Control** (start/stop/restart), and **Firmware Check**.
  - Added `100.64.0.0/10` (Tailscale/CGNAT VPN) subnet support and `WakeViaRelay` to **CoreWatch LAN Mesh** (`src/lan_mesh.rs`).
- **🟠 Proxmox VE Host Power & Wake-on-LAN (`src/homelab.rs`, `src/proxmox.rs`, `ui/proxmox-manager.js`)**:
  - Added **`⚡ Wake`**, **`↻ Restart`**, and **`⏻ Shutdown`** to the Proxmox VE toolbar and Host Nodes cards, plus **`⚡ Wake`** on Fleet & Nodes Proxmox cards.
  - Added automatic LAN ARP MAC learning when probing online hosts, right-click MAC editing, dual-path Wake-on-LAN (local UDP magic packet + automatic OPNsense WoL relay over WireGuard), and Proxmox cluster node wake (`POST /nodes/{node}/wakeonlan`).
- **🧠 Always-On Standard Memory Optimization (`src/main.rs`, `src/webview_mem.rs`, `src/app_icons.rs`)**:
  - Replaced the restart-required Low-Memory Mode toggle by baking zero-downside optimizations directly into Standard mode (`--process-per-site`, V8 `--optimize-for-size`, tighter icon cache, automatic `SetMemoryUsageTargetLevel(LOW)` on window blur/tray + `trim_working_set()`, and always-on inactive-tab DOM eviction) while keeping GPU compositing enabled for smooth charts and blur (`--disable-gpu` kept as a CLI troubleshooting flag).
- **🛡️ Startup Hardware Stability, Contextual Bluetooth Battery & Dashboard Card UX**:
  - Added Ring-0 PCI/SMBus startup lockup protections (`src/hw_sensors.rs`, `src/rgb_smbus.rs`, `src/rgb_studio.rs`).
  - Moved Bluetooth peripheral battery levels into **Input & HID Lab** and **Bluetooth Devices** and streamlined **Battery & Power** (`src/battery.rs`, `src/gamepad.rs`).
  - Added right-click reverse sizing on Dashboard card resize buttons and matched button dimensions (`18px × 18px`) to collapse/expand (`ui/dashboard-layout.js`, `ui/style.css`, `ui/dashboard.css`).

---

## RustCoreWatch `v2.4.0-beta.4`

- **🕸️ CoreWatch LAN Mesh & RustDesk Integration**:
  - Broadcasts local RustDesk ID & Direct IP status over encrypted peer telemetry (`PeerTelemetrySnapshot`), adds **RustDesk Direct IP** (`TCP 21118`) toggle + **🔄 Refresh RustDesk** session-rotated local password (`rustdesk.exe --password`), sets RustDesk ID as the primary connection target, and fixes multi-MB Quick-Drop file transfers on Windows (`set_nonblocking(false)` + 15s transfer timeout).
- **🎥 Lock-Free Global Streamer Mode (`ui/streamer-privacy.js`)**:
  - Removed full-page `🔒` tab locks; sensitive paths, IPs, MAC/BSSIDs, emails, webhooks, Steam64 IDs, hostnames, and RustDesk IDs are now redacted live and reversibly across all modules and the console.
- **🧩 7 Standalone In-App Upgrades**:
  - Native XML Battery Report & `powercfg` timeout controls, in-app Win11 Dynamic Lighting toggle, native CoreWatch routing in Input & HID Lab, `pnputil` device Restart/Enable/Disable, Defender Exclusions & Threats in Security & Repair, in-app Phone Link screenshot lightbox, and in-app `.wslconfig` editor.
- **📄 Unique Report Filenames & Settings `Reports` Tab**:
  - Per-report default filenames and quick-export controls in **Settings → 📄 Reports** (`ultimadiagx`, `snapshots`, `battery`, `security_audit`, `diagnostic_brief`).
- **🖥️ UX, Laptop Mode, Gamepad & App Center Upgrades**:
  - Sidebar right-click layout controls (Density & Width), File Organizer **📂** Open-in-Explorer buttons, drag-and-drop Dashboard card reordering, auto-detected Laptop Mode, AntiMicroX gamepad-to-KB/M support, RGB Theme Sync unlock fix, and multi-manager (`WinGet` / `Choco` / `Scoop`) App Center version/uninstall fixes.

---

## RustCoreWatch `v2.4.0-beta.3`

- **📋 Jira Manager Overhaul**:
  - Added quick **JQL presets** (`My Open`, `In Progress`, `Recently Updated (7d)`, `High Priority`), a rich **Issue Detail Inspector**, **Subtask creation** (`CreateSubtask`), **Attachment upload & viewer** (`UploadAttachment`, `OpenAttachment`), **Assign to Me** (`AssignToMe`), linked issues, comment composer, and Activity / History tabs.
- **📡 Per-App Live Network Traffic Monitor & Firewall Blocker**:
  - Added `src/net_traffic.rs` with live per-application Rx/Tx bandwidth tracking (ETW + TCP/UDP fallback), remote endpoint inspection with optional reverse DNS, per-process **Watch** live event stream, 1-click **Windows Firewall Block / Unblock** (protecting critical OS & anti-cheat executables), and redacted report export.
- **📦 App Center Batch Upgrade Progress & GPU Driver Fix**:
  - Added real-time per-package progress streaming during batch WinGet upgrades (`execute_with_progress`), cleaner ANSI/spinner log parsing, and improved GPU driver update checks & backend availability handling.
- **✍️ WriteWatch Per-Process Deep Watch & Sharing Center Permissions**:
  - Added focused per-process **Watch** (`WatchPid`) with live write/read throughput sparklines, per-process file-write event logs, and refined layout styling.
  - Added **Sharing Center** SMB permission inspection and editing (`SharePermission`, `SetPermissions`) with principal validation.
- **🔔 Expanded Smart Alerts & Watchdog (26 Trigger Metrics + 1-Click Presets)**:
  - Expanded from 6 to **26 watchdog metrics** across 6 categories: **WriteWatch** disk write rate (system or per-process) & projected SSD GB/day burn, **System & Per-App Network Traffic** (Mbps Rx/Tx), **App / Process Running & Stopped** (Anti-Cheat-safe read-only process name enumeration), **Windows System Uptime** reboot reminders, **GPU Power Draw & VRAM %**, **Fan / AIO Pump RPM Floor**, **NVMe / Storage Temp**, **Per-Drive Free Space** targeting (e.g. `D:`), **Laptop & Wireless Controller Battery %**, **Windows Pending Reboot**, **UltimaDiagX Error Count**, **Anti-Cheat Safe Mode Active**, **Native TCP Ping Latency**, and **Homelab / Proxmox Node Offline**.
  - Added `AlertsEngine::active_metric_needs()` so on-demand probes only run when an armed rule uses them (preserving **Strict Zero-Idle**), plus 8 **1-click Quick Presets** and a context-aware Target input in the Watchdog UI.
- **🧩 In-App Module Hub, Unified Setup Wizard & Plugin Cleanup**:
  - Replaced duplicate Settings tab toggles with a unified **Module Hub** (`🧩` in the header) featuring hardware-aware **`★ Recommended`** badges, clickable **Module Detail Popups**, **Safe Ephemeral Quick Run**, **1-Click Role Bundles**, **Hide / Show / Uninstall**, and **Shareable Stack Codes (`RCW1-...`)** — integrated directly into **Setup Wizard Step 4**, alongside a streamlined Plugin Manager with plugin uninstall support.
- **🐙 GitHub Manager Per-Project Custom Build Buttons**:
  - Configure a custom build script (`.ps1`, `.bat`, `.cmd`, `.py`), project manifest (`Cargo.toml`, `package.json`, `.sln`/`.csproj`, `Makefile`, `CMakeLists.txt`), or custom compiler/executable per repository with **`📂 Browse…`**, extra arguments, and custom button labels. Clicking **`🔨 Build`** launches visibly in Windows Terminal / PowerShell / CMD at that repository's root.
- **🌐 Proxmox VE Homelab Monitoring & VM/LXC Control**:
  - Added native `proxmox` (port `8006`) HTTPS monitoring with DPAPI-encrypted `PVEAPIToken`, `/api2/json/cluster/resources` node/VM/LXC table, and 1-click **Start / Shutdown / Reboot / Stop** guest controls.
- **📅 Header Clock Calendar & Clickable UltimaDiagX Timeline**:
  - *Left-click* the header clock for an interactive **Calendar** popover (*right-click* toggles 12h/24h); click any bar in the **UltimaDiagX** 24-bucket histogram to filter and inspect events in that time window.
- **⚡ TelemetryHub, Zero-Idle Thermal Supervisor & Smoke-Test Fix**:
  - Added single shared telemetry producer (`TelemetryHub`), converted `ThermalEngine` to a strict zero-idle `Condvar` supervisor, and fixed the intermittent Disk Partitioner scan race during `--smoke-test`.
- **📚 Security, Privacy & Official Wiki**:
  - Expanded `SECURITY.md` with Anti-Cheat guardrails, added `PRIVACY.md` local-first privacy policy, refreshed `README.md` with the Blossom Pulse cover + theme gallery, and synced the live GitHub Wiki.

---

## RustCoreWatch `v2.4.0-beta.2`

- **🛡️ Strict Anti-Cheat Safe Mode & Guardrails**:
  - Automatic detection of **Riot Vanguard**, **Easy Anti-Cheat**, **BattlEye**, **EA Javelin**, **FACEIT**, and **ACE** with a live **`🛡️ AC Safe`** header badge: auto-pauses `RIDEV_INPUTSINK` Raw Input, disconnects `ViGEmBus`, skips `OpenProcess(PROCESS_SET_INFORMATION)` on game PIDs in Game Profiles, protects anti-cheat processes/services in Tasks & WriteWatch, removes legacy `LibreHardwareMonitor` (`WinRing0`) from default installer presets, and runs `build/Test-AntiCheatAudit.ps1` on every build.
- **📱 Phone Link Phase 1 (Android Hub via ADB + `scrcpy`)**:
  - Live Android device telemetry (battery %, temperature, charging state, Android version, storage usage, Wi-Fi IP), 1-click **Screen Mirroring (`scrcpy`)** with FPS/Stay-Awake/Screen-Off options, Wireless ADB Pair & Connect, 1-click screenshots, file push to `/sdcard/Download/`, and media/navigation remote controls, plus 1-click portable HTTPS ZIP installation for `ADB` and `scrcpy` (works in both Standard User and Admin mode).
- **🎲 Steam Profile & Library + Game Roulette**:
  - Zero-config local Steam VDF/ACF detection + optional DPAPI-encrypted Steam Web API key for full owned-vs-installed library tracking, playtime/backlog metrics, 1-click **Install (`steam://install/`)** & **Play**, and an interactive **Game Roulette**.
- **🎮 PlayStation (PS1–PS5) & Multi-Controller Upgrade**:
  - Native Win32 Raw Input HID decoding for PS4 DualShock 4 (USB & Bluetooth, including **Touchpad**) and PS5 DualSense (**Touchpad & Mic Mute**), dynamic per-generation SVG layouts (PS1–PS5, Xbox, Switch), fused 60 FPS Xbox W3C + XInput, and a **Player 1–4 Roster** with **Make P1** priority.
- **📡 Bluetooth Devices Overhaul**:
  - Renamed from *Gaming Devices* to **Bluetooth Devices**, fixed multi-radio & WinRT Classic/BLE Connect/Disconnect handshakes, and added in-app **Scan Nearby to Pair**.
- **📦 App Center → Install Center & Activity Log**:
  - Combined Package Managers + Curated Catalog into **Install Center**, made red `OFF` manager pills click-installable, added **Uninstall** buttons to installed Curated Catalog cards, and added a shared **Activity Log Drawer**.
- **🖥️ Display Adapter Driver Update Check**:
  - Added 1-click **`↻ Check`** and **`⬇ Install`** controls next to the GPU driver version (converting NVIDIA WDDM strings like `32.0.16.2147` → `621.47` and querying official WHQL releases).
- **🤖 Automated GitHub Actions Release Pipeline**:
  - Added `.github/workflows/release.yml` (Node 24–native actions) to run `Test-AntiCheatAudit.ps1`, Clippy, unit tests, JS syntax checks, `Build-Beta.ps1`, and `Test-DefenderAudit.ps1` and publish `Setup.exe`, `Portable.zip`, and `SHA256SUMS.txt` directly from public source.

---

## RustCoreWatch `v2.4.0-beta.1`

- **🛡️ Full 3-Tier Hardware, Data, OS & Wear Safety Hardening**:
  - Locked minimum cooling safety floors (**AIO Pump ≥ 35%**, **CPU Fan ≥ 20%**, **GPU Fan ≥ 30%**), emergency thermal failsafe override (`≥ 90°C CPU / ≥ 86°C GPU / ≥ 50°C Coolant`), laptop SuperIO guards, SMBus/PCI mutex coordination, and 3-second max XInput rumble auto-stop.
  - Protected core Windows services, typed `FORMAT` / `DELETE` tokens in Disk Partitioner, Backup & Sync `/MIR` guards, File Organizer atomic staging, and `KillOnCloseJob` sandboxing for Plugins & SDK.
  - ATA `CHECK POWER MODE` (`0xE5`) to avoid waking spun-down HDDs, ≤ 14 Hz SMBus/NVAPI Rainbow pacing, Micro-HUD `KillTimer` suspension, and 72-hour automatic solved-issue purging in UltimaDiagX.
- **📚 34-Page Official Documentation Wiki**: Added module-by-module guides under `docs/wiki/`.

---

## RustCoreWatch `v2.3.0-beta.9`

- **⛶ Borderless Full Screen (`F11`), Adaptive Header & Per-Card Typography**: Progressive `ResizeObserver` header density, per-card font sizing/style, and live pop-out sync.
- **🟢🟡🔴 3-State Live Telemetry Control & `PRIVACY.md`**: Cycle `Live` → `Paused` → `Off` directly from the header pill.
- **🩺 UltimaDiagX Crash Brief & Context Menus**: Plain-English `"Why did my PC restart?"` verdict card, atomic Mark Solved/Restore, and redacted Markdown exports.
- **🖥️ Modular Micro-HUD & Anti-Cheat-Safe ETW FPS Counter**: 9 reorderable tiles, 3 layout styles, and zero-injection ETW DXGI FPS + 1% Lows.
- **🧠 Low-Memory Mode & Lazy Frontend**: 53–69% lower private RAM and ~7 MB host working set in tray.

---

## RustCoreWatch `v2.2`

- **🛠️ ViGEmBus 250 Hz Virtual Controller Bridge & DirectInput Calibration**
- **🌈 Standalone Native RGB Lighting Studio** (Win32 USB HID, NVAPI I2C, PawnIO SMBus, Windows 11 Dynamic Lighting)
- **🌡️ Thermal & Cooling Lab** (Ryzen SMN, Intel MSR/RAPL, NVML, AIO USB HID, SuperIO PWM & bearing health diagnostics)
- **⚡ Native Rust `.rs` Plugin SDK & SHA-256 Verified Auto-Updater**
