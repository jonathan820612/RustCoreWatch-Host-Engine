# 🗺️ Disk Map *(Includes Disk Partitioner)*

![Disk Map & Storage Inspector](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/disk-map.png)

Menu location: **`🧰 System`** → **`🗺️ Disk Map (Visual Treemap)`** (also accessible via **`🗺️ Map`** on Dashboard Storage cards).

---

## Functions & Features
- **High-Speed Multithreaded Drive Scanner**: Rapidly indexes drives/folders and displays real local disk allocation.
- **Largest Local Offenders & Cleanup Insights**:
  - Leads *ahead* of the treemap with top space-consuming folders/files and **Estimated Recoverable Space**.
  - **Safe Recycle Preview**: Preview and safely recycle unneeded large files/caches directly.
- **Native Win32 Cloud-File Attribute Awareness**: Inspects `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` / offline flags so **OneDrive / iCloud online-only stubs** are counted separately from true local SSD bytes used.
- **Inline Drive Health / SMART Banners**: Displays drive health & temperature warnings right at the top of the scanned volume.
- **Interactive Canvas Treemap & Extensions Mode**: Click rectangles to drill into subfolders, or switch to **Extensions** view (`.iso`, `.vhdx`, `.mp4`, etc.).
- **Disk Partitioner *(Pro Upgrades — Resizable / Maximizable Modal)***:
  - **Pending Operations Queue & Visual Preview**: Queue multi-step partition edits (*Shrink*, *Create*, *Format*, *Set Letter*) with a live disk-bar layout preview, **Undo / Discard All**, and single-confirmation **Apply All** execution.
  - **Interactive Resize Slider & 1-Click Split Partition Wizard**: Visual min/max resize slider backed by `Get-PartitionSupportedSize` plus a single-dialog shrink-and-create **Split Partition** workflow.
  - **Lossless MBR → GPT Pre-Flight & Converter (`mbr2gpt`)**: Run `mbr2gpt /validate` with a pass/fail readiness checklist before lossless conversion for UEFI / Secure Boot / Resizable BAR.
  - **Partition Table Backup & Layout Snapshot (`.json`)**: Export and compare disk GUID/signature, partition offsets, sizes, types, and labels before destructive edits.
  - **Volume Health (`Repair-Volume`), 4K Alignment & Disk Map Jump**: Online filesystem scan & spot-fix, SSD `Offset % 4096 == 0` alignment indicator, SMART health/temperature badge, and 1-click jump into **Disk Map**.
  - **BitLocker Awareness & Virtual Disk (`.vhdx`) Mounting**: Clear 🔒 BitLocker encryption badges on encrypted volumes plus **Create / Mount / Detach `.vhdx`** virtual disks.
- **`🐢 Slowdown Check` Shortcut**: Launches **Why is my PC slow?** directly if low free space is hurting SSD performance.
