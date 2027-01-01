# 🎮 Game Profiles (CPU Topology, EcoQoS & Triggers)

![Per-Game Performance Profiles](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/game-profiles.png)

Menu location: **`🎮 Gaming` → `🎮 Game Profiles`**.

---

## Overview

**Game Profiles** automatically optimizes Windows CPU scheduling, power plans, and background priority when you launch specific games or creative workloads — and cleanly reverts every setting back to your baseline when you exit.

---

## Key Features

- **Hybrid Intel (P-Core / E-Core) & AMD X3D Dual-CCD Topology Routing**:
  - Automatically detects Hybrid Intel architectures (`P-Cores` vs `E-Cores`) and dual-CCD AMD Ryzen X3D CPUs (`CCD0` 3D V-Cache vs `CCD1` frequency CCD) so games stay on optimal cores.
- **EcoQoS Background Throttling**:
  - Applies Windows **EcoQoS** (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) to non-critical background apps while a game profile is active.
- **Automatic Process Triggers & Clean Revert**:
  - Bind any profile to a game executable (e.g., `eldenring.exe`). Profiles activate automatically on launch and restore your exact pre-game baseline (with per-setting receipts) on exit.
- **Strict Anti-Cheat Safe Mode**:
  - Automatically pauses `OpenProcess(PROCESS_SET_INFORMATION)` affinity/priority tuning whenever **Riot Vanguard**, **Easy Anti-Cheat**, **BattlEye**, **EA Javelin**, **FACEIT**, or **ACE** is active. See **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**.
