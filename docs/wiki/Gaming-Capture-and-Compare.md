# 📊 Gaming Capture & Compare (90s Frametime Blackbox)

![Game Capture & Compare](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/gaming-capture-compare.png)

Menu location: **`🎮 Gaming` → `📊 Gaming Capture & Compare`**.

---

## Overview

**Gaming Capture & Compare** is a zero-idle, 90-second rolling performance recorder using native Win32 **ETW (`Microsoft-Windows-DXGI`)** and DWM frame timing — capturing stutters and 1% lows without injecting any DLLs or hooks into your games.

---

## Key Features

- **Zero-Idle 90s Rolling Buffer & `Ctrl+Shift+F9` Stamp**:
  - Stays parked until armed. Press **`Ctrl+Shift+F9`** right after a hitch or stutter to freeze and save the last 90 seconds of frametime deltas, CPU/GPU temps, clocks, throttling flags, and background CPU/disk spikes.
- **Ranked Stutter Suspects + UltimaDiagX Correlation**:
  - Automatically correlates frame spikes with background process bursts, thermal/power throttling, and recent **UltimaDiagX** driver/system events.
- **Before / After A/B Comparison**:
  - Compare two captured runs side-by-side (`Baseline` vs `After Tweak`) to verify whether driver updates, Game Profiles, or fan/power changes actually improved average FPS and 1% lows.
- **Anti-Cheat Safe by Design**: Uses read-only kernel ETW events — zero game-process memory reads, zero DLL injection, and zero graphics API hooks.
