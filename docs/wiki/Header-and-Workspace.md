# Header Controls, Workspace Customization & Tools

<!-- SCREENSHOT: header-controls.png -->
*![Header Controls Screenshot Placeholder](assets/header-controls.png)*

The adaptive command header adapts cleanly across narrow, standard, 1080p maximized, and borderless fullscreen windows while keeping every workspace control within reach.

---

## 1. Left Utility Strip
- **Brand Icon (`CoreWatch`)**: Click to open the project repository (`CoreWatch-Host-Engine`).
- **Version Badge (`v2.4.0-beta.4`)**: Click to immediately check for newer RustCoreWatch releases (see **🧰 System → [📦 App Center](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/App-Center)** for full application & package updates).
- **`⌘ Ctrl+K` Command Palette**: Fuzzy-search any module tab, action, preset, settings panel, or diagnostic tool.
- **`🔓` Window Lock Mode**: Cycles `Unlocked → Position Locked → Position & Size Locked` so you never accidentally drag or resize your monitoring window.
- **`📌` Always on Top**: Pins RustCoreWatch above other windows (also saved in Layout Profiles).

---

## 2. Center Clock & Right Status Strip
- **Local System Time Clock**: *Left-click* to open the floating **Calendar** popover (month navigation + Today jump); *Right-click* to toggle **12-hour vs 24-hour** format.
- **`Live telemetry` Pill**:
  - *Left-click*: Cycles telemetry mode (`Live → Paused → Off`).
  - *Right-click*: Pick a polling cadence (`Real-time / Fast`, `Balanced`, `Low Footprint`) directly.
- **`🛡️ AC Safe` (Anti-Cheat Safe Mode Badge)**: Appears automatically when **Riot Vanguard**, **Easy Anti-Cheat**, **BattlEye**, **EA Javelin**, **FACEIT**, or **ACE** is active — confirming that global Raw Input, `ViGEmBus`, and Game Profiles handle tuning are paused (see **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**).
- **`🔗 Peer` (LAN Mesh Active Indicator)**: Appears when **CoreWatch LAN Mesh** peers are active or exchanging authorized workspace actions.
- **`🔔` Smart Alerts Bell**: Shows active badge count and opens **Ops & Guard → Smart Alerts**.
- **`🧩` Module Hub**: Opens the unified in-app **[Modules Hub](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Modules-Hub)** to install, Quick Run, hide/show, or uninstall optional modules, browse hardware-aware `★ Recommended` badges, and import/export **Stack Codes (`RCW1-...`)**.
- **Mode Pill (`🖥️ Normal`)**: Switch **System Profiles** (`Normal`, `Work / Focus`, `Gaming`, `Streaming / Present`, `Night`) or **Automation Scenes** right from the header.
- **`🖥️ HUD` (Transparent Micro-HUD)**:
  - *Left-click*: Toggle the native Win32 always-on-top Micro-HUD (`FPS`, `CPU`, `GPU`, `RAM`, `NET`). FPS uses zero-injection Win32 ETW (`Microsoft-Windows-DXGI`) + DWM fallback so it never hooks game rendering pipelines.
  - *Right-click*: Configure Horizontal / Vertical / Compact layout, Opacity (`45%–100%`), Scale, Position, Click-Through, and tracked metrics.
- **`🎥 Streamer` (Streamer Mode)**: Masks hostnames, local/public IPs, MAC addresses, SSIDs, SSH usernames/hosts, and Homelab addresses across the UI while streaming or recording.
- **`↻ Refresh`**: Immediately triggers a full telemetry refresh cycle.
- **`⚙️ Settings` (`Ctrl+,`)**: General behavior (Start with Windows, Minimize to Tray, Always Run as Admin, Low-Memory Mode, Hardware/Telemetry cadence, Directories, Disabled/Uninstalled modules).
- **`⋯` More Menu**:
  - **Quick Controls overflow** (automatically hosts right-bar utilities on narrow viewports)
  - **`✏️ Dashboard Layout`**: Card order, visibility, `Wide`/`Quarter`/`Dock` toggles, `Aa` per-card typography, **Layout Profiles**, and presets (`Full`, `Hardware`, `Network`, `Compact`, `Quick Health`)
  - **`🎨 Theme & Appearance Studio`**: Palettes, custom hex accent/background pickers, Wallpaper image upload/blur/fade, Window Opacity (`50%–100%`), and Global Font Size
  - **`Support on Ko-fi`**
- **`−` / `□` / `⛶` / `⏻ EXIT`**: Minimize, Maximize/Restore, **`⛶` Full Screen (`F11` / `Esc`)**, and cleanly shut down CoreWatch & restore hardware Auto fan states.
