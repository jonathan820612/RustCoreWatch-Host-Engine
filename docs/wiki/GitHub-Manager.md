# 🐙 GitHub Manager

![GitHub Manager](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/github-manager.png)

Menu location: **`💻 Dev & Work`** → **`🐙 GitHub Manager`**.

---

## Functions & Features
- **Local Workspace Repository Scanner**: Scans your configured projects directory (**Settings → Directories → Projects Root**) and detects Git working trees.
- **Live Repo Status**: Shows active branch, ahead/behind commit counts, dirty/staged file count, and last commit summary.
- **Quick Developer Actions**:
  - **Open in VS Code** / configured editor
  - **Open Terminal** at repository root
  - **`git fetch` / `git pull`** directly from the card
  - **Custom Per-Project Build (`🔨 Set Build` / `🔨 Build` / `⚙️`)**: Configure a build script (`.ps1`, `.bat`, `.cmd`, `.py`) or compiler/runner (`Cargo`, `dotnet`, `npm`, `MSBuild`, `CMake`, `Make`, or a custom executable) plus optional arguments and a custom button label per repository. Clicking **`🔨 Build`** launches the build visibly in Windows Terminal (`wt.exe`) or PowerShell/CMD at that repository's root so you can monitor live output.
- **Clone & Releases**:
  - Clone any repository URL or signed-in GitHub repository into your workspace root.
  - Browse repository GitHub Releases, tags, and release assets (uses Windows DPAPI-encrypted GitHub token when signed in or `gh` CLI).
