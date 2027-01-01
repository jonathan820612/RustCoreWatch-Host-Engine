# 🧩 Plugins & Extension SDK

![Plugins & Extension SDK](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/plugins-sdk.png)

Menu location: **`🧰 System`** → **`🧩 Plugins & Extension SDK`**.

---

## Functions & Features
- **Plugin Discovery & Toggle**: Scans `%LOCALAPPDATA%\CoreWatch\plugins\` and `<install-dir>\plugins\` cleanly so you can enable, disable, or refresh community extensions at any time.
- **1-Click Starter Generators**:
  - **✨ Create Starter Plugin**: Generates a working PowerShell plugin (`plugin.json` + `run.ps1`) wired into live `stdin` host telemetry.
  - **🦀 Create Rust (.rs) Starter**: Generates a native single-file Rust plugin (`main.rs`) automatically compiled with `rustc -O` and cached into `.cache/main.exe`.
- **Action Runners & Output Cards**: Executes custom plugin actions with strict timeouts (`2–20s`) and renders returned metric badges (`ok`, `info`, `warn`, `crit`), status summaries, and logs safely.
- **Open Plugins Folder**: Opens `%LOCALAPPDATA%\CoreWatch\plugins\` directly in File Explorer.

👉 See the full developer reference in **[Modding, Customization & Plugin SDK Guide](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Modding-and-Plugin-SDK)**.
