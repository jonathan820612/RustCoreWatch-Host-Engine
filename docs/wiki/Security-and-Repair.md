# 🛡️ Security & Repair

![Security Posture & Repair Toolkit](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/security-repair.png)

Menu location: **`🛡️ Ops & Guard`** → **`🛡️ Security & Repair`**.

---

## Functions & Features
- **Windows Security Posture Audit**:
  - Checks **Windows Defender** real-time/cloud/tamper protection, **Windows Firewall** profiles, **BitLocker** encryption per volume, **TPM 2.0** readiness, **Secure Boot / HVCI**, **UAC**, and **Remote Desktop (RDP)** state — including readiness checks commonly required by **Riot Vanguard** and modern kernel anti-cheats (see **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**).
- **Configuration & Network Tamper Inspector**:
  - Audits `C:\Windows\System32\drivers\etc\hosts`, Windows HTTP Proxy settings, and System/User `PATH` entries.
- **Native System Repair Toolkit** *(Admin)*:
  - 1-click runners for **`DISM /Online /Cleanup-Image /RestoreHealth`**, **`sfc /scannow`**, **`chkdsk /scan`**, and Winsock/DNS reset with live progress output.
- **1-Click IT Support Bundle (`.zip`)**: Packages redacted system diagnostics, UltimaDiagX summary, network status, and driver/service lists for support escalation.
