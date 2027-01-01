# 🕹️ Input & HID Lab *(Gamepad, ANSI Keyboard, Mouse & Generic HID)*

![Input & HID Diagnostics Lab](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/input-and-hid-lab.png)

Menu location: **`🎮 Gaming`** → **`🕹️ Input & HID Lab`**.

> [!NOTE]
> **Privacy & Foreground-Only Guardrail:** Raw Input capture (`RIM_TYPEMOUSE`, `RIM_TYPEKEYBOARD`, `RIM_TYPEHID`) only activates while **Input & HID Lab** is open and the RustCoreWatch window is the active foreground window (`GetForegroundWindow()`). Capture automatically pauses on tab switch, window blur, or minimize, and typed keys are never logged or saved to disk.

> [!IMPORTANT]
> **Strict Anti-Cheat Safe Mode:** Whenever **Riot Vanguard**, **Easy Anti-Cheat**, **BattlEye**, **EA Javelin**, **FACEIT**, or **ACE** is detected running, CoreWatch automatically pauses and blocks global Raw Input (`RIDEV_INPUTSINK`) capture and disconnects any active **ViGEmBus** virtual controller bridge (indicated by the **`🛡️ AC Safe`** header badge). See **[Anti-Cheat Safety & Guardrails](https://github.com/jonathan820612/RustCoreWatch-Host-Engine/wiki/Anti-Cheat-Safety)**.

---

## Sub-Tabs & Diagnostics Tools

### 1. `🎮 Gamepad`
- **Interactive Virtual Controller Visualizer**: Live SVG controller shells with automatic or manual layout selection for **PlayStation (PS1, PS2, PS3, PS4 DualShock 4, PS5 DualSense)**, **Xbox**, and **Nintendo Switch**, highlighting all buttons, triggers, bumpers, D-pad, thumbsticks, **Touchpad**, and **Mic Mute**.
- **Native PlayStation + Multi-Controller Support**: Direct Win32 Raw Input HID decoding for PS4 DualShock 4 (USB & Bluetooth) and PS5 DualSense fused at **60 FPS** alongside Xbox XInput — allowing Xbox + PlayStation controllers to be tested simultaneously without axis/trigger cross-talk, complete with a **Player 1–4 Roster** and **★ Make P1** priority assignment.
- **Stick Drift, Circularity & Triggers**: Left/right stick X/Y drift rings, 360° circularity error %, `0–100%` analog trigger throw peaks, switch chatter detection, dual-motor XInput rumble tests (3s max safety cap), and optional **250 Hz ViGEmBus Virtual Xbox 360 Bridge** + DirectInput calibration *(automatically paused when an anti-cheat is active)*.

### 2. `⌨️ Keyboard (ANSI)`
- **Virtual ANSI Layouts**: Switch between **ANSI 104 (Full-Size)**, **ANSI 87 (TKL)**, and **ANSI 65% (68-Key)** with proportional keycaps (`2.25u` / `2.75u` Shift, `6.25u` Space, Numpad `2u` Enter/`+`).
- **Sweep Mode & NKRO**: Tracks simultaneous key rollover (`Current` & `Max NKRO`), shades every verified key (`Tested X / Total`), flags sub-`35 ms` switch bounce/chatter, and displays live actuation hold durations (`ms`).
- **Key Lock *(Full Hotkey Deactivation)***: Enabled by default on the Keyboard tab (**`Raw Input · Hotkeys Locked`**). Deactivates app shortcuts, WebView2 browser accelerators (`ICoreWebView2Settings3`: `F5`, `F12`, `Ctrl+F`, `Ctrl+P`, `Ctrl+R`, `Ctrl+/-`), and Win32 keyboard hotkeys (`RIDEV_NOHOTKEYS`, `Alt+Space` / `SC_KEYMENU`, Blackbox `Ctrl+Shift+F9`, and capture-phase `keydown`/`keyup`/`keypress` + keyboard-only `contextmenu`) while keeping all **mouse controls active**. Auto-blurs layout/toggle controls on interaction and restores all hotkeys when unchecked, unfocused, or switching tabs. *(Windows-reserved chords like `Ctrl+Alt+Del`, `Win+L`, and `Alt+Tab` remain OS-handled without low-level hooks for anti-cheat safety.)*

### 3. `🖱️ Mouse`
- **Interactive Virtual Mouse & Trail Canvas**: Highlights `LMB`, `RMB`, `MMB`, `X1/X2` side buttons, vertical/horizontal scroll wheel, and renders raw relative deltas to reveal angle snapping or jitter.
- **Polling Rate Scope & Chatter (`< 40 ms`)**: Microsecond `QueryPerformanceCounter` interval histogram (`125–8000 Hz`, Peak, Avg, P99, Jitter `σ`) and per-button double-click fault detection.
- **DPI / CPI Ruler Calibration**: Zero the raw count counter and slide the mouse by a physical ruler distance (`cm` or `in`) to measure true effective sensor DPI vs target.

### 4. `🕹️ HID / Joystick`
- **Native `HidP_*` Descriptor Parser**: Dynamically discovers axes (`X/Y/Z/Rx/Ry/Rz/Slider/Dial`), 8-way POV Hat Switch compass, and numbered button matrices for any HID joystick, HOTAS, throttle, or racing wheel.
- **Live Raw Report Hex Inspector**: Displays up to 64 bytes of the latest HID input report and highlights bytes that changed since the previous packet.

### 5. `⏱️ Latency & Tests`
- **Hardware Polling & OS-to-Frame Pipeline Scope**: Side-by-side QPC hardware packet intervals, OS event → `requestAnimationFrame` paint delivery latency (`ms`), and display refresh rate estimate.
- **5-Trial Human Reaction Time Bench**: Visual (+ optional Web Audio cue) reflex benchmark supporting Mouse Click, `Space`, or any Gamepad button with Average, Best, Worst, and Spread (`σ ms`).
