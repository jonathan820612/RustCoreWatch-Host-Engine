"use strict";

function createInputLab(invoke, opts = {}) {
    const byId = (id) => document.getElementById(id);
    const show = (id, text) => { const el = byId(id); if (el) el.textContent = text; };
    const toast = (msg, tone = "info", ms = 2400) => window.showToast?.(msg, tone, ms);
    const SVG_NS = "http://www.w3.org/2000/svg";

    function el(tag, cls = "", text = "") {
        const n = document.createElement(tag);
        if (cls) n.className = cls;
        if (text !== "") n.textContent = text;
        return n;
    }

    function svgEl(tag, attrs = {}, text = "") {
        const n = document.createElementNS(SVG_NS, tag);
        for (const [k, v] of Object.entries(attrs)) {
            n.setAttribute(k, String(v));
        }
        if (text !== "") n.textContent = text;
        return n;
    }

    function pill(text, tone = "neutral") {
        const map = { ok: "diag-ok", warn: "diag-warn", crit: "diag-crit", info: "task-proto-tcp", neutral: "diag-neutral" };
        return el("span", "diag-pill " + (map[tone] || "diag-neutral"), text);
    }

    function kpiChip(label, value, tone = "") {
        const chip = el("span", "mod-kpi-chip" + (tone ? " is-" + tone : ""));
        chip.append(document.createTextNode(label + ": "), el("strong", "", String(value)));
        return chip;
    }

    // =========================================================================
    // 1. STATE & SUB-TAB LIFECYCLE (FOREGROUND-ONLY RAW INPUT)
    // =========================================================================
    let isVisible = false;
    let activePane = "gamepad";
    let pollTimer = null;
    let pollInFlight = false;
    let lastSnap = null;
    let rawCaptureActive = false;

    const statusBanner = () => opts.onStatus?.() || byId("gp-status");

    function desiredCaptureFlags(pane) {
        if (pane === "gamepad") return { kb: false, mouse: false, hid: true };
        if (pane === "keyboard") return { kb: true, mouse: false, hid: false };
        if (pane === "mouse") return { kb: false, mouse: true, hid: false };
        if (pane === "hid") return { kb: false, mouse: false, hid: true };
        if (pane === "latency") return { kb: true, mouse: true, hid: true };
        return { kb: false, mouse: false, hid: false };
    }

    async function syncCaptureState() {
        const shouldRun = isVisible && !document.hidden && document.hasFocus();
        const flags = desiredCaptureFlags(activePane);
        const needRaw = shouldRun && (flags.kb || flags.mouse || flags.hid);

        if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }

        if (!needRaw) {
            if (rawCaptureActive) {
                rawCaptureActive = false;
                try { await invoke("input_lab_stop"); } catch { /* ignore */ }
            }
            updateForegroundBadge(false, !shouldRun);
            return;
        }

        try {
            const suppressHotkeys = Boolean(flags.kb && activePane === "keyboard" && captureKeyLock);
            const st = await invoke("input_lab_start", {
                captureKeyboard: flags.kb,
                captureMouse: flags.mouse,
                captureHid: flags.hid,
                suppressHotkeys
            });
            rawCaptureActive = Boolean(st?.active);
            updateForegroundBadge(rawCaptureActive, false, st?.message);
            void pollNow();
            const intervalMs = activePane === "gamepad" ? 16 : 33;
            pollTimer = setInterval(() => {
                if (isVisible && !document.hidden && document.hasFocus()) void pollNow();
            }, intervalMs);
        } catch (err) {
            rawCaptureActive = false;
            updateForegroundBadge(false, false, String(err));
        }
    }

    function updateForegroundBadge(active, pausedForFocus, message = "") {
        const badge = byId("il-capture-badge");
        if (badge) {
            if (activePane === "gamepad") {
                if (pausedForFocus) {
                    badge.className = "diag-pill diag-warn";
                    badge.textContent = "Paused (Unfocused)";
                } else if (active) {
                    badge.className = "diag-pill diag-ok";
                    badge.textContent = "Raw HID + XInput Live";
                } else {
                    badge.className = "diag-pill task-proto-tcp";
                    badge.textContent = "XInput + W3C Live";
                }
            } else if (pausedForFocus) {
                badge.className = "diag-pill diag-warn";
                badge.textContent = "Paused (Unfocused)";
            } else if (active) {
                badge.className = "diag-pill diag-ok";
                badge.textContent = (activePane === "keyboard" && captureKeyLock)
                    ? "Raw Input · Hotkeys Locked"
                    : "Raw Input · Foreground Only";
            } else {
                badge.className = "diag-pill diag-neutral";
                badge.textContent = "Raw Input Standby";
            }
        }
        if (message && activePane !== "gamepad") {
            const s = statusBanner();
            if (s) s.textContent = message;
        }
    }

    function setPane(pane) {
        const valid = ["gamepad", "keyboard", "mouse", "hid", "latency"];
        activePane = valid.includes(pane) ? pane : "gamepad";
        for (const btn of document.querySelectorAll("[data-input-pane]")) {
            const match = btn.dataset.inputPane === activePane;
            btn.classList.toggle("active", match);
            btn.setAttribute("aria-selected", match ? "true" : "false");
        }
        for (const id of valid) {
            const panel = byId(`input-pane-${id}`);
            if (panel) panel.hidden = id !== activePane;
        }
        if (activePane === "keyboard" && captureKeyLock && !isTextEntryFocused()) {
            document.activeElement?.blur?.();
        }
        void syncCaptureState();
        if (activePane === "mouse") drawMouseTrail();
        if (activePane === "latency") drawPollingChart("il-lat-poll-canvas", getLatencySourceStats());
    }

    for (const btn of document.querySelectorAll("[data-input-pane]")) {
        btn.addEventListener("click", () => setPane(btn.dataset.inputPane));
    }

    window.addEventListener("focus", () => { if (isVisible) void syncCaptureState(); });
    window.addEventListener("blur", () => {
        domPressedKeys.clear();
        if (isVisible) void syncCaptureState();
    });
    document.addEventListener("visibilitychange", () => {
        if (document.hidden) domPressedKeys.clear();
        if (isVisible) void syncCaptureState();
    });

    // =========================================================================
    // 2. INTERACTIVE VIRTUAL SVG GAMEPAD (XBOX / PS1-PS5 / SWITCH)
    // =========================================================================
    const gpSvgMap = {};
    let gpShellMode = "auto";
    let renderedShellStyle = "";
    let lastInpForShell = null;

    const SHELL_LABELS = {
        xbox:   { b0: "A", b1: "B", b2: "X", b3: "Y", l1: "LB", r1: "RB", l2: "LT", r2: "RT", b8: "VIEW", b9: "MENU", b16: "XBOX" },
        ps5:    { b0: "✕", b1: "○", b2: "□", b3: "△", l1: "L1", r1: "R1", l2: "L2", r2: "R2", b8: "CREATE", b9: "OPT", b16: "PS", b17: "TOUCHPAD", b18: "MIC" },
        ps4:    { b0: "✕", b1: "○", b2: "□", b3: "△", l1: "L1", r1: "R1", l2: "L2", r2: "R2", b8: "SHARE", b9: "OPT", b16: "PS", b17: "TOUCHPAD" },
        ps3:    { b0: "✕", b1: "○", b2: "□", b3: "△", l1: "L1", r1: "R1", l2: "L2", r2: "R2", b8: "SELECT", b9: "START", b16: "PS" },
        ps2:    { b0: "✕", b1: "○", b2: "□", b3: "△", l1: "L1", r1: "R1", l2: "L2", r2: "R2", b8: "SELECT", b9: "START", b16: "ANALOG" },
        ps1:    { b0: "✕", b1: "○", b2: "□", b3: "△", l1: "L1", r1: "R1", l2: "L2", r2: "R2", b8: "SELECT", b9: "START" },
        switch: { b0: "B", b1: "A", b2: "Y", b3: "X", l1: "L", r1: "R", l2: "ZL", r2: "ZR", b8: "−", b9: "+", b16: "HOME" }
    };

    function resolveShellStyle(inp) {
        if (gpShellMode !== "auto") return gpShellMode;
        const det = inp?.detectedShellStyle;
        return SHELL_LABELS[det] ? det : "xbox";
    }

    function buildGamepadSvg(style = "xbox") {
        const host = byId("il-gamepad-svg-host");
        if (!host) return;
        for (const k of Object.keys(gpSvgMap)) delete gpSvgMap[k];
        renderedShellStyle = SHELL_LABELS[style] ? style : "xbox";
        const labels = SHELL_LABELS[renderedShellStyle];
        const isPs = renderedShellStyle.startsWith("ps");

        const svg = svgEl("svg", { viewBox: "0 0 560 315", class: "il-device-svg", role: "img", "aria-label": "Interactive virtual controller visualizer" });

        // Silhouette body + handles
        svg.append(
            svgEl("path", {
                class: "il-svg-body",
                d: "M150,78 C178,70 382,70 410,78 C452,90 486,144 494,218 C498,256 476,282 444,282 C416,282 396,246 376,222 C356,214 204,214 184,222 C164,246 144,282 116,282 C84,282 62,256 66,218 C74,144 108,90 150,78 Z"
            })
        );

        // Triggers (LT/RT or L2/R2) proportional fill + Bumpers (LB/RB or L1/R1)
        const mkTrigger = (x, id, label) => {
            const g = svgEl("g", { class: "il-svg-part", id: `gpv-t-${id}` });
            const bg = svgEl("rect", { x, y: 16, width: 78, height: 22, rx: 6, class: "il-svg-key" });
            const fill = svgEl("rect", { x: x + 2, y: 18, width: 0, height: 18, rx: 4, class: "il-svg-trigger-fill" });
            const txt = svgEl("text", { x: x + 39, y: 31, class: "il-svg-label" }, label);
            g.append(bg, fill, txt);
            gpSvgMap[`t_${id}`] = { g, fill, txt, maxW: 74 };
            return g;
        };
        const mkBumper = (x, btnIdx, labelKey) => {
            const rect = svgEl("rect", { x, y: 46, width: 88, height: 22, rx: 9, class: "il-svg-key" });
            const txt = svgEl("text", { x: x + 44, y: 61, class: "il-svg-label" }, labels[labelKey]);
            gpSvgMap[`b_${btnIdx}`] = rect;
            gpSvgMap[`lbl_${labelKey}`] = txt;
            return [rect, txt];
        };
        svg.append(mkTrigger(118, "lt", `${labels.l2} 0%`), mkTrigger(364, "rt", `${labels.r2} 0%`));
        svg.append(...mkBumper(113, 4, "l1"), ...mkBumper(359, 5, "r1"));

        // Analog Sticks (symmetrical lower on PS2-PS5, omitted on PS1, asymmetric on Xbox/Switch)
        const mkStick = (cx, cy, btnIdx, tag) => {
            const sock = svgEl("circle", { cx, cy, r: 34, class: "il-svg-socket" });
            const cross = svgEl("path", { d: `M${cx - 28},${cy} H${cx + 28} M${cx},${cy - 28} V${cy + 28}`, class: "il-svg-crosshair" });
            const cap = svgEl("circle", { cx, cy, r: 19, class: "il-svg-stick-cap" });
            const txt = svgEl("text", { x: cx, y: cy + 4, class: "il-svg-label" }, tag);
            svg.append(sock, cross, cap, txt);
            gpSvgMap[`stick_${tag}`] = { cx, cy, cap, txt, radius: 18 };
            gpSvgMap[`b_${btnIdx}`] = cap;
        };
        if (renderedShellStyle !== "ps1") {
            if (isPs) {
                mkStick(214, 196, 10, "L3");
                mkStick(346, 196, 11, "R3");
            } else {
                mkStick(162, 134, 10, "L3");
                mkStick(334, 190, 11, "R3");
            }
        }

        // D-Pad (12=Up, 13=Down, 14=Left, 15=Right)
        const dCx = isPs ? 156 : 218;
        const dCy = isPs ? 136 : 190;
        const dPads = [
            [12, `M${dCx - 10},${dCy - 10} v-22 h20 v22 z`, "▲", dCx, dCy - 18],
            [13, `M${dCx - 10},${dCy + 10} v22 h20 v-22 z`, "▼", dCx, dCy + 25],
            [14, `M${dCx - 10},${dCy - 10} h-22 v20 h22 z`, "◀", dCx - 21, dCy + 4],
            [15, `M${dCx + 10},${dCy - 10} h22 v20 h-22 z`, "▶", dCx + 21, dCy + 4]
        ];
        svg.append(svgEl("rect", { x: dCx - 10, y: dCy - 10, width: 20, height: 20, class: "il-svg-socket" }));
        for (const [idx, d, glyph, tx, ty] of dPads) {
            const p = svgEl("path", { d, class: "il-svg-key" });
            const t = svgEl("text", { x: tx, y: ty, class: "il-svg-label il-svg-sm" }, glyph);
            svg.append(p, t);
            gpSvgMap[`b_${idx}`] = p;
        }

        // Face Buttons (0=Down/A/Cross, 1=Right/B/Circle, 2=Left/X/Square, 3=Up/Y/Triangle)
        const fCx = 402, fCy = 136;
        const faceColors = isPs
            ? ["#60a5fa", "#f87171", "#f472b6", "#4ade80"]
            : ["#4ade80", "#f87171", "#60a5fa", "#facc15"];
        const faces = [
            [0, fCx, fCy + 28, "b0", faceColors[0]],
            [1, fCx + 28, fCy, "b1", faceColors[1]],
            [2, fCx - 28, fCy, "b2", faceColors[2]],
            [3, fCx, fCy - 28, "b3", faceColors[3]]
        ];
        for (const [idx, x, y, lkey, tint] of faces) {
            const c = svgEl("circle", { cx: x, cy: y, r: 14, class: "il-svg-key", style: `--gp-tint:${tint}` });
            const t = svgEl("text", { x, y: y + 4, class: "il-svg-label" }, labels[lkey]);
            svg.append(c, t);
            gpSvgMap[`b_${idx}`] = c;
            gpSvgMap[`lbl_${lkey}`] = t;
        }

        // Center Controls: Touchpad for PS4/PS5, Select/Start/PS/Analog for PS1-PS3, View/Xbox/Menu for Xbox/Switch
        if (renderedShellStyle === "ps4" || renderedShellStyle === "ps5") {
            const tp = svgEl("rect", { x: 222, y: 84, width: 116, height: 54, rx: 8, class: "il-svg-key il-svg-touchpad" });
            const tpLbl = svgEl("text", { x: 280, y: 115, class: "il-svg-label il-svg-xs" }, labels.b17);
            svg.append(tp, tpLbl);
            gpSvgMap.b_17 = tp;
            gpSvgMap.lbl_b17 = tpLbl;

            if (renderedShellStyle === "ps4") {
                svg.append(svgEl("rect", { x: 230, y: 86, width: 100, height: 4, rx: 2, class: "il-svg-lightbar" }));
            }

            const shareBtn = svgEl("rect", { x: 196, y: 92, width: 18, height: 28, rx: 6, class: "il-svg-key" });
            const shareLbl = svgEl("text", { x: 205, y: 132, class: "il-svg-label il-svg-xs" }, labels.b8);
            const optBtn = svgEl("rect", { x: 346, y: 92, width: 18, height: 28, rx: 6, class: "il-svg-key" });
            const optLbl = svgEl("text", { x: 355, y: 132, class: "il-svg-label il-svg-xs" }, labels.b9);
            const psBtn = svgEl("circle", { cx: 280, cy: 162, r: 13, class: "il-svg-key" });
            const psLbl = svgEl("text", { x: 280, y: 165.5, class: "il-svg-label il-svg-xs" }, labels.b16);
            svg.append(shareBtn, shareLbl, optBtn, optLbl, psBtn, psLbl);
            gpSvgMap.b_8 = shareBtn;
            gpSvgMap.lbl_b8 = shareLbl;
            gpSvgMap.b_9 = optBtn;
            gpSvgMap.lbl_b9 = optLbl;
            gpSvgMap.b_16 = psBtn;
            gpSvgMap.lbl_b16 = psLbl;

            if (renderedShellStyle === "ps5") {
                const micBtn = svgEl("rect", { x: 266, y: 184, width: 28, height: 14, rx: 5, class: "il-svg-key" });
                const micLbl = svgEl("text", { x: 280, y: 194, class: "il-svg-label il-svg-xs" }, labels.b18);
                svg.append(micBtn, micLbl);
                gpSvgMap.b_18 = micBtn;
                gpSvgMap.lbl_b18 = micLbl;
            }
        } else if (renderedShellStyle === "ps1") {
            const selBtn = svgEl("rect", { x: 230, y: 128, width: 34, height: 14, rx: 4, class: "il-svg-key" });
            const selLbl = svgEl("text", { x: 247, y: 154, class: "il-svg-label il-svg-xs" }, labels.b8);
            const stBtn = svgEl("rect", { x: 296, y: 128, width: 34, height: 14, rx: 4, class: "il-svg-key" });
            const stLbl = svgEl("text", { x: 313, y: 154, class: "il-svg-label il-svg-xs" }, labels.b9);
            svg.append(selBtn, selLbl, stBtn, stLbl);
            gpSvgMap.b_8 = selBtn;
            gpSvgMap.lbl_b8 = selLbl;
            gpSvgMap.b_9 = stBtn;
            gpSvgMap.lbl_b9 = stLbl;
        } else {
            const centers = [[8, 240, 126, 13, "b8"], [16, 280, 122, 15, "b16"], [9, 320, 126, 13, "b9"]];
            for (const [idx, x, y, r, lkey] of centers) {
                const c = svgEl("circle", { cx: x, cy: y, r, class: "il-svg-key" });
                const t = svgEl("text", { x, y: y + 3.5, class: "il-svg-label il-svg-xs" }, labels[lkey]);
                svg.append(c, t);
                gpSvgMap[`b_${idx}`] = c;
                gpSvgMap[`lbl_${lkey}`] = t;
            }
        }

        host.replaceChildren(svg);
    }

    byId("gp-shell-select")?.addEventListener("change", (ev) => {
        gpShellMode = ev.currentTarget.value || "auto";
        buildGamepadSvg(resolveShellStyle(lastInpForShell));
        if (lastInpForShell) updateGamepadVisual(lastInpForShell);
    });

    function updateGamepadVisual(inp) {
        lastInpForShell = inp || null;
        const targetStyle = resolveShellStyle(inp);
        if (!renderedShellStyle || renderedShellStyle !== targetStyle) {
            buildGamepadSvg(targetStyle);
        }
        const lt = Math.max(0, Math.min(1, inp?.lt ?? 0));
        const rt = Math.max(0, Math.min(1, inp?.rt ?? 0));
        const labels = SHELL_LABELS[renderedShellStyle] || SHELL_LABELS.xbox;

        const ltCal = Boolean(inp?.ltCalibrated);
        const rtCal = Boolean(inp?.rtCalibrated);
        if (gpSvgMap.t_lt) {
            gpSvgMap.t_lt.fill.setAttribute("width", String(Math.round(gpSvgMap.t_lt.maxW * lt)));
            gpSvgMap.t_lt.txt.textContent = `${labels.l2} ${Math.round(lt * 100)}%${ltCal ? " ✓" : ""}`;
            gpSvgMap.t_lt.g.classList.toggle("is-pressed", lt > 0.08);
            gpSvgMap.t_lt.g.classList.toggle("is-calibrated", ltCal);
        }
        if (gpSvgMap.t_rt) {
            gpSvgMap.t_rt.fill.setAttribute("width", String(Math.round(gpSvgMap.t_rt.maxW * rt)));
            gpSvgMap.t_rt.txt.textContent = `${labels.r2} ${Math.round(rt * 100)}%${rtCal ? " ✓" : ""}`;
            gpSvgMap.t_rt.g.classList.toggle("is-pressed", rt > 0.08);
            gpSvgMap.t_rt.g.classList.toggle("is-calibrated", rtCal);
        }
        const moveStick = (tag, x, y) => {
            const s = gpSvgMap[`stick_${tag}`];
            if (!s) return;
            const nx = s.cx + Math.max(-1, Math.min(1, x)) * s.radius;
            const ny = s.cy + Math.max(-1, Math.min(1, y)) * s.radius;
            s.cap.setAttribute("cx", nx.toFixed(1));
            s.cap.setAttribute("cy", ny.toFixed(1));
            s.txt.setAttribute("x", nx.toFixed(1));
            s.txt.setAttribute("y", (ny + 4).toFixed(1));
        };
        moveStick("L3", inp?.lx ?? 0, inp?.ly ?? 0);
        moveStick("R3", inp?.rx ?? 0, inp?.ry ?? 0);

        for (const b of (inp?.btns || [])) {
            const node = gpSvgMap[`b_${b.idx}`];
            if (node) node.classList.toggle("is-pressed", Boolean(b.pressed));
        }
    }

    // =========================================================================
    // 3. ANSI KEYBOARD VISUALIZER (104 FULL / 87 TKL / 65%)
    // =========================================================================
    // Each row uses u-widths so ANSI stagger (1.5u Tab, 1.75u Caps, 2.25u LShift,
    // 2.75u RShift, 6.25u Space) renders accurately.
    const K = (code, label, u = 1, extra = "") => ({ code, label, u, extra });
    const G = (u) => ({ gap: u });

    const ANSI_MAIN_ROWS = [
        [K("Escape", "Esc"), G(1), K("F1", "F1"), K("F2", "F2"), K("F3", "F3"), K("F4", "F4"), G(0.5), K("F5", "F5"), K("F6", "F6"), K("F7", "F7"), K("F8", "F8"), G(0.5), K("F9", "F9"), K("F10", "F10"), K("F11", "F11"), K("F12", "F12")],
        [K("Backquote", "` ~"), K("Digit1", "1"), K("Digit2", "2"), K("Digit3", "3"), K("Digit4", "4"), K("Digit5", "5"), K("Digit6", "6"), K("Digit7", "7"), K("Digit8", "8"), K("Digit9", "9"), K("Digit0", "0"), K("Minus", "-"), K("Equal", "="), K("Backspace", "Backspace", 2)],
        [K("Tab", "Tab", 1.5), K("KeyQ", "Q"), K("KeyW", "W"), K("KeyE", "E"), K("KeyR", "R"), K("KeyT", "T"), K("KeyY", "Y"), K("KeyU", "U"), K("KeyI", "I"), K("KeyO", "O"), K("KeyP", "P"), K("BracketLeft", "["), K("BracketRight", "]"), K("Backslash", "\\ |", 1.5)],
        [K("CapsLock", "Caps", 1.75), K("KeyA", "A"), K("KeyS", "S"), K("KeyD", "D"), K("KeyF", "F"), K("KeyG", "G"), K("KeyH", "H"), K("KeyJ", "J"), K("KeyK", "K"), K("KeyL", "L"), K("Semicolon", ";"), K("Quote", "'"), K("Enter", "Enter", 2.25)],
        [K("ShiftLeft", "Shift", 2.25), K("KeyZ", "Z"), K("KeyX", "X"), K("KeyC", "C"), K("KeyV", "V"), K("KeyB", "B"), K("KeyN", "N"), K("KeyM", "M"), K("Comma", ","), K("Period", "."), K("Slash", "/"), K("ShiftRight", "Shift", 2.75)],
        [K("ControlLeft", "Ctrl", 1.25), K("MetaLeft", "Win", 1.25), K("AltLeft", "Alt", 1.25), K("Space", "Space", 6.25), K("AltRight", "Alt", 1.25), K("MetaRight", "Win", 1.25), K("ContextMenu", "Menu", 1.25), K("ControlRight", "Ctrl", 1.25)]
    ];

    const ANSI_NAV_ROWS = [
        [K("PrintScreen", "PrtSc"), K("ScrollLock", "ScrLk"), K("Pause", "Pause")],
        [K("Insert", "Ins"), K("Home", "Home"), K("PageUp", "PgUp")],
        [K("Delete", "Del"), K("End", "End"), K("PageDown", "PgDn")],
        [G(3)],
        [G(1), K("ArrowUp", "↑"), G(1)],
        [K("ArrowLeft", "←"), K("ArrowDown", "↓"), K("ArrowRight", "→")]
    ];

    const ANSI_NUMPAD_KEYS = [
        K("NumLock", "Num", 1, "r1 c1"), K("NumpadDivide", "/", 1, "r1 c2"), K("NumpadMultiply", "*", 1, "r1 c3"), K("NumpadSubtract", "-", 1, "r1 c4"),
        K("Numpad7", "7", 1, "r2 c1"), K("Numpad8", "8", 1, "r2 c2"), K("Numpad9", "9", 1, "r2 c3"), K("NumpadAdd", "+", 1, "r2 span-r2 c4"),
        K("Numpad4", "4", 1, "r3 c1"), K("Numpad5", "5", 1, "r3 c2"), K("Numpad6", "6", 1, "r3 c3"),
        K("Numpad1", "1", 1, "r4 c1"), K("Numpad2", "2", 1, "r4 c2"), K("Numpad3", "3", 1, "r4 c3"), K("NumpadEnter", "Ent", 1, "r4 span-r2 c4"),
        K("Numpad0", "0", 2, "r5 span-c2 c1"), K("NumpadDecimal", ".", 1, "r5 c3")
    ];

    const ANSI_65_ROWS = [
        [K("Escape", "Esc"), K("Digit1", "1"), K("Digit2", "2"), K("Digit3", "3"), K("Digit4", "4"), K("Digit5", "5"), K("Digit6", "6"), K("Digit7", "7"), K("Digit8", "8"), K("Digit9", "9"), K("Digit0", "0"), K("Minus", "-"), K("Equal", "="), K("Backspace", "Backspace", 2), K("Delete", "Del")],
        [K("Tab", "Tab", 1.5), K("KeyQ", "Q"), K("KeyW", "W"), K("KeyE", "E"), K("KeyR", "R"), K("KeyT", "T"), K("KeyY", "Y"), K("KeyU", "U"), K("KeyI", "I"), K("KeyO", "O"), K("KeyP", "P"), K("BracketLeft", "["), K("BracketRight", "]"), K("Backslash", "\\ |", 1.5), K("Home", "Home")],
        [K("CapsLock", "Caps", 1.75), K("KeyA", "A"), K("KeyS", "S"), K("KeyD", "D"), K("KeyF", "F"), K("KeyG", "G"), K("KeyH", "H"), K("KeyJ", "J"), K("KeyK", "K"), K("KeyL", "L"), K("Semicolon", ";"), K("Quote", "'"), K("Enter", "Enter", 2.25), K("PageUp", "PgUp")],
        [K("ShiftLeft", "Shift", 2.25), K("KeyZ", "Z"), K("KeyX", "X"), K("KeyC", "C"), K("KeyV", "V"), K("KeyB", "B"), K("KeyN", "N"), K("KeyM", "M"), K("Comma", ","), K("Period", "."), K("Slash", "/"), K("ShiftRight", "Shift", 1.75), K("ArrowUp", "↑"), K("PageDown", "PgDn")],
        [K("ControlLeft", "Ctrl", 1.25), K("MetaLeft", "Win", 1.25), K("AltLeft", "Alt", 1.25), K("Space", "Space", 6.25), K("AltRight", "Alt", 1), K("ControlRight", "Ctrl", 1), G(1), K("ArrowLeft", "←"), K("ArrowDown", "↓"), K("ArrowRight", "→")]
    ];

    let kbLayout = "ansi104";
    let sweepMode = true;
    let captureKeyLock = true;
    const kbKeyNodes = new Map();
    const domPressedKeys = new Set();
    const domTestedKeys = new Set();
    let domMaxRollover = 0;

    function makeKeyNode(item) {
        if (item.gap) {
            const gap = el("div", "ikb-gap");
            gap.style.setProperty("--u", String(item.gap));
            return gap;
        }
        const key = el("div", "ikb-key" + (item.extra ? " " + item.extra : ""), item.label);
        key.dataset.code = item.code;
        key.style.setProperty("--u", String(item.u || 1));
        key.title = item.code;
        kbKeyNodes.set(item.code, key);
        return key;
    }

    function renderKeyboardLayout() {
        const host = byId("il-kb-board");
        if (!host) return;
        kbKeyNodes.clear();
        host.className = `ikb-board layout-${kbLayout}`;

        if (kbLayout === "ansi65") {
            const cluster = el("div", "ikb-cluster ikb-main");
            for (const row of ANSI_65_ROWS) {
                const r = el("div", "ikb-row");
                for (const item of row) r.append(makeKeyNode(item));
                cluster.append(r);
            }
            host.replaceChildren(cluster);
        } else {
            const mainCluster = el("div", "ikb-cluster ikb-main");
            ANSI_MAIN_ROWS.forEach((row, idx) => {
                const r = el("div", "ikb-row" + (idx === 0 ? " is-fn-row" : ""));
                for (const item of row) r.append(makeKeyNode(item));
                mainCluster.append(r);
            });
            const navCluster = el("div", "ikb-cluster ikb-nav");
            ANSI_NAV_ROWS.forEach((row, idx) => {
                const r = el("div", "ikb-row" + (idx === 0 ? " is-fn-row" : ""));
                for (const item of row) r.append(makeKeyNode(item));
                navCluster.append(r);
            });

            if (kbLayout === "ansi87") {
                host.replaceChildren(mainCluster, navCluster);
            } else {
                const npWrap = el("div", "ikb-cluster ikb-numpad-wrap");
                const spacer = el("div", "ikb-row is-fn-row");
                spacer.append(makeKeyNode(G(4)));
                const npGrid = el("div", "ikb-numpad-grid");
                for (const item of ANSI_NUMPAD_KEYS) npGrid.append(makeKeyNode(item));
                npWrap.append(spacer, npGrid);
                host.replaceChildren(mainCluster, navCluster, npWrap);
            }
        }
        applyKeyboardVisuals();
    }

    function applyKeyboardVisuals() {
        const kb = lastSnap?.keyboard;
        const pressedSet = new Set(kb?.pressedKeys?.length ? kb.pressedKeys : Array.from(domPressedKeys));
        const testedSet = new Set([...(kb?.testedKeys || []), ...domTestedKeys]);
        const chatterSet = new Set((kb?.chatter || []).filter((c) => c.count > 0).map((c) => c.id));

        for (const [code, node] of kbKeyNodes.entries()) {
            node.classList.toggle("is-pressed", pressedSet.has(code));
            node.classList.toggle("is-tested", sweepMode && testedSet.has(code));
            node.classList.toggle("is-chatter", chatterSet.has(code));
        }

        const kpi = byId("il-kb-kpi");
        if (kpi) {
            const totalLayoutKeys = kbKeyNodes.size;
            let testedInLayout = 0;
            for (const code of kbKeyNodes.keys()) {
                if (testedSet.has(code)) testedInLayout++;
            }
            const curNkro = Math.max(kb?.currentRollover || 0, domPressedKeys.size);
            const maxNkro = Math.max(kb?.maxRollover || 0, domMaxRollover);
            const chatterTotal = (kb?.chatter || []).reduce((a, b) => a + (b.count || 0), 0);
            const p = kb?.polling || {};
            kpi.replaceChildren(
                kpiChip("Active NKRO", curNkro, curNkro > 0 ? "ok" : ""),
                kpiChip("Max Rollover", `${maxNkro}-Key`, maxNkro >= 6 ? "ok" : ""),
                kpiChip("Tested Keys", `${testedInLayout}/${totalLayoutKeys}`, testedInLayout === totalLayoutKeys && totalLayoutKeys > 0 ? "ok" : ""),
                kpiChip("Poll Rate", p.currentHz ? `${p.currentHz} Hz` : "Type keys", p.currentHz >= 500 ? "ok" : ""),
                kpiChip("Last Hold", kb?.lastHoldMs != null ? `${kb.lastHoldMs.toFixed(1)} ms` : "—"),
                kpiChip("Shortest Hold", kb?.shortestHoldMs != null ? `${kb.shortestHoldMs.toFixed(1)} ms` : "—"),
                kpiChip("Chatter", chatterTotal, chatterTotal > 0 ? "warn" : "ok")
            );
        }

        const logEl = byId("il-kb-log");
        if (logEl && kb?.recentEvents) {
            if (!kb.recentEvents.length) {
                logEl.textContent = "Press keys on your ANSI keyboard to inspect scan timing, hold duration, NKRO rollover & switch chatter.";
            } else {
                logEl.replaceChildren(...kb.recentEvents.slice(0, 12).map((ev) => {
                    const msg = ev.pressed
                        ? `▼ ${ev.code}${ev.intervalMs != null ? ` (Δ${ev.intervalMs.toFixed(1)}ms)` : ""}${ev.chatter ? " ⚠BOUNCE" : ""}`
                        : `▲ ${ev.code}${ev.holdMs != null ? ` (${ev.holdMs.toFixed(1)}ms)` : ""}`;
                    return pill(msg, ev.chatter ? "warn" : ev.pressed ? "info" : "neutral");
                }));
            }
        }
    }

    byId("il-kb-layout")?.addEventListener("change", (ev) => {
        kbLayout = ev.currentTarget.value || "ansi104";
        ev.currentTarget?.blur?.();
        renderKeyboardLayout();
    });
    byId("il-kb-sweep")?.addEventListener("change", (ev) => {
        sweepMode = Boolean(ev.currentTarget.checked);
        ev.currentTarget?.blur?.();
        applyKeyboardVisuals();
    });
    byId("il-kb-lock")?.addEventListener("change", (ev) => {
        captureKeyLock = Boolean(ev.currentTarget.checked);
        ev.currentTarget?.blur?.();
        void syncCaptureState();
    });
    byId("il-kb-reset")?.addEventListener("click", async (ev) => {
        ev.currentTarget?.blur?.();
        domPressedKeys.clear();
        domTestedKeys.clear();
        domMaxRollover = 0;
        try { await invoke("input_lab_reset", { scope: "keyboard" }); } catch { /* ignore */ }
        if (lastSnap) {
            lastSnap.keyboard = { pressedKeys: [], testedKeys: [], currentRollover: 0, maxRollover: 0, chatter: [], recentEvents: [], polling: {} };
        }
        applyKeyboardVisuals();
        toast("Reset keyboard sweep, rollover & chatter stats.", "info");
    });

    // =========================================================================
    // 4. INTERACTIVE MOUSE SVG, TRAIL PLOT, POLLING SCOPE & DPI RULER
    // =========================================================================
    const mouseSvgMap = {};
    const trailPoints = [{ x: 0, y: 0 }];
    let wheelFlashTimer = null;
    let hwheelFlashTimer = null;
    let dpiActive = false;
    let dpiBaselineCounts = 0;

    function buildMouseSvg() {
        const host = byId("il-mouse-svg-host");
        if (!host) return;
        const svg = svgEl("svg", { viewBox: "0 0 240 310", class: "il-device-svg il-mouse-svg", role: "img", "aria-label": "Interactive virtual mouse visualizer" });

        // Base chassis
        svg.append(
            svgEl("path", {
                class: "il-svg-body",
                d: "M120,18 C176,18 196,68 196,136 C196,232 174,292 120,292 C66,292 44,232 44,136 C44,68 64,18 120,18 Z"
            })
        );

        // LMB & RMB
        const lmb = svgEl("path", { class: "il-svg-key", d: "M117,22 C74,24 52,68 50,126 L117,126 Z" });
        const rmb = svgEl("path", { class: "il-svg-key", d: "M123,22 C166,24 188,68 190,126 L123,126 Z" });
        const lmbTxt = svgEl("text", { x: 84, y: 82, class: "il-svg-label" }, "LMB");
        const rmbTxt = svgEl("text", { x: 156, y: 82, class: "il-svg-label" }, "RMB");

        // Scroll Wheel + Up/Down/Tilt Arrows
        const mmb = svgEl("rect", { x: 109, y: 52, width: 22, height: 48, rx: 10, class: "il-svg-key" });
        const mmbTxt = svgEl("text", { x: 120, y: 80, class: "il-svg-label il-svg-xs" }, "MMB");
        const wUp = svgEl("text", { x: 120, y: 44, class: "il-svg-label il-svg-sm" }, "▲");
        const wDn = svgEl("text", { x: 120, y: 114, class: "il-svg-label il-svg-sm" }, "▼");
        const wL = svgEl("text", { x: 98, y: 80, class: "il-svg-label il-svg-xs" }, "◀");
        const wR = svgEl("text", { x: 142, y: 80, class: "il-svg-label il-svg-xs" }, "▶");

        // Side buttons X2 (Fwd) & X1 (Back)
        const x2 = svgEl("rect", { x: 38, y: 118, width: 13, height: 34, rx: 5, class: "il-svg-key" });
        const x1 = svgEl("rect", { x: 38, y: 158, width: 13, height: 34, rx: 5, class: "il-svg-key" });
        const x2Txt = svgEl("text", { x: 24, y: 139, class: "il-svg-label il-svg-xs" }, "X2");
        const x1Txt = svgEl("text", { x: 24, y: 179, class: "il-svg-label il-svg-xs" }, "X1");

        // Live Optical Sensor Motion Indicator
        svg.append(svgEl("circle", { cx: 120, cy: 204, r: 34, class: "il-svg-socket" }));
        const vec = svgEl("line", { x1: 120, y1: 204, x2: 120, y2: 204, class: "il-svg-vector" });
        const dot = svgEl("circle", { cx: 120, cy: 204, r: 6, class: "il-svg-stick-cap" });
        const vecTxt = svgEl("text", { x: 120, y: 256, class: "il-svg-label il-svg-xs" }, "SENSOR Δ 0, 0");

        svg.append(lmb, rmb, lmbTxt, rmbTxt, mmb, mmbTxt, wUp, wDn, wL, wR, x2, x1, x2Txt, x1Txt, vec, dot, vecTxt);
        host.replaceChildren(svg);
        Object.assign(mouseSvgMap, { lmb, rmb, mmb, x1, x2, wUp, wDn, wL, wR, vec, dot, vecTxt });
    }

    function flashWheel(node, timerKey) {
        if (!node) return;
        node.classList.add("is-pressed");
        if (timerKey === "v") {
            clearTimeout(wheelFlashTimer);
            wheelFlashTimer = setTimeout(() => { mouseSvgMap.wUp?.classList.remove("is-pressed"); mouseSvgMap.wDn?.classList.remove("is-pressed"); }, 180);
        } else {
            clearTimeout(hwheelFlashTimer);
            hwheelFlashTimer = setTimeout(() => { mouseSvgMap.wL?.classList.remove("is-pressed"); mouseSvgMap.wR?.classList.remove("is-pressed"); }, 180);
        }
    }

    function drawMouseTrail() {
        const canvas = byId("il-mouse-trail");
        if (!canvas) return;
        const ctx = canvas.getContext("2d");
        const w = canvas.width, h = canvas.height;
        ctx.clearRect(0, 0, w, h);

        // Subtle reference grid
        ctx.strokeStyle = "rgba(148, 163, 184, 0.14)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(w / 2, 0); ctx.lineTo(w / 2, h);
        ctx.moveTo(0, h / 2); ctx.lineTo(w, h / 2);
        ctx.stroke();

        if (trailPoints.length < 2) return;
        const n = trailPoints.length;
        for (let i = 1; i < n; i++) {
            const alpha = (0.15 + 0.85 * (i / n)).toFixed(2);
            ctx.strokeStyle = `rgba(56, 189, 248, ${alpha})`;
            ctx.lineWidth = 2;
            ctx.beginPath();
            ctx.moveTo(w / 2 + trailPoints[i - 1].x, h / 2 + trailPoints[i - 1].y);
            ctx.lineTo(w / 2 + trailPoints[i].x, h / 2 + trailPoints[i].y);
            ctx.stroke();
        }
        const tip = trailPoints[n - 1];
        ctx.fillStyle = "#4ade80";
        ctx.beginPath();
        ctx.arc(w / 2 + tip.x, h / 2 + tip.y, 4.5, 0, Math.PI * 2);
        ctx.fill();
    }

    function updateMouseUi(m) {
        if (!mouseSvgMap.lmb) buildMouseSvg();
        const mask = m.buttonsMask || 0;
        mouseSvgMap.lmb?.classList.toggle("is-pressed", (mask & 0x01) !== 0);
        mouseSvgMap.rmb?.classList.toggle("is-pressed", (mask & 0x02) !== 0);
        mouseSvgMap.mmb?.classList.toggle("is-pressed", (mask & 0x04) !== 0);
        mouseSvgMap.x1?.classList.toggle("is-pressed", (mask & 0x08) !== 0);
        mouseSvgMap.x2?.classList.toggle("is-pressed", (mask & 0x10) !== 0);

        if (m.wheelDelta > 0) flashWheel(mouseSvgMap.wUp, "v");
        else if (m.wheelDelta < 0) flashWheel(mouseSvgMap.wDn, "v");
        if (m.hwheelDelta > 0) flashWheel(mouseSvgMap.wR, "h");
        else if (m.hwheelDelta < 0) flashWheel(mouseSvgMap.wL, "h");

        const mag = Math.hypot(m.deltaX || 0, m.deltaY || 0);
        const cap = mag > 0 ? Math.min(28, Math.max(4, mag * 0.45)) : 0;
        const ux = mag > 0 ? (m.deltaX / mag) * cap : 0;
        const uy = mag > 0 ? (m.deltaY / mag) * cap : 0;
        mouseSvgMap.vec?.setAttribute("x2", (120 + ux).toFixed(1));
        mouseSvgMap.vec?.setAttribute("y2", (204 + uy).toFixed(1));
        mouseSvgMap.dot?.setAttribute("cx", (120 + ux).toFixed(1));
        mouseSvgMap.dot?.setAttribute("cy", (204 + uy).toFixed(1));
        if (mouseSvgMap.vecTxt) mouseSvgMap.vecTxt.textContent = `SENSOR Δ ${m.deltaX || 0}, ${m.deltaY || 0}`;

        // Append relative sensor samples for smoothness / angle snapping canvas
        if (Array.isArray(m.recentSamples) && m.recentSamples.length) {
            const canvas = byId("il-mouse-trail");
            const halfW = (canvas?.width || 320) * 0.46;
            const halfH = (canvas?.height || 170) * 0.44;
            for (const [dx, dy] of m.recentSamples) {
                const last = trailPoints[trailPoints.length - 1] || { x: 0, y: 0 };
                let nx = last.x + dx * 0.25;
                let ny = last.y + dy * 0.25;
                if (Math.abs(nx) > halfW || Math.abs(ny) > halfH) {
                    // Gently re-center within trail box
                    nx = Math.max(-halfW, Math.min(halfW, nx));
                    ny = Math.max(-halfH, Math.min(halfH, ny));
                }
                trailPoints.push({ x: nx, y: ny });
                if (trailPoints.length > 260) trailPoints.shift();
            }
            if (activePane === "mouse") drawMouseTrail();
        }

        const p = m.polling || {};
        const totalBounces = (m.chatter || []).reduce((a, c) => a + (c.count || 0), 0);
        const kpi = byId("il-mouse-kpi");
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Live Poll", p.currentHz ? `${p.currentHz} Hz` : "Move mouse", p.currentHz >= 500 ? "ok" : ""),
                kpiChip("Peak Poll", p.peakHz ? `${p.peakHz} Hz` : "—", p.peakHz >= 1000 ? "ok" : ""),
                kpiChip("Avg / P99", p.sampleCount ? `${p.avgMs.toFixed(2)} / ${p.p99Ms.toFixed(2)} ms` : "—"),
                kpiChip("Jitter σ", p.sampleCount ? `${p.jitterMs.toFixed(2)} ms` : "—", p.jitterMs > 1.5 ? "warn" : "ok"),
                kpiChip("Counts", Math.round(m.totalDistCounts || 0)),
                kpiChip("Chatter", totalBounces, totalBounces > 0 ? "warn" : "ok")
            );
        }

        // Mouse button chatter & click stats table
        const chatterGrid = byId("il-mouse-chatter");
        if (chatterGrid) {
            const labels = ["LMB", "RMB", "MMB", "Side Back (X1)", "Side Fwd (X2)"];
            const ids = ["lmb", "rmb", "mmb", "x1", "x2"];
            const counts = m.clickCounts || [0, 0, 0, 0, 0];
            chatterGrid.replaceChildren(...ids.map((id, i) => {
                const ce = (m.chatter || []).find((c) => c.id === id);
                const item = el("div", "il-stat-row" + (ce?.count > 0 ? " is-chatter" : ""));
                const left = el("strong", "", labels[i]);
                const mid = el("span", "mod-card-sub", `${counts[i] || 0} clicks · min ${ce ? ce.shortestMs.toFixed(1) + " ms" : "—"}`);
                const badge = pill(ce?.count > 0 ? `⚠ ${ce.count} bounce` : "Clean", ce?.count > 0 ? "warn" : "ok");
                item.append(left, mid, badge);
                return item;
            }));
        }

        // DPI / CPI ruler live readout
        if (dpiActive) {
            const deltaCounts = Math.max(0, (m.totalDistCounts || 0) - dpiBaselineCounts);
            const rawDist = Math.max(0.1, Number(byId("il-dpi-dist")?.value || 10));
            const unit = byId("il-dpi-unit")?.value || "cm";
            const targetDpi = Math.max(50, Number(byId("il-dpi-target")?.value || 800));
            const inches = unit === "in" ? rawDist : rawDist / 2.54;
            const measuredDpi = Math.round(deltaCounts / inches);
            const devPct = ((measuredDpi - targetDpi) / targetDpi) * 100;
            show("il-dpi-counts", `${Math.round(deltaCounts)} raw counts (${inches.toFixed(2)} in target)`);
            show("il-dpi-measured", `${measuredDpi} DPI`);
            show("il-dpi-dev", `${devPct >= 0 ? "+" : ""}${devPct.toFixed(1)}% vs ${targetDpi} DPI`);
        }

        if (activePane === "mouse") {
            drawPollingChart("il-mouse-poll-canvas", p);
        }
    }

    byId("il-mouse-clear-trail")?.addEventListener("click", () => {
        trailPoints.length = 0;
        trailPoints.push({ x: 0, y: 0 });
        drawMouseTrail();
    });
    byId("il-dpi-start")?.addEventListener("click", () => {
        dpiBaselineCounts = lastSnap?.mouse?.totalDistCounts || 0;
        dpiActive = true;
        const stopBtn = byId("il-dpi-stop");
        if (stopBtn) stopBtn.disabled = false;
        show("il-dpi-counts", "0 raw counts — slide mouse smoothly in a straight line by your ruler distance.");
        show("il-dpi-measured", "0 DPI");
        show("il-dpi-dev", "Measuring…");
        toast("DPI ruler counter zeroed. Move mouse the exact target distance.", "info");
    });
    byId("il-dpi-stop")?.addEventListener("click", () => {
        if (!dpiActive) return;
        dpiActive = false;
        const stopBtn = byId("il-dpi-stop");
        if (stopBtn) stopBtn.disabled = true;
        const measured = byId("il-dpi-measured")?.textContent || "—";
        const dev = byId("il-dpi-dev")?.textContent || "—";
        const deltaCounts = Math.max(0, (lastSnap?.mouse?.totalDistCounts || 0) - dpiBaselineCounts);
        show("il-dpi-counts", `Stopped — ${Math.round(deltaCounts)} raw counts (${measured} · ${dev})`);
        toast(`Stopped DPI measurement (${measured}).`, "ok");
    });
    byId("il-mouse-reset")?.addEventListener("click", async () => {
        trailPoints.length = 0;
        trailPoints.push({ x: 0, y: 0 });
        dpiActive = false;
        dpiBaselineCounts = 0;
        const stopBtn = byId("il-dpi-stop");
        if (stopBtn) stopBtn.disabled = true;
        show("il-dpi-measured", "—");
        show("il-dpi-dev", "—");
        show("il-dpi-counts", "Ready to measure.");
        try { await invoke("input_lab_reset", { scope: "mouse" }); } catch { /* ignore */ }
        drawMouseTrail();
        drawPollingChart("il-mouse-poll-canvas", {});
        toast("Reset mouse polling, click chatter & sensor counters.", "info");
    });

    // Suppress app/native right-click menu, middle-click autoscroll, and side-button Back/Forward inside Mouse test cards
    // while preserving the CoreWatch context menu on the upper Input Lab header and tab bar.
    const mouseCardsBody = document.querySelector("#input-pane-mouse > .mod-scroll");
    if (mouseCardsBody) {
        mouseCardsBody.addEventListener("contextmenu", (ev) => {
            if (ev.target.closest("input, textarea, select")) return;
            ev.preventDefault();
            ev.stopPropagation();
        });
        mouseCardsBody.addEventListener("mousedown", (ev) => {
            if (ev.button === 1 || ev.button === 3 || ev.button === 4) {
                ev.preventDefault();
            }
        });
        mouseCardsBody.addEventListener("auxclick", (ev) => {
            if (ev.button !== 0) {
                ev.preventDefault();
                ev.stopPropagation();
            }
        });
    }

    // =========================================================================
    // 5. SHARED POLLING & JITTER HISTOGRAM CHART
    // =========================================================================
    function drawPollingChart(canvasId, polling) {
        const canvas = byId(canvasId);
        if (!canvas) return;
        const ctx = canvas.getContext("2d");
        const w = canvas.width, h = canvas.height;
        ctx.clearRect(0, 0, w, h);

        const samples = polling?.recentIntervalsMs || [];
        const maxVal = Math.max(4, Math.min(24, ...(samples.length ? samples : [2])));

        // Reference rate lines (1000Hz=1ms, 500Hz=2ms, 125Hz=8ms)
        const refs = [[1, "1000Hz (1ms)", "rgba(74,222,128,0.45)"], [2, "500Hz (2ms)", "rgba(56,189,248,0.35)"], [8, "125Hz (8ms)", "rgba(246,224,94,0.35)"]];
        ctx.font = "10px Consolas, monospace";
        for (const [ms, lbl, col] of refs) {
            if (ms > maxVal) continue;
            const y = h - 10 - (ms / maxVal) * (h - 22);
            ctx.strokeStyle = col;
            ctx.setLineDash([4, 3]);
            ctx.beginPath();
            ctx.moveTo(0, y);
            ctx.lineTo(w, y);
            ctx.stroke();
            ctx.setLineDash([]);
            ctx.fillStyle = col;
            ctx.fillText(lbl, 4, y - 3);
        }

        if (!samples.length) return;
        const barW = Math.max(2, (w - 8) / samples.length);
        for (let i = 0; i < samples.length; i++) {
            const v = Math.min(maxVal, samples[i]);
            const bh = (v / maxVal) * (h - 22);
            const x = 4 + i * barW;
            const y = h - 10 - bh;
            ctx.fillStyle = v <= 1.25 ? "#4ade80" : v <= 2.5 ? "#38bdf8" : v <= 8.5 ? "#facc15" : "#f87171";
            ctx.fillRect(x, y, Math.max(1.5, barW - 1), bh);
        }
    }

    // =========================================================================
    // 6. GENERIC HID / JOYSTICK / HOTAS VISUALIZER (HidP_*)
    // =========================================================================
    let selectedHidId = "";
    let prevHidHexBytes = [];

    function renderHidHatSvg(hat) {
        const host = byId("il-hid-hat-svg");
        if (!host) return;
        const svg = svgEl("svg", { viewBox: "0 0 110 110", class: "il-hat-svg", role: "img", "aria-label": "POV Hat compass" });
        svg.append(
            svgEl("circle", { cx: 55, cy: 55, r: 46, class: "il-svg-socket" }),
            svgEl("path", { d: "M12,55 H98 M55,12 V98", class: "il-svg-crosshair" }),
            svgEl("text", { x: 55, y: 18, class: "il-svg-label il-svg-xs" }, "N"),
            svgEl("text", { x: 55, y: 101, class: "il-svg-label il-svg-xs" }, "S"),
            svgEl("text", { x: 14, y: 58, class: "il-svg-label il-svg-xs" }, "W"),
            svgEl("text", { x: 96, y: 58, class: "il-svg-label il-svg-xs" }, "E")
        );
        let dx = 0, dy = 0;
        if (hat && hat.angleDeg != null) {
            const rad = ((hat.angleDeg - 90) * Math.PI) / 180;
            dx = Math.cos(rad) * 32;
            dy = Math.sin(rad) * 32;
        }
        svg.append(
            svgEl("line", { x1: 55, y1: 55, x2: (55 + dx).toFixed(1), y2: (55 + dy).toFixed(1), class: "il-svg-vector" }),
            svgEl("circle", { cx: (55 + dx).toFixed(1), cy: (55 + dy).toFixed(1), r: 8, class: "il-svg-stick-cap" })
        );
        host.replaceChildren(svg);
        show("il-hid-hat-label", hat ? `${hat.direction}${hat.angleDeg != null ? ` (${hat.angleDeg}°)` : ""} · raw ${hat.raw}` : "No POV Hat reported");
    }

    function drawHidXyCanvas(axes) {
        const canvas = byId("il-hid-xy-canvas");
        if (!canvas) return;
        const ctx = canvas.getContext("2d");
        const w = canvas.width, h = canvas.height, cx = w / 2, cy = h / 2, r = w * 0.42;
        ctx.clearRect(0, 0, w, h);
        ctx.strokeStyle = "rgba(148, 163, 184, 0.28)";
        ctx.strokeRect(cx - r, cy - r, r * 2, r * 2);
        ctx.beginPath();
        ctx.moveTo(cx - r, cy); ctx.lineTo(cx + r, cy);
        ctx.moveTo(cx, cy - r); ctx.lineTo(cx, cy + r);
        ctx.stroke();

        const axX = axes?.find((a) => a.name === "X") || axes?.[0];
        const axY = axes?.find((a) => a.name === "Y") || axes?.[1];
        const nx = axX ? axX.normalized : 0;
        const ny = axY ? axY.normalized : 0;
        const px = cx + nx * r;
        const py = cy + ny * r;
        ctx.strokeStyle = "#38bdf8";
        ctx.lineWidth = 2;
        ctx.beginPath(); ctx.moveTo(cx, cy); ctx.lineTo(px, py); ctx.stroke();
        ctx.fillStyle = "#4ade80";
        ctx.beginPath(); ctx.arc(px, py, 5.5, 0, Math.PI * 2); ctx.fill();
        show("il-hid-xy-label", `X: ${nx.toFixed(2)}  Y: ${ny.toFixed(2)}`);
    }

    function updateHidUi(snap) {
        const hidDevs = snap?.hidDevices || [];
        const sel = byId("il-hid-select");
        if (sel) {
            const sig = hidDevs.map((d) => d.handleId).join(",");
            if (sel.dataset.sig !== sig) {
                sel.dataset.sig = sig;
                sel.replaceChildren();
                if (!hidDevs.length) {
                    const o = el("option", "", "Waiting for active HID joystick / HOTAS / controller report…");
                    o.value = "";
                    sel.append(o);
                } else {
                    for (const d of hidDevs) {
                        const o = el("option", "", `${d.name} (${d.usageName} · ${d.vid || "HID"}:${d.pid || "0000"})`);
                        o.value = d.handleId;
                        sel.append(o);
                    }
                    if (!selectedHidId || !hidDevs.some((d) => d.handleId === selectedHidId)) {
                        selectedHidId = hidDevs[0].handleId;
                    }
                    sel.value = selectedHidId;
                }
            }
        }

        // Show enumerated HID inventory chips even before first report arrives
        const invBox = byId("il-hid-enum");
        if (invBox) {
            const allHid = (snap?.devices || []).filter((d) => d.kind === "hid");
            if (!allHid.length) {
                invBox.replaceChildren(el("span", "mod-card-sub", "No HID joysticks, gamepads, or multi-axis controllers reported by Windows Raw Input."));
            } else {
                invBox.replaceChildren(...allHid.map((d) => pill(`🕹️ ${d.name} (${d.usageName}${d.vid ? " · " + d.vid + ":" + d.pid : ""})`, "info")));
            }
        }

        const active = hidDevs.find((d) => d.handleId === selectedHidId) || hidDevs[0] || null;
        const kpi = byId("il-hid-kpi");
        if (!active) {
            if (kpi) {
                kpi.replaceChildren(
                    kpiChip("Active HID", "Standby"),
                    kpiChip("Enumerated", (snap?.devices || []).filter((d) => d.kind === "hid").length),
                    kpiChip("Instruction", "Move stick or press a button")
                );
            }
            drawHidXyCanvas([]);
            renderHidHatSvg(null);
            byId("il-hid-axes")?.replaceChildren(el("div", "mod-card-sub", "HID axes will populate automatically from the device descriptor once a report arrives."));
            byId("il-hid-buttons")?.replaceChildren();
            byId("il-hid-hex")?.replaceChildren(el("span", "mod-card-sub", "Waiting for raw HID packets…"));
            return;
        }

        const p = active.polling || {};
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Device", active.name, "ok"),
                kpiChip("Poll Rate", p.currentHz ? `${p.currentHz} Hz` : "Idle", p.currentHz >= 120 ? "ok" : ""),
                kpiChip("Peak", p.peakHz ? `${p.peakHz} Hz` : "—"),
                kpiChip("Buttons", `${active.pressedButtons.length} held / ${active.testedButtons.length} tested / ${active.buttonCount}`),
                kpiChip("Reports", active.reportCount || 0)
            );
        }

        drawHidXyCanvas(active.axes || []);
        renderHidHatSvg(active.hat || null);

        // Dynamic axes bars
        const axesHost = byId("il-hid-axes");
        if (axesHost) {
            axesHost.replaceChildren(...(active.axes || []).map((ax) => {
                const row = el("div", "il-hid-axis-row");
                const head = el("div", "mod-card-head");
                head.append(el("strong", "", ax.name), el("span", "mod-card-sub", `raw ${ax.raw} [${ax.min}..${ax.max}] · ${(ax.normalized * 100).toFixed(0)}%`));
                const bar = el("div", "gp-trigger-bar-wrap");
                const fill = el("div", "gp-trigger-bar-fill");
                const pct = ((ax.normalized + 1) / 2) * 100;
                fill.style.width = `${Math.max(0, Math.min(100, pct)).toFixed(1)}%`;
                bar.append(fill);
                row.append(head, bar);
                return row;
            }));
        }

        // Dynamic button matrix
        const btnGrid = byId("il-hid-buttons");
        if (btnGrid) {
            const count = Math.max(active.buttonCount || 0, ...(active.testedButtons || [0]));
            const pressedSet = new Set(active.pressedButtons || []);
            const testedSet = new Set(active.testedButtons || []);
            const nodes = [];
            for (let b = 1; b <= Math.min(128, count); b++) {
                const node = el("div", "gp-btn-pill", `Btn ${b}`);
                node.classList.toggle("is-pressed", pressedSet.has(b));
                node.classList.toggle("is-tested", !pressedSet.has(b) && testedSet.has(b));
                nodes.push(node);
            }
            btnGrid.replaceChildren(...(nodes.length ? nodes : [el("span", "mod-card-sub", "No HID input buttons defined in descriptor.")]));
        }

        // Live Raw Hex Inspector (highlight changed bytes)
        const hexHost = byId("il-hid-hex");
        if (hexHost) {
            const bytes = (active.lastReportHex || "").split(/\s+/).filter(Boolean);
            hexHost.replaceChildren(...bytes.map((hex, idx) => {
                const changed = prevHidHexBytes[idx] && prevHidHexBytes[idx] !== hex;
                return el("span", "il-hex-byte" + (changed ? " is-changed" : ""), hex);
            }));
            prevHidHexBytes = bytes;
        }
    }

    byId("il-hid-select")?.addEventListener("change", (ev) => {
        selectedHidId = ev.currentTarget.value || "";
        prevHidHexBytes = [];
        if (lastSnap) updateHidUi(lastSnap);
    });
    byId("il-hid-rescan")?.addEventListener("click", async () => {
        try { await invoke("input_lab_reset", { scope: "rescan" }); } catch { /* ignore */ }
        void pollNow();
        toast("Rescanned Windows Raw Input HID devices.", "info");
    });
    byId("il-hid-reset")?.addEventListener("click", async () => {
        prevHidHexBytes = [];
        try { await invoke("input_lab_reset", { scope: "hid" }); } catch { /* ignore */ }
        toast("Reset generic HID tested button & polling stats.", "info");
    });

    // =========================================================================
    // 7. LATENCY, OS-TO-FRAME PIPELINE & REACTION TIME BENCH
    // =========================================================================
    const pipeDeltas = [];
    let pendingDomTs = null;
    let pipeRafQueued = false;
    let estDisplayHz = 0;

    function measureDisplayHz() {
        let frames = 0;
        let t0 = 0;
        const step = (ts) => {
            if (!t0) t0 = ts;
            else frames++;
            if (frames < 12) {
                requestAnimationFrame(step);
            } else {
                const hz = Math.round((frames * 1000) / Math.max(1, ts - t0));
                if (hz >= 30 && hz <= 540) estDisplayHz = hz;
            }
        };
        requestAnimationFrame(step);
    }

    function recordOsToFrameStamp(evTimeStamp) {
        if (!isVisible || (activePane !== "latency" && activePane !== "keyboard" && activePane !== "mouse")) return;
        pendingDomTs = evTimeStamp;
        if (pipeRafQueued) return;
        pipeRafQueued = true;
        requestAnimationFrame((rafTs) => {
            pipeRafQueued = false;
            if (pendingDomTs == null) return;
            const d = rafTs - pendingDomTs;
            pendingDomTs = null;
            if (d >= 0 && d < 250) {
                pipeDeltas.push(d);
                if (pipeDeltas.length > 30) pipeDeltas.shift();
                if (activePane === "latency") updatePipelineReadout();
            }
        });
    }

    function getLatencySourceStats() {
        const src = byId("il-lat-source")?.value || "mouse";
        if (src === "keyboard") return lastSnap?.keyboard?.polling || {};
        if (src === "hid") {
            const dev = lastSnap?.hidDevices?.find((d) => d.handleId === selectedHidId) || lastSnap?.hidDevices?.[0];
            return dev?.polling || {};
        }
        return lastSnap?.mouse?.polling || {};
    }

    function updatePipelineReadout() {
        const p = getLatencySourceStats();
        const kpi = byId("il-lat-kpi");
        const avgPipe = pipeDeltas.length ? pipeDeltas.reduce((a, b) => a + b, 0) / pipeDeltas.length : 0;
        const minPipe = pipeDeltas.length ? Math.min(...pipeDeltas) : 0;
        const maxPipe = pipeDeltas.length ? Math.max(...pipeDeltas) : 0;
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("HW Poll Rate", p.currentHz ? `${p.currentHz} Hz` : "Interact", p.currentHz >= 500 ? "ok" : ""),
                kpiChip("HW Interval", p.sampleCount ? `${p.avgMs.toFixed(2)} ms (P99 ${p.p99Ms.toFixed(2)})` : "—"),
                kpiChip("Jitter σ", p.sampleCount ? `${p.jitterMs.toFixed(2)} ms` : "—", p.jitterMs > 1.5 ? "warn" : "ok"),
                kpiChip("OS → Paint", pipeDeltas.length ? `${avgPipe.toFixed(1)} ms (${minPipe.toFixed(1)}–${maxPipe.toFixed(1)})` : "Move/Click", avgPipe > 0 && avgPipe < 18 ? "ok" : ""),
                kpiChip("Display Rate", estDisplayHz ? `~${estDisplayHz} Hz` : "Measuring…")
            );
        }
        drawPollingChart("il-lat-poll-canvas", p);
    }

    byId("il-lat-source")?.addEventListener("change", () => updatePipelineReadout());

    // Human Reaction Time Bench (5 trials, visual + optional Web Audio chime)
    const rt = {
        phase: "idle", // idle | wait | go | result | false_start | done
        timer: null,
        goTs: 0,
        trials: [],
        maxTrials: 5,
        audioCtx: null
    };

    function playGoBeep() {
        if (!byId("il-rt-sound")?.checked) return;
        try {
            const Ctx = window.AudioContext || window.webkitAudioContext;
            if (!Ctx) return;
            if (!rt.audioCtx) rt.audioCtx = new Ctx();
            if (rt.audioCtx.state === "suspended") void rt.audioCtx.resume();
            const osc = rt.audioCtx.createOscillator();
            const gain = rt.audioCtx.createGain();
            osc.type = "sine";
            osc.frequency.value = 880;
            gain.gain.value = 0.08;
            osc.connect(gain);
            gain.connect(rt.audioCtx.destination);
            osc.start();
            osc.stop(rt.audioCtx.currentTime + 0.07);
        } catch { /* audio optional */ }
    }

    function renderRtState(headline, sub) {
        const pad = byId("il-rt-pad");
        if (pad) {
            pad.className = `il-rt-pad is-${rt.phase}`;
            pad.replaceChildren(el("div", "il-rt-headline", headline), el("div", "il-rt-sub", sub));
        }
        const chips = byId("il-rt-trials");
        if (chips) {
            chips.replaceChildren(...rt.trials.map((ms, idx) => pill(`#${idx + 1}: ${ms} ms`, ms < 220 ? "ok" : ms < 320 ? "info" : "warn")));
        }
        const summary = byId("il-rt-stats");
        if (summary) {
            if (!rt.trials.length) {
                summary.replaceChildren(kpiChip("Trials", `0 / ${rt.maxTrials}`), kpiChip("Average", "—"), kpiChip("Best", "—"), kpiChip("Consistency", "—"));
            } else {
                const avg = rt.trials.reduce((a, b) => a + b, 0) / rt.trials.length;
                const best = Math.min(...rt.trials);
                const worst = Math.max(...rt.trials);
                const sd = Math.sqrt(rt.trials.map((v) => (v - avg) ** 2).reduce((a, b) => a + b, 0) / rt.trials.length);
                summary.replaceChildren(
                    kpiChip("Trials", `${rt.trials.length} / ${rt.maxTrials}`),
                    kpiChip("Average", `${Math.round(avg)} ms`, avg < 240 ? "ok" : ""),
                    kpiChip("Best", `${best} ms`, "ok"),
                    kpiChip("Worst", `${worst} ms`),
                    kpiChip("Spread σ", `${sd.toFixed(1)} ms`)
                );
            }
        }
    }

    function armNextReactionTrial() {
        clearTimeout(rt.timer);
        rt.phase = "wait";
        renderRtState("WAIT FOR GREEN…", `Trial ${rt.trials.length + 1} of ${rt.maxTrials} — stay steady (click, Space, or gamepad button)`);
        const delay = 1300 + Math.floor(Math.random() * 2400);
        rt.timer = setTimeout(() => {
            rt.phase = "go";
            rt.goTs = performance.now();
            playGoBeep();
            renderRtState("GO! CLICK OR PRESS NOW!", "React as fast as possible");
        }, delay);
    }

    function triggerReactionInput() {
        if (rt.phase === "idle" || rt.phase === "done") {
            if (rt.phase === "done") rt.trials = [];
            armNextReactionTrial();
            return;
        }
        if (rt.phase === "wait") {
            clearTimeout(rt.timer);
            rt.phase = "false_start";
            renderRtState("TOO EARLY!", "Wait for green! Click or press Space to retry this trial.");
            return;
        }
        if (rt.phase === "false_start" || rt.phase === "result") {
            armNextReactionTrial();
            return;
        }
        if (rt.phase === "go") {
            const ms = Math.max(1, Math.round(performance.now() - rt.goTs));
            rt.trials.push(ms);
            if (rt.trials.length >= rt.maxTrials) {
                rt.phase = "done";
                const avg = Math.round(rt.trials.reduce((a, b) => a + b, 0) / rt.trials.length);
                renderRtState(`BENCHMARK COMPLETE · ${avg} ms AVG`, `Last: ${ms} ms · Click or press Space to run another 5-trial set.`);
            } else {
                rt.phase = "result";
                renderRtState(`${ms} ms`, `Trial ${rt.trials.length} of ${rt.maxTrials} recorded — click or press Space for next trial.`);
            }
        }
    }

    byId("il-rt-pad")?.addEventListener("pointerdown", (ev) => {
        if (ev.button === 0) triggerReactionInput();
    });
    byId("il-rt-reset")?.addEventListener("click", () => {
        clearTimeout(rt.timer);
        rt.phase = "idle";
        rt.trials = [];
        renderRtState("CLICK OR PRESS SPACE TO START", "5-trial visual + optional audio reflex test (Mouse, Keyboard, or Gamepad)");
    });
    renderRtState("CLICK OR PRESS SPACE TO START", "5-trial visual + optional audio reflex test (Mouse, Keyboard, or Gamepad)");

    // =========================================================================
    // 8. DOM FALLBACK / PIPELINE LISTENERS & BACKEND POLLING
    // =========================================================================
    function isTypingTarget(target) {
        const tag = target?.tagName?.toUpperCase();
        return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
    }

    function isTextEntryFocused() {
        const active = document.activeElement;
        if (!active) return false;
        if (active.isContentEditable) return true;
        const tag = active.tagName?.toUpperCase();
        if (tag === "TEXTAREA") return true;
        if (tag === "INPUT") {
            const type = (active.type || "text").toLowerCase();
            return !["checkbox", "radio", "button", "submit", "reset", "range", "color"].includes(type);
        }
        return false;
    }

    function isKeyboardHotkeyLockActive() {
        return isVisible
            && activePane === "keyboard"
            && captureKeyLock
            && !document.hidden
            && !document.querySelector("dialog[open], [popover]:popover-open")
            && !isTextEntryFocused();
    }
    window.cwIsKeyboardTestLocked = isKeyboardHotkeyLockActive;

    let lastContextKeyTs = 0;

    window.addEventListener("keydown", (ev) => {
        if (!isVisible) return;
        recordOsToFrameStamp(ev.timeStamp);

        if (activePane === "latency" && ev.code === "Space" && !ev.repeat && !isTypingTarget(ev.target)) {
            ev.preventDefault();
            triggerReactionInput();
            return;
        }
        if (activePane !== "keyboard") return;

        if (isKeyboardHotkeyLockActive()) {
            if (ev.code === "ContextMenu" || (ev.code === "F10" && ev.shiftKey)) {
                lastContextKeyTs = performance.now();
            }
            ev.preventDefault();
            ev.stopImmediatePropagation();
            if (!ev.repeat && ev.code) {
                domPressedKeys.add(ev.code);
                domTestedKeys.add(ev.code);
                if (domPressedKeys.size > domMaxRollover) domMaxRollover = domPressedKeys.size;
                applyKeyboardVisuals();
            }
            return;
        }
        if (isTypingTarget(ev.target)) return;
        if (!ev.repeat && ev.code) {
            domPressedKeys.add(ev.code);
            domTestedKeys.add(ev.code);
            if (domPressedKeys.size > domMaxRollover) domMaxRollover = domPressedKeys.size;
            applyKeyboardVisuals();
        }
    }, true);

    window.addEventListener("keyup", (ev) => {
        if (!isVisible || activePane !== "keyboard") return;
        if (isKeyboardHotkeyLockActive()) {
            ev.preventDefault();
            ev.stopImmediatePropagation();
        }
        if (ev.code) {
            domPressedKeys.delete(ev.code);
            applyKeyboardVisuals();
        }
    }, true);

    window.addEventListener("keypress", (ev) => {
        if (!isKeyboardHotkeyLockActive()) return;
        ev.preventDefault();
        ev.stopImmediatePropagation();
    }, true);

    window.addEventListener("contextmenu", (ev) => {
        if (!isKeyboardHotkeyLockActive()) return;
        if (ev.pointerType === "" || ev.button === -1 || performance.now() - lastContextKeyTs < 250) {
            ev.preventDefault();
            ev.stopImmediatePropagation();
        }
    }, true);

    document.addEventListener("pointerdown", (ev) => {
        if (isVisible) recordOsToFrameStamp(ev.timeStamp);
    });
    document.addEventListener("pointermove", (ev) => {
        if (isVisible && activePane === "latency") recordOsToFrameStamp(ev.timeStamp);
    });

    async function pollNow() {
        if (pollInFlight || !isVisible || document.hidden) return;
        pollInFlight = true;
        try {
            const snap = await invoke("input_lab_poll");
            lastSnap = snap;
            if (activePane === "keyboard") applyKeyboardVisuals();
            if (activePane === "mouse" && snap?.mouse) updateMouseUi(snap.mouse);
            if (activePane === "hid") updateHidUi(snap);
            if (activePane === "latency") {
                updateHidUi(snap);
                updatePipelineReadout();
            }
        } catch { /* ignore */ } finally {
            pollInFlight = false;
        }
    }

    function initCollapsibleCards() {
        const storageKey = "cw.inputLab.collapsed";
        let saved = [];
        try {
            const raw = localStorage.getItem(storageKey);
            if (raw) saved = JSON.parse(raw);
            if (!Array.isArray(saved)) saved = [];
        } catch { saved = []; }
        const collapsed = new Set(saved);
        const persist = () => {
            try { localStorage.setItem(storageKey, JSON.stringify([...collapsed])); } catch { /* ignore */ }
        };

        for (const card of document.querySelectorAll("#viewGamepadLabPanel .mod-card[data-il-collapse]")) {
            const key = card.dataset.ilCollapse;
            const head = card.querySelector(":scope > .mod-card-head");
            if (!head) continue;
            let actions = head.querySelector(":scope > .il-head-actions");
            if (!actions) {
                actions = el("div", "il-head-actions");
                head.append(actions);
            }
            const btn = el("button", "card-ctrl-btn ctrl-collapse", "-");
            btn.type = "button";
            const applyState = (isCol) => {
                card.classList.toggle("il-card-collapsed", isCol);
                btn.textContent = isCol ? "+" : "-";
                btn.classList.toggle("is-collapse", !isCol);
                btn.classList.toggle("is-expand", isCol);
                btn.setAttribute("aria-expanded", isCol ? "false" : "true");
                btn.title = isCol ? "Expand section" : "Collapse section";
            };
            applyState(collapsed.has(key));
            btn.addEventListener("click", () => {
                const next = !card.classList.contains("il-card-collapsed");
                if (next) collapsed.add(key);
                else collapsed.delete(key);
                applyState(next);
                persist();
            });
            actions.append(btn);
        }
    }

    initCollapsibleCards();
    buildGamepadSvg();
    renderKeyboardLayout();
    buildMouseSvg();
    measureDisplayHz();

    let prevGpPressedAny = false;
    return {
        setVisible(vis) {
            isVisible = Boolean(vis);
            if (!isVisible) domPressedKeys.clear();
            void syncCaptureState();
        },
        setPane(pane) { setPane(pane); },
        activePane() { return activePane; },
        getActiveHidGamepad() {
            const list = lastSnap?.hidDevices;
            if (!Array.isArray(list) || !list.length) return null;
            return list.find((h) => h?.normalizedGamepad && (h.reportCount || 0) > 0)
                || list.find((h) => h?.normalizedGamepad)
                || null;
        },
        getAllHidGamepads() {
            const list = lastSnap?.hidDevices;
            if (!Array.isArray(list) || !list.length) return [];
            return list
                .filter((h) => h?.normalizedGamepad)
                .slice()
                .sort((a, b) => (b.reportCount || 0) - (a.reportCount || 0));
        },
        updateGamepadVisual(inp) {
            updateGamepadVisual(inp);
            if (isVisible && activePane === "latency") {
                const any = Boolean(inp?.btns?.some((b) => b.pressed));
                if (any && !prevGpPressedAny) triggerReactionInput();
                prevGpPressedAny = any;
            }
        }
    };
}
