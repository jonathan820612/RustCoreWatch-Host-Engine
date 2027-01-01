# 🗺️ Interactive Motherboard Blueprint

![Interactive Motherboard Blueprint](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/motherboard-blueprint.png)

Optional module managed in **Modules Hub** (`🧩` → **Motherboard Blueprint**).  
Launch locations when enabled:
- **Dashboard → System Identity → `🗺️ Map`**
- **Thermal & Cooling Lab → `🗺️ Board Map`**
- **Command Palette (`Ctrl+K`) → `🗺️ Interactive Motherboard Blueprint`**

---

## Overview

The **Interactive Motherboard Blueprint** renders a customizable, live-telemetry PCB diagram of your physical motherboard. You can drag, resize, add, color-code, rotate, and bind real motherboard headers, M.2 slots, PCIe lanes, VRM heatsinks, and power/I/O connectors directly to your system's live SuperIO fans, AIO pump, RGB zones, and temperatures.

---

## Customizing Your Layout (`🔓 Edit Layout`)

1. Click **`🔓 Edit Layout`** in the top-left of the Blueprint modal to unlock editing mode (background polling pauses automatically while editing so dropdowns never jump).
2. **Select Form Factor & Model**:
   - Choose **`ATX (Standard)`**, **`E-ATX (Extended)`**, **`Micro-ATX`**, or **`Mini-ITX`**.
   - Edit the **Board Model** name or click **`🔎 Specs & Manual`** to open a browser search for your motherboard's official specifications and manual.
3. **Add Missing Components**:
   - `+ Fan / AIO`, `+ 5V ARGB`, `+ 12V RGB`, `+ VRM Heatsink`, `+ Power`, `+ Chipset`, `+ M.2 NVMe`, `+ PCIe`, `+ SATA`, `+ USB`, `+ BIOS Battery`, `+ F_AUDIO`, `+ F_PANEL`, and `+ CLR_CMOS`.
4. **Move, Resize & Rotate**:
   - **Drag & Snap**: Left-click and drag any component on the 10 px grid.
   - **Resize**: Drag the bottom-right blue grip handle on the selected component (min `36×20`), or type exact **Width (px)** / **Height (px)** values.
   - **Rotate Text**: **Right-click** any component while Edit Mode is unlocked (or click **`↔ Text: Horizontal` / `↕ Text: Vertical`** in the inspector) to rotate labels `-90°` for narrow vertical headers like `ATX_24PIN` or `SATA`. All SVG text is clipped cleanly inside its component border.
5. **Structured Connector Specs & Color Coding**:
   - Select from hardcoded Connector Spec dropdowns (e.g., **4-Pin PWM / 3-Pin DC**, **PCIe Gen + Bus Length**, **Single / Dual / Quad-Channel + DDR3/4/5**, **M.2 Interface + CPU/Chipset Routing**, **CR2032**, **HD Audio**, **Clear CMOS**).
   - Pick a **Component Color** (`Auto (By Type)`, `Blue`, `Cyan`, `Green`, `Purple`, `Amber`, `Teal`, `Red`, `Slate / Grey`).
6. Click **`🔒 Lock Layout`** when finished to resume live telemetry polling.

---

## Live Sensor & AIO Pump Binding

- **Fan & AIO Headers**: Select any Fan header to assign its physical SuperIO sensor (`SYS_FAN1`, `CPU_OPT`, etc.) and click **`💧 Mark as AIO Pump`** to bind it directly to Thermal Lab's AIO Pump safety floor (`≥ 35%`).
- **CPU / GPU / RAM / NVMe / Thermistors**: Use the **Telemetry Source** dropdown on non-fan components to choose `Auto (Match by Component)`, `None`, `CPU Load & Temp`, `CPU Clock & Temp`, `GPU Temp & Power`, `GPU Load & Temp`, `RAM Usage`, `First NVMe / SSD Temp`, or any individual live sensor from `Thermal Lab`.

---

## Saved Layout Files

Layouts are stored per-motherboard as standard JSON files at:
- **`%LOCALAPPDATA%\CoreWatch\board-layouts\<board-slug>.json`**
- Every edit auto-saves directly to your board's `.json` file.
- Click **`📁 Layouts Folder`** in the modal header to open the directory, **`📤 Export JSON`** to save a `.json` file via a native Windows Save dialog (defaulting to `board-layouts/`), or **`📥 Import JSON`** to load any `.json` layout file directly from disk and update your active board layout.
