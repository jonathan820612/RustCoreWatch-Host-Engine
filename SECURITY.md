# Security Policy

## Supported Versions

| Edition / Branch | Status | Security & Anti-Cheat Updates |
| --- | --- | --- |
| **RustCoreWatch `v2.4.x` (`dev-beta` / `main`)** | Active Flagship | Full security patches, Defender audits, and Anti-Cheat Guardrails |
| **Legacy PowerShell (`v0.9.3` / `legacy-powershell/`)** | End-of-Life | Archived — no new features or security updates |

---

## Report a Vulnerability

Use [GitHub's private vulnerability reporting form](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/security/advisories/new). Include the RustCoreWatch version, Windows version, affected feature, expected impact, and steps to reproduce privately. Redact credentials, tokens, and personal data from logs and screenshots.

- **Anti-Cheat False Positives / Compatibility Issues:** If any anti-cheat blocks, warns, or flags RustCoreWatch, please open an issue or private advisory with the exact game title, anti-cheat name/error code, and RustCoreWatch version (`SHA-256` from the release).

---

## Verify a Download

- Compare your downloaded `RustCoreWatch-*-Setup.exe` or `RustCoreWatch-*-Portable.zip` against the `RustCoreWatch-*-SHA256SUMS.txt` file attached to each [GitHub Release](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases). See **[Building, Signing & Verification](docs/wiki/Building-and-Verification.md)** for PowerShell `Get-FileHash` verification commands.
- Release binaries are compiled directly from public source on GitHub Actions (`windows-latest`) via [Build & Publish Release](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/actions/workflows/release.yml) and checked on every commit by [Windows checks](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/actions/workflows/windows.yml).
- **Code Signing Notice:** Current `v2.4.x` releases are unsigned; Windows SmartScreen may show a publisher warning until Authenticode signing (e.g., via SignPath.io) is enabled. Always verify the SHA-256 checksum against the GitHub Release before running.
- For published security fixes, see [GitHub Security Advisories](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/security/advisories).

---

## Anti-Cheat Safety & Zero-Injection Guardrails

RustCoreWatch is engineered to run safely alongside **Riot Vanguard (`vgk.sys` / `vgc.exe`)**, **Easy Anti-Cheat (EAC / EOS)**, **BattlEye (`BEDaisy` / `BEService`)**, **EA Javelin Anti-Cheat**, **FACEIT Anti-Cheat**, **Anti-Cheat Expert (ACE)**, and **Call of Duty RICOCHET**.

1. **Zero-Injection & Zero-Hook Architecture (Build-Time Enforced)**
   - Every build runs [`build/Test-AntiCheatAudit.ps1`](build/Test-AntiCheatAudit.ps1), which scans `src/*.rs` (excluding comments) and fails the build if any high-risk symbol appears: `WriteProcessMemory`, `ReadProcessMemory`, `CreateRemoteThread`, `VirtualAllocEx`, `SetWindowsHookEx`, `SendInput`, `SeDebugPrivilege`, `PROCESS_ALL_ACCESS`, `PROCESS_VM_WRITE`, or `WinRing0`.
   - The always-on-top **Micro-HUD FPS counter** uses passive Win32 ETW (`Microsoft-Windows-DXGI`) with a DWM fallback — never DirectX/Vulkan/OpenGL `Present()` DLL injection.
2. **Automatic Strict Anti-Cheat Safe Mode**
   - When an active anti-cheat process is detected (`vgc.exe`, `vgtray.exe`, `easyanticheat*.exe`, `beservice.exe`, `eaanticheat*.exe`, `faceit*.exe`, `ace-service64.exe`, `sguard64.exe`), CoreWatch automatically engages **Strict Anti-Cheat Safe Mode** and shows a **`🛡️ AC Safe`** badge in the header:
     - **Global Raw Input (`RIDEV_INPUTSINK`)** in Input & HID Lab is automatically stopped and blocked from starting.
     - **`ViGEmBus` Virtual Controller Bridge** is automatically disconnected and blocked.
     - **Game Profiles** skips `OpenProcess(PROCESS_SET_INFORMATION)` priority/affinity writes on the protected game PID and logs a `Protected` receipt (while still applying safe OS power plans, cooling curves, and non-anti-cheat background EcoQoS).
3. **Protected Anti-Cheat Processes & Services**
   - Tasks & Ports (`src/tasks.rs`) and WriteWatch (`src/write_watch.rs`) include anti-cheat executables and Windows services (`vgc`, `vgk`, `easyanticheat`, `easyanticheat_eos`, `beservice`, `bedaisy`, `eaanticheatservice`, `faceit`, `faceitservice`, `ace-game`, `ace-base`, `ricochet`) on protected denylists so they cannot be accidentally terminated, stopped, or throttled mid-match.

Full details live in **[Anti-Cheat Safety & Guardrails](docs/wiki/Anti-Cheat-Safety.md)**.

---

## Privilege Model, Optional Drivers & Defender Guardrails

- **Least-Privilege Default:** RustCoreWatch installs and runs in **Standard User mode** by default. Elevation (UAC) is only needed for CPU die temps/SMBus RAM RGB (`PawnIO`), system service/power controls, or SMART/NVMe disk pass-through.
- **Signed `PawnIO` vs. Legacy `WinRing0`:** CPU die temperatures and SMBus/SuperIO hardware sensors use the signed **[PawnIO](https://pawnio.eu/)** kernel driver. The legacy `LibreHardwareMonitor` (`WinRing0`) sensor helper is excluded from all default installer presets (`Types: custom` in [`build/RustCoreWatch.iss`](build/RustCoreWatch.iss)).
- **Optional `ViGEmBus`:** The virtual Xbox 360 controller bridge is opt-in, disabled by default, and automatically paused whenever an anti-cheat is detected.
- **Mandatory Windows Defender Audit:** Every release build runs [`build/Test-DefenderAudit.ps1`](build/Test-DefenderAudit.ps1), verifying static behavioral guardrails (no `schtasks.exe /Create`, no Defender exclusion tampering, no hidden Setup child spawns) and scanning all final artifacts (`RustCoreWatch.exe`, `Portable.zip`, `Setup.exe`) in an unexcluded temp directory via `MpCmdRun.exe`.

---

## Credentials, Local Tools & Privacy Boundaries

- **Encrypted Secret Storage:** GitHub PATs, Jira tokens, Steam Web API keys, and Homelab credentials are encrypted per-user with **Windows DPAPI (`CryptProtectData`)** — never stored in plaintext config files or transmitted to any CoreWatch-operated server.
- **Phone Link (Android Hub):** Portable `adb` (Google Platform-Tools) and `scrcpy` (Genymobile) are downloaded only on explicit user action over HTTPS into `%LOCALAPPDATA%\com.corewatch.rust.dashboard\tools\`.
- **Plugin SDK Trust Model:** Local plugins (`.ps1`, `.py`, `.js`, `.rs`, `.exe`) run under the user's Windows permissions inside `%LOCALAPPDATA%\com.corewatch.rust.dashboard\plugins\`. Only install third-party plugins from sources you trust.
- See **[PRIVACY.md](PRIVACY.md)** for full local-only data and zero-telemetry commitments.

---

## Release Security Review

- The [RustSec workflow](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/actions/workflows/rustsec.yml) checks `Cargo.lock` on pull requests, pushes to `main`, weekly (`cron`), and on published releases (`RustSec-audit.md`). The automated check applies no exceptions; any decision to ship with an advisory must be documented in release notes with the advisory ID, rationale, and review date.
- Prioritize Tauri command permissions, elevated helpers/drivers (`PawnIO` / `ViGEmBus`), updater/installer paths, and plugin execution during code review. Test standard-user and elevated setup, upgrades, and uninstall in a clean Windows VM.
- Authenticode-sign and timestamp the installer and first-party executables once code signing is provisioned (e.g., SignPath.io), publish `SHA256SUMS.txt` for all final assets, and link malware/Defender scan results by exact artifact hash.
- When releases are built in GitHub Actions, publish an [artifact attestation](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) and SPDX software bill of materials where applicable.
- For an independent review, publish the reviewed commit, scope, date, and remediation status on GitHub after coordinating disclosure of any vulnerabilities.
