# 🧭 Tasks, Services & Ports

![Tasks, Services & Ports Inspector](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/tasks-and-ports.png)

Button location: Top Navigation Bar → **`🧭 Tasks & Ports`**.

> [!NOTE]
> **Anti-Cheat Protection Guardrail:** Core Windows processes/services and active anti-cheat executables/services (`vgc`, `vgk`, `vgtray`, `easyanticheat*`, `beservice`, `bedaisy`, `eaanticheat*`, `faceit*`, `ace-*`, `sguard64`, `ricochet`) are protected and cannot be terminated or stopped mid-match. See **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**.

---

## Sub-Views & Controls

### 1. Processes *(Pro Processes Workbench)*
- **Collapsible Live Telemetry Strip**: Live **CPU / GPU / RAM** timeline graph plus per-core / X3D CCD utilization bars.
- **`All Processes` / `Active Processes` Tabs**: Switch quickly between every running process and actively working processes.
- **Dense Sortable Table with Real Process Icons**: Displays `Name`, `PID`, `CPU %`, `RAM MiB`, **Priority**, **Affinity**, **I/O Priority**, **Threads**, **Status**, `Elevated`, `Suspended`, and `Executable Path`.
- **Search & Filter**: Filter by name, PID, elevated status, or resource hogging.
- **Context Menu & Persistent Rules**:
  - **Open File Location** in Explorer
  - **Set Process Priority** (`Idle`, `Below Normal`, `Normal`, `Above Normal`, `High`) & **CPU Affinity** — with optional **persistent rules** (respecting **Anti-Cheat Safe Mode**)
  - **End Process** (with confirmation when enabled)
- **Live Bottom Summary Bar**: Summarizes total process count, threads, and CPU/memory totals in real time.

### 2. Services (Windows SCM Inspector)
- Direct native enumeration via `advapi32.dll` Service Control Manager (`QueryServiceStatusEx` / `QueryServiceConfigW`).
- Automatically flags **Stopped Automatic Services** in red (`Auto` start services that are not currently running—great for spotting crashed audio, network, or update services).
- **Admin Controls**: Start, Stop, Restart, or change Startup Type.

### 3. Listening Ports (TCP / UDP)
- Queries native Windows socket tables (`GetExtendedTcpTable` / `GetExtendedUdpTable`) mapping every open listening port (`0.0.0.0`, `::`, `127.0.0.1`) directly to its owning PID and executable.
- Distinguishes TCP vs UDP with color pills and receives direct cross-links from **Docker & Dev Services**.
