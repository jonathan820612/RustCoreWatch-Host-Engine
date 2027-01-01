# 📦 App Center *(Installed Apps, Updates & Install Center)*

![App Center — Installed Apps](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/app-center.png)

Menu location: **`🧰 System`** → **`📦 App Center`**.

> [!NOTE]
> Starting in `v2.4.0-beta.1`, the former **App Manager**, **Unified Update Center**, and **App Installer** modules are unified into **`📦 App Center`** so installed software, available updates, false-positive filtering, package managers, and new installations live in a single workspace.

---

## Sub-Tabs & Features

### 1. `📦 Installed Apps`
- **Unified Inventory & Chocolatey Deduplication**: Scans Windows Uninstall registry hives (`HKLM`/`HKCU` 64-bit & `WOW6432Node`) alongside **Scoop** and **Chocolatey** packages, displaying publisher, version, install date, and estimated disk size. Chocolatey companion/internal packages (`.install`, `.portable`, `.commandline`, `.app`, `.installer`, `-client`, `.extension`) are hidden when their parent package exists, and Chocolatey packages merge cleanly into matching Windows Registry rows (preserving exact `choco_package` IDs for clean uninstalls and bundle exports).
- **Filter Chips**: Quickly filter by `All`, `User`, `Pkg Mgr`, `System`, `Orphaned`, or `Updates` (apps with verified updates available).
- **Bulk Uninstall, Leftover Scanner & Orphaned Cleanup**:
  - **Bulk Uninstall**: Multi-select checkboxes for sequential uninstallation.
  - **Post-Uninstall Leftover Folder Scanner**: Optional scan of `AppData`, `ProgramData`, and `Program Files` for leftover folders sent safely to the **Windows Recycle Bin** (zero snake-oil registry cleaners).
  - **👻 Orphaned Entries**: Flags Windows Uninstall registry entries whose uninstaller and install folder are missing on disk with 1-click removal.
- **Package Bundle Export / Import (`.json`)**: Export your WinGet / Scoop / Chocolatey stack to `.json` and 1-click reinstall on a fresh Windows setup.
- **Inline Update Flags & Top-of-List Sorting**: Applications with verified updates automatically float to the top of the list with an inline `↑ v<available>` badge and `installed → available` version comparison.
- **Per-App Actions**:
  - **`↑ Upgrade`** — Runs the package update in-app when an update is available.
  - **`>_` Interactive Terminal Upgrade** — Launches an interactive terminal upgrade (`winget upgrade --id ... --interactive`) for installers that require prompts or elevation.
  - **`▶ Launch`** — Launches the application directly (useful for self-updating launchers/apps that handle updates internally).
  - **Open Install Folder** & **Uninstall / Modify**.

### 2. `🔄 Updates`
- **Unified Scan Across Update Sources**:
  1. **WinGet Upgrades** (`winget upgrade` with ANSI-spinner stripping)
  2. **PowerShell & Runtimes** (PowerShell, .NET, Java, Node, Python)
  3. **RustCoreWatch Self-Updater** (downloads releases with publisher/Authenticode `CoreWatch` and SHA-256 verification before launch)
- **Batch & Single-Row Upgrade Controls**:
  - **Upgrade Selected** or **Upgrade All** with **Real-Time Per-Package Batch Upgrade Progress**, per-row **`Upgrade`**, **`>_`** interactive terminal fallback (with tailored WinGet exit-code diagnostics when an in-app silent upgrade fails), and **`▶ Launch`**.
  - **`Skip v<version>`** — Version-aware skip persisted to `skipped-update-versions.json`; suppresses alerts for that specific version while automatically re-alerting when a newer version is published.
  - **`Pin / Ignore`** — Permanently excludes a package from upgrade prompts.

### Automatic False-Positive & Track-Mismatch Detection
To prevent misleading upgrade prompts (for example, when an app switches installer tracks or ships a newer build whose version string appears lower than a WinGet catalog entry), **App Center** cross-checks `winget show` metadata (`Release Date` and `Installer Type`) against the local installation:
- Compares the WinGet manifest `Release Date` against the installed executable's `LastWriteTime`.
- Flags per-user non-MSI installations mismatched against WinGet `wix`/`msi` installers.
- Detects `0.x` preview/rewrite tracks compared against `>= 1.x` catalog entries.
- Suspected false positives are separated into a dedicated section, excluded from the main update badge count and batch upgrades, and offer 1-click **`Skip v<version>`** or **`Upgrade Anyway`** controls.

### 3. `📦 Install Center` *(Package Managers + Curated Catalog)*

![App Center — Curated Install Catalog](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/app-center-install-catalog.png)

- **Click-Installable Package Manager Pills**: Live availability and version detection for **WinGet**, **Chocolatey**, and **Scoop** — clicking a red `OFF` manager pill installs it directly.
- **Curated Catalog & Live WinGet Search**: Browse curated utility, developer, **Game Dev**, and **LAN Mesh Remote Tools** (**Deskflow**, **RustDesk**, **Moonlight**, **Sunshine**) categories with installed status detection, **`▶ Launch`**, 1-click/batch installs (**WinGet-first** with automatic **Chocolatey / Scoop** fallback), and **`🗑 Uninstall`** buttons on installed catalog entries.
- **Shared Activity Log Drawer**: Displays real-time output, completion receipts, and error diagnostics whenever an install, upgrade, or uninstall runs.
