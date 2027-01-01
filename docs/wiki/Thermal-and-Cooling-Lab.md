# 🌡️ Thermal & Cooling Lab

![Thermal & Cooling Lab](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/thermal-lab.png)

Menu location: **`🧰 System`** → **`🌡️ Thermal & Cooling Lab`**.

---

## Hardware Telemetry Backends
- **Pure-Rust CPU**: Reads AMD Ryzen SMN (`AMDFamily17.bin`) and Intel MSR/RAPL (`IntelMSR.bin`) package/CCD temps & wattage (`Admin + PawnIO`).
- **Pure-Rust SuperIO (`LpcIO.bin`)**: Direct ITE (`IT8688E`, `IT8792E`/`0x8733`, `IT8686E`, `IT8689E`, `IT8665E`, `IT8696E`, etc.) and Nuvoton (`NCT677x`/`NCT679x`) motherboard fan RPM, PWM control, and thermistor temperatures (`Admin + PawnIO`).
- **NVML (GPU)**: Direct NVIDIA GPU temperature, wattage, fan RPM, 0-dB idle detection, and manual/curve PWM control (`nvml.dll`, Standard User).
- **USB AIO HID**: Direct USB HID telemetry & duty control for NZXT Kraken, Corsair Commander/iCUE, and Aquacomputer liquid coolers.
- **NVMe / SMART**: 4-tier native SSD/HDD temperature reader (`IOCTL_STORAGE_QUERY_PROPERTY` 14/15, NVMe Health Log Page `0x02`, `IOCTL_ATA_PASS_THROUGH` SMART `0xC2`/`0xBE`, and WMI `MSFT_StorageReliabilityCounter` fallback) + ACPI Thermal Zones.
- **HWiNFO / WMI**: Optional Standard User fallback reading HWiNFO64 SM2 shared memory or LibreHardwareMonitor/OpenHardwareMonitor WMI.

> [!NOTE]
> **Anti-Cheat Driver Guidance:** For CPU die temps and SuperIO fan control alongside **Riot Vanguard** or **Easy Anti-Cheat**, use the signed **PawnIO** driver (`AMDFamily17.bin` / `IntelMSR.bin` / `LpcIO.bin`). The legacy `LibreHardwareMonitor` (`WinRing0`) helper is excluded from all default installer presets to prevent anti-cheat launch blocks. See **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**.

---

## Controls & Fan Health Diagnostics
- **Global Cooling Presets**: `Auto (BIOS)`, `Silent`, `Balanced`, `Performance`, `Max 100%`.
- **Per-Channel Fan & Pump Cards**:
  - **Auto** (restores exact initial BIOS SmartGuardian registers cleanly), **Manual PWM** slider, and interactive **4-Point Custom Curves** with hysteresis and temperature sensor binding.
  - **Minimum Safety Duty Floors (`v2.4.0-beta.1`)**: Critical cooling channels enforce hard minimum floors (**AIO Pump ≥ 35%**, **CPU Fan ≥ 20%**, **GPU Fan ≥ 30%**), even if relabeled. GPU native 0-dB idle still works when set to `Auto`.
  - **Emergency Thermal Failsafe & Crash Recovery**: Custom (`Manual`/`Curve`) channels automatically ramp to **100%** if CPU reaches **≥ 90°C**, GPU **≥ 86°C**, or Coolant **≥ 50°C** (clearing 5°C below threshold). Active overrides track an `active-hw-overrides.json` marker so unexpected shutdowns trigger BIOS Auto restoration on next launch.
  - **Laptop SuperIO & HDD Sleep Guards**: Skips direct `0x2E`/`0x4E` SuperIO probing on laptop/portable SMBIOS chassis to avoid EC conflicts, restores Nuvoton bank register `0x4E` to Bank `0`, and uses ATA `CHECK POWER MODE` (`0xE5`) so spun-down archive HDDs aren't woken up by SMART checks.
  - **Header Tagging & Hiding (`🏷️` / `🙈`)**: Rename any motherboard header (e.g. `Arctic AIO Pump`), assign role (`pump`, `cooler`, `cpu`, `chassis`, `vrm`, `gpu`), or hide unplugged headers.
  - **Manual AIO Pump Header Selector**: Explicitly mark which SuperIO header your AIO pump is plugged into (e.g. `CPU_OPT` or `SYS_FAN2`) as a reliable override/backup to auto-detection, enforcing the ≥ 35% pump safety floor.
  - **🗺️ Board Map Shortcut**: Opens the optional **[Interactive Motherboard Blueprint](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Motherboard-Blueprint)** (when enabled in Modules Hub) to visually map SuperIO fan headers, AIO pump status, and live component temperatures on your PCB.
- **🩺 Run Fan & Pump Health Check**: Steps controllable channels through `45% → 75% → Auto` (~5s) while keeping AIO pumps ≥ 65%, aborts safely if CPU ≥ 82°C or GPU ≥ 78°C (`≥ 85°C`/`≥ 81°C` mid-check), and re-applies active curves cleanly afterwards.
- **Grouped Component Temperatures**: Separate live sections for **Processor (CPU)**, **Graphics (GPU)**, **Liquid / AIO Cooler**, **Motherboard, VRM & Chipset**, **Storage (NVMe / SSD)**, **Memory (DIMM)**, and **Power Supply** with Min/Max & sparklines.
