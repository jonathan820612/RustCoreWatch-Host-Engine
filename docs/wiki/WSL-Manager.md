# 🐧 WSL Manager

![WSL Manager](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/wsl-manager.png)

Menu location: **`💻 Dev & Work`** → **`🐧 WSL Manager`**.

---

## Functions & Features
- **Installed Distros Inventory**: Decodes UTF-16LE `wsl.exe -l -v` output reliably with distro name, Running/Stopped state, WSL version (`WSL 1` / `WSL 2`), default marker, and `.vhdx` virtual disk footprint.
- **Distro Controls**:
  - **Launch Shell** directly inside Windows Terminal / PowerShell
  - **Terminate Distro** / **Shutdown All WSL**
  - **Set Default Distro**
  - **Compact VHDX**: Reclaims unused sparse space from ext4 `.vhdx` images cleanly
  - **Export / Import `.tar` Backups** and **Unregister**
- **Online Catalog**: Browse installable Linux distributions (`wsl --list --online`) and install with 1 click into your configured **WSL Install Root**.
- **`.wslconfig` Editor**: Safely edits memory caps, processor limits, swap size, and networking modes in `%USERPROFILE%\.wslconfig` while preserving comments and unknown settings.
