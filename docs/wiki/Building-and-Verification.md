# Building, Signing & Verification

This guide covers building **RustCoreWatch** from source, running automated quality/Defender checks, and verifying official releases.

---

## Prerequisites (First-Time Setup)

If this is your first time building a Rust + Windows app from source, install these tools once (open **PowerShell** or **Terminal**):

1. **Windows 10 / 11 (64-bit)** with Microsoft Edge WebView2 Runtime *(already preinstalled on Windows 11)*.
2. **Git** *(to download and update the source code)*:
   ```powershell
   winget install Git.Git
   ```
3. **Visual Studio C++ Build Tools** *(gives Rust the Windows `link.exe` linker and Windows SDK)*:
   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools
   ```
   When the Visual Studio Installer opens, check **"Desktop development with C++"** and click **Install**.
4. **Rust Toolchain (`rustup`)**:
   ```powershell
   winget install Rustlang.Rustup
   ```
5. **Inno Setup 6** *(required to package the `Setup.exe` installer)*:
   ```powershell
   winget install JRSoftware.InnoSetup
   ```
6. **Restart your terminal** *(or reboot once)* after installing so `git`, `cargo`, and `ISCC.exe` are on your `PATH`.
7. *Optional:* **PawnIO signed driver** (`winget install namazso.PawnIO`) for Ryzen/Intel CPU die temperatures and SMBus DRAM RGB control (requires running RustCoreWatch as Administrator).

---

## All-in-One Beta & Release Pipeline (`Build-Beta.ps1`)

The automated build script runs the full 8-step verification and packaging pipeline: [Test-AntiCheatAudit.ps1](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/blob/main/build/Test-AntiCheatAudit.ps1), `rustfmt --edition 2024 --check`, bundled UI JavaScript syntax checks (`node --check` when available), RustSec (`cargo audit`), Clippy (`-D warnings`), Rust unit tests, Release compilation, live GUI smoke tests (`default`, `--narrow`, `--maximized`), Portable ZIP packaging, Inno Setup installer compilation, SHA-256 checksums, and [Test-DefenderAudit.ps1](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/blob/main/build/Test-DefenderAudit.ps1):

```powershell
# Run all audits, tests, Release build, smoke tests, Portable ZIP, Installer & Defender Audit
.\build\Build-Beta.ps1

# Build Release .exe + Portable ZIP + audits/smoke tests (skips Inno Setup)
.\build\Build-Beta.ps1 -SkipInstaller

# Bump version (beta | patch | minor | major) across Cargo.toml, Cargo.lock & tauri.conf.json
.\build\Build-Beta.ps1 -Bump beta

# Optional skip switches for fast local iteration:
# -SkipRustSec  -SkipSmokeTests  -SkipTests  -SkipDefenderAudit
```

Unsigned local builds write to `dist/dev/`:
- `dist\dev\RustCoreWatch-<version>-Portable.zip`
- `dist\dev\RustCoreWatch-<version>-Setup.exe` (when Inno Setup 6.7+ is installed)
- `dist\dev\RustCoreWatch-<version>-SHA256SUMS.txt`

### Signed Releases

Configure Windows SDK SignTool with `RUSTCOREWATCH_SIGNTOOL` and either `RUSTCOREWATCH_SIGNING_THUMBPRINT` or Artifact Signing (`RUSTCOREWATCH_SIGNING_DLIB` and `RUSTCOREWATCH_SIGNING_METADATA`). Expected publisher: `CoreWatch` (`CN=2295FD1F-8FD6-46D0-88DD-4673418EBBBD`).

```powershell
.\build\Sign-ReleaseFile.ps1 -CheckConfiguration
.\build\Build-Beta.ps1 -SignRelease
```

Add `-UpdateWinGet` to sync `manifests/winget/` from the signed installer and checksum.

---

## Interactive Custom Installer Builder (`Launch-CustomBuilder.cmd`)

![Interactive Custom Installer Builder](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/custom-installer-builder.png)

If you want to build your own customized **`Setup.exe`** installer—picking only the exact modules, presets, companion tools, and launch defaults you want—follow these steps:

### Step 1: Get the Source Code
Clone the repository (or click **Code → Download ZIP** on GitHub and extract it):
```powershell
git clone https://github.com/jonathan820612/RustCoreWatch-Host-Engine.git
cd RustCoreWatch-Host-Engine
```

### Step 2: Open the Interactive Builder
1. Open the **`build\`** folder inside `RustCoreWatch-Host-Engine`.
2. **Double-click `Launch-CustomBuilder.cmd`** *(or run `.\build\Launch-CustomBuilder.cmd` from PowerShell)*.
   > Why `.cmd` instead of `.ps1`? On Windows, double-clicking a `.ps1` file opens Notepad by default. `Launch-CustomBuilder.cmd` simply launches `Build-CustomInstaller.ps1` cleanly in hidden GUI mode with no extra console window.
3. Check the bottom-left status bar of the builder window: it should show `Inno Setup 6: ...\ISCC.exe`.

### Step 3: Pick Your Modules
Choose what goes into your build using any combination of:
- **Presets bar (top):** 1-click starting points (*Core Only*, *Home & Essentials*, *Gamer & RGB*, *Creator & Streamer*, *Developer*, *IT / Homelab*, or *Full Suite*).
- **Module checkboxes:** Check/uncheck any of the **34 modules**, use the **Search Modules** bar to filter by name, or click **All / None** on any category card.
- **Stack Code (`RCW1-...`):** Paste a Stack Code exported from RustCoreWatch's in-app **Module Hub** and click **Import**, or click **Copy** to share your selection.

### Step 4: Choose Installer & Build Options (Right Panel)
- **Installer Mode:**
  - **Baked (Include Selected Only):** Your generated `Setup.exe` will *only* list and install the modules you checked.
  - **Custom Preset (Keep All Optional):** Pre-selects your chosen modules by default in Setup while still letting anyone toggle other modules during installation.
- **Output Tag / Name Suffix:** Names your output file (e.g. `Homelab` produces `RustCoreWatch-<version>-Homelab-Setup.exe`).
- **Companion Tools & Drivers:**
  - *Include `corewatch-agent.exe`* — bundles the headless LAN/homelab agent.
  - *Include Legacy Sensor Helper* — only needed if you separately staged `target\release\sensors`.
  - *Include PawnIO driver assets* — keep checked (default) for CPU die temps & SMBus RAM RGB.
- **Install Launch Defaults:** Check *Default to Administrator Mode* if you want Setup to pre-select Admin launch.
- **Build Options:** Check *Also create Portable `.zip`* if you want a zip alongside the installer.

### Step 5: Build & Find Your Output
1. Click **Build Custom Installer**.
2. Watch progress live in the bottom log box *(first build takes ~2–5 minutes while Rust compiles dependencies; later builds are much faster)*.
3. When the **"Custom installer created!"** popup appears, click **Open Output Folder** (or open `dist\custom\`):
   - `dist\custom\RustCoreWatch-<version>-<Tag>-Setup.exe` — your custom Windows installer
   - `dist\custom\RustCoreWatch-<version>-<Tag>-Portable.zip` — *(if checked)*
   - `dist\custom\SHA256SUMS.txt` — SHA-256 verification checksums

### Troubleshooting First-Time Builds
- **`Inno Setup 6 not found` (orange text at bottom-left):** Run `winget install JRSoftware.InnoSetup`, then reopen `Launch-CustomBuilder.cmd`.
- **`linker 'link.exe' not found` during `cargo build`:** Open **Visual Studio Installer**, modify **Build Tools**, and make sure **"Desktop development with C++"** is checked.
- **`cargo` is not recognized:** Close and reopen your terminal (or restart Windows once) after installing `Rustlang.Rustup`.

---

## Manual Release & Development Commands

```powershell
# 1. Build optimized Release binaries (locked dependencies)
cargo build --locked --release --bins

# 2. Optional legacy sensor helper (skip for Riot Vanguard/EAC games; prefer PawnIO)
.\prepare-sensors.ps1 -Release

# 3. Launch RustCoreWatch (native GUI subsystem — zero console window)
.\target\release\RustCoreWatch.exe

# 4. Optional: run the headless fleet agent on remote PCs / servers
cargo build --release --bin corewatch-agent --features fleet-agent
.\target\release\corewatch-agent.exe --bind 0.0.0.0 --port 9177 --token my-secret
```

### Development Checks & CLI Utilities

```powershell
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --locked

# CLI verification utilities
.\target\release\RustCoreWatch.exe --smoke-test | Out-Host
.\target\release\RustCoreWatch.exe --smoke-test --narrow | Out-Host
.\target\release\RustCoreWatch.exe --rgb-test "#00b4ff" | Out-Host
.\target\release\RustCoreWatch.exe --snapshot | Out-Host
.\target\release\RustCoreWatch.exe --diagnostics 24 | Out-Host
```

> [!TIP]
> **Standard Always-On Memory Optimization:** WebView2 process consolidation (`--renderer-process-limit=1`, `--process-per-site`), V8 heap size optimization (`--optimize-for-size`), automatic focus/tray `SetMemoryUsageTargetLevel(LOW)` + working-set trimming, and inactive-tab DOM eviction are enabled automatically in Standard mode while keeping GPU compositing active for smooth charts and blur effects. Pass `--disable-gpu` on launch only if troubleshooting a buggy GPU driver.

---

## Verifying Downloaded Releases (SHA-256 & Authenticode)

Compare the SHA-256 digest of any downloaded installer or portable ZIP against `RustCoreWatch-<version>-SHA256SUMS.txt` in [GitHub Releases](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases) (automatically built from clean public source by [`.github/workflows/release.yml`](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/blob/main/.github/workflows/release.yml) and audited by [`Test-AntiCheatAudit.ps1`](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/blob/main/build/Test-AntiCheatAudit.ps1) + [`Test-DefenderAudit.ps1`](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/blob/main/build/Test-DefenderAudit.ps1)):

```powershell
Get-FileHash -LiteralPath '.\RustCoreWatch-<version>-Setup.exe' -Algorithm SHA256
Get-AuthenticodeSignature -LiteralPath '.\RustCoreWatch-<version>-Setup.exe' |
    Format-List Status, SignerCertificate
```
