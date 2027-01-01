# ⚡ System Profiles & Modes *(Includes Automation Scenes)*

![System Profiles & Automation Scenes](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/system-profiles.png)

Menu location: **`🧰 System`** → **`⚡ System Profiles & Modes`** (or quick switcher via Header Mode Pill `🖥️ Normal`).

---

## 1. Unified Automation Scenes
Orchestrates 5 subsystems in a single click: **System Power Profile + Thermal Curve Preset + RGB Preset + Micro-HUD Visibility + Smart Alert Mute**.
- **Built-in Scenes**:
  - **Focus Workstation**: Normal power, Balanced cooling, Theme-Sync RGB, HUD off, Alerts on.
  - **Gaming Overdrive**: Gaming High/Ultimate power, Performance fan curves, Gaming Crimson RGB, HUD on, Alerts muted *(auto-triggers on game executables when enabled)*.
  - **Silent Night / Stealth**: Night power, Silent fan curves, Blackout RGB off, HUD off, Alerts muted.
  - **Max Cooling & Benchmark**: Gaming max power, 100% cooling preset, CPU Thermal gradient RGB, HUD on, Alerts on *(auto-triggers on benchmark apps when enabled)*.
- **Custom Automation Scenes**: Create your own scene combinations with optional `.exe` process auto-triggers and automatic baseline restoration when the app closes.

> [!NOTE]
> **Per-Game Profiles Anti-Cheat Safe Mode:** When an active anti-cheat (`Riot Vanguard`, `Easy Anti-Cheat`, `BattlEye`, `EA Javelin`, `FACEIT`, `ACE`) is detected during **Game Profiles** activation, CoreWatch automatically skips `OpenProcess(PROCESS_SET_INFORMATION)` priority/affinity writes on the game PID and logs a `Protected` receipt, while still applying safe OS power plans, cooling curves, RGB presets, and non-anti-cheat background EcoQoS. See **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**.

## 2. Standalone System Profiles
- **Presets**: `Normal`, `Work / Focus`, `Gaming`, `Streaming / Present`, `Night` (plus custom modes).
- Controls Windows **Power Plan** (Balanced / High Performance / Ultimate Performance / Power Saver), **Do Not Disturb (Focus Assist)**, **Keep Screen Awake** (`SetThreadExecutionState`), and **Windows Night Light**.
