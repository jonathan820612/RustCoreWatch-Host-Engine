# 💾 Backup & Folder Sync

![Backup & Folder Sync](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/backup-sync.png)

Menu location: **`🛡️ Ops & Guard`** → **`💾 Backup & Folder Sync`**.

---

## Functions & Features
- **Incremental & Mirror Jobs**: Create named folder backup jobs backed by native Windows **`robocopy.exe`** (multi-threaded, restartable, junction-safe) targeting local disks, USB drives, or UNC NAS shares.
- **Ignore Patterns**: Exclude build/cache directories (`node_modules`, `target`, `.git`, `*.tmp`, etc.).
- **Dry-Run Preview**: Simulate any job first (`/L`) to inspect exact files that would copy or purge before modifying destination folders.
- **Run History Logs**: Saves per-run exit status, file counts, bytes copied, and timestamps.

---

## Mirror (`/MIR`) & Path Guardrails (`v2.4.0-beta.1`)
- **Empty / Unmounted Source Protection**: Aborts `/MIR` runs immediately if the source folder contains zero entries, preventing an unmounted drive from wiping its backup mirror.
- **Overlap & Protected Target Checks**: Blocks nested source/destination folders, blocks mirroring onto protected Windows directories, and rejects `/` flag injection inside exclude patterns.
