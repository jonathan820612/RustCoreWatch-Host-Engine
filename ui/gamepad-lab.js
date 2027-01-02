"use strict";

function createGamepadLab(invoke) {
    const byId = (id) => document.getElementById(id);
    const toast = (msg, tone = "info", ms = 2600) => window.showToast?.(msg, tone, ms);
    const show = (id, text) => { const el = byId(id); if (el) el.textContent = text; };

    function el(tag, cls = "", text = "") {
        const n = document.createElement(tag);
        if (cls) n.className = cls;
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

    // Standard W3C Gamepad button names (index 0..18)
    const STD_BUTTONS = [
        "A / ✕", "B / ○", "X / □", "Y / △",
        "LB / L1", "RB / R1", "LT / L2", "RT / R2",
        "View / Share", "Menu / Opt", "L3", "R3",
        "D-Up", "D-Down", "D-Left", "D-Right", "Guide / PS",
        "Touchpad", "Mic Mute"
    ];
    const PS_BUTTONS = [
        "✕ Cross", "○ Circle", "□ Square", "△ Triangle",
        "L1", "R1", "L2", "R2",
        "Share / Create", "Options", "L3", "R3",
        "D-Up", "D-Down", "D-Left", "D-Right", "PS",
        "Touchpad", "Mic Mute"
    ];
    function buttonLabelFor(idx, shellStyle) {
        if (String(shellStyle || "").startsWith("ps")) {
            if (idx === 8 && (shellStyle === "ps1" || shellStyle === "ps2" || shellStyle === "ps3")) return "Select";
            if (idx === 9 && (shellStyle === "ps1" || shellStyle === "ps2" || shellStyle === "ps3")) return "Start";
            if (idx === 16 && shellStyle === "ps2") return "Analog";
            return PS_BUTTONS[idx] || `Btn ${idx + 1}`;
        }
        return STD_BUTTONS[idx] || `Btn ${idx + 1}`;
    }

    const KNOWN_VID_PID = {
        "054C:0CE6": { model: "PlayStation 5 DualSense", shellStyle: "ps5", hasTouchpad: true },
        "054C:0DF2": { model: "PlayStation 5 DualSense Edge", shellStyle: "ps5", hasTouchpad: true },
        "054C:05C4": { model: "PlayStation 4 DualShock 4 (Gen 1)", shellStyle: "ps4", hasTouchpad: true },
        "054C:09CC": { model: "PlayStation 4 DualShock 4 (Gen 2)", shellStyle: "ps4", hasTouchpad: true },
        "054C:0BA0": { model: "PlayStation 4 DualShock 4 (Wireless Adaptor)", shellStyle: "ps4", hasTouchpad: true },
        "054C:0268": { model: "PlayStation 3 DualShock 3 / SIXAXIS", shellStyle: "ps3", hasTouchpad: false },
        "054C:0CDA": { model: "PlayStation 1 Classic Controller", shellStyle: "ps1", hasTouchpad: false },
        "0810:0001": { model: "PlayStation 2 DualShock 2 (USB Adapter)", shellStyle: "ps2", hasTouchpad: false },
        "0810:0003": { model: "PlayStation 2 DualShock 2 (USB Adapter)", shellStyle: "ps2", hasTouchpad: false },
        "0E8F:0003": { model: "PlayStation 2 DualShock 2 (USB Adapter)", shellStyle: "ps2", hasTouchpad: false },
        "045E:0B12": { model: "Xbox Series X|S Controller", shellStyle: "xbox", hasTouchpad: false },
        "045E:0B13": { model: "Xbox Series X|S Controller (BLE)", shellStyle: "xbox", hasTouchpad: false },
        "045E:028E": { model: "Xbox 360 Controller", shellStyle: "xbox", hasTouchpad: false },
        "057E:2009": { model: "Nintendo Switch Pro Controller", shellStyle: "switch", hasTouchpad: false }
    };

    function detectControllerProfile(pad, hidControllers) {
        const idStr = String(pad?.id || "");
        const m = idStr.match(/Vendor:\s*([0-9a-fA-F]{4})\s+Product:\s*([0-9a-fA-F]{4})/i);
        const vid = m ? m[1].toUpperCase() : null;
        const pid = m ? m[2].toUpperCase() : null;
        const hid = Array.isArray(hidControllers)
            ? hidControllers.find((c) => {
                const cv = String(c.vid || "").replace(/^0x/i, "").toUpperCase();
                const cp = String(c.pid || "").replace(/^0x/i, "").toUpperCase();
                return vid && pid && cv === vid && cp === pid;
            }) || (hidControllers.length === 1 ? hidControllers[0] : null)
            : null;
        const known = vid && pid ? KNOWN_VID_PID[`${vid}:${pid}`] : null;
        if (hid || known) {
            const shellStyle = hid?.shellStyle || known?.shellStyle || "xbox";
            const model = hid?.model || known?.model || idStr || "HID Gamepad";
            const hasTouchpad = Boolean(hid?.hasTouchpad ?? known?.hasTouchpad);
            const transport = hid?.transport || (idStr.toLowerCase().includes("bluetooth") ? "Bluetooth" : "USB / HID");
            return { model, shellStyle, hasTouchpad, transport };
        }
        const low = idStr.toLowerCase();
        if (low.includes("dualsense") || low.includes("ps5")) return { model: "PlayStation 5 DualSense", shellStyle: "ps5", hasTouchpad: true, transport: "HID" };
        if (low.includes("dualshock 4") || low.includes("ps4") || (low.includes("wireless controller") && low.includes("054c"))) {
            return { model: "PlayStation 4 DualShock 4", shellStyle: "ps4", hasTouchpad: true, transport: "HID" };
        }
        if (low.includes("dualshock 3") || low.includes("ps3") || low.includes("sixaxis")) return { model: "PlayStation 3 DualShock 3", shellStyle: "ps3", hasTouchpad: false, transport: "HID" };
        if (low.includes("dualshock 2") || low.includes("ps2")) return { model: "PlayStation 2 DualShock 2", shellStyle: "ps2", hasTouchpad: false, transport: "HID" };
        if (low.includes("switch") || low.includes("joy-con")) return { model: "Nintendo Switch Controller", shellStyle: "switch", hasTouchpad: false, transport: "HID" };
        return { model: idStr || "HID Gamepad", shellStyle: "xbox", hasTouchpad: false, transport: "USB / HID" };
    }
    // XInput bitmask -> STD_BUTTONS index
    const XINPUT_BITS = [
        [0x1000, 0], [0x2000, 1], [0x4000, 2], [0x8000, 3],
        [0x0100, 4], [0x0200, 5], [0x0020, 8], [0x0010, 9],
        [0x0040, 10], [0x0080, 11], [0x0001, 12], [0x0002, 13],
        [0x0004, 14], [0x0008, 15]
    ];

    let activeGamepadView = false;
    let rafId = null;
    let xinputTimer = null;
    let lastXInput = null;
    let selectedSlot = 0;
    const inputLab = typeof createInputLab === "function" ? createInputLab(invoke) : null;

    // Circularity trails & diagnostics state
    const trails = { L: [], R: [] };
    const maxSectors = { L: new Float32Array(72), R: new Float32Array(72) };
    const peakTriggers = { L: 0, R: 0 };
    const prevPressed = new Map();
    const lastPressTime = new Map();
    const chatterCount = new Map();
    let lastPacketTime = 0;
    let lastPacketSig = "";
    const pollDeltas = [];
    let deadzonePct = 5;

    // Software calibration & ViGEmBus virtual controller profile (XInput Y+ up for centers)
    const CAL_STORAGE_KEY = "cw_gp_calibration_v1";
    const cal = {
        leftDeadzonePct: 6,
        rightDeadzonePct: 6,
        leftCenterX: 0,
        leftCenterY: 0,
        rightCenterX: 0,
        rightCenterY: 0,
        ltMinPct: 0,
        ltMaxPct: 100,
        rtMinPct: 0,
        rtMaxPct: 100,
        antiDeadzonePct: 0,
        debounceMs: 30,
        buttonMap: {},
        swapSticks: false,
        swapTriggers: false,
        invertLeftY: false,
        invertRightY: false
    };
    let vigemStatus = null;
    let kbmStatus = null;
    let kbmProfile = null;

    function clampNum(val, min, max, fallback) {
        const n = Number(val);
        return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
    }

    function applyCalProfile(src) {
        if (!src || typeof src !== "object") return;
        cal.leftDeadzonePct = Math.round(clampNum(src.leftDeadzonePct, 0, 45, 6));
        cal.rightDeadzonePct = Math.round(clampNum(src.rightDeadzonePct, 0, 45, 6));
        cal.leftCenterX = clampNum(src.leftCenterX, -0.5, 0.5, 0);
        cal.leftCenterY = clampNum(src.leftCenterY, -0.5, 0.5, 0);
        cal.rightCenterX = clampNum(src.rightCenterX, -0.5, 0.5, 0);
        cal.rightCenterY = clampNum(src.rightCenterY, -0.5, 0.5, 0);
        cal.ltMinPct = Math.round(clampNum(src.ltMinPct, 0, 50, 0));
        cal.ltMaxPct = Math.round(clampNum(src.ltMaxPct, 20, 100, 100));
        if (cal.ltMaxPct < cal.ltMinPct + 10) cal.ltMaxPct = Math.min(100, cal.ltMinPct + 10);
        cal.rtMinPct = Math.round(clampNum(src.rtMinPct, 0, 50, 0));
        cal.rtMaxPct = Math.round(clampNum(src.rtMaxPct, 20, 100, 100));
        if (cal.rtMaxPct < cal.rtMinPct + 10) cal.rtMaxPct = Math.min(100, cal.rtMinPct + 10);
        cal.antiDeadzonePct = Math.round(clampNum(src.antiDeadzonePct, 0, 30, 0));
        cal.debounceMs = Math.round(clampNum(src.debounceMs, 0, 60, 30));
        cal.buttonMap = src.buttonMap && typeof src.buttonMap === "object" && !Array.isArray(src.buttonMap)
            ? Object.fromEntries(Object.entries(src.buttonMap).map(([k, v]) => [String(k), String(v)]))
            : {};
        cal.swapSticks = Boolean(src.swapSticks);
        cal.swapTriggers = Boolean(src.swapTriggers);
        cal.invertLeftY = Boolean(src.invertLeftY);
        cal.invertRightY = Boolean(src.invertRightY);
    }

    function saveCalProfile() {
        try {
            localStorage.setItem(CAL_STORAGE_KEY, JSON.stringify({
                leftDeadzonePct: cal.leftDeadzonePct,
                rightDeadzonePct: cal.rightDeadzonePct,
                leftCenterX: cal.leftCenterX,
                leftCenterY: cal.leftCenterY,
                rightCenterX: cal.rightCenterX,
                rightCenterY: cal.rightCenterY,
                ltMinPct: cal.ltMinPct,
                ltMaxPct: cal.ltMaxPct,
                rtMinPct: cal.rtMinPct,
                rtMaxPct: cal.rtMaxPct,
                antiDeadzonePct: cal.antiDeadzonePct,
                debounceMs: cal.debounceMs,
                buttonMap: { ...cal.buttonMap },
                swapSticks: Boolean(cal.swapSticks),
                swapTriggers: Boolean(cal.swapTriggers),
                invertLeftY: Boolean(cal.invertLeftY),
                invertRightY: Boolean(cal.invertRightY)
            }));
        } catch { /* ignore */ }
    }

    function loadCalProfile() {
        try {
            const raw = localStorage.getItem(CAL_STORAGE_KEY);
            if (!raw) return;
            const parsed = JSON.parse(raw);
            applyCalProfile(parsed);
        } catch { /* ignore */ }
    }

    function syncRemapCheckboxes() {
        for (const [cbId, key] of [
            ["gp-remap-swap-sticks", "swapSticks"],
            ["gp-remap-swap-triggers", "swapTriggers"],
            ["gp-remap-inv-ly", "invertLeftY"],
            ["gp-remap-inv-ry", "invertRightY"]
        ]) {
            const node = byId(cbId);
            if (node) node.checked = Boolean(cal[key]);
        }
    }

    function confirmAction(title, message, label = "Confirm") {
        if (typeof confirmDashboardAction === "function") {
            return confirmDashboardAction(title, message, label);
        }
        return Promise.resolve(window.confirm(`${title}\n\n${message}`));
    }

    function formatMac(hex) {
        const clean = String(hex || "").replace(/[^0-9A-Fa-f]/g, "").toUpperCase();
        if (clean.length !== 12) return clean;
        return clean.match(/.{1,2}/g).join(":");
    }

    function correctTriggerPreview(val01, minPct, maxPct) {
        const lo = Math.min(90, Math.max(0, minPct)) / 100;
        const hi = Math.max(lo + 0.05, Math.min(100, Math.max(10, maxPct)) / 100);
        return Math.max(0, Math.min(1, (val01 - lo) / (hi - lo)));
    }

    function correctStickMagPreview(canvasX, canvasY, cx, cyXinput, dzPct, adzPct) {
        const dx = Math.max(-1, Math.min(1, canvasX - cx));
        const dy = Math.max(-1, Math.min(1, (-canvasY) - cyXinput));
        const mag = Math.hypot(dx, dy);
        const dz = Math.max(0, Math.min(0.45, dzPct / 100));
        if (mag <= dz || mag < 1e-6) return 0;
        const norm = Math.max(0, Math.min(1, (mag - dz) / (1 - dz)));
        const adz = Math.max(0, Math.min(0.30, adzPct / 100));
        return Math.max(0, Math.min(1, adz + norm * (1 - adz)));
    }

    function resolvePhysicalXInputSlot() {
        const controllers = buildUnifiedControllers();
        const active = controllers.length ? controllers[Math.min(selectedSlot, controllers.length - 1)] : null;
        const vSlot = vigemStatus?.active && vigemStatus.virtualSlot != null ? vigemStatus.virtualSlot : null;
        if (active && active.xinputSlot != null && active.xinputSlot !== vSlot) {
            return active.xinputSlot;
        }
        if (vigemStatus?.active && vigemStatus.sourceSlot != null && vigemStatus.sourceSlot !== vSlot) {
            return vigemStatus.sourceSlot;
        }
        const xslots = Array.isArray(lastXInput?.slots) ? lastXInput.slots : [];
        const firstPhys = xslots.find((s) => s.slot !== vSlot);
        return firstPhys ? firstPhys.slot : null;
    }

    function buildCorrectionProfile() {
        return {
            sourceSlot: resolvePhysicalXInputSlot() ?? 0,
            leftDeadzonePct: cal.leftDeadzonePct,
            rightDeadzonePct: cal.rightDeadzonePct,
            leftCenterX: cal.leftCenterX,
            leftCenterY: cal.leftCenterY,
            rightCenterX: cal.rightCenterX,
            rightCenterY: cal.rightCenterY,
            ltMinPct: cal.ltMinPct,
            ltMaxPct: cal.ltMaxPct,
            rtMinPct: cal.rtMinPct,
            rtMaxPct: cal.rtMaxPct,
            debounceMs: cal.debounceMs,
            antiDeadzonePct: cal.antiDeadzonePct,
            buttonMap: { ...cal.buttonMap },
            swapSticks: Boolean(cal.swapSticks),
            swapTriggers: Boolean(cal.swapTriggers),
            invertLeftY: Boolean(cal.invertLeftY),
            invertRightY: Boolean(cal.invertRightY)
        };
    }

    function syncAutofillButtonState() {
        const btn = byId("gp-cal-autofill");
        if (!btn) return;
        const hasAlteration = cal.ltMaxPct < 100 || cal.rtMaxPct < 100 || cal.ltMinPct > 0 || cal.rtMinPct > 0
            || cal.leftCenterX !== 0 || cal.leftCenterY !== 0 || cal.rightCenterX !== 0 || cal.rightCenterY !== 0;
        const isActiveFix = Boolean(vigemStatus?.active && hasAlteration);
        btn.classList.toggle("btn-fix-active", isActiveFix);
        btn.textContent = isActiveFix
            ? `✓ Auto-Fix Active (Slot ${(vigemStatus.virtualSlot ?? 1) + 1})`
            : "🎯 Auto-Fill from Measured Drift & Peaks";
    }

    function syncCalControls() {
        const setVal = (id, v) => { const n = byId(id); if (n) n.value = String(v); };
        setVal("gp-cal-ldz", cal.leftDeadzonePct);
        setVal("gp-cal-rdz", cal.rightDeadzonePct);
        setVal("gp-cal-lt-min", cal.ltMinPct);
        setVal("gp-cal-lt-max", cal.ltMaxPct);
        setVal("gp-cal-rt-min", cal.rtMinPct);
        setVal("gp-cal-rt-max", cal.rtMaxPct);
        setVal("gp-cal-adz", cal.antiDeadzonePct);
        setVal("gp-cal-debounce", cal.debounceMs);
        show("gp-cal-ldz-val", `${cal.leftDeadzonePct}%`);
        show("gp-cal-rdz-val", `${cal.rightDeadzonePct}%`);
        show("gp-cal-lt-range-val", `${cal.ltMinPct}% – ${cal.ltMaxPct}%`);
        show("gp-cal-rt-range-val", `${cal.rtMinPct}% – ${cal.rtMaxPct}%`);
        show("gp-cal-adz-val", `${cal.antiDeadzonePct}%`);
        show("gp-cal-debounce-val", `${cal.debounceMs} ms`);
        show(
            "gp-cal-centers",
            `Resting bias: L(${cal.leftCenterX.toFixed(2)}, ${cal.leftCenterY.toFixed(2)}) · R(${cal.rightCenterX.toFixed(2)}, ${cal.rightCenterY.toFixed(2)})`
        );
        syncAutofillButtonState();
        lastRenderKey = "";
    }

    function setPreviewChip(id, label, text, tone = "") {
        const node = byId(id);
        if (!node) return;
        node.className = "mod-kpi-chip" + (tone ? " is-" + tone : "");
        node.replaceChildren(document.createTextNode(label + ": "), el("strong", "", text));
    }

    function renderVigemStatus(st) {
        vigemStatus = st;
        lastRosterKey = "";
        lastRenderKey = "";
        show("gp-vigem-msg", st?.message || "System-wide virtual Xbox 360 bridge standby.");
        const startBtn = byId("gp-vigem-start");
        const updBtn = byId("gp-vigem-update");
        const stopBtn = byId("gp-vigem-stop");
        const instBtn = byId("gp-vigem-install");
        if (startBtn) startBtn.disabled = !st?.vigemInstalled;
        if (updBtn) updBtn.disabled = !st?.active;
        if (stopBtn) stopBtn.disabled = !st?.active;
        if (instBtn) {
            instBtn.hidden = false;
            if (st?.active) {
                instBtn.className = "diag-pill diag-ok appmgr-pill-btn";
                instBtn.textContent = `● Bridge Active · Slot ${(st.virtualSlot ?? 1) + 1}`;
                instBtn.title = "Virtual Xbox 360 bridge active";
                instBtn.disabled = true;
            } else if (st?.vigemInstalled) {
                instBtn.className = "diag-pill diag-ok appmgr-pill-btn";
                instBtn.textContent = "✓ ViGEmBus: Installed (Idle)";
                instBtn.title = "ViGEmBus driver installed — start Virtual Bridge or click Auto-Fill to activate";
                instBtn.disabled = true;
            } else {
                instBtn.className = "diag-pill diag-crit appmgr-pill-btn is-installable";
                instBtn.textContent = "⬇ ViGEmBus: Not Installed";
                instBtn.title = "Click to install ViGEmBus virtual controller driver";
                instBtn.disabled = false;
            }
        }
        syncAutofillButtonState();
    }

    async function refreshVigemStatus() {
        try {
            const st = await invoke("gamepad_vigem_status");
            renderVigemStatus(st);
            if (st?.active && st?.profile) {
                applyCalProfile(st.profile);
                syncCalControls();
                syncRemapCheckboxes();
                renderRemapGrid();
            }
        } catch (err) {
            show("gp-vigem-msg", String(err));
        }
    }

    function resetDiagnostics() {
        trails.L.length = 0;
        trails.R.length = 0;
        maxSectors.L.fill(0);
        maxSectors.R.fill(0);
        peakTriggers.L = 0;
        peakTriggers.R = 0;
        chatterCount.clear();
        pollDeltas.length = 0;
        show("gp-status", "Reset stick trails, circularity error, trigger peaks & chatter counters.");
    }

    function drawStick(canvasId, x, y, trail, sectors, dz) {
        const canvas = byId(canvasId);
        if (!canvas) return { mag: 0, circErr: null };
        const ctx = canvas.getContext("2d");
        const w = canvas.width;
        const h = canvas.height;
        const cx = w / 2;
        const cy = h / 2;
        const r = w * 0.42;

        ctx.clearRect(0, 0, w, h);

        // Outer unit circle + crosshair
        ctx.strokeStyle = "rgba(148, 163, 184, 0.25)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.arc(cx, cy, r, 0, Math.PI * 2);
        ctx.stroke();

        ctx.beginPath();
        ctx.moveTo(cx - r, cy); ctx.lineTo(cx + r, cy);
        ctx.moveTo(cx, cy - r); ctx.lineTo(cx, cy + r);
        ctx.stroke();

        // Deadzone ring
        if (dz > 0) {
            ctx.fillStyle = "rgba(246, 224, 94, 0.08)";
            ctx.strokeStyle = "rgba(246, 224, 94, 0.45)";
            ctx.beginPath();
            ctx.arc(cx, cy, r * (dz / 100), 0, Math.PI * 2);
            ctx.fill();
            ctx.stroke();
        }

        // Record trail & circularity sectors
        const mag = Math.hypot(x, y);
        if (mag > 0.15) {
            trail.push([x, y]);
            if (trail.length > 360) trail.shift();
        }
        if (mag > 0.55) {
            let ang = Math.atan2(y, x);
            if (ang < 0) ang += Math.PI * 2;
            const bin = Math.min(71, Math.floor((ang / (Math.PI * 2)) * 72));
            if (mag > sectors[bin]) sectors[bin] = mag;
        }

        // Draw recorded trail
        if (trail.length > 1) {
            ctx.strokeStyle = "rgba(56, 189, 248, 0.48)";
            ctx.lineWidth = 1.5;
            ctx.beginPath();
            for (let i = 0; i < trail.length; i++) {
                const px = cx + trail[i][0] * r;
                const py = cy + trail[i][1] * r;
                if (i === 0) ctx.moveTo(px, py);
                else ctx.lineTo(px, py);
            }
            ctx.stroke();
        }

        // Stick vector & dot
        const px = cx + Math.max(-1.12, Math.min(1.12, x)) * r;
        const py = cy + Math.max(-1.12, Math.min(1.12, y)) * r;
        ctx.strokeStyle = "#38bdf8";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(cx, cy);
        ctx.lineTo(px, py);
        ctx.stroke();

        const isDrifting = mag > 0.05 && mag < 0.35;
        ctx.fillStyle = isDrifting ? "#f6e05e" : "#38bdf8";
        ctx.beginPath();
        ctx.arc(px, py, 5, 0, Math.PI * 2);
        ctx.fill();

        // Compute average circularity error over populated sectors (need >= 16 sectors)
        let pop = 0, errSum = 0;
        for (let i = 0; i < sectors.length; i++) {
            if (sectors[i] > 0.55) {
                pop++;
                errSum += Math.abs(sectors[i] - 1.0);
            }
        }
        const circErr = pop >= 16 ? (errSum / pop) * 100 : null;
        return { mag, circErr };
    }

    const PLAYER_ORDER_KEY = "cw_gp_player_order";
    function loadPlayerOrder() {
        try {
            const raw = localStorage.getItem(PLAYER_ORDER_KEY);
            const arr = raw ? JSON.parse(raw) : [];
            return Array.isArray(arr) ? arr.map(String) : [];
        } catch {
            return [];
        }
    }
    function savePlayerOrder(order) {
        try {
            localStorage.setItem(PLAYER_ORDER_KEY, JSON.stringify(order.slice(0, 16)));
        } catch { /* ignore */ }
    }
    let playerOrder = loadPlayerOrder();
    let lastRosterKey = "";

    function promoteToPlayerOne(deviceKey, label) {
        if (!deviceKey) return;
        playerOrder = [deviceKey, ...playerOrder.filter((k) => k !== deviceKey)];
        savePlayerOrder(playerOrder);
        selectedSlot = 0;
        const sel = byId("gp-slot-select");
        if (sel) sel.value = "0";
        lastRosterKey = "";
        lastRenderKey = "";
        toast(`${label} assigned as Player 1`, "ok");
    }

    function buildUnifiedControllers() {
        const list = [];
        const xslots = Array.isArray(lastXInput?.slots) ? lastXInput.slots : [];
        const rawHids = inputLab?.getAllHidGamepads?.() || [];
        const pads = (navigator.getGamepads ? Array.from(navigator.getGamepads()) : []).filter(Boolean);

        // 1. Native Win32 Raw HID controllers (PlayStation, Switch, DirectInput; never Xbox 045E)
        for (const rh of rawHids) {
            const ng = rh.normalizedGamepad;
            if (!ng) continue;
            const rv = String(rh.vid || "").replace(/^0x/i, "").toUpperCase();
            const rp = String(rh.pid || "").replace(/^0x/i, "").toUpperCase();
            if (rv === "045E" || (ng.shellStyle === "xbox" && xslots.length > 0)) continue;

            const hidMatch = (lastXInput?.hidControllers || []).find((c) => {
                const cv = String(c.vid || "").replace(/^0x/i, "").toUpperCase();
                const cp = String(c.pid || "").replace(/^0x/i, "").toUpperCase();
                return cv === rv && cp === rp;
            });
            const transport = hidMatch?.transport || "Raw HID";
            const totalBtns = ng.shellStyle === "ps5" ? 19 : ng.hasTouchpad ? 18 : 17;
            const btns = [];
            for (let i = 0; i < totalBtns; i++) {
                btns.push({
                    idx: i,
                    label: buttonLabelFor(i, ng.shellStyle),
                    pressed: (ng.buttonsMask & (1 << i)) !== 0
                });
            }
            const batPct = ng.batteryPercent ?? hidMatch?.batteryPercent;
            const batteryText = batPct != null
                ? `🔋 ${batPct}%${ng.batteryCharging ? " ⚡" : ""} · ${transport}`
                : transport;
            const deviceKey = `hid:${rv}:${rp}`;
            list.push({
                deviceKey,
                connected: true,
                name: ng.model || rh.name || "PlayStation / HID Controller",
                source: `${transport} · Native Win32 Raw HID`,
                detectedShellStyle: ng.shellStyle,
                hasTouchpad: Boolean(ng.hasTouchpad),
                lx: ng.lx,
                ly: ng.ly,
                rx: ng.rx,
                ry: ng.ry,
                lt: ng.lt,
                rt: ng.rt,
                btns,
                batteryText,
                xinputSlot: null,
                hardwareHz: rh.polling?.currentHz || 0,
                hardwareAvgMs: rh.polling?.avgMs || 0,
                isActiveInput: Boolean(ng.buttonsMask || Math.hypot(ng.lx, ng.ly) > 0.25 || Math.hypot(ng.rx, ng.ry) > 0.25 || ng.lt > 0.1 || ng.rt > 0.1),
                sig: `rawhid|${deviceKey}|${ng.shellStyle}|${ng.lx.toFixed(3)},${ng.ly.toFixed(3)},${ng.rx.toFixed(3)},${ng.ry.toFixed(3)},${ng.lt.toFixed(2)},${ng.rt.toFixed(2)},${ng.buttonsMask}`
            });
        }

        // 2. Native XInput Slots fused with 60+ FPS W3C Gamepad API when available
        const xboxPads = pads.filter((p) => detectControllerProfile(p, lastXInput?.hidControllers).shellStyle === "xbox");
        xslots.forEach((xs, xi) => {
            const xHid = (lastXInput?.hidControllers || []).find((c) => String(c.vid || "").replace(/^0x/i, "").toUpperCase() === "045E");
            const shellStyle = "xbox";
            const isVirtualBridge = Boolean(vigemStatus?.active && vigemStatus.virtualSlot != null && xs.slot === vigemStatus.virtualSlot);
            const w3cPad = isVirtualBridge ? null : (xboxPads[xi] || xboxPads[xs.slot] || null);
            let lx, ly, rx, ry, lt, rt, btns, source, sig;
            if (w3cPad) {
                const axes = w3cPad.axes || [];
                lx = axes[0] || 0;
                ly = axes[1] || 0;
                rx = axes[2] || 0;
                ry = axes[3] || 0;
                lt = w3cPad.buttons?.[6]?.value ?? xs.leftTrigger;
                rt = w3cPad.buttons?.[7]?.value ?? xs.rightTrigger;
                const rawBtns = w3cPad.buttons || [];
                const totalBtns = Math.max(rawBtns.length, 17);
                btns = [];
                for (let i = 0; i < totalBtns; i++) {
                    const b = rawBtns[i];
                    btns.push({
                        idx: i,
                        label: buttonLabelFor(i, shellStyle),
                        pressed: Boolean(b?.pressed || (b?.value ?? 0) > 0.5)
                    });
                }
                source = `${xHid?.transport || "Xbox"} · W3C 60Hz + XInput`;
                sig = `xpad|${xs.slot}|${lx.toFixed(3)},${ly.toFixed(3)},${rx.toFixed(3)},${ry.toFixed(3)},${lt.toFixed(2)},${rt.toFixed(2)},${btns.map((b) => b.pressed ? "1" : "0").join("")}`;
            } else {
                lx = xs.lx;
                ly = -xs.ly;
                rx = xs.rx;
                ry = -xs.ry;
                lt = xs.leftTrigger;
                rt = xs.rightTrigger;
                btns = STD_BUTTONS.slice(0, 17).map((_, i) => {
                    let pressed = false;
                    if (i === 6) pressed = xs.leftTrigger > 0.15;
                    else if (i === 7) pressed = xs.rightTrigger > 0.15;
                    else {
                        const pair = XINPUT_BITS.find(([, idx]) => idx === i);
                        if (pair) pressed = (xs.buttons & pair[0]) !== 0;
                    }
                    return { idx: i, label: buttonLabelFor(i, shellStyle), pressed };
                });
                source = `${xHid?.transport || "XInput"} · Native ${lastXInput?.xinputDll || "XInput"}`;
                sig = `xinput|${xs.slot}|${xs.packetNumber}`;
            }
            if (isVirtualBridge) {
                source = "CoreWatch 250 Hz ViGEmBus Output";
            }
            const deviceKey = `xinput:${xs.slot}`;
            list.push({
                deviceKey,
                connected: true,
                name: isVirtualBridge
                    ? `Virtual Xbox 360 Bridge (Slot ${xs.slot + 1} · Corrected)`
                    : (xHid?.model || `Xbox / XInput Controller (Slot ${xs.slot + 1})`),
                source,
                detectedShellStyle: shellStyle,
                hasTouchpad: false,
                lx, ly, rx, ry, lt, rt, btns,
                batteryText: isVirtualBridge ? "250 Hz Bridge · Corrected" : `${xs.batteryType} · ${xs.batteryLevel}`,
                xinputSlot: xs.slot,
                isVirtualBridge,
                hardwareHz: 0,
                hardwareAvgMs: 0,
                isActiveInput: Boolean(btns.some((b) => b.pressed) || Math.hypot(lx, ly) > 0.25 || Math.hypot(rx, ry) > 0.25 || lt > 0.1 || rt > 0.1),
                sig
            });
        });

        // 3. W3C Gamepad API fallback for any browser-only controllers not covered above
        for (const pad of pads) {
            const prof = detectControllerProfile(pad, lastXInput?.hidControllers);
            const alreadyHid = list.some((c) => c.detectedShellStyle === prof.shellStyle && c.deviceKey.startsWith("hid:"));
            const alreadyXInput = prof.shellStyle === "xbox" && xslots.length > 0;
            if (alreadyHid || alreadyXInput) continue;
            const axes = pad.axes || [];
            const lx = axes[0] || 0;
            const ly = axes[1] || 0;
            const rx = axes[2] || 0;
            const ry = axes[3] || 0;
            const lt = pad.buttons?.[6]?.value ?? 0;
            const rt = pad.buttons?.[7]?.value ?? 0;
            const rawBtns = pad.buttons || [];
            const minCount = prof.shellStyle === "ps5" ? 19 : prof.hasTouchpad ? 18 : 17;
            const totalBtns = Math.max(rawBtns.length, minCount);
            const btns = [];
            for (let i = 0; i < totalBtns; i++) {
                const b = rawBtns[i];
                btns.push({
                    idx: i,
                    label: buttonLabelFor(i, prof.shellStyle),
                    pressed: Boolean(b?.pressed || (b?.value ?? 0) > 0.5)
                });
            }
            const deviceKey = `w3c:${pad.index}:${prof.shellStyle}`;
            list.push({
                deviceKey,
                connected: true,
                name: prof.model,
                source: `${prof.transport} · W3C HID`,
                detectedShellStyle: prof.shellStyle,
                hasTouchpad: prof.hasTouchpad,
                lx, ly, rx, ry, lt, rt, btns,
                batteryText: prof.transport,
                xinputSlot: null,
                isActiveInput: Boolean(btns.some((b) => b.pressed) || Math.hypot(lx, ly) > 0.25),
                sig: `w3c|${pad.index}|${prof.shellStyle}|${lx.toFixed(3)},${ly.toFixed(3)},${rx.toFixed(3)},${ry.toFixed(3)},${lt.toFixed(2)},${rt.toFixed(2)},${btns.map((b) => b.pressed ? "1" : "0").join("")}`
            });
        }

        // Sort by user's custom Player 1-4 order
        list.sort((a, b) => {
            const ia = playerOrder.indexOf(a.deviceKey);
            const ib = playerOrder.indexOf(b.deviceKey);
            const ra = ia === -1 ? 999 : ia;
            const rb = ib === -1 ? 999 : ib;
            return ra - rb;
        });
        return list;
    }

    const rosterPills = new Map();
    function renderPlayerRoster(controllers, inspectedIdx) {
        const host = byId("gp-player-roster");
        if (!host) return;
        const rKey = controllers.map((c, i) => `${i}:${c.deviceKey}:${i === inspectedIdx ? 1 : 0}:${c.isVirtualBridge ? 1 : 0}`).join("|");
        if (rKey === lastRosterKey) {
            for (const c of controllers) {
                const p = rosterPills.get(c.deviceKey);
                if (p) p.className = "diag-pill " + ((c.isActiveInput || c.isVirtualBridge) ? "diag-ok" : "diag-neutral");
            }
            return;
        }
        lastRosterKey = rKey;
        rosterPills.clear();

        host.replaceChildren();
        if (!controllers.length) {
            host.append(el("span", "mod-card-sub", "No active controllers detected yet — plug in or press any button on USB or Bluetooth."));
            return;
        }
        controllers.forEach((c, idx) => {
            const chip = el("div", `gp-player-chip${idx === 0 ? " is-p1" : ""}${idx === inspectedIdx ? " is-selected" : ""}`);
            chip.title = `Click to inspect Player ${idx + 1} (${c.name})`;
            chip.addEventListener("click", () => {
                selectedSlot = idx;
                const sel = byId("gp-slot-select");
                if (sel) sel.value = String(idx);
                resetDiagnostics();
                lastRosterKey = "";
                lastRenderKey = "";
            });

            const statusPill = pill(c.batteryText, (c.isActiveInput || c.isVirtualBridge) ? "ok" : "neutral");
            rosterPills.set(c.deviceKey, statusPill);
            chip.append(
                el("span", "gp-player-badge", `P${idx + 1}`),
                el("strong", "", c.name),
                statusPill
            );
            if (idx > 0) {
                const p1Btn = el("button", "console-clear-btn", "★ Make P1");
                p1Btn.type = "button";
                p1Btn.title = `Assign ${c.name} as Player 1`;
                p1Btn.addEventListener("click", (ev) => {
                    ev.stopPropagation();
                    promoteToPlayerOne(c.deviceKey, c.name);
                });
                chip.append(p1Btn);
            }
            host.append(chip);
        });
    }

    function readActiveInput() {
        const controllers = buildUnifiedControllers();
        const idx = controllers.length ? Math.min(selectedSlot, controllers.length - 1) : 0;
        renderPlayerRoster(controllers, idx);
        if (controllers.length) {
            return controllers[idx];
        }
        return {
            connected: false,
            name: "No Controller Active",
            source: "Standby — plug in or press any button on a wired/Bluetooth controller",
            lx: 0, ly: 0, rx: 0, ry: 0, lt: 0, rt: 0,
            btns: STD_BUTTONS.map((label, i) => ({ idx: i, label, pressed: false })),
            batteryText: "—",
            xinputSlot: null,
            sig: ""
        };
    }

    let lastRenderKey = "";
    let xinputInFlight = false;
    let hidScanQueued = false;

    function updateFrame() {
        if (!activeGamepadView || document.hidden) {
            rafId = null;
            return;
        }
        rafId = requestAnimationFrame(updateFrame);
        const inp = readActiveInput();

        // Polling rate Hz measurement
        const now = performance.now();
        if (inp.connected && inp.sig && inp.sig !== lastPacketSig) {
            if (lastPacketTime > 0) {
                const dt = now - lastPacketTime;
                if (dt > 0.5 && dt < 250) {
                    pollDeltas.push(dt);
                    if (pollDeltas.length > 40) pollDeltas.shift();
                }
            }
            lastPacketTime = now;
            lastPacketSig = inp.sig;
        }
        const calKey = `${cal.leftDeadzonePct},${cal.rightDeadzonePct},${cal.leftCenterX},${cal.leftCenterY},${cal.rightCenterX},${cal.rightCenterY},${cal.ltMinPct},${cal.ltMaxPct},${cal.rtMinPct},${cal.rtMaxPct},${cal.antiDeadzonePct},${vigemStatus?.active ? 1 : 0},${vigemStatus?.virtualSlot ?? -1}`;
        const renderKey = `${inp.connected ? 1 : 0}|${inp.name}|${inp.source}|${inp.batteryText}|${inp.sig}|${deadzonePct}|${trails.L.length}|${trails.R.length}|${calKey}`;
        if (renderKey === lastRenderKey) return;
        lastRenderKey = renderKey;

        const rafAvgDt = pollDeltas.length ? pollDeltas.reduce((a, b) => a + b, 0) / pollDeltas.length : 0;
        const rafHz = rafAvgDt > 0 ? Math.round(1000 / rafAvgDt) : 0;
        const hz = inp.hardwareHz > 0 ? inp.hardwareHz : rafHz;
        const avgDt = inp.hardwareAvgMs > 0 ? inp.hardwareAvgMs : rafAvgDt;

        const isBridgedSource = Boolean(vigemStatus?.active && inp.xinputSlot != null && inp.xinputSlot === vigemStatus.sourceSlot);
        const ltAltered = cal.ltMinPct > 0 || cal.ltMaxPct < 100;
        const rtAltered = cal.rtMinPct > 0 || cal.rtMaxPct < 100;
        const fixedLt = Math.round(correctTriggerPreview(inp.lt, cal.ltMinPct, cal.ltMaxPct) * 100);
        const fixedRt = Math.round(correctTriggerPreview(inp.rt, cal.rtMinPct, cal.rtMaxPct) * 100);
        const ltActiveFix = Boolean((isBridgedSource || inp.isVirtualBridge) && ltAltered);
        const rtActiveFix = Boolean((isBridgedSource || inp.isVirtualBridge) && rtAltered);

        inputLab?.updateGamepadVisual?.({
            ...inp,
            lt: (isBridgedSource && ltAltered) ? fixedLt / 100 : inp.lt,
            rt: (isBridgedSource && rtAltered) ? fixedRt / 100 : inp.rt,
            ltCalibrated: ltActiveFix,
            rtCalibrated: rtActiveFix
        });

        const lRes = drawStick("gp-canvas-l", inp.lx, inp.ly, trails.L, maxSectors.L, deadzonePct);
        const rRes = drawStick("gp-canvas-r", inp.rx, inp.ry, trails.R, maxSectors.R, deadzonePct);

        if (inp.lt > peakTriggers.L) peakTriggers.L = inp.lt;
        if (inp.rt > peakTriggers.R) peakTriggers.R = inp.rt;

        const lDrift = lRes.mag > 0.05 && lRes.mag < 0.35;
        const rDrift = rRes.mag > 0.05 && rRes.mag < 0.35;
        const recDz = Math.min(25, Math.max(5, Math.ceil(Math.max(lRes.mag, rRes.mag) * 100) + 2));

        show("gp-active-name", inp.name);
        show("gp-active-sub", `${inp.source} · Battery: ${inp.batteryText}`);

        const kpi = byId("gp-kpi");
        if (kpi) {
            const totalChatter = Array.from(chatterCount.values()).reduce((a, b) => a + b, 0);
            const entries = [
                ["Status", inp.connected ? "Connected" : "Waiting", inp.connected ? "ok" : ""],
                ["Poll Rate", hz ? `${hz} Hz (${avgDt.toFixed(1)}ms)` : "Move stick", hz >= 120 ? "ok" : ""],
                ["Stick Drift", (lDrift || rDrift) ? "Detected" : "Clean", (lDrift || rDrift) ? "warn" : "ok"],
                ["Rec. Deadzone", inp.connected ? `${recDz}%` : "5%", ""],
                ["Btn Chatter", String(totalChatter), totalChatter > 0 ? "warn" : "ok"]
            ];
            if (kpi.childElementCount !== entries.length) {
                kpi.replaceChildren(...entries.map(([lbl, val, tone]) => kpiChip(lbl, val, tone)));
            } else {
                entries.forEach(([, val, tone], i) => {
                    const chip = kpi.children[i];
                    if (!chip) return;
                    chip.className = "mod-kpi-chip" + (tone ? " is-" + tone : "");
                    const st = chip.querySelector("strong");
                    if (st && st.textContent !== val) st.textContent = val;
                });
            }
        }

        show("gp-l-xy", `X: ${inp.lx.toFixed(3)}  Y: ${inp.ly.toFixed(3)}`);
        show("gp-l-mag", `Offset: ${(lRes.mag * 100).toFixed(1)}%${lDrift ? " ⚠ DRIFT" : ""}`);
        show("gp-l-circ", `Circularity Err: ${lRes.circErr != null ? lRes.circErr.toFixed(1) + "%" : "Rotate 360°"}`);

        show("gp-r-xy", `X: ${inp.rx.toFixed(3)}  Y: ${inp.ry.toFixed(3)}`);
        show("gp-r-mag", `Offset: ${(rRes.mag * 100).toFixed(1)}%${rDrift ? " ⚠ DRIFT" : ""}`);
        show("gp-r-circ", `Circularity Err: ${rRes.circErr != null ? rRes.circErr.toFixed(1) + "%" : "Rotate 360°"}`);

        // Live Raw -> Corrected Software Preview (matches Rust ViGEmBus correction math 1:1)
        const fixedLs = correctStickMagPreview(inp.lx, inp.ly, cal.leftCenterX, cal.leftCenterY, cal.leftDeadzonePct, cal.antiDeadzonePct) * 100;
        const fixedRs = correctStickMagPreview(inp.rx, inp.ry, cal.rightCenterX, cal.rightCenterY, cal.rightDeadzonePct, cal.antiDeadzonePct) * 100;

        const ltBar = byId("gp-lt-fill");
        const rtBar = byId("gp-rt-fill");
        if (ltBar) {
            ltBar.style.width = `${(isBridgedSource && ltAltered) ? fixedLt : Math.round(inp.lt * 100)}%`;
            ltBar.classList.toggle("is-calibrated", ltActiveFix);
            ltBar.classList.toggle("is-calibrated-pending", !ltActiveFix && ltAltered);
        }
        if (rtBar) {
            rtBar.style.width = `${(isBridgedSource && rtAltered) ? fixedRt : Math.round(inp.rt * 100)}%`;
            rtBar.classList.toggle("is-calibrated", rtActiveFix);
            rtBar.classList.toggle("is-calibrated-pending", !rtActiveFix && rtAltered);
        }
        show(
            "gp-lt-val",
            isBridgedSource && ltAltered
                ? `Raw ${Math.round(inp.lt * 100)}% → Fixed ${fixedLt}% (Bridge Slot ${(vigemStatus.virtualSlot ?? 1) + 1})`
                : `${Math.round(inp.lt * 100)}% (Peak ${Math.round(peakTriggers.L * 100)}%)`
        );
        show(
            "gp-rt-val",
            isBridgedSource && rtAltered
                ? `Raw ${Math.round(inp.rt * 100)}% → Fixed ${fixedRt}% (Bridge Slot ${(vigemStatus.virtualSlot ?? 1) + 1})`
                : `${Math.round(inp.rt * 100)}% (Peak ${Math.round(peakTriggers.R * 100)}%)`
        );

        setPreviewChip("gp-prev-lt", "LT", `${Math.round(inp.lt * 100)}% → ${fixedLt}%`, fixedLt >= 98 ? "ok" : "");
        setPreviewChip("gp-prev-rt", "RT", `${Math.round(inp.rt * 100)}% → ${fixedRt}%`, fixedRt >= 98 ? "ok" : "");
        setPreviewChip("gp-prev-ls", "LS", `${(lRes.mag * 100).toFixed(1)}% → ${fixedLs.toFixed(1)}%`, lDrift && fixedLs === 0 ? "ok" : "");
        setPreviewChip("gp-prev-rs", "RS", `${(rRes.mag * 100).toFixed(1)}% → ${fixedRs.toFixed(1)}%`, rDrift && fixedRs === 0 ? "ok" : "");

        // Button matrix + chatter detection
        const grid = byId("gp-buttons-grid");
        if (grid) {
            if (grid.childElementCount !== inp.btns.length) {
                grid.replaceChildren(...inp.btns.map((b) => {
                    const node = el("div", "gp-btn-pill", b.label);
                    node.dataset.btnIdx = String(b.idx);
                    return node;
                }));
            }
            for (let i = 0; i < inp.btns.length; i++) {
                const b = inp.btns[i];
                const was = prevPressed.get(b.idx) || false;
                if (b.pressed && !was) {
                    const prevT = lastPressTime.get(b.idx) || 0;
                    if (prevT > 0 && now - prevT < 35) {
                        chatterCount.set(b.idx, (chatterCount.get(b.idx) || 0) + 1);
                    }
                    lastPressTime.set(b.idx, now);
                }
                prevPressed.set(b.idx, b.pressed);
                const node = grid.children[i];
                if (node) {
                    node.classList.toggle("is-pressed", b.pressed);
                    node.classList.toggle("is-chatter", (chatterCount.get(b.idx) || 0) > 0);
                    node.classList.toggle("is-calibrated", (b.idx === 6 && ltActiveFix) || (b.idx === 7 && rtActiveFix));
                    node.classList.toggle("is-calibrated-pending", (b.idx === 6 && !ltActiveFix && ltAltered) || (b.idx === 7 && !rtActiveFix && rtAltered));
                }
            }
        }

        // Automated diagnostics summary
        const diagEl = byId("gp-diag-findings");
        if (diagEl) {
            const notes = [];
            if (!inp.connected) {
                notes.push("Connect a controller via USB or Bluetooth and press any button to start live diagnostics.");
            } else {
                if (lDrift) notes.push(`⚠ Left Stick resting drift (${(lRes.mag * 100).toFixed(1)}%) — try Windows Calibration (joy.cpl) or raise in-game deadzone to ${recDz}%.`);
                if (rDrift) notes.push(`⚠ Right Stick resting drift (${(rRes.mag * 100).toFixed(1)}%) — try Windows Calibration (joy.cpl) or raise in-game deadzone to ${recDz}%.`);
                if (lRes.circErr != null && lRes.circErr > 12) notes.push(`⚠ Left Stick high circularity error (${lRes.circErr.toFixed(1)}%) — worn potentiometer or outer gate.`);
                if (rRes.circErr != null && rRes.circErr > 12) notes.push(`⚠ Right Stick high circularity error (${rRes.circErr.toFixed(1)}%) — worn potentiometer or outer gate.`);
                if (peakTriggers.L > 0.1 && peakTriggers.L < 0.95) {
                    const peakFixedL = Math.round(correctTriggerPreview(peakTriggers.L, cal.ltMinPct, cal.ltMaxPct) * 100);
                    if (isBridgedSource && peakFixedL >= 98) {
                        notes.push(`✅ Left Trigger raw hardware peaked at ${Math.round(peakTriggers.L * 100)}%, actively rescaled to ${peakFixedL}% via Virtual Bridge (Slot ${(vigemStatus.virtualSlot ?? 1) + 1}).`);
                    } else if (cal.ltMaxPct < 100 && peakFixedL >= 98) {
                        notes.push(`⚠ Left Trigger only reached ${Math.round(peakTriggers.L * 100)}% max travel — LT Max set to ${cal.ltMaxPct}%; start the Virtual Bridge (250 Hz) below to output 100%.`);
                    } else {
                        notes.push(`⚠ Left Trigger only reached ${Math.round(peakTriggers.L * 100)}% max travel — click "Auto-Fill from Measured Drift & Peaks" below to compensate to 100%.`);
                    }
                }
                if (peakTriggers.R > 0.1 && peakTriggers.R < 0.95) {
                    const peakFixedR = Math.round(correctTriggerPreview(peakTriggers.R, cal.rtMinPct, cal.rtMaxPct) * 100);
                    if (isBridgedSource && peakFixedR >= 98) {
                        notes.push(`✅ Right Trigger raw hardware peaked at ${Math.round(peakTriggers.R * 100)}%, actively rescaled to ${peakFixedR}% via Virtual Bridge (Slot ${(vigemStatus.virtualSlot ?? 1) + 1}).`);
                    } else if (cal.rtMaxPct < 100 && peakFixedR >= 98) {
                        notes.push(`⚠ Right Trigger only reached ${Math.round(peakTriggers.R * 100)}% max travel — RT Max set to ${cal.rtMaxPct}%; start the Virtual Bridge (250 Hz) below to output 100%.`);
                    } else {
                        notes.push(`⚠ Right Trigger only reached ${Math.round(peakTriggers.R * 100)}% max travel — click "Auto-Fill from Measured Drift & Peaks" below to compensate to 100%.`);
                    }
                }
                for (const [idx, cnt] of chatterCount.entries()) {
                    notes.push(`⚠ Switch chatter on ${STD_BUTTONS[idx] || "Btn " + (idx + 1)} (${cnt} rapid double-fires < 35ms).`);
                }
                if (!notes.length) notes.push("✅ No stick drift, trigger travel issues, or button chatter detected so far. Rotate both sticks 360° and squeeze both triggers to complete full check.");
            }
            diagEl.textContent = notes.join("\n");
        }
    }

    async function pollXInputBackend(includeHid = false) {
        hidScanQueued ||= includeHid;
        if (document.hidden || xinputInFlight) return;
        const scanHid = hidScanQueued;
        hidScanQueued = false;
        xinputInFlight = true;
        try {
            lastXInput = await invoke("gamepad_snapshot", { includeHid: scanHid });
            if (scanHid && lastXInput?.hidControllers) {
                const hidBox = byId("gp-hid-list");
                const vpSelect = byId("gp-cal-vidpid");
                const prevVp = vpSelect?.value || "";
                if (hidBox) {
                    hidBox.replaceChildren();
                    if (!lastXInput.hidControllers.length) {
                        hidBox.append(el("span", "mod-card-sub", "No dedicated HID gamepads reported on USB/Bluetooth."));
                    } else {
                        for (const c of lastXInput.hidControllers) {
                            const label = c.model && c.model !== c.name ? `${c.model}` : c.name;
                            const tp = c.hasTouchpad ? " · Touchpad" : "";
                            hidBox.append(pill(`🎮 ${label} (${c.transport}${tp})`, "info"));
                        }
                    }
                }
                if (vpSelect) {
                    const seenVp = new Set();
                    vpSelect.replaceChildren();
                    for (const c of lastXInput.hidControllers) {
                        const cleanVid = String(c.vid || "").replace(/^0x/i, "").toUpperCase();
                        const cleanPid = String(c.pid || "").replace(/^0x/i, "").toUpperCase();
                        if (!cleanVid || !cleanPid || cleanVid === "0000" || cleanPid === "0000") continue;
                        const vp = `VID_${cleanVid}&PID_${cleanPid}`;
                        if (seenVp.has(vp)) continue;
                        seenVp.add(vp);
                        const opt = el("option", "", `${c.model || c.name} (${vp})`);
                        opt.value = vp;
                        vpSelect.append(opt);
                    }
                    if (!seenVp.size) {
                        const opt = el("option", "", "No USB/BT HID VID/PID detected (Rescan HID)");
                        opt.value = "";
                        vpSelect.append(opt);
                    } else if (prevVp && seenVp.has(prevVp)) {
                        vpSelect.value = prevVp;
                    }
                }
            }
        } catch { /* ignore */ } finally {
            xinputInFlight = false;
            if (activeGamepadView && hidScanQueued) void pollXInputBackend();
        }
    }

    function setGamepadVisible(vis) {
        activeGamepadView = Boolean(vis);
        lastRenderKey = "";
        if (rafId) { cancelAnimationFrame(rafId); rafId = null; }
        if (xinputTimer) { clearInterval(xinputTimer); xinputTimer = null; }
        inputLab?.setVisible?.(activeGamepadView && !document.hidden);
        if (activeGamepadView && !document.hidden) {
            void pollXInputBackend(true);
            void refreshVigemStatus();
            void refreshKbmStatus();
            xinputTimer = setInterval(() => { if (activeGamepadView && !document.hidden) void pollXInputBackend(false); }, 50);
            rafId = requestAnimationFrame(updateFrame);
        }
    }
    document.addEventListener("visibilitychange", () => {
        if (!activeGamepadView) return;
        if (document.hidden) {
            if (rafId) { cancelAnimationFrame(rafId); rafId = null; }
            if (xinputTimer) { clearInterval(xinputTimer); xinputTimer = null; }
            inputLab?.setVisible?.(false);
        } else {
            setGamepadVisible(true);
        }
    });

    // Wire Gamepad Lab buttons
    byId("gp-slot-select")?.addEventListener("change", (ev) => {
        selectedSlot = Number(ev.currentTarget.value) || 0;
        resetDiagnostics();
    });
    byId("gp-dz-slider")?.addEventListener("input", (ev) => {
        deadzonePct = Number(ev.currentTarget.value) || 0;
        show("gp-dz-val", `${deadzonePct}%`);
    });
    byId("gp-reset-btn")?.addEventListener("click", resetDiagnostics);
    byId("gp-rescan-btn")?.addEventListener("click", () => {
        void pollXInputBackend(true);
        toast("Refreshing XInput & HID controllers…", "info");
    });

    async function runGpAction(action) {
        try {
            const msg = await invoke("gamepad_action", { action });
            show("gp-status", msg);
            toast(msg, "ok");
        } catch (err) {
            show("gp-status", String(err));
            toast(String(err), "crit");
        }
    }

    byId("gp-rumble-left")?.addEventListener("click", () => {
        const l = Number(byId("gp-rumble-l-pct")?.value || 80);
        void runGpAction({ kind: "rumble", slot: selectedSlot, left_pct: l, right_pct: 0, duration_ms: 700 });
    });
    byId("gp-rumble-right")?.addEventListener("click", () => {
        const r = Number(byId("gp-rumble-r-pct")?.value || 80);
        void runGpAction({ kind: "rumble", slot: selectedSlot, left_pct: 0, right_pct: r, duration_ms: 700 });
    });
    byId("gp-rumble-both")?.addEventListener("click", () => {
        const l = Number(byId("gp-rumble-l-pct")?.value || 80);
        const r = Number(byId("gp-rumble-r-pct")?.value || 80);
        void runGpAction({ kind: "rumble", slot: selectedSlot, left_pct: l, right_pct: r, duration_ms: 900 });
    });
    byId("gp-rumble-stop")?.addEventListener("click", () => void runGpAction({ kind: "stop_all_rumble" }));
    byId("gp-open-bt")?.addEventListener("click", () => void window.cwApp?.selectView?.("gamingdevices"));
    byId("gp-restart-bt")?.addEventListener("click", () => void runGpAction({ kind: "restart_bluetooth_service" }));

    // Wire Software Calibration & ViGEmBus Bridge controls
    function bindRange(id, setter) {
        byId(id)?.addEventListener("input", (ev) => {
            setter(Number(ev.currentTarget.value) || 0);
            syncCalControls();
            saveCalProfile();
        });
    }
    bindRange("gp-cal-ldz", (v) => { cal.leftDeadzonePct = v; });
    bindRange("gp-cal-rdz", (v) => { cal.rightDeadzonePct = v; });
    bindRange("gp-cal-lt-min", (v) => {
        cal.ltMinPct = v;
        if (cal.ltMaxPct < v + 10) cal.ltMaxPct = Math.min(100, v + 10);
    });
    bindRange("gp-cal-lt-max", (v) => {
        cal.ltMaxPct = v;
        if (cal.ltMinPct > v - 10) cal.ltMinPct = Math.max(0, v - 10);
    });
    bindRange("gp-cal-rt-min", (v) => {
        cal.rtMinPct = v;
        if (cal.rtMaxPct < v + 10) cal.rtMaxPct = Math.min(100, v + 10);
    });
    bindRange("gp-cal-rt-max", (v) => {
        cal.rtMaxPct = v;
        if (cal.rtMinPct > v - 10) cal.rtMinPct = Math.max(0, v - 10);
    });
    bindRange("gp-cal-adz", (v) => { cal.antiDeadzonePct = v; });
    bindRange("gp-cal-debounce", (v) => { cal.debounceMs = v; });

    byId("gp-cal-autofill")?.addEventListener("click", async () => {
        const inp = readActiveInput();
        if (inp.isVirtualBridge) {
            toast("Select the physical controller (P1) before running Auto-Fill so raw hardware peaks can be measured.", "warn");
            return;
        }
        const notes = [];
        if (inp.connected) {
            const lMag = Math.hypot(inp.lx, inp.ly);
            const rMag = Math.hypot(inp.rx, inp.ry);
            if (lMag < 0.45) {
                cal.leftCenterX = Number(inp.lx.toFixed(3));
                cal.leftCenterY = Number((-inp.ly).toFixed(3));
                cal.leftDeadzonePct = Math.max(6, Math.min(35, Math.ceil(lMag * 100) + 3));
                notes.push(`LS center & ${cal.leftDeadzonePct}% DZ`);
            }
            if (rMag < 0.45) {
                cal.rightCenterX = Number(inp.rx.toFixed(3));
                cal.rightCenterY = Number((-inp.ry).toFixed(3));
                cal.rightDeadzonePct = Math.max(6, Math.min(35, Math.ceil(rMag * 100) + 3));
                notes.push(`RS center & ${cal.rightDeadzonePct}% DZ`);
            }
        }
        if (peakTriggers.L >= 0.20 && peakTriggers.L < 0.96) {
            cal.ltMaxPct = Math.max(20, Math.min(100, Math.round(peakTriggers.L * 100) - 3));
            notes.push(`LT max ${cal.ltMaxPct}%`);
        } else if (peakTriggers.L >= 0.96 && cal.ltMaxPct < 100) {
            cal.ltMaxPct = 100;
            notes.push("LT max restored to 100%");
        }
        if (peakTriggers.R >= 0.20 && peakTriggers.R < 0.96) {
            cal.rtMaxPct = Math.max(20, Math.min(100, Math.round(peakTriggers.R * 100) - 3));
            notes.push(`RT max ${cal.rtMaxPct}%`);
        } else if (peakTriggers.R >= 0.96 && cal.rtMaxPct < 100) {
            cal.rtMaxPct = 100;
            notes.push("RT max restored to 100%");
        }
        syncCalControls();
        saveCalProfile();
        const physSlot = resolvePhysicalXInputSlot();
        let bridgeFailed = false;
        if (vigemStatus?.active) {
            try {
                const st = await invoke("gamepad_vigem_update", { profile: buildCorrectionProfile() });
                renderVigemStatus(st);
                notes.push("applied live to Virtual Bridge");
            } catch (err) {
                bridgeFailed = true;
                toast(String(err), "crit");
            }
        } else if (vigemStatus?.vigemInstalled && physSlot !== null && notes.length) {
            try {
                const st = await invoke("gamepad_vigem_start", { profile: buildCorrectionProfile() });
                renderVigemStatus(st);
                void pollXInputBackend(false);
                notes.push(`started Virtual Bridge (Slot ${(st.virtualSlot ?? 1) + 1})`);
            } catch (err) {
                bridgeFailed = true;
                show("gp-vigem-msg", String(err));
                toast(String(err), "warn");
            }
        } else if (!vigemStatus?.vigemInstalled && notes.length) {
            notes.push("install ViGEmBus or click Write Windows Calibration to apply");
        }
        const summary = notes.length
            ? `Auto-filled calibration: ${notes.join(", ")}.${bridgeFailed ? " (Virtual Bridge did not start — see message above.)" : ""}`
            : "Squeeze both triggers fully and release both sticks first so drift & peak travel can be measured.";
        show("gp-status", summary);
        if (!bridgeFailed) {
            toast(summary, notes.length ? "ok" : "info");
        }
    });

    byId("gp-cal-reset-sliders")?.addEventListener("click", async () => {
        cal.leftDeadzonePct = 6;
        cal.rightDeadzonePct = 6;
        cal.leftCenterX = 0;
        cal.leftCenterY = 0;
        cal.rightCenterX = 0;
        cal.rightCenterY = 0;
        cal.ltMinPct = 0;
        cal.ltMaxPct = 100;
        cal.rtMinPct = 0;
        cal.rtMaxPct = 100;
        cal.antiDeadzonePct = 0;
        cal.debounceMs = 30;
        syncCalControls();
        try { localStorage.removeItem(CAL_STORAGE_KEY); } catch { /* ignore */ }
        if (vigemStatus?.active) {
            try {
                const st = await invoke("gamepad_vigem_update", { profile: buildCorrectionProfile() });
                renderVigemStatus(st);
                toast("Reset software correction values and updated active Virtual Bridge.", "info");
                return;
            } catch (err) {
                toast(String(err), "warn");
            }
        }
        toast("Reset software correction values to defaults.", "info");
    });

    byId("gp-vigem-start")?.addEventListener("click", async () => {
        if (resolvePhysicalXInputSlot() === null) {
            const msg = "No physical XInput/Xbox controller detected for the Virtual Xbox 360 Bridge. For PlayStation/DirectInput controllers, use Write Windows Calibration or Steam Input.";
            show("gp-vigem-msg", msg);
            toast(msg, "warn");
            return;
        }
        try {
            const st = await invoke("gamepad_vigem_start", { profile: buildCorrectionProfile() });
            renderVigemStatus(st);
            void pollXInputBackend(false);
            show("gp-status", st.message);
            toast(st.message, "ok");
        } catch (err) {
            show("gp-vigem-msg", String(err));
            toast(String(err), "crit");
        }
    });
    byId("gp-vigem-update")?.addEventListener("click", async () => {
        try {
            const st = await invoke("gamepad_vigem_update", { profile: buildCorrectionProfile() });
            renderVigemStatus(st);
            toast("Updated live Virtual Xbox 360 correction curve.", "ok");
        } catch (err) {
            toast(String(err), "crit");
        }
    });
    byId("gp-vigem-stop")?.addEventListener("click", async () => {
        try {
            const st = await invoke("gamepad_vigem_stop");
            renderVigemStatus(st);
            show("gp-status", st.message);
            toast(st.message, "info");
        } catch (err) {
            toast(String(err), "crit");
        }
    });
    byId("gp-vigem-install")?.addEventListener("click", () => void runGpAction({ kind: "open_vigem_install" }));

    // Controller -> Controller Remapper & AntiMicroX KBM Profile Builder
    const XINPUT_REMAP_BUTTONS = [
        ["A", "A"], ["B", "B"], ["X", "X"], ["Y", "Y"],
        ["LB", "LB"], ["RB", "RB"], ["Back", "Back"], ["Start", "Start"],
        ["LS", "LS (Click)"], ["RS", "RS (Click)"],
        ["DUp", "D-Up"], ["DDown", "D-Down"], ["DLeft", "D-Left"], ["DRight", "D-Right"]
    ];
    const KBM_INPUT_LABELS = [
        ["RT", "RT (Right Trigger)"], ["LT", "LT (Left Trigger)"],
        ["RB", "RB"], ["LB", "LB"],
        ["A", "A"], ["B", "B"], ["X", "X"], ["Y", "Y"],
        ["LS", "LS (Click)"], ["RS", "RS (Click)"],
        ["Start", "Start"], ["Back", "Back"],
        ["DUp", "D-Up"], ["DDown", "D-Down"], ["DLeft", "D-Left"], ["DRight", "D-Right"]
    ];
    const KBM_ACTION_OPTIONS = [
        ["None", "None"],
        ["LeftClick", "Mouse Left"], ["RightClick", "Mouse Right"], ["MiddleClick", "Mouse Middle"],
        ["WheelUp", "Wheel Up"], ["WheelDown", "Wheel Down"],
        ["Space", "Space"], ["Shift", "Shift"], ["Ctrl", "Ctrl"], ["Alt", "Alt"],
        ["Tab", "Tab"], ["Esc", "Esc"], ["Enter", "Enter"], ["Back", "Backspace"],
        ["E", "E"], ["Q", "Q"], ["F", "F"], ["R", "R"],
        ["W", "W"], ["A", "A"], ["S", "S"], ["D", "D"],
        ["1", "1"], ["2", "2"], ["3", "3"], ["4", "4"], ["5", "5"], ["6", "6"], ["7", "7"], ["8", "8"], ["9", "9"],
        ["F1", "F1"], ["F2", "F2"], ["F3", "F3"], ["F4", "F4"], ["F5", "F5"],
        ["Up", "Arrow Up"], ["Down", "Arrow Down"], ["Left", "Arrow Left"], ["Right", "Arrow Right"]
    ];

    async function pushLiveRemapIfActive() {
        saveCalProfile();
        if (!vigemStatus?.active) return;
        try {
            const st = await invoke("gamepad_vigem_update", { profile: buildCorrectionProfile() });
            renderVigemStatus(st);
        } catch (err) {
            toast(String(err), "warn");
        }
    }

    function renderRemapGrid() {
        const grid = byId("gp-remap-grid");
        if (!grid) return;
        grid.replaceChildren(...XINPUT_REMAP_BUTTONS.map(([id, label]) => {
            const cell = el("label", "gp-remap-cell");
            cell.append(el("span", "", label));
            const sel = document.createElement("select");
            sel.className = "tab-sort-select";
            sel.setAttribute("aria-label", `Remap ${label}`);
            const defOpt = document.createElement("option");
            defOpt.value = id;
            defOpt.textContent = `${label} (Default)`;
            sel.append(defOpt);
            for (const [tId, tLabel] of XINPUT_REMAP_BUTTONS) {
                if (tId === id) continue;
                const opt = document.createElement("option");
                opt.value = tId;
                opt.textContent = `→ ${tLabel}`;
                sel.append(opt);
            }
            const noneOpt = document.createElement("option");
            noneOpt.value = "None";
            noneOpt.textContent = "Disabled";
            sel.append(noneOpt);
            sel.value = cal.buttonMap[id] || id;
            sel.addEventListener("change", () => {
                if (sel.value === id) delete cal.buttonMap[id];
                else cal.buttonMap[id] = sel.value;
                void pushLiveRemapIfActive();
            });
            cell.append(sel);
            return cell;
        }));
    }

    for (const [cbId, key] of [
        ["gp-remap-swap-sticks", "swapSticks"],
        ["gp-remap-swap-triggers", "swapTriggers"],
        ["gp-remap-inv-ly", "invertLeftY"],
        ["gp-remap-inv-ry", "invertRightY"]
    ]) {
        byId(cbId)?.addEventListener("change", (ev) => {
            cal[key] = Boolean(ev.currentTarget.checked);
            void pushLiveRemapIfActive();
        });
    }

    byId("gp-remap-reset")?.addEventListener("click", () => {
        cal.buttonMap = {};
        cal.swapSticks = false;
        cal.swapTriggers = false;
        cal.invertLeftY = false;
        cal.invertRightY = false;
        for (const cbId of ["gp-remap-swap-sticks", "gp-remap-swap-triggers", "gp-remap-inv-ly", "gp-remap-inv-ry"]) {
            const node = byId(cbId);
            if (node) node.checked = false;
        }
        renderRemapGrid();
        void pushLiveRemapIfActive();
        toast("Controller button & stick remap reset to defaults.", "info");
    });

    function renderKbmGrid() {
        const grid = byId("gp-kbm-grid");
        if (!grid || !kbmProfile) return;
        const ls = byId("gp-kbm-ls-mode");
        const rs = byId("gp-kbm-rs-mode");
        const spd = byId("gp-kbm-mouse-speed");
        if (ls) ls.value = kbmProfile.leftStickMode || "wasd";
        if (rs) rs.value = kbmProfile.rightStickMode || "mouse";
        if (spd) spd.value = String(kbmProfile.mouseSpeed ?? 55);
        show("gp-kbm-speed-val", String(kbmProfile.mouseSpeed ?? 55));

        grid.replaceChildren(...KBM_INPUT_LABELS.map(([id, label]) => {
            const cell = el("label", "gp-remap-cell");
            cell.append(el("span", "", label));
            const sel = document.createElement("select");
            sel.className = "tab-sort-select";
            sel.setAttribute("aria-label", `Bind ${label}`);
            for (const [val, text] of KBM_ACTION_OPTIONS) {
                const opt = document.createElement("option");
                opt.value = val;
                opt.textContent = text;
                sel.append(opt);
            }
            const cur = kbmProfile.bindings?.[id] || "None";
            sel.value = KBM_ACTION_OPTIONS.some(([v]) => v === cur) ? cur : "None";
            sel.addEventListener("change", () => {
                if (!kbmProfile.bindings) kbmProfile.bindings = {};
                if (sel.value === "None") delete kbmProfile.bindings[id];
                else kbmProfile.bindings[id] = sel.value;
            });
            cell.append(sel);
            return cell;
        }));
    }

    function renderKbmStatus(st) {
        kbmStatus = st;
        const instBtn = byId("gp-kbm-install");
        const launchBtn = byId("gp-kbm-launch");
        const stopBtn = byId("gp-kbm-stop");
        if (instBtn) {
            instBtn.hidden = false;
            if (st?.anticheatActive) {
                instBtn.className = "diag-pill diag-crit appmgr-pill-btn";
                instBtn.textContent = `🛡️ AC Safe (${st.anticheatActive})`;
                instBtn.title = `Blocked while ${st.anticheatActive} is active`;
                instBtn.disabled = true;
            } else if (st?.antimicroxRunning) {
                instBtn.className = "diag-pill diag-ok appmgr-pill-btn";
                instBtn.textContent = "● AntiMicroX: Running";
                instBtn.title = st.antimicroxPath || "AntiMicroX running";
                instBtn.disabled = true;
            } else if (st?.antimicroxInstalled) {
                instBtn.className = "diag-pill diag-ok appmgr-pill-btn";
                instBtn.textContent = "✓ AntiMicroX: ON";
                instBtn.title = st.antimicroxPath || "AntiMicroX installed";
                instBtn.disabled = true;
            } else {
                instBtn.className = "diag-pill diag-crit appmgr-pill-btn is-installable";
                instBtn.textContent = "⬇ AntiMicroX: OFF";
                instBtn.title = "Click to install AntiMicroX via App Center";
                instBtn.disabled = false;
            }
        }
        if (launchBtn) launchBtn.disabled = Boolean(st?.anticheatActive);
        if (stopBtn) stopBtn.disabled = !st?.antimicroxRunning;

        const presetSel = byId("gp-kbm-preset");
        if (presetSel && Array.isArray(st?.profiles)) {
            const prevId = kbmProfile?.id || presetSel.value || st.profiles[0]?.id;
            presetSel.replaceChildren(...st.profiles.map((p) => {
                const opt = document.createElement("option");
                opt.value = p.id;
                opt.textContent = p.name;
                return opt;
            }));
            const chosen = st.profiles.find((p) => p.id === prevId) || st.profiles[0];
            if (chosen) {
                presetSel.value = chosen.id;
                kbmProfile = structuredClone(chosen);
                renderKbmGrid();
                show("gp-kbm-msg", chosen.description || `Profile '${chosen.name}' loaded.`);
            }
        }
    }

    async function refreshKbmStatus() {
        try {
            const st = await invoke("gamepad_kbm_status");
            renderKbmStatus(st);
        } catch (err) {
            show("gp-kbm-msg", String(err));
        }
    }

    byId("gp-kbm-preset")?.addEventListener("change", (ev) => {
        const id = ev.currentTarget.value;
        const found = kbmStatus?.profiles?.find((p) => p.id === id);
        if (found) {
            kbmProfile = structuredClone(found);
            renderKbmGrid();
            show("gp-kbm-msg", found.description || `Loaded '${found.name}'.`);
        }
    });
    byId("gp-kbm-ls-mode")?.addEventListener("change", (ev) => {
        if (kbmProfile) kbmProfile.leftStickMode = ev.currentTarget.value;
    });
    byId("gp-kbm-rs-mode")?.addEventListener("change", (ev) => {
        if (kbmProfile) kbmProfile.rightStickMode = ev.currentTarget.value;
    });
    byId("gp-kbm-mouse-speed")?.addEventListener("input", (ev) => {
        const v = Number(ev.currentTarget.value) || 55;
        if (kbmProfile) kbmProfile.mouseSpeed = v;
        show("gp-kbm-speed-val", String(v));
    });

    byId("gp-kbm-install")?.addEventListener("click", async () => {
        const btn = byId("gp-kbm-install");
        if (btn) {
            btn.disabled = true;
            btn.textContent = "⏳ AntiMicroX…";
        }
        show("gp-kbm-msg", "Installing AntiMicroX via App Center (WinGet / Choco / Scoop)…");
        toast("Installing AntiMicroX via App Center…", "info");
        try {
            await invoke("app_installer_action", {
                action: { kind: "install_batch", ids: ["AntiMicroX.antimicrox"], manager: null }
            });
            await refreshKbmStatus();
            toast("AntiMicroX installed and ready.", "ok");
        } catch (err) {
            show("gp-kbm-msg", String(err));
            toast(String(err), "crit");
            await refreshKbmStatus();
        }
    });

    byId("gp-kbm-save")?.addEventListener("click", async () => {
        if (!kbmProfile) return;
        try {
            const st = await invoke("gamepad_kbm_save_profile", { profile: kbmProfile });
            renderKbmStatus(st);
            show("gp-kbm-msg", `Saved profile '${kbmProfile.name}'.`);
            toast(`Saved '${kbmProfile.name}' KBM profile.`, "ok");
        } catch (err) {
            toast(String(err), "crit");
        }
    });

    byId("gp-kbm-export")?.addEventListener("click", async () => {
        if (!kbmProfile) return;
        try {
            const path = await invoke("gamepad_kbm_export", { profile: kbmProfile });
            show("gp-kbm-msg", `Exported AntiMicroX profile: ${path}`);
            toast(`Exported .amgp profile to ${path}`, "ok");
        } catch (err) {
            toast(String(err), "crit");
        }
    });

    byId("gp-kbm-launch")?.addEventListener("click", async () => {
        if (!kbmProfile) return;
        try {
            const msg = await invoke("gamepad_kbm_launch", { profile: kbmProfile });
            show("gp-kbm-msg", msg);
            toast(msg, "ok");
            setTimeout(() => void refreshKbmStatus(), 600);
        } catch (err) {
            show("gp-kbm-msg", String(err));
            toast(String(err), "crit");
        }
    });

    byId("gp-kbm-stop")?.addEventListener("click", async () => {
        try {
            const msg = await invoke("gamepad_kbm_stop");
            show("gp-kbm-msg", msg);
            toast(msg, "info");
            setTimeout(() => void refreshKbmStatus(), 400);
        } catch (err) {
            toast(String(err), "crit");
        }
    });

    loadCalProfile();
    syncRemapCheckboxes();
    renderRemapGrid();

    byId("gp-win-cal-write")?.addEventListener("click", () => {
        const vidPid = byId("gp-cal-vidpid")?.value || "";
        if (!vidPid) {
            toast("No HID controller VID/PID selected. Plug in or connect a controller and click Rescan HID.", "warn");
            return;
        }
        void runGpAction({
            kind: "write_windows_calibration",
            vid_pid: vidPid,
            lt_max_pct: cal.ltMaxPct,
            rt_max_pct: cal.rtMaxPct,
            lx_center: cal.leftCenterX,
            ly_center: -cal.leftCenterY,
            rx_center: cal.rightCenterX,
            ry_center: -cal.rightCenterY
        });
    });
    byId("gp-win-cal-reset")?.addEventListener("click", async () => {
        const vidPid = byId("gp-cal-vidpid")?.value || null;
        const target = vidPid || "ALL DirectInput controllers";
        if (!(await confirmAction("Reset Windows Calibration?", `Delete custom Windows DirectInput calibration entries for ${target} and restore factory defaults?`, "Reset"))) {
            return;
        }
        void runGpAction({ kind: "reset_windows_calibration", vid_pid: vidPid });
    });
    byId("gp-usb-power-fix")?.addEventListener("click", () => void runGpAction({ kind: "disable_gamepad_power_saving" }));
    byId("gp-open-steam")?.addEventListener("click", () => void runGpAction({ kind: "open_steam_controller" }));
    syncCalControls();

    // =========================================================================
    // 2. GAMING & WIRELESS DEVICE MANAGER (Controllers, Earbuds, Phones, Peripherals)
    // =========================================================================
    let gamingDevicesData = null;
    let gdFilter = "all";

    function catIcon(cat) {
        if (cat === "controller") return "🎮";
        if (cat === "audio") return "🎧";
        if (cat === "phone") return "📱";
        if (cat === "peripheral") return "🖱️";
        return "📡";
    }

    async function runGdAction(action, reloadAfter = false) {
        try {
            const msg = await invoke("gamepad_action", { action });
            show("gd-status", msg);
            toast(msg, "ok");
            if (reloadAfter) await loadGamingDevices();
        } catch (err) {
            show("gd-status", String(err));
            toast(String(err), "crit");
        }
    }

    function renderBluetoothAdapters(adapters) {
        const grid = byId("gd-bt-adapters-grid");
        const countPill = byId("gd-bt-adapters-count");
        if (countPill) {
            countPill.textContent = `${adapters.length} radio${adapters.length === 1 ? "" : "s"}`;
            countPill.className = "diag-pill " + (adapters.some((a) => a.hasIssue) ? "diag-warn" : adapters.length ? "diag-ok" : "diag-neutral");
        }
        if (!grid) return;
        grid.replaceChildren();
        if (!adapters.length) {
            grid.append(el("div", "mod-card-sub", "No onboard or USB Bluetooth radio adapters detected. Plug in a Bluetooth dongle and click Scan Hardware."));
            return;
        }
        for (const ad of adapters) {
            const card = el("div", "mod-card" + (ad.enabled ? " is-active" : ""));
            const head = el("div", "mod-card-head");
            const badges = el("span", "panel-actions");
            if (ad.hasIssue) badges.append(pill(`⚠ CODE ${ad.errorCode}`, "crit"));
            else if (ad.enabled) badges.append(pill("ENABLED", "ok"));
            else badges.append(pill("DISABLED", "warn"));
            head.append(el("strong", "", `📡 ${ad.name}`), badges);
            card.append(
                head,
                el("div", "mod-card-sub", `${ad.manufacturer} · ${ad.status}`),
                el("div", "gd-adapter-id", ad.instanceId)
            );
            const acts = el("div", "panel-actions");
            if (ad.enabled) {
                const disBtn = el("button", "console-clear-btn", "⏸ Disable");
                disBtn.type = "button";
                disBtn.addEventListener("click", async () => {
                    if (!(await confirmAction(`Disable ${ad.name}?`, "Bluetooth devices paired to this radio will temporarily disconnect until you re-enable it.", "Disable"))) return;
                    await runGdAction({ kind: "set_bluetooth_adapter", instance_id: ad.instanceId, op: "disable" }, true);
                });
                const rstBtn = el("button", "console-clear-btn", "🔄 Restart");
                rstBtn.type = "button";
                rstBtn.addEventListener("click", () => void runGdAction({ kind: "set_bluetooth_adapter", instance_id: ad.instanceId, op: "restart" }, true));
                acts.append(disBtn, rstBtn);
            } else {
                const enBtn = el("button", "console-clear-btn btn-accent-action", "▶ Enable");
                enBtn.type = "button";
                enBtn.addEventListener("click", () => void runGdAction({ kind: "set_bluetooth_adapter", instance_id: ad.instanceId, op: "enable" }, true));
                acts.append(enBtn);
            }
            const rmBtn = el("button", "console-clear-btn btn-danger", "🗑 Remove");
            rmBtn.type = "button";
            rmBtn.addEventListener("click", async () => {
                if (!(await confirmAction(`Remove ${ad.name}?`, "Removes this Bluetooth adapter device node from Windows PnP (use Scan Hardware or reconnect the USB dongle to reinstall it).", "Remove Adapter"))) return;
                await runGdAction({ kind: "set_bluetooth_adapter", instance_id: ad.instanceId, op: "remove" }, true);
            });
            acts.append(rmBtn);
            card.append(acts);
            grid.append(card);
        }
    }

    function renderGamingDevices() {
        const grid = byId("gd-devices-grid");
        if (!grid || !gamingDevicesData) return;
        const d = gamingDevicesData;
        const adapters = Array.isArray(d.bluetoothAdapters) ? d.bluetoothAdapters : [];
        renderBluetoothAdapters(adapters);
        const kpi = byId("gd-kpi");
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("BT Radios", adapters.length, adapters.some((a) => a.hasIssue) ? "warn" : adapters.length ? "ok" : ""),
                kpiChip("Total Devices", d.total),
                kpiChip("Controllers", d.controllersCount, d.controllersCount ? "ok" : ""),
                kpiChip("Earbuds / Audio", d.audioCount, d.audioCount ? "ok" : ""),
                kpiChip("Phones", d.phonesCount),
                kpiChip("Issues", d.issuesCount, d.issuesCount ? "crit" : "ok")
            );
        }
        const q = (byId("gd-search")?.value || "").trim().toLowerCase();
        const filtered = d.devices.filter((dev) => {
            if (gdFilter !== "all" && dev.category !== gdFilter) return false;
            return !q || dev.name.toLowerCase().includes(q) || dev.manufacturer.toLowerCase().includes(q) || dev.connection.toLowerCase().includes(q);
        });
        show("gd-status", `Showing ${filtered.length} of ${d.total} Bluetooth device${d.total === 1 ? "" : "s"} (${adapters.length} Bluetooth radio${adapters.length === 1 ? "" : "s"}).`);
        grid.replaceChildren();
        if (!filtered.length) {
            grid.append(el("div", "mod-card", "No matching controllers, wireless earbuds, phones, or gaming peripherals found. Click Refresh after pairing or plugging in a device."));
            return;
        }
        for (const dev of filtered) {
            const card = el("div", "mod-card" + (dev.isDefaultAudio ? " is-active" : ""));
            const head = el("div", "mod-card-head");
            const badges = el("span", "panel-actions");
            badges.append(pill(dev.connection, "info"));
            if (dev.bluetoothConnected === true) badges.append(pill("CONNECTED", "ok"));
            else if (dev.bluetoothConnected === false) badges.append(pill("PAIRED", "neutral"));
            if (dev.isDefaultAudio) badges.append(pill("DEFAULT AUDIO", "ok"));
            if (dev.hasIssue) badges.append(pill("⚠ ISSUE", "crit"));
            head.append(el("strong", "", `${catIcon(dev.category)} ${dev.name}`), badges);
            const macSuffix = dev.bluetoothAddress ? ` · MAC ${formatMac(dev.bluetoothAddress)}` : "";
            card.append(
                head,
                el("div", "mod-card-sub", `${dev.manufacturer} · ${dev.status}${macSuffix}`)
            );
            if (dev.batteryPercent != null) {
                const batRow = el("div", "mod-card-sub", `🔋 Battery: ${dev.batteryPercent}%`);
                const bar = el("div", "gp-bat-bar");
                const fill = el("div", "gp-bat-fill" + (dev.batteryPercent <= 15 ? " is-low" : dev.batteryPercent <= 35 ? " is-warn" : ""));
                fill.style.width = `${Math.max(4, Math.min(100, dev.batteryPercent))}%`;
                bar.append(fill);
                card.append(batRow, bar);
            } else {
                const isDisc = dev.bluetoothConnected === false || String(dev.status || "").includes("Disconnected");
                card.append(el("div", "mod-card-sub", isDisc ? "🔋 Battery: — (Disconnected)" : "🔋 Battery: Not reported by device"));
            }
            if (dev.issueDetail) {
                card.append(el("div", "mod-card-sub", `⚠ ${dev.issueDetail}`));
            }
            const acts = el("div", "panel-actions");
            if (dev.category === "controller" || dev.category === "peripheral") {
                const isController = dev.category === "controller";
                const testBtn = el("button", "console-clear-btn btn-accent-action", isController ? "🎮 Test in Input Lab" : "🕹️ Open Input Lab");
                testBtn.type = "button";
                testBtn.addEventListener("click", () => {
                    if (dev.xinputSlot != null) {
                        selectedSlot = dev.xinputSlot;
                        const sel = byId("gp-slot-select");
                        if (sel) sel.value = String(dev.xinputSlot);
                    }
                    const lower = `${dev.name} ${dev.connection}`.toLowerCase();
                    const targetPane = isController ? "gamepad"
                        : lower.includes("mouse") ? "mouse"
                        : lower.includes("key") ? "keyboard" : "hid";
                    void window.cwApp?.selectView?.("gamepad")?.then?.(() => inputLab?.setPane?.(targetPane));
                });
                acts.append(testBtn);
            }
            if (dev.audioEndpointId && !dev.isDefaultAudio) {
                const setBtn = el("button", "console-clear-btn btn-accent-action", "🔊 Set Default Output");
                setBtn.type = "button";
                setBtn.addEventListener("click", () => void runGdAction({ kind: "set_default_audio", endpoint_id: dev.audioEndpointId }, true));
                acts.append(setBtn);
            }
            if (dev.category === "phone") {
                const plBtn = el("button", "console-clear-btn btn-accent-action", "📱 Open Phone Link");
                plBtn.type = "button";
                plBtn.addEventListener("click", () => void window.cwApp?.selectView?.("phonelink"));
                acts.append(plBtn);
            }
            if (dev.bluetoothAddress) {
                const isConnected = dev.bluetoothConnected === true;
                const connBtn = el(
                    "button",
                    isConnected ? "console-clear-btn" : "console-clear-btn btn-accent-action",
                    isConnected ? "🔌 Disconnect" : "🔗 Connect"
                );
                connBtn.type = "button";
                connBtn.title = isConnected
                    ? `Disconnect ${dev.name} (${formatMac(dev.bluetoothAddress)})`
                    : `Connect to paired Bluetooth device ${dev.name} (${formatMac(dev.bluetoothAddress)})`;
                connBtn.addEventListener("click", async () => {
                    connBtn.disabled = true;
                    connBtn.textContent = isConnected ? "Disconnecting…" : "Connecting…";
                    try {
                        await runGdAction({
                            kind: isConnected ? "disconnect_bluetooth_device" : "connect_bluetooth_device",
                            address_hex: dev.bluetoothAddress,
                            name: dev.name,
                        }, true);
                        // Follow-up refresh in case the Bluetooth radio finishes handshaking shortly after
                        window.setTimeout(() => { void loadGamingDevices(); }, 2500);
                    } finally {
                        if (connBtn.isConnected) {
                            connBtn.disabled = false;
                            connBtn.textContent = isConnected ? "🔌 Disconnect" : "🔗 Connect";
                        }
                    }
                });
                acts.append(connBtn);

                const unpairBtn = el("button", "console-clear-btn btn-danger", "🗑 Unpair BT");
                unpairBtn.type = "button";
                unpairBtn.addEventListener("click", async () => {
                    if (!(await confirmAction(`Unpair ${dev.name}?`, `Remove Bluetooth pairing for ${dev.name} (${formatMac(dev.bluetoothAddress)}) from Windows?`, "Unpair"))) return;
                    await runGdAction({ kind: "remove_bluetooth_device", address_hex: dev.bluetoothAddress }, true);
                });
                acts.append(unpairBtn);
            }
            if (acts.childElementCount > 0) card.append(acts);
            grid.append(card);
        }
    }

    let gamingDevicesInFlight = false;
    let gdPollTimer = null;
    function syncGdPollTimer() {
        if (gdPollTimer) return;
        gdPollTimer = setInterval(() => {
            const panel = byId("viewGamingDevicesPanel");
            if (!panel || panel.hidden) {
                clearInterval(gdPollTimer);
                gdPollTimer = null;
                return;
            }
            void loadGamingDevices(true);
        }, 30000);
    }
    async function loadGamingDevices(silent = false) {
        if (gamingDevicesInFlight) return;
        gamingDevicesInFlight = true;
        if (!silent) show("gd-status", "Scanning Bluetooth devices, adapters, controllers, earbuds & audio endpoints…");
        try {
            gamingDevicesData = await invoke("gaming_devices_snapshot");
            renderGamingDevices();
            syncGdPollTimer();
        } catch (err) {
            if (!silent) show("gd-status", String(err));
        } finally {
            gamingDevicesInFlight = false;
        }
    }

    let nearbyScanInFlight = false;
    async function scanNearbyBluetooth() {
        if (nearbyScanInFlight) return;
        nearbyScanInFlight = true;
        const card = byId("gd-nearby-card");
        const grid = byId("gd-nearby-grid");
        const countPill = byId("gd-nearby-count");
        const scanBtn = byId("gd-scan-nearby");
        if (card) card.hidden = false;
        if (scanBtn) {
            scanBtn.disabled = true;
            scanBtn.textContent = "⏳ Scanning (~3s)…";
        }
        if (grid) {
            grid.replaceChildren(el("div", "mod-card-sub", "Scanning for nearby Classic Bluetooth & BLE devices in pairing mode…"));
        }
        show("gd-status", "Scanning for nearby discoverable Bluetooth devices…");
        try {
            const found = await invoke("bluetooth_scan_nearby");
            if (countPill) {
                countPill.textContent = `${found.length} found`;
                countPill.className = "diag-pill " + (found.length ? "diag-ok" : "diag-neutral");
            }
            if (!grid) return;
            grid.replaceChildren();
            if (!found.length) {
                grid.append(el("div", "mod-card-sub", "No unpaired Bluetooth devices found nearby. Put your device in pairing mode (e.g. hold Share + PS on DualShock 4) and try again."));
                show("gd-status", "Nearby Bluetooth scan finished — 0 unpaired devices found.");
                return;
            }
            for (const dev of found) {
                const item = el("div", "mod-card");
                const head = el("div", "mod-card-head");
                const badges = el("span", "panel-actions");
                badges.append(pill(dev.protocol || "Bluetooth", "info"));
                head.append(el("strong", "", `📡 ${dev.name}`), badges);
                const subText = dev.addressHex ? `MAC ${formatMac(dev.addressHex)}` : "Ready to pair";
                const acts = el("div", "panel-actions");
                const pairBtn = el("button", "console-clear-btn btn-accent-action", "🔗 Pair");
                pairBtn.type = "button";
                pairBtn.disabled = dev.canPair === false;
                pairBtn.addEventListener("click", async () => {
                    pairBtn.disabled = true;
                    pairBtn.textContent = "Pairing…";
                    try {
                        await runGdAction({
                            kind: "pair_bluetooth_device",
                            device_id: dev.id,
                            address_hex: dev.addressHex || null,
                            name: dev.name,
                        }, true);
                    } finally {
                        if (pairBtn.isConnected) {
                            pairBtn.disabled = false;
                            pairBtn.textContent = "🔗 Pair";
                        }
                    }
                });
                acts.append(pairBtn);
                item.append(head, el("div", "mod-card-sub", subText), acts);
                grid.append(item);
            }
            show("gd-status", `Found ${found.length} nearby discoverable Bluetooth device(s).`);
        } catch (err) {
            show("gd-status", String(err));
            toast(String(err), "crit");
        } finally {
            nearbyScanInFlight = false;
            if (scanBtn) {
                scanBtn.disabled = false;
                scanBtn.textContent = "🔍 Scan Nearby to Pair";
            }
        }
    }

    byId("gd-refresh-btn")?.addEventListener("click", () => void loadGamingDevices());
    byId("gd-scan-nearby")?.addEventListener("click", () => void scanNearbyBluetooth());
    byId("gd-nearby-close")?.addEventListener("click", () => {
        const card = byId("gd-nearby-card");
        if (card) card.hidden = true;
    });
    byId("gd-scan-hw")?.addEventListener("click", () => void runGdAction({ kind: "scan_hardware_changes" }, true));
    byId("gd-search")?.addEventListener("input", renderGamingDevices);
    for (const btn of document.querySelectorAll("[data-gd-filter]")) {
        btn.addEventListener("click", () => {
            gdFilter = btn.dataset.gdFilter || "all";
            for (const b of document.querySelectorAll("[data-gd-filter]")) b.classList.toggle("active", b === btn);
            renderGamingDevices();
        });
    }
    byId("gd-open-phonelink")?.addEventListener("click", () => void window.cwApp?.selectView?.("phonelink"));
    byId("gd-open-devmgmt")?.addEventListener("click", () => void window.cwApp?.selectView?.("devices"));
    byId("gd-restart-bt")?.addEventListener("click", () => void runGdAction({ kind: "restart_bluetooth_service" }, true));

    return {
        showGamepad(vis) { setGamepadVisible(vis); },
        loadGamingDevices() { return loadGamingDevices(); },
        leaveGamingDevices() {
            if (gdPollTimer) {
                clearInterval(gdPollTimer);
                gdPollTimer = null;
            }
            gamingDevicesData = null;
            byId("gd-devices-grid")?.replaceChildren();
        }
    };
}
