# 🛡️ Anti-Cheat Safety & Guardrails

RustCoreWatch is engineered from the ground up to run safely alongside kernel and user-mode anti-cheat systems — including **Riot Vanguard (`vgk.sys` / `vgc.exe`)**, **Easy Anti-Cheat (EAC / EOS)**, **BattlEye (`BEDaisy` / `BEService`)**, **EA Javelin Anti-Cheat**, **FACEIT Anti-Cheat**, **Anti-Cheat Expert (ACE)**, and **Call of Duty RICOCHET**.

---

## 1. Zero-Injection Architecture

RustCoreWatch **never** injects DLLs, hooks game rendering pipelines, or reads/writes game process memory:

| Technique | Used by Overlays/Tweakers | RustCoreWatch Approach |
| --- | --- | --- |
| **In-Game Overlay / FPS** | `Present()` / DXGI DLL injection | **Zero-injection ETW** (`Microsoft-Windows-DXGI`) + DWM fallback in a separate always-on-top Win32 window |
| **Game Memory & Handles** | `ReadProcessMemory`, `WriteProcessMemory`, `CreateRemoteThread`, `SeDebugPrivilege` | **Never used.** Verified at build time by [`Test-AntiCheatAudit.ps1`](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/blob/main/build/Test-AntiCheatAudit.ps1) |
| **Input & Macro Hooks** | `SetWindowsHookEx`, `SendInput` | **Never used.** Gamepad & HID Lab reads standard Win32 Raw Input / XInput passively |
| **Hardware Sensors** | Legacy `WinRing0` (blocked by Vanguard/EAC/Defender) | Signed **[PawnIO](https://pawnio.eu/)** kernel driver (`AMDFamily17.bin` / `IntelMSR.bin` / `LpcIO.bin`) |

---

## 2. Automatic Strict Anti-Cheat Safe Mode

When you run CoreWatch alongside an active anti-cheat (`vgc.exe`, `vgtray.exe`, `easyanticheat.exe`, `easyanticheat_eos.exe`, `beservice.exe`, `eaanticheat.gameservice.exe`, `faceitservice.exe`, `ace-service64.exe`, `sguard64.exe`), **Strict Anti-Cheat Safe Mode** engages automatically and displays a live **`🛡️ AC Safe`** badge in the top bar:

- **Global Raw Input Auto-Paused:** Input & HID Lab (`RIDEV_INPUTSINK`) is automatically stopped and blocked from starting while an anti-cheat is active.
- **ViGEmBus Auto-Disconnected:** Any active virtual Xbox 360 controller bridge is automatically stopped and blocked until the anti-cheat exits.
- **Game Profiles Safe Mode:** CoreWatch skips `OpenProcess(PROCESS_SET_INFORMATION)` priority and CPU affinity writes on the protected game PID and logs an **`Anti-Cheat Safe Mode`** receipt (`Protected`).
- **What still applies safely:** Windows Power Plan switching, Thermal & Cooling Lab fan/AIO curves, Night Light pause, RGB presets, and background EcoQoS (with anti-cheat executables excluded from throttling).

---

## 3. Protected Anti-Cheat Processes & Services

To prevent accidental disconnects or anti-cheat kicks mid-match:

- **Tasks & Ports (`src/tasks.rs`)** and **WriteWatch (`src/write_watch.rs`)** refuse to terminate, suspend, or throttle protected anti-cheat executables (`vgc`, `vgtray`, `easyanticheat`, `easyanticheat_eos`, `beservice`, `eaanticheat.gameservice`, `faceitclient`, `faceitservice`, `ace-service64`, `sguard64`, `ricochet`).
- **Windows Services Health Inspector (`src/tasks.rs`)** marks anti-cheat services (`vgc`, `vgk`, `easyanticheat`, `easyanticheat_eos`, `beservice`, `bedaisy`, `eaanticheatservice`, `faceit`, `faceitservice`, `ace-game`, `ace-base`) as protected so they cannot be accidentally stopped or disabled.

---

## 4. Optional Drivers & Competitive Play Guidance

- **Hardware Sensors (`PawnIO` vs. Legacy `LibreHardwareMonitor`)**:
  - Prefer the signed **PawnIO** driver during installation.
  - Skip the optional legacy **Hardware Sensor Helper** (`LibreHardwareMonitorLib.dll`) if you regularly play **Riot Vanguard** or **Easy Anti-Cheat** titles, as legacy `WinRing0`-based helpers are commonly blocked by anti-cheat drivers and Windows Defender.
- **Virtual Controller Bridge (`ViGEmBus`)**:
  - **ViGEmBus** is optional and disabled by default. Only enable the virtual controller bridge in the **Input & HID Lab** when fixing stick drift or weak triggers in single-player or non-anti-cheat games; turn the bridge off before launching competitive anti-cheat titles.

---

## 5. Automated Build-Time Static Audit

Every release and beta build executed via `.\build\Build-Beta.ps1` automatically runs **`build/Test-AntiCheatAudit.ps1`**, which:

1. Strips comments from all `src/*.rs` files and fails the build if any forbidden symbol appears (`WriteProcessMemory`, `ReadProcessMemory`, `CreateRemoteThread`, `VirtualAllocEx`, `SetWindowsHookEx`, `SendInput`, `SeDebugPrivilege`, `PROCESS_ALL_ACCESS`, `PROCESS_VM_WRITE`, `WinRing0`).
2. Verifies that runtime anti-cheat denylists and **Anti-Cheat Safe Mode** remain intact across `src/tasks.rs`, `src/write_watch.rs`, and `src/game_profiles.rs`.
