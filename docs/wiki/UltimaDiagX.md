# 🩺 UltimaDiagX — System Diagnostics & Crash Analysis

![UltimaDiagX — Crash & Event Logs](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/ultimadiagx.png)

Button location: Top Navigation Bar → **`🩺 UltimaDiagX`**.

---

## Overview & How Scanning Works
UltimaDiagX scans **10 Windows Event Log channels in parallel** via native `wevtapi.dll` (`System`, `Application`, `Setup`, `Microsoft-Windows-Kernel-WHEA/Errors`, `Ntfs/Operational`, `WindowsUpdateClient`, `WLAN-AutoConfig`, `DHCP-Client`, `Windows Defender`, `TaskScheduler`), pulls the **Windows Reliability Monitor** index and **WER crash counts**, and inspects crash dumps in `%SystemRoot%\Minidump` and `MEMORY.DMP`.

---

## Controls & Sections

### 1. Top Bar & Scan Filters
- **Event Viewer / Reliability Mon**: Launches native `eventvwr.msc` or `perfmon /rel`.
- **Live Watch: OFF/ON**: Auto-refreshes logs every 5 seconds while armed.
- **Export Report**: Saves a full Markdown report (left-click) or **Redacted Report** (right-click header menu).
- **Window**: `Last hour`, `Last 24 hours`, `Last 7 days`, `Last 30 days`.
- **Checkboxes**: `Include warnings`, `Hide known benign events`, `Show solved`, plus **`↩ Restore Solved (N)`** button when solved events exist.

### 2. System Diagnostic Synopsis (`0–100` Score)
- Calculates a live health score starting from `100` (`−15` Criticals up to 45, `−2` Errors up to 30, `−1` per 4 Warnings up to 12, `−12` Hardware/WHEA, `−12` Storage/Disk, and Reliability penalty below `7.0`).
- **24-Bucket Histogram**: Shows event density over the selected window color-coded by Critical, Error, and Warning. **Click any bar** to filter the timeline to that time bucket and automatically inspect the top event.

### 3. 💥 Crash Brief ("Why Did My PC Restart?")
- Appears automatically when `Kernel-Power 41`, `BugCheck 1001`, WHEA hardware errors, or recent `.dmp` dumps exist—providing evidence confidence, suspected subsystem/culprit, and ordered troubleshooting steps.

### 4. 8-Subsystem Health Matrix
- Interactive health tiles across `Kernel & Power`, `Hardware / WHEA`, `Storage & Disk`, `Graphics / GPU`, `Network & DNS`, `Applications & Crashes`, `Windows Update & Services`, and `System Security`.
- **Left-click** a tile to filter the timeline below; **Right-click** to mark all open events in that subsystem as solved (or restore them).

### 5. Diagnostic Tools Drawer Row
- **Channel coverage**: Record counts and access limits per channel.
- **Recurring events**: Most frequent `Provider · Event ID` signatures.
- **Crash dumps**: Dump size, stop code, clickable code translator, and **`📁 Locate`** in Explorer.
- **Windows code translator**: Decodes hex/decimal Win32, HRESULT, NTSTATUS, and BugCheck stop codes (e.g. `0x80070005`, `0x00000124`) with recommended fixes.

### 6. Event Timeline & Details Inspector
- Searchable, sortable table displaying single-line timestamps, severity pill, clickable `Provider · Event ID`, channel pill (`System`, `Application`, etc.), message preview snippet, and subsystem.
- Clicking any row opens the **Event Details** pane with full Windows event text, clickable extracted hex error codes, **`💡 Recommended Fix`**, **`🕐 Nearby (±5m)`** correlation filter, **Copy Event**, and **Mark Solved**.

---

## How Solved Events Are Stored & Auto-Purged (72 Hours)
- **Persistence File**: `%LOCALAPPDATA%\CoreWatch\dashboard-preferences.json` (`diagxDismissed` array).
- **Entry Format**: Stores `{ channel, record, time_ms, solved_at_ms }` (up to 1,024 entries).
- **Automatic 72-Hour Purge**: Every solved item is stamped with `solved_at_ms` when marked and is **automatically purged 72 hours later** (evaluated on startup and on every UltimaDiagX scan). Use **Show solved** or **`↩ Restore Solved (N)`** anytime within the 72-hour window to review or un-mark entries.
