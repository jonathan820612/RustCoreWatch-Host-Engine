# Modding, Customization & Plugin SDK Guide

RustCoreWatch is designed from the ground up to be modular and hackable — both visually (Themes, Per-Card Typography, Layout Profiles) and programmatically via the **Plugin / Extension SDK (`System → 🧩 Plugins & SDK`)**.

![Plugins & Extension SDK](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/plugins-sdk.png)

---

## 1. Plugin Discovery Paths

RustCoreWatch scans two directories on startup and whenever you click **↻ Refresh Catalog**:
1. **User Plugins (Recommended)**: `%LOCALAPPDATA%\CoreWatch\plugins\<plugin-id>\plugin.json`
2. **Bundled / Portable Plugins**: `<install-dir>\plugins\<plugin-id>\plugin.json`

> [!TIP]
> `<plugin-id>` in `plugin.json` must be `1–48` characters containing only ASCII letters, digits, `-`, `_`, or `.`. Duplicate IDs prefer the user directory (`%LOCALAPPDATA%`) so you can override bundled plugins cleanly.

---

## 2. `plugin.json` Manifest Reference

```json
{
  "id": "ups-monitor",
  "name": "CyberPower UPS Monitor",
  "version": "1.0.0",
  "author": "Community Author",
  "description": "Reads UPS load, battery charge, and runtime and renders live cards.",
  "icon": "🔋",
  "entryCommand": "powershell.exe",
  "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "run.ps1"],
  "timeoutSec": 10,
  "permissions": ["telemetry_read"],
  "actions": [
    {
      "id": "self-test",
      "label": "Run Quick Test",
      "args": ["-Mode", "test"]
    }
  ]
}
```

### Field Reference
| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `id` | string *(req)* | — | Unique identifier (`[A-Za-z0-9._-]`, max 48 chars). |
| `name` | string *(req)* | — | Display title shown in Plugins Hub. |
| `version` | string | `"1.0.0"` | SemVer string. |
| `author` | string | `"Community"` | Author attribution. |
| `description` | string | `""` | Short explanation of what the plugin monitors/does. |
| `icon` | string | `"🧩"` | Emoji or short glyph badge. |
| `entryCommand` | string *(req)* | — | Command or path relative to plugin dir: `"main.rs"` (auto-compiled), `"my.exe"`, `"powershell.exe"`, `"python"`, `"node"`, etc. Must not contain `..`. |
| `args` | string[] | `[]` | Default CLI arguments passed on every run. |
| `timeoutSec` | number | `10` | Execution limit clamped cleanly between `2` and `20` seconds. |
| `permissions` | string[] | `[]` | Declarative metadata tags (e.g. `["telemetry_read"]`). |
| `actions` | object[] | `[]` | Extra action buttons (`{ id, label, args }`). When clicked, `act.args` are appended after `manifest.args`. |

---

## 3. Runtime JSON Protocol (`stdin` → `stdout`)

### Host Context Input (`stdin`)
Every time a plugin runs, RustCoreWatch launches the process hidden (`CREATE_NO_WINDOW`) in the plugin's folder and writes one JSON object to `stdin`:

```json
{
  "cpuPct": 14.2,
  "ramPct": 41.8,
  "cpuTemp": 52.5,
  "gpuTemp": 36.0,
  "version": "2.4.0-beta.1"
}
```
*(Fields may be `null` if a sensor isn't currently active on the host.)*

### Structured Output (`stdout`)
Print a single valid JSON object to `stdout` (rendered safely with zero HTML injection):

```json
{
  "title": "CyberPower UPS Status",
  "status": "OK",
  "summary": "On Line AC power · battery healthy.",
  "metrics": [
    { "label": "Battery", "value": "100%", "tone": "ok" },
    { "label": "Load", "value": "28%", "tone": "info" },
    { "label": "Est. Runtime", "value": "48 min", "tone": "ok" },
    { "label": "Input Voltage", "value": "121 V", "tone": "neutral" }
  ],
  "log": "Optional verbose diagnostic trace or raw readout text"
}
```

#### Valid `tone` Values for Metrics
- `"ok"` — Green badge (healthy / nominal)
- `"info"` — Blue accent badge (informational)
- `"warn"` — Amber badge (warning / elevated)
- `"crit"` — Red badge (critical / fault)

---

## 4. Plugin Language Tutorials

### Option A: Single-File Auto-Compiled Rust (`.rs`) *(Fastest Native Runtime)*
Click **🦀 Create Rust (.rs) Starter** in **Plugins & SDK** or drop `main.rs` + `plugin.json` into `%LOCALAPPDATA%\CoreWatch\plugins\my-rust-plugin\`:

```json
{
  "id": "my-rust-plugin",
  "name": "Native Rust Custom Probe",
  "version": "1.0.0",
  "author": "You",
  "icon": "🦀",
  "entryCommand": "main.rs",
  "args": [],
  "timeoutSec": 15
}
```

`main.rs`:
```rust
use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    let _ = io::stdin().read_to_string(&mut input);
    println!(
        r#"{{"title":"Rust Plugin","status":"OK","summary":"Ran natively with zero deps.","metrics":[{{"label":"Status","value":"Active","tone":"ok"}}],"log":"Done"}}"#
    );
}
```
- **How compilation works**: On first run (and whenever `main.rs` mtime changes), RustCoreWatch automatically invokes `rustc -O --edition=2021 main.rs -o .cache\main.exe`. Future runs launch `.cache\main.exe` directly in `< 5 ms`. *(Requires `rustc` in `PATH` on the developer PC.)*

### Option B: Precompiled Cargo `.exe` Plugin *(Zero Prerequisites on User PCs)*
If you want external crates (`serde`, `reqwest`, `windows-sys`) or zero dependency on `rustc` for end users:
1. Build a small Rust CLI (`cargo build --release`).
2. Copy `target\release\my_plugin.exe` next to `plugin.json`.
3. Set `"entryCommand": "my_plugin.exe"`.

### Option C: PowerShell Plugin (`powershell.exe`)
Click **✨ Create Starter Plugin** in **Plugins & SDK** to scaffold `run.ps1`:
```powershell
param([string]$Mode = "default")
$ctx = [Console]::In.ReadToEnd() | ConvertFrom-Json -ErrorAction SilentlyContinue
$cpu = if ($ctx -and $null -ne $ctx.cpuPct) { "$([math]::Round($ctx.cpuPct,1))%" } else { "N/A" }

[ordered]@{
  title   = "PowerShell Sample ($Mode)"
  status  = "OK"
  summary = "Received live CPU telemetry over stdin."
  metrics = @(
    @{ label = "Host"; value = $env:COMPUTERNAME; tone = "info" }
    @{ label = "CPU Load"; value = $cpu; tone = "ok" }
  )
  log     = "Executed cleanly at $(Get-Date -Format 'HH:mm:ss')"
} | ConvertTo-Json -Depth 4 -Compress
```

### Option D: Python (`python.exe`) or Node.js (`node.exe`)
Set `"entryCommand": "python.exe"` and `"args": ["plugin.py"]` (or `"node.exe"` / `"index.js"`), read `sys.stdin` / `fs.readFileSync(0, 'utf8')`, and `print(json.dumps(...))`.

---

## 5. Customizing Appearance, Layouts & Sharing Presets

![Theme Studio — Emerald Matrix](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/theme-studio-emerald-matrix.png)

Everything visual is stored cleanly in JSON so you can back up, version, or share setups cleanly:
- **Location**: `%LOCALAPPDATA%\CoreWatch\dashboard-preferences.json`
- **`theme`**: Accent/soft/surface/border hex colors, wallpaper intensity/fade/blur, window transparency.
- **`layout`**: Card `order`, `wide` span array, `quarter` span array, `hidden` cards, `docked` cards, `collapsed` cards, `hiddenMetrics`, and pixel `heights`.
- **`cardStyles`**: Per-card `{ fontScale, family, font, density, surface, header }` rules (`Aa` button or title-bar right-click).
- **`layoutProfiles`**: Named snapshots bundle (`id`, `name`, `layout`, `fontSize`, `cardStyles`, `opacity`, `alwaysOnTop`) — managed inside **`… → Dashboard Layout`** so you can switch whole workstation profiles instantaneously.

---

## 6. Contributing Code Back to RustCoreWatch
If you want to build a first-class built-in Rust module rather than an external plugin:
1. Create `src/my_module.rs` exposing clean `State` + `Action` + `Snapshot` structs (no `powershell.exe` spawning — use Win32/registry/COM/WMI crates already in `Cargo.toml`).
2. Add tests in `#[cfg(test)] mod tests`.
3. Register the Tauri commands in `src/main.rs` (`tauri::generate_handler![]`), add UI template + lazy loader in `ui/index.html` + `ui/dashboard.js`, and add the module entry to `docs/modules-catalog.json`.
4. Verify with `cargo clippy --all-targets --all-features --locked -- -D warnings`, `cargo test --locked`, and `.\build\Build-Beta.ps1`.
