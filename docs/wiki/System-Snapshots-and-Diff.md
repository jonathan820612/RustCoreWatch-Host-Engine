# 📸 System Snapshots & Diff

![System Snapshots & Diff](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/snapshots-diff.png)

Menu location: **`🛡️ Ops & Guard`** → **`📸 System Snapshots & Diff`**.

---

## Functions & Features
- **Lightweight State Snapshots**: Captures compact JSON baselines of Installed Apps, Startup Apps, Windows Services, PnP Drivers, `hosts` file entries, and Network configuration.
- **⏱️ Auto-Snapshot Schedule**: Enable automatic background snapshots (*Every 6h / 12h / Daily / Every 3 days / Weekly*) with configurable auto-snapshot retention (*5 / 10 / 20 / 30*, never deleting manual snapshots).
- **Native Windows Restore Points**: Create OS System Restore Points directly from the toolbar (Admin).
- **Before vs. After State Diff & System Change Timeline**:
  - Select any **Baseline Snapshot** and **Comparison Snapshot** (or **Current Live System**).
  - Instantly inspects **Added**, **Removed**, and **Modified** items across apps, startup entries, services, and drivers, plus a correlated **System Change Timeline** (*"What Changed?"*) linking Windows Updates, driver updates, app installs, snapshot diffs, UltimaDiagX crashes, and Gaming Captures.
