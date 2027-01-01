# 🌐 Multi-PC / Homelab Monitor

![CoreWatch LAN Mesh & Homelab](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/lan-mesh.png)

Menu location: **`💻 Dev & Work`** → **`🌐 Multi-PC / Homelab`**.

---

## Functions & Features
- **🕸️ [CoreWatch LAN Mesh (Dedicated Guide)](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/CoreWatch-LAN-Mesh)** *(Dedicated Sub-Section in Homelab)*:
  - **Strict Opt-In (`OFF` by default)**: Zero listening sockets until enabled; binds strictly to private LAN subnets (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) with UDP discovery (`9178`) + TCP peer server (`9179`).
  - **6-Digit PIN Pairing + DPAPI Keys**: Pair PCs via a one-time 6-digit PIN shown on the target PC; all requests are authenticated with `HMAC-SHA256` + 300s replay protection and peer keys are encrypted at rest with Windows DPAPI.
  - **Granular Per-Peer Permissions & Audit Log**: Independently toggle **Telemetry**, **Workspace (RGB/Profile Sync, Quick-Drop, DiagX Pull)**, and **Alert Forwarding** per peer, with a visible header `🔗 Peer` indicator and local audit log.
  - **Activity Console & Windows Prerequisites Guide**: Built-in color-coded **LAN Mesh Activity Console** (logs every Drop File, Clipboard, Wake, DiagX, Sync, and launch result) and an expandable **Windows Prerequisites & Setup Guide** (Firewall, RDP, OpenSSH, Wake-on-LAN, Deskflow/RustDesk/Moonlight+Sunshine).
  - **Encrypted Quick-Drop & Remote Tools**: Send encrypted clipboard text or files (to `%USERPROFILE%\Downloads\CoreWatch-Drops\`), pull remote **UltimaDiagX** crash briefs, sync **System Profiles / RGB** room-wide, send **Wake-on-LAN**, or launch signed external tools (**Windows RDP**, **SSH**, **Deskflow / Input Leap**, **RustDesk**, **Moonlight**) with zero `SendInput`/RAT hooks.
- **Unified Remote Node Fleet**: Add secondary desktops, home servers, **Proxmox VE** hosts/clusters, or NAS appliances into one telemetry grid.
- **🟠 Proxmox VE Monitoring, Host Power & VM/LXC Control**:
  - Connects natively over HTTPS (port `8006`, self-signed LAN certificates supported) using the Proxmox REST API (`/api2/json/cluster/resources`).
  - Displays live cluster/node **CPU %**, **RAM GiB**, **Storage Pool usage**, and a **VMs & LXC Containers** table with 1-click **Start**, **Reboot**, **Shutdown**, and **Force Stop** actions.
  - **Host Power (`⚡ Wake`, `↻ Restart`, `⏻ Shutdown`)**: Wake offline Proxmox hosts via **Wake-on-LAN** (auto-learns MACs via LAN ARP when online; right-click **`⚡ Wake`** to edit MAC; automatically relays through **OPNsense** when configured so it works over WireGuard too), or reboot/shutdown physical nodes directly from the toolbar.
  - **Setup**: In Proxmox VE, go to **Datacenter → Permissions → API Tokens → Add**, create a token (uncheck *Privilege Separation* or grant `PVEAuditor` + `VM.PowerMgmt` + `Sys.PowerMgmt` for host power), and paste `user@pam!tokenid=secret` into **API / Agent Token** (encrypted at rest via Windows DPAPI `CryptProtectData`).
- **🧱 OPNsense Router Workspace**:
  - Connects natively to OPNsense over HTTPS (`key:secret` API credentials encrypted with Windows DPAPI) to manage **Wake-on-LAN** hosts, view **WireGuard** tunnel & peer handshakes, inspect **DHCP / Kea leases** with 1-click **⚡ Wake**, control OPNsense **services** (start/stop/restart), and check for **firmware updates**.
- **Multi-Protocol Probing**:
  - **ICMP / TCP Ping**: Up/Down availability + millisecond latency tracking.
  - **HTTP / HTTPS Endpoints**: Status code health checks (local dashboards, NAS UI, Reverse Proxy).
  - **SSH / WinRM / `corewatch-agent` Telemetry**: Optional remote CPU, RAM, and disk utilization checks.
- **Quick Actions**: Probe Now, Launch SSH terminal, Launch RDP (`mstsc.exe`), Open Web UI, and Streamer Mode hostname/IP redaction.

---

## CoreWatch Companion Agent Setup (Port `9177`)

`corewatch-agent` is a lightweight, headless companion executable for **headless servers, render nodes, NAS boxes, or secondary machines** where you do not want to run the full RustCoreWatch GUI. *(If the remote machine is a Windows desktop already running the full RustCoreWatch app, use **CoreWatch LAN Mesh** on port `9179` instead for auto-discovery and 6-digit PIN pairing.)*

### 1. Build or Copy `corewatch-agent.exe`
```powershell
cargo build --release --bin corewatch-agent
```
Copy `target\release\corewatch-agent.exe` to the remote machine (standalone binary; no extra runtime required).

### 2. Start the Agent on the Remote Machine
```powershell
# Recommended: require a Bearer token
.\corewatch-agent.exe --port 9177 --token YOUR_SECRET_TOKEN --name "RenderNode"

# Or open LAN (no token)
.\corewatch-agent.exe --port 9177
```
- **CLI Flags**: `--bind 0.0.0.0` (default), `--port 9177` (default), `--token SECRET` (or `COREWATCH_AGENT_TOKEN` env var), `--name ALIAS`.
- **Endpoints**:
  - `GET /health` — unauthenticated liveness check
  - `GET /telemetry` — live CPU, RAM, Disk, Network & Process JSON telemetry (`Authorization: Bearer <token>` when `--token` is set)
- **Windows Firewall (Remote Machine)**:
  ```powershell
  New-NetFirewallRule -DisplayName "CoreWatch Agent" -Direction Inbound -Protocol TCP -LocalPort 9177 -Profile Private -Action Allow
  ```

### 3. Add the Node in RustCoreWatch
Under **`💻 Dev & Work` → `🌐 Multi-PC / Homelab` → `+ Add Homelab / Fleet Agent Node`**:
1. **Name**: e.g., `RenderNode`
2. **Host / IP**: Remote machine's LAN IP (e.g., `192.168.1.20`)
3. **Protocol**: **`CoreWatch Agent (9177)`**
4. **Port**: `9177`
5. **Role**: e.g., `Fleet` / `Server` / `NAS`
6. **API / Agent Token (optional)**: Exact `--token` secret (encrypted at rest via Windows DPAPI), or leave blank for open LAN.
7. Click **`+ Add Node`**.
