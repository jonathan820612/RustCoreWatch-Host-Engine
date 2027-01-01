# ✍️ WriteWatch (SSD Wear Monitor)

![SSD Write Monitor (WriteWatch)](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/write-watch.png)

Menu location: **`🧰 System`** → **`✍️ WriteWatch (SSD Wear Monitor)`**.

---

## Functions & Features
Detects background processes making constant, unnecessary writes that accelerate SSD flash wear (`TBW`).
- **Process Write Activity (All I/O)**: Polls Win32 `GetProcessIoCounters` deltas across running processes to compute live **Write Rate (`KB/s` / `MB/s`)**, **Total Written (Session)**, and **Projected `GB/Day` Burn Rate**. Because Windows reports process I/O counters across all drives and pipes combined, process write totals are system-wide rather than isolated to a single drive letter.
- **Drive-Level SMART Wear Strip**: Summarizes physical drives, bus type, SMART wear %, health, and current temperatures per physical drive.
- **Opt-In Hot-File Directory Watcher**: Arms `ReadDirectoryChangesW` on a target folder/drive only when toggled on to pinpoint exact hot file paths (with 1-click **Redacted Report Export**).
- **Per-Process Deep Watch**: Select any high-write process to track its sustained write bursts and file activity stream live.
- **Direct Mitigation Actions**: Open File Location, **Lower Process I/O Priority**, or **End Process**.

> [!NOTE]
> **Anti-Cheat Protection Guardrail:** Critical Windows processes and active anti-cheat executables (`vgc.exe`, `vgtray.exe`, `easyanticheat*.exe`, `beservice.exe`, `eaanticheat*.exe`, `faceit*.exe`, `ace-service64.exe`, `sguard*.exe`) are blocked from I/O priority throttling. See **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**.
