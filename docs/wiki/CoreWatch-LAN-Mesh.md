# 🕸️ CoreWatch LAN Mesh (Opt-In Peer Discovery & Room Control)

![CoreWatch LAN Mesh](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/lan-mesh.png)

Menu location: **`💻 Dev & Work` → `🌐 Multi-PC / Homelab` → `🕸️ CoreWatch LAN Mesh`** sub-section.

---

## Security-First Architecture

CoreWatch LAN Mesh is **strictly opt-in (`OFF` by default)**:
- **Zero Open Ports by Default**: When disabled, no UDP or TCP sockets are bound.
- **Private RFC1918 LAN Only**: Binds and accepts connections strictly from private subnets (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) using **UDP `9178`** for discovery beacons and **TCP `9179`** for authenticated peer requests.
- **6-Digit PIN Pairing + Windows DPAPI Keys**: Pairing generates a one-time 6-digit PIN on the target PC with explicit confirmation, derives a per-peer shared secret stored encrypted via Windows **DPAPI** (`CryptProtectData`), and signs all requests with **`HMAC-SHA256`** + a **300-second replay window**.
- **Granular Per-Peer Permissions**: Independently toggle **`Telemetry`**, **`Workspace (RGB / Drop / DiagX)`**, and **`Alerts`** for every paired PC.
- **Visible Active-Peer Indicator & Audit Log**: Whenever a remote peer is connected or exercising permissions, the header displays a **`🔗 Peer`** indicator and logs every action to the local audit log.

---

## Features & Controls

### 1. Live Peer Telemetry Wall & Alert Forwarding
- Displays live **CPU %**, **CPU Temp**, **GPU %**, **GPU Temp**, **RAM %**, and **Uptime** for every paired PC running RustCoreWatch on your LAN.
- Forwards **Smart Alerts / Watchdog** triggers across paired PCs when **Alerts** permission is enabled.

### 2. Encrypted LAN Quick-Drop (Clipboard & File Transfer)
- **`📋 Clipboard`**: Securely pushes clipboard text to a paired PC.
- **`📁 Drop File`**: Sends any file over the authenticated LAN channel directly into **`%USERPROFILE%\Downloads\CoreWatch-Drops\`** on the target PC.

### 3. Room-Wide Workspace Sync & Remote UltimaDiagX
- **Room-Wide RGB & Profile/Scene Sync**: Apply a **System Profile**, **Automation Scene**, or **RGB Lighting Studio** preset across all paired room PCs at once.
- **`🩺 DiagX`**: Pulls a live **UltimaDiagX** crash brief and recent critical/error summary from a paired PC without needing remote desktop access.

### 4. External KVM, Streaming & Remote Launchers
To keep `RustCoreWatch.exe` 100% free of `SendInput` / remote-control / RAT heuristics (protecting Windows Defender and Anti-Cheat trust), remote input and screen control delegate cleanly to signed external tools:
- **Red / Green Installed Detection**: Each launcher button highlights **green** when the tool is installed or **red** when missing, with 1-click install available from **App Center → Curated Catalog**:
  - **`⚡ Wake`**: Sends a **Wake-on-LAN** magic packet to the peer's MAC address (or relays through another online peer via `WakeViaRelay` / OPNsense).
  - **`🔒 Lock`**: Immediately locks the paired peer's Windows session (`LockWorkStation`, requires **Workspace** permission).
  - **`⏻ Shutdown` & `⏱️ Timed Shutdown`**: Gracefully shuts down a paired peer (5s immediate or `1–1440` minute scheduled delay, requires **Workspace** permission and logs to the LAN Mesh Audit Log). Displays a **live pending-shutdown countdown banner** on the target PC with 1-click **Cancel Shutdown**.
  - **`🖥️ RDP`**: Launches Windows Remote Desktop (`mstsc.exe`).
  - **`⌨️ SSH`**: Opens an SSH session in Windows Terminal.
  - **`🖱️ Deskflow`**: Launches **Deskflow / Input Leap** for seamless multi-PC mouse & keyboard sharing.
  - **`🖥️ RustDesk`**: Launches **RustDesk** for remote desktop control.
  - **`🎮 Moonlight`**: Launches **Moonlight** (pairs with **Sunshine** on the host PC) for low-latency game/desktop streaming.

### 5. LAN Mesh Activity Console & Windows Prerequisites Guide
- **Activity Console**: A dedicated, color-coded live log inside the LAN Mesh section recording every pairing event, Drop File transfer receipt, Clipboard push, Wake packet, DiagX pull, Sync, and launcher result.
- **Windows Prerequisites & Setup Guide**: Built-in expandable checklist detailing the Windows settings and firewall rules required for **Private Network Profile**, **ICMP/LAN Mesh ports (`9178`/`9179`)**, **Remote Desktop**, **OpenSSH Server**, **Wake-on-LAN (BIOS + NIC Magic Packet)**, **Deskflow**, **RustDesk**, and **Sunshine/Moonlight**.
