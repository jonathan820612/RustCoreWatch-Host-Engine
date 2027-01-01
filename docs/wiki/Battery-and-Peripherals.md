# 🔋 Battery & Peripherals

![Battery & Power](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/battery-peripherals.png)

Menu location: **`🛡️ Ops & Guard`** → **`🔋 Battery & Peripherals`**.

---

## Functions & Features
- **System / Laptop Battery Health**: Reads native ACPI / Win32 battery data showing **Design Capacity (mWh)**, **Full Charge Capacity (mWh)**, **Wear %**, **Cycle Count**, AC/DC power state, and live charge/discharge wattage.
- **Windows Power Diagnostics**: 1-click generators for native `powercfg /batteryreport` and `powercfg /sleepstudy` reports.
- **Bluetooth & Wireless Peripheral Battery Levels**: Reads Windows PnP `DEVPKEY_Device_BatteryPercentage` across wireless mice, keyboards, headsets, and controllers.
