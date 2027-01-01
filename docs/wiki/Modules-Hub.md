# 🧩 Modules Hub & Unified Setup Wizard

![Module Hub](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/modules-hub.png)

Header location: Top Navigation Bar → **`🧩`** (**Module Hub**), or first-boot **Setup Wizard (Step 4)**.

---

## Overview

**Modules Hub** is the single control center for managing all optional RustCoreWatch modules. Every non-core tab and tool can be inspected, temporarily run without cluttering your navigation bar, hidden from the UI, or uninstalled from backend execution.

---

## Key Features

### 1. Hardware-Aware `★ Recommended` Badges & Detail Popups
- On launch, RustCoreWatch safely inspects your system profile (battery presence, RGB HID/NVAPI/SMBus controllers, Steam library, connected gamepads, Git workspace, WSL/Docker, etc.) and tags relevant modules with a **`★ Recommended`** badge.
- Clicking any module card opens a **Module Detail Popup** explaining what the tool does, practical usage tips, and who/why it is recommended for.

### 2. Hide vs. Uninstall (Backend Enforcement)
- **Hide**: Removes the module's button/tab from the header navigation bar, Command Palette, and Dashboard shortcuts while keeping it ready to re-show anytime.
- **Uninstall**: Disables the module in **both** the UI and the Rust backend (`module_access::guard`), immediately stopping any background hardware loops (such as `ThermalEngine`, `RgbEngine`, or `LanMeshEngine`) and rejecting Tauri commands for that module.

### 3. Safe Ephemeral **`⚡ Quick Run`**
- Need a diagnostic tool like **Disk Map**, **UltimaDiagX**, or **Motherboard Blueprint** just once? Click **`⚡ Quick Run`** to open and use it immediately without pinning it to your top bar — closing the view or window automatically clears the temporary session grant.

### 4. 1-Click Role Bundles & Shareable Stack Codes (`RCW1-...`)
- **Role Bundles**: Switch entire module sets in 1 click (`Core Only (Minimal)`, `Home & Essentials`, `Gamer & RGB`, `Developer`, `IT / Homelab`, `Full Suite (All)`).
- **Stack Codes (`RCW1-...`)**: Click **`🔗 Copy Stack Code`** to export your active module layout as a compact `RCW1-...` code to share with friends or restore on another PC via **`Import Code`**.
