# 📟 Dashboard

![RustCoreWatch Dashboard](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/dashboard-cover.jpg)

The **Dashboard** is the primary landing view (`tabDashboard`), presenting 7 modular telemetry cards in a customizable responsive grid alongside the **Needs Attention / Quick Health Strip**.

---

## Dashboard Interaction Basics
- **Right-click any metric row**: Switch live visualization style (`Bar`, `Sparkline`, `Area`, `Segmented LED`, `Minimal`), apply to all metrics, or copy the reading.
- **Right-click any card header**:
  - **Pop Out Card** into a standalone floating window
  - **Card Width**: Toggle `Normal` (half row), `Wide` (full row), or `Quarter`
  - **🎨 Card Font & Style…**: Set per-card font scale (`70%–130%`), font family, typeface style, compact/roomy density, surface look, and compact header
  - **Move to Dock / Collapse / Hide Card**

---

## The 7 Dashboard Cards

### 1. ⚡ Hardware Metrics
- **Processor**: Live CPU % utilization, throttle status (`None reported` or active thermal/power state), clock speed, CPU die temperature, package wattage, and 24h Historian sparkline overlay.
- **Graphics**: GPU utilization %, driver version with 1-click **`↻ Check`** and **`⬇ Install`** driver update controls, GPU core temp, board wattage, and **VRAM Allocation** progress bar.
- **RAM Memory Allocation**: Used / Total GiB + **L1 / L2 / L3 Cache Matrix**.
- **Pagefile Commitment & Top Process**: Current commit charge and highest memory consumer (click to inspect in **Tasks & Ports**).

### 2. 👤 System Identity
- **Host / Domain**, **Logged-In Users**, **Windows Version & Build**, **Install / Boot Timestamp**, **Java Runtime**, **Windows Telemetry Status**, and **Privilege / Stability** (`Administrator` vs `Standard User`, `Pending Reboot`, recent crash indicator).

### 3. 💾 Storage
- Lists mounted local volumes, optical drives, and removable media with capacity bars, filesystem type, live **% Active Time & Latency (`ms`)**, **Health / SMART Temperature** badges, **`🗺️ Map`** button (launches **Disk Map** directly on that drive), and **Browse** shortcut.

### 4. 🛠️ System Infrastructure
- **Motherboard & BIOS Version** (clickable into Devices, with **`🗺️ Map`** button to open the optional **Interactive Motherboard Blueprint**), live **Power Plan Dropdown** (change Windows power plan inline, including duplicate-free **Ultimate Performance** provisioning), **System Uptime**, active **Audio Output / Input** switchers, and **Display Refresh / Resolution** summary.

### 5. 📡 Network Profile
- Active adapter summary, **DNS / Gateway / ARP** reachability badges, optional **Public IP** lookup, adapter **Driver & Link Speed**, inline **Gateway Ping / Speed Test**, and **Live RX/TX Mirrored Throughput Graph**.

### 6. 🛡️ Windows Security
- Live status of **Windows Defender** real-time/tamper protection, **Firewall** profiles, **UAC**, and **BitLocker**, with quick navigation into **Security & Repair**.

### 7. 📑 Log Console
- Unified live activity & event stream with filter tabs (`All`, `System`, `Sources`, `Errors`), **Live System: ON/OFF** toggle (streams Windows Event Log updates on demand with `SYS`, `APP`, `PROC`, `SVC`, `DEF`, `NET`, and `HW` source badges), **Clear**, and **Copy**.
- All in-app feedback, status receipts, and error messages from RustCoreWatch are logged permanently here with timestamps and a dedicated magenta **`RCWatch`** badge (never disappearing corner popups). Switches to a compact dropdown toolbar automatically when docked.

---

## Built-In Themes & Theme Studio

RustCoreWatch ships with 12 built-in presets, live surface/accent pickers, card glass opacity & blur controls, RGB sync, and JSON preset import/export:

![Theme Studio — Emerald Matrix](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/theme-studio-emerald-matrix.png)

| Cyberpunk Neon | Amber Forge |
| --- | --- |
| ![Cyberpunk Neon Theme](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/theme-cyberpunk-neon.png) | ![Amber Forge Theme](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/theme-amber-forge.png) |
