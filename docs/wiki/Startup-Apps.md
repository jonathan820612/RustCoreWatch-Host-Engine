# 🚀 Startup Apps

![Startup Apps Manager](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/startup-apps.png)

Menu location: **`🧰 System`** → **`🚀 Startup Apps`**.

---

## Functions & Features
- **Boot Registry & Folder Inventory**: Enumerates all `HKCU\...\Run`, `HKLM\...\Run`, `RunOnce`, Startup Approved keys, and Windows Startup folder shortcuts.
- **Health & Validity Badges**: Flags missing/broken target executables cleanly (`File Not Found`).
- **Controls**:
  - **Enable / Disable** items non-destructively (uses Windows StartupApproved registry state or safe disable toggle)
  - **Add New Startup Entry**
  - **Delete Entry** / **Open File Location**.
- Feeds startup counts directly into the **Quick Health / Slowdown Check**.
