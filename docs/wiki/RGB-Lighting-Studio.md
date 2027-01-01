# 🌈 RGB Lighting Studio

![RGB Lighting Studio](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/rgb-studio.png)

Menu location: **`🎮 Gaming`** → **`🌈 RGB Lighting Studio`**.

---

## Pure-Rust Hardware Backends (Zero OEM Bloatware Required)
- **USB HID (`rgb_hid.rs`)**: Native USB HID drivers for Gigabyte RGB Fusion 2.0 (`IT5702`/`IT8297`/`IT5711`), ASUS Aura USB (`0x0B05`), MSI Mystic Light (`0x1462`/`0x0DB0`), ASRock Polychrome USB (`0x26CE`), and Razer Chroma keyboards & mice (including varstore single-color wear protection).
- **NVIDIA GPU (`rgb_nvapi.rs`)**: Direct GPU shroud/logo illumination control via `nvapi64.dll`.
- **Motherboard & DRAM SMBus (`rgb_smbus.rs`)**: Direct DDR4/DDR5 RAM & ENE/Corsair SMBus control via **PawnIO** (`SmbusI801.bin` / `SmbusPIIX4.bin`, Admin + PawnIO).
- **Windows 11 Dynamic Lighting & OpenRGB SDK**: Native Win11 LampArray and optional OpenRGB local SDK bridge support.

---

## Lighting Effects & Built-in Presets
- **Modes**: `Static`, `Breathing`, `Color Cycle`, **`Theme Accent Sync`** (matches your active Dashboard accent hex), **`Thermal Reactive`** (live color gradient driven by CPU or GPU temperature), and **`Blackout`** (clears pinned devices and alert flashes and turns LEDs off).
- **Profile & Scene Integration**: Linked directly with **System Profiles** & **Automation Scenes** (`Gaming Overdrive` → `Gaming Crimson`, `Silent Night` → `Blackout`, `Focus Workstation` → `Theme-Sync`, `Max Cooling` → `CPU Thermal`).
- **Device Pinning & Alert Flash**: Pin individual devices to override global effects, or enable Smart Alert flash-on-critical-threshold.

---

## Safety & Wear Guardrails (`v2.4.0-beta.1`)
- **SMBus & PCI Coordination**: Acquires both `Global\Access_SMBUS.HTP.Method` and `Global\Access_PCI` around SMBus probing and transfers.
- **SMBIOS & Sensor Pre-Check**: Checks `Win32_PhysicalMemory` and chassis type before probing DRAM SMBus (skipping laptops and confirmed non-RGB OEM RAM), never touches SPD EEPROM (`0x50–0x57`) or JC-42.4 thermal sensors, and skips workstation/compute NVIDIA GPUs on NVAPI I²C.
- **Bus Pacing & Flash Wear Reduction**: Paces continuous SMBus/NVAPI Rainbow animations at ≤ 14 Hz (`70ms`) and verifies/caches monochrome Razer `VARSTORE` EEPROM state before rewriting flash.
- **Native Motherboard USB HID Protection & Responsiveness**: MSI Mystic Light `0x52` feature reports always enforce `save_data = 0` and ASRock Polychrome USB skips flash-commit writes so live animations avoid MCU flash wear, while native USB HID reads/writes run over Win32 overlapped I/O with bounded timeouts.
