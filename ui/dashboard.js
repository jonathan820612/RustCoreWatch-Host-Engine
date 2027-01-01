"use strict";

const byId = (id) => document.getElementById(id);
const unavailable = "—";
const smokeErrors = [];
let statusErrorUntil = 0;

function showToast(message, tone = "info", durationMs = 3400, action = null) {
    if (!message) return;
    log(message, tone);
    const stack = byId("cwToastStack");
    if (!stack || document.hidden) return;
    const normTone = tone === "ok" || tone === "warn" ? tone : (tone === "crit" || tone === "err") ? "crit" : "info";
    const icons = { ok: "✓", warn: "⚠", crit: "✕", info: "ℹ" };
    const card = document.createElement("div");
    card.className = `cw-toast tone-${normTone}`;
    card.setAttribute("role", "status");
    const ico = element("span", "cw-toast-ico", icons[normTone]);
    const displayMsg = (document.documentElement.dataset.streamerMode === "on" && typeof window.cwCensor === "function")
        ? window.cwCensor(String(message))
        : String(message);
    const text = element("span", "cw-toast-msg", displayMsg);
    card.append(ico, text);
    const dismiss = () => {
        if (card.dataset.dismissed) return;
        card.dataset.dismissed = "1";
        card.classList.add("is-leaving");
        setTimeout(() => card.remove(), 190);
    };
    if (action?.label && typeof action.onClick === "function") {
        const actBtn = document.createElement("button");
        actBtn.type = "button";
        actBtn.className = "cw-toast-action";
        actBtn.textContent = action.label;
        actBtn.addEventListener("click", () => {
            dismiss();
            action.onClick();
        });
        card.append(actBtn);
    }
    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "cw-toast-close";
    closeBtn.setAttribute("aria-label", "Dismiss notification");
    closeBtn.textContent = "✕";
    closeBtn.addEventListener("click", dismiss);
    card.append(closeBtn);
    const ms = Math.max(1800, Math.min(10000, Number(durationMs) || 3400));
    const bar = document.createElement("div");
    bar.className = "cw-toast-bar";
    bar.style.animationDuration = `${ms}ms`;
    card.append(bar);
    stack.append(card);
    while (stack.childElementCount > 4) stack.firstElementChild?.remove();
    setTimeout(dismiss, ms);
}
window.showToast = showToast;

const SPARK_MAX = 60;
const sparkBuffers = { cpu: [], gpu: [], vram: [], ram: [], pagefile: [], rx: [], tx: [] };
const SVG_NS = "http://www.w3.org/2000/svg";
const METRIC_STYLE_KEY = "cw-metric-styles-v1";
const METRIC_STYLES = [
    ["bar", "▬ Bar (Default)"],
    ["area", "⛰️ Area Graph"],
    ["segmented", "▮▮ Segmented LED"],
    ["minimal", "◷ Minimal (Compact)"]
];
const METRIC_VIZ_CONFIG = {
    "hw-cpu": { label: "CPU Load", buffer: "cpu", color: "var(--cw-accent-soft)", dynamic: true, track: ".track-bg" },
    "hw-gpu": { label: "GPU Load", buffer: "gpu", color: "#b794f4", dynamic: true, track: ".track-bg" },
    "hw-vram": { label: "VRAM Allocation", buffer: "vram", color: "#9f7aea", dynamic: true, track: ".track-bg" },
    "hw-ram": { label: "RAM Allocation", buffer: "ram", color: "#38b2ac", dynamic: true, track: ".track-bg" },
    "hw-pagefile": { label: "Pagefile Commitment", buffer: "pagefile", color: "#63b3ed", dynamic: true, track: ".track-bg" },
    "net-bandwidth": { label: "Network Throughput", buffer: "net", color: "#4299e1", dynamic: false, track: ".activity-track-chassis" }
};
let metricStyles = {};
try {
    const raw = JSON.parse(localStorage.getItem(METRIC_STYLE_KEY) || "{}");
    if (raw && typeof raw === "object") metricStyles = raw;
} catch { metricStyles = {}; }
const metricVizNodes = new Map();

function metricStyle(key) {
    const s = metricStyles[key];
    if (s === "line") return "area";
    return METRIC_STYLES.some(([id]) => id === s) ? s : "bar";
}

function saveMetricStyles(next, persist = true) {
    metricStyles = { ...next };
    if (persist) {
        try { localStorage.setItem(METRIC_STYLE_KEY, JSON.stringify(metricStyles)); } catch {}
    }
    for (const key of Object.keys(METRIC_VIZ_CONFIG)) {
        const entry = metricVizNodes.get(key);
        if (!entry) continue;
        entry.host.dataset.vizStyle = metricStyle(key);
        renderMetricViz(key);
    }
}

function initMetricVisualizers() {
    for (const [key, cfg] of Object.entries(METRIC_VIZ_CONFIG)) {
        const host = document.querySelector(`[data-metric-key="${key}"]`);
        if (!host) continue;
        const anchor = host.querySelector(`:scope > ${cfg.track}`);
        if (!anchor) continue;
        const chartWrap = element("div", "cw-metric-chart");
        const svg = document.createElementNS(SVG_NS, "svg");
        svg.setAttribute("viewBox", "0 0 240 40");
        svg.setAttribute("preserveAspectRatio", "none");
        for (const y of [10, 20, 30]) {
            const gl = document.createElementNS(SVG_NS, "line");
            gl.setAttribute("x1", "0"); gl.setAttribute("x2", "240");
            gl.setAttribute("y1", String(y)); gl.setAttribute("y2", String(y));
            gl.setAttribute("class", "cw-chart-grid");
            svg.append(gl);
        }
        const areaA = document.createElementNS(SVG_NS, "polygon");
        areaA.setAttribute("class", "cw-chart-area");
        const lineA = document.createElementNS(SVG_NS, "polyline");
        lineA.setAttribute("class", "cw-chart-line");
        const dotA = document.createElementNS(SVG_NS, "circle");
        dotA.setAttribute("class", "cw-chart-dot");
        dotA.setAttribute("r", "2.4");
        svg.append(areaA, lineA, dotA);
        let areaB = null, lineB = null;
        if (cfg.buffer === "net") {
            const divider = document.createElementNS(SVG_NS, "line");
            divider.setAttribute("x1", "120"); divider.setAttribute("x2", "120");
            divider.setAttribute("y1", "0"); divider.setAttribute("y2", "40");
            divider.setAttribute("class", "cw-chart-divider");
            areaB = document.createElementNS(SVG_NS, "polygon");
            areaB.setAttribute("class", "cw-chart-area");
            lineB = document.createElementNS(SVG_NS, "polyline");
            lineB.setAttribute("class", "cw-chart-line");
            svg.append(divider, areaB, lineB);
        }
        chartWrap.append(svg);

        const led = element("div", "cw-metric-led");
        const leds = [];
        for (let i = 0; i < 20; i++) {
            const seg = document.createElement("span");
            led.append(seg);
            leds.push(seg);
        }
        anchor.after(chartWrap, led);
        host.dataset.vizStyle = metricStyle(key);
        metricVizNodes.set(key, { host, cfg, svg, areaA, lineA, dotA, areaB, lineB, leds });

        host.addEventListener("contextmenu", (ev) => {
            const closest = ev.target instanceof Element ? ev.target.closest("[data-metric-key]") : null;
            if (closest !== host) return;
            if (ev.defaultPrevented) return;
            ev.preventDefault();
            ev.stopPropagation();
            const current = metricStyle(key);
            const items = METRIC_STYLES.map(([id, name]) => ({
                id: "viz-" + id,
                name: (current === id ? "✓ " : "   ") + name,
                active: current === id,
                run: () => saveMetricStyles({ ...metricStyles, [key]: id })
            }));
            items.push(
                {
                    id: "viz-all",
                    name: `Apply ${METRIC_STYLES.find(([id]) => id === current)?.[1] || current} to all metrics`,
                    run: () => {
                        const all = {};
                        for (const k of Object.keys(METRIC_VIZ_CONFIG)) all[k] = current;
                        saveMetricStyles(all);
                        showToast(`Applied ${current} style to all dashboard metrics`, "ok", 1800);
                    }
                },
                {
                    id: "viz-reset",
                    name: "↺ Reset all metrics to Bar",
                    run: () => {
                        saveMetricStyles({});
                        showToast("Reset all metrics to Bar style", "info", 1600);
                    }
                }
            );
            void openContextMenu(host, `${cfg.label} display style`, items, { x: ev.clientX, y: ev.clientY });
        });
    }
    window.addEventListener("storage", (ev) => {
        if (ev.key === METRIC_STYLE_KEY) {
            try { saveMetricStyles(JSON.parse(ev.newValue || "{}") || {}, false); } catch {}
        }
    });
}

function renderMetricViz(key) {
    const entry = metricVizNodes.get(key);
    if (!entry) return;
    const style = metricStyle(key);
    if (style === "bar" || style === "minimal") return;
    const { cfg, areaA, lineA, dotA, areaB, lineB, leds } = entry;
    const w = 240, h = 40;

    if (cfg.buffer === "net") {
        const rx = sparkBuffers.rx, tx = sparkBuffers.tx;
        const maxV = Math.max(1024, ...rx, ...tx);
        if (style === "segmented") {
            const rxLit = rx.length ? Math.round((rx[rx.length - 1] / maxV) * 10) : 0;
            const txLit = tx.length ? Math.round((tx[tx.length - 1] / maxV) * 10) : 0;
            for (let i = 0; i < 20; i++) {
                leds[i].className = i < 10
                    ? (10 - i <= rxLit ? "is-lit-accent" : "")
                    : (i - 10 < txLit ? "is-lit-purple" : "");
            }
            return;
        }
        // Mirrored Area Graphs matching the RX (left-end) and TX (right-end) bar anchors:
        // RX grows & plots from left edge (x = 0 -> 119); TX grows & plots from right edge (x = 240 -> 121).
        const halfW = 119;
        const plotMirrored = (values, poly, area, color, fromRight) => {
            if (values.length < 2) { poly.setAttribute("points", ""); area.setAttribute("points", ""); return; }
            const step = halfW / (SPARK_MAX - 1);
            const coords = [];
            // Newest sample sits at the outer edge (x = 0 for RX, x = 240 for TX), trailing toward center
            for (let i = 0; i < values.length; i++) {
                const v = values[values.length - 1 - i];
                const x = fromRight ? (w - i * step) : (i * step);
                const y = h - 2 - Math.min(1, Math.max(0, v / maxV)) * (h - 5);
                coords.push([x.toFixed(1), y.toFixed(1)]);
            }
            const pts = coords.map((p) => p.join(",")).join(" ");
            poly.setAttribute("stroke", color);
            poly.setAttribute("points", pts);
            area.setAttribute("fill", color);
            area.setAttribute("points", `${coords[0][0]},${h} ${pts} ${coords[coords.length - 1][0]},${h}`);
        };
        dotA.setAttribute("r", "0");
        plotMirrored(rx, lineA, areaA, "#4299e1", false);
        plotMirrored(tx, lineB, areaB, "#b794f4", true);
        return;
    }

    const values = sparkBuffers[cfg.buffer] || [];
    const latest = values.length ? values[values.length - 1] : 0;
    const stroke = cfg.dynamic
        ? (latest >= 90 ? "#f56565" : latest >= 75 ? "#ecc94b" : cfg.color)
        : cfg.color;

    if (style === "segmented") {
        const lit = Math.round(Math.min(100, Math.max(0, latest)) / 5);
        for (let i = 0; i < 20; i++) {
            leds[i].className = i < lit
                ? (i >= 17 ? "is-lit-crit" : i >= 14 ? "is-lit-warn" : "is-lit-ok")
                : "";
        }
        return;
    }

    if (values.length < 2) {
        lineA.setAttribute("points", "");
        areaA.setAttribute("points", "");
        dotA.setAttribute("r", "0");
        return;
    }
    const step = w / (SPARK_MAX - 1);
    const offset = (SPARK_MAX - values.length) * step;
    const coords = values.map((v, i) => [
        (offset + i * step).toFixed(1),
        (h - 3 - Math.min(1, Math.max(0, v / 100)) * (h - 6)).toFixed(1)
    ]);
    lineA.setAttribute("stroke", stroke);
    lineA.setAttribute("points", coords.map((p) => p.join(",")).join(" "));
    const last = coords[coords.length - 1];
    dotA.setAttribute("cx", last[0]);
    dotA.setAttribute("cy", last[1]);
    dotA.setAttribute("fill", stroke);
    dotA.setAttribute("r", "2.6");
    if (style === "area") {
        areaA.setAttribute("fill", stroke);
        areaA.setAttribute("points", `${coords[0][0]},${h} ${coords.map((p) => p.join(",")).join(" ")} ${last[0]},${h}`);
    } else {
        areaA.setAttribute("points", "");
    }
}

function pushSpark(key, value) {
    if (typeof value !== "number" || !Number.isFinite(value)) return;
    const arr = sparkBuffers[key];
    arr.push(value);
    if (arr.length > SPARK_MAX) arr.shift();
}

function renderSingleSpark(svgId, values, color, maxFixed = 100, unit = "%") {
    const svg = byId(svgId);
    if (!svg || values.length < 2) return;
    const w = 56, h = 14;
    const maxV = maxFixed || Math.max(1, ...values);
    const step = w / (SPARK_MAX - 1);
    const offset = (SPARK_MAX - values.length) * step;
    const pts = values.map((v, i) => {
        const x = (offset + i * step).toFixed(1);
        const y = (h - 1 - Math.min(1, Math.max(0, v / maxV)) * (h - 2)).toFixed(1);
        return `${x},${y}`;
    }).join(" ");
    const poly = svg.firstElementChild || (() => {
        const p = document.createElementNS(SVG_NS, "polyline");
        p.setAttribute("fill", "none");
        p.setAttribute("stroke-width", "1.4");
        p.setAttribute("stroke-linejoin", "round");
        p.setAttribute("stroke-linecap", "round");
        svg.append(p);
        return p;
    })();
    poly.setAttribute("stroke", color);
    poly.setAttribute("points", pts);
    const avg = values.reduce((a, b) => a + b, 0) / values.length;
    const peak = Math.max(...values);
    svg.title = `20s Avg ${Math.round(avg)}${unit} · Peak ${Math.round(peak)}${unit}`;
}

function renderNetSpark() {
    const svg = byId("sparkNet");
    const rx = sparkBuffers.rx, tx = sparkBuffers.tx;
    if (!svg || (rx.length < 2 && tx.length < 2)) return;
    const w = 64, h = 14;
    const maxV = Math.max(1024, ...rx, ...tx);
    const drawLine = (idx, values, color) => {
        if (values.length < 2) return;
        const step = w / (SPARK_MAX - 1);
        const offset = (SPARK_MAX - values.length) * step;
        const pts = values.map((v, i) => `${(offset + i * step).toFixed(1)},${(h - 1 - Math.min(1, v / maxV) * (h - 2)).toFixed(1)}`).join(" ");
        while (svg.childElementCount <= idx) {
            const p = document.createElementNS(SVG_NS, "polyline");
            p.setAttribute("fill", "none");
            p.setAttribute("stroke-width", "1.3");
            svg.append(p);
        }
        const poly = svg.children[idx];
        poly.setAttribute("stroke", color);
        poly.setAttribute("points", pts);
    };
    drawLine(0, rx, "#4299e1");
    drawLine(1, tx, "#b794f4");
    const peakRx = rx.length ? Math.max(...rx) : 0;
    const peakTx = tx.length ? Math.max(...tx) : 0;
    svg.title = `20s Peak RX ${rate(peakRx)} · TX ${rate(peakTx)}`;
}

let smokeModeActive = false;
function recordSmokeError(msg) {
    if (smokeErrors.length < 50) smokeErrors.push(msg);
    if (smokeModeActive) {
        window.__TAURI__?.core?.invoke("finish_dashboard_smoke", { error: msg }).catch(() => {});
    }
}

(function installErrorCollectors() {
    const origConsoleError = console.error.bind(console);
    console.error = (...args) => {
        if (smokeErrors.length < 50) {
            smokeErrors.push("console.error: " + args.map((a) => (a instanceof Error ? a.message : String(a))).join(" "));
        }
        origConsoleError(...args);
    };
    window.addEventListener("error", (ev) => {
        if (/ResizeObserver loop/i.test(String(ev.message || ""))) return;
        recordSmokeError(`JS error: ${ev.message} (${ev.filename}:${ev.lineno})`);
    });
    window.addEventListener("unhandledrejection", (ev) => {
        recordSmokeError(`Unhandled rejection: ${ev.reason instanceof Error ? ev.reason.message : String(ev.reason)}`);
    });
})();

const detailsLabels = {
    domain: "lblWorkgroup", host: "lblHostName", os: "lblOsEdition", build: "lblWinBuild",
    update: "lblUpdateLevel", directX: "lblDirectX", virtualization: "lblVirtualization",
    secureBoot: "lblSecureBoot", elevation: "lblElevation",
    board: "lblMotherboard", bios: "lblBiosVersion", powerPlan: "lblPowerPlan",
    audioOutput: "lblAudioOutput", audioInput: "lblAudioInput", ipv4: "lblIntIPv4",
    subnet: "lblSubnetMask", gateway: "lblGateway", assignment: "lblNetAssignment",
    wifiSsid: "lblWlanSsid", link: "lblLinkCap", mac: "lblMacAddress",
    ethernet: "lblEthernet", wifi: "lblWifi"
};

function show(id, value) {
    const element = byId(id);
    if (!element) return;
    if (id === "status") {
        if (value === "Action failed. See log.") statusErrorUntil = Date.now() + 6000;
        const text = String(value || "");
        element.classList.toggle("is-live", text === "Live telemetry");
        element.classList.toggle("is-paused", text.startsWith("Paused") || text === "Telemetry paused");
        element.classList.toggle("is-off", text === "Telemetry off");
        element.classList.toggle("is-error", /error|failed/i.test(text));
    }
    const missing = value == null || value === "";
    const next = missing ? unavailable : String(value);
    if (element.textContent !== next) element.textContent = next;
    if (element.dataset.origAriaLabel === undefined) {
        element.dataset.origAriaLabel = element.getAttribute("aria-label") ?? "";
    }
    if (element.dataset.unavailable !== String(missing)) {
        element.dataset.unavailable = String(missing);
        const orig = element.dataset.origAriaLabel;
        if (missing) {
            element.setAttribute("aria-label", orig ? `${orig} (Unavailable)` : "Unavailable");
        } else if (orig) {
            element.setAttribute("aria-label", orig);
        } else {
            element.removeAttribute("aria-label");
        }
    }
}

function percent(used, total) {
    return total > 0 ? used * 100 / total : 0;
}

function updateTelemetryFill(fill, value) {
    const clamped = Math.round(Math.min(100, Math.max(0, value || 0)) * 10) / 10;
    const key = String(clamped);
    if (fill.dataset.lastPct !== key) {
        fill.dataset.lastPct = key;
        fill.style.transform = `scaleX(${clamped / 100})`;
    }
    return clamped;
}

function bar(id, value, dynamicLoad = false) {
    const fill = byId(id);
    if (!fill) return;
    const clamped = updateTelemetryFill(fill, value);
    if (dynamicLoad) {
        fill.classList.toggle("bar-crit", clamped >= 90);
        fill.classList.toggle("bar-warn", clamped >= 75 && clamped < 90);
    }
}

const gib = (value) => (value / 1024 ** 3).toFixed(2) + " GiB";

function usage(label, track, value) {
    const pct = value ? Math.round(percent(value.used, value.total)) : 0;
    show(label, value ? `${gib(value.used)} / ${gib(value.total)} (${pct}%)` : null);
    bar(track, value ? percent(value.used, value.total) : 0, true);
}

function uptime(seconds) {
    const days = Math.floor(seconds / 86400);
    const hours = Math.floor(seconds / 3600) % 24;
    const minutes = Math.floor(seconds / 60) % 60;
    return days + "d " + hours + "h " + String(minutes).padStart(2, "0") + "m";
}

function rate(bytes) {
    if (bytes == null) return "0.00 KB/s";
    if (bytes >= 1024 ** 2) return (bytes / 1024 ** 2).toFixed(2) + " MB/s";
    return (bytes / 1024).toFixed(2) + " KB/s";
}

function rateBar(bytes) {
    return bytes > 0 ? Math.min(50, Math.max(4, (2 * Math.log(bytes) / Math.log(1.5)) * 0.5)) : 0;
}

let latestTopProcess = null;

function processMemory(bytes) {
    return bytes >= 1024 ** 3 ? gib(bytes) : Math.round(bytes / 1024 ** 2) + " MiB";
}

function processDetails(process) {
    const cpu = process.top_cpu;
    const ram = process.top_ram;
    return `PID ${process.pid}\nTop CPU — ${cpu ? `${cpu.name} (${Math.round(cpu.cpu_percent)}%)` : "Idle"}\nTop RAM — ${ram.name} (${processMemory(ram.memory)})`;
}

function renderLive(live) {
    show("lblCpuModel", live.cpu_name);
    show("lblCpuLoad", live.cpu_percent == null ? null : Math.round(live.cpu_percent) + "%");
    bar("barCpuLoad", live.cpu_percent, true);
    show("lblCpuClock", live.cpu_mhz == null ? null : (live.cpu_mhz / 1000).toFixed(2) + " GHz");
    byId("lblCpuClock").title = live.cpu_mhz_live
        ? "Effective clock estimated from Windows % Processor Performance"
        : "Windows processor frequency reading";
    usage("lblRamUsage", "barRamUsage", live.ram);
    const pagefile = live.commit && live.ram ? {
        used: Math.max(0, live.commit.used - live.ram.used),
        total: Math.max(0, live.commit.total - live.ram.total)
    } : null;
    usage("lblPagefileUsage", "barPagefileUsage", pagefile);
    byId("lblPagefileUsage").title = live.commit ? `System commit ${gib(live.commit.used)} / ${gib(live.commit.total)}. The bar shows estimated commitment above physical RAM.` : "";
    show("lblUptime", uptime(live.uptime_seconds));
    const process = latestTopProcess = live.top_process;
    show("lblTopProcess", process && (
        process.name + " (" + (process.cpu_spike ? Math.round(process.cpu_percent) + "% CPU · " : "")
        + processMemory(process.memory) + ")"
    ));
    byId("lblTopProcess").disabled = !process;
    byId("lblTopProcess").title = process ? processDetails(process) : "Sampling processes…";
    show("lblNetRx", rate(live.traffic?.rx));
    show("lblNetTx", rate(live.traffic?.tx));
    bar("barNetRx", rateBar(live.traffic?.rx));
    bar("barNetTx", rateBar(live.traffic?.tx));
    const dashVisible = !document.hidden && !byId("viewDashboardGrid")?.hidden;
    if (live.cpu_percent != null) {
        pushSpark("cpu", live.cpu_percent);
        if (dashVisible) {
            renderSingleSpark("sparkCpu", sparkBuffers.cpu, live.cpu_percent >= 85 ? "#f56565" : live.cpu_percent >= 65 ? "#ecc94b" : "var(--cw-accent-soft)");
            renderMetricViz("hw-cpu");
        }
    }
    if (live.ram && live.ram.total > 0) {
        const ramPct = percent(live.ram.used, live.ram.total);
        pushSpark("ram", ramPct);
        if (dashVisible) {
            renderSingleSpark("sparkRam", sparkBuffers.ram, ramPct >= 85 ? "#f56565" : ramPct >= 70 ? "#ecc94b" : "#38b2ac");
            renderMetricViz("hw-ram");
        }
    }
    if (pagefile && pagefile.total > 0) {
        pushSpark("pagefile", percent(pagefile.used, pagefile.total));
        if (dashVisible) renderMetricViz("hw-pagefile");
    }
    if (live.traffic) {
        pushSpark("rx", live.traffic.rx || 0);
        pushSpark("tx", live.traffic.tx || 0);
        if (dashVisible) {
            renderNetSpark();
            renderMetricViz("net-bandwidth");
        }
    }
}

function element(tag, className, text) {
    const node = document.createElement(tag);
    node.className = className;
    if (text != null) node.textContent = text;
    return node;
}

function actionButton(label, action, submit = false) {
    const button = element("button", "console-clear-btn", label);
    button.type = submit ? "submit" : "button";
    if (action) button.addEventListener("click", action);
    return button;
}

function ipv4Prefix(mask) {
    if (!mask) return null;
    return mask.split(".").reduce((length, octet) => length + Number(octet).toString(2).replaceAll("0", "").length, 0);
}

function formatLink(bps) {
    if (!(bps > 0)) return null;
    return bps >= 1e9 ? Number((bps / 1e9).toFixed(2)) + " Gbps" : Math.round(bps / 1e6) + " Mbps";
}

function adapterBadge(info, detailed = false) {
    const [label, theme] = !info.enabled ? [detailed ? "Disabled" : "OFF", "off"]
        : info.online ? [detailed ? "Connected" : "ON", "on"] : ["D/C", "dc"];
    return element("span", "adapter-status-badge status-" + theme, label);
}

function updateText(node, value) {
    if (node.textContent !== value) node.textContent = value;
}

const volumeRows = new Map();
let openStorageMap;
let diskMapAvailable = true;
const mapEligible = (volume) => ["Local Volume", "Removable", "Optical Drive", "RAM Disk"].includes(volume.drive_type);

function createVolumeRow(mount) {
    const row = element("div", "metric-row storage-tight-row");
    const header = element("div", "metric-metadata");
    const entry = { row, volume: null };
    const drive = actionButton("", async () => {
        const label = await askDashboard("Rename volume", mount, { label: "Volume label", value: entry.volume.label });
        if (typeof label === "string") await dashboardCommand("label_volume", { mount, label }, "Volume label updated.");
    });
    drive.className = "storage-interactive-row-header";
    entry.drive = drive;
    entry.icon = element("span", "storage-tag-icon");
    entry.title = element("span", "drive-title");
    drive.append(entry.icon, entry.title);
    entry.usage = element("span", "storage-data-numeric-text");
    header.append(drive, entry.usage);
    const track = element("div", "track-bg");
    entry.fill = element("div", "track-fill dashboard-live-fill");
    track.append(entry.fill);
    const footer = element("div", "storage-diag-footer");
    const badges = element("div", "storage-diag-badges");
    const open = actionButton("📂", () => dashboardCommand("open_volume", { mount }));
    open.className = "storage-map-btn storage-explorer-btn";
    open.title = `Open ${mount} in File Explorer`;
    open.setAttribute("aria-label", open.title);
    entry.map = actionButton("🗺 Map", () => openStorageMap(mount));
    entry.map.className = "storage-map-btn";
    entry.map.title = `Open ${mount} in Disk Map`;
    entry.health = element("span", "diag-pill");
    entry.activity = element("span", "diag-pill diag-neutral");
    entry.kind = element("span", "driver-tag tight-tag");
    badges.append(entry.map, open, entry.health, entry.activity);
    footer.append(entry.kind, badges);
    row.append(header, track, footer);
    return entry;
}

function renderVolumes(volumes) {
    const container = byId("storageVolumeContainer");
    const mounts = new Set(volumes.map((volume) => volume.mount));
    for (const [mount, entry] of volumeRows) {
        if (!mounts.has(mount)) {
            entry.row.remove();
            volumeRows.delete(mount);
        }
    }
    if (!volumes.length) {
        if (!container.querySelector(".driver-text-node")) {
            container.replaceChildren(element("div", "driver-text-node", "No mounted volumes detected."));
        } else {
            container.firstElementChild.textContent = "No mounted volumes detected.";
        }
        return;
    }
    let cursor = container.firstElementChild;
    for (const volume of volumes) {
        const entry = volumeRows.get(volume.mount) ?? createVolumeRow(volume.mount);
        volumeRows.set(volume.mount, entry);
        entry.volume = volume;
        entry.map.hidden = !diskMapAvailable || !mapEligible(volume);
        updateText(entry.icon, volume.removable ? "🟢 " : "🏷️ ");
        updateText(entry.title, (volume.label || "Local Disk") + " (" + volume.mount.slice(0, 2) + ")");
        entry.title.className = "drive-title " + (volume.removable ? "text-removable" : "text-local");
        entry.drive.title = `Rename ${entry.title.textContent}`;
        const usedPercent = percent(volume.used, volume.total);
        updateText(entry.usage, gib(volume.used) + " / " + gib(volume.total) + " (" + Math.round(usedPercent) + "%)");
        updateTelemetryFill(entry.fill, usedPercent);
        entry.fill.style.backgroundColor = volume.removable ? "#9f7aea" : "";
        entry.fill.classList.toggle("bar-crit", usedPercent >= 95);
        entry.fill.classList.toggle("bar-warn", usedPercent >= 85 && usedPercent < 95);
        const wear = volume.wear_percent;
        const temp = volume.temperature_c;
        updateText(entry.health, [volume.health ?? "SMART N/A", wear == null ? null : `${wear}% Wear`, temp == null ? null : `${temp}°C`].filter(Boolean).join(" · "));
        entry.health.className = "diag-pill " + (volume.health === "Unhealthy" || wear >= 90 ? "diag-crit"
            : volume.health === "Warning" || wear >= 70 ? "diag-warn" : volume.health === "Healthy" ? "diag-ok" : "diag-neutral");
        entry.health.title = [volume.disk_name, volume.health && `Health ${volume.health}`, wear != null && `Wear ${wear}%`,
            volume.temperature_c != null && `Disk temperature ${volume.temperature_c} °C`,
            volume.read_errors != null && `Read errors ${volume.read_errors}`, volume.write_errors != null && `Write errors ${volume.write_errors}`]
            .filter(Boolean).join(" · ") || "Windows did not report SMART status for this volume.";
        const active = volume.active_percent;
        const latency = volume.latency_ms;
        const activity = [active != null && `${active}%`, latency != null && `${latency.toFixed(1)}ms`].filter(Boolean).join(" · ");
        updateText(entry.activity, "I/O " + (activity || "—"));
        entry.activity.className = "diag-pill " + (active >= 90 || latency >= 35 ? "diag-crit" : active >= 70 || latency >= 15 ? "diag-warn" : "diag-neutral");
        entry.activity.title = [active != null && `Active time ${active}%`, latency != null && `Average transfer latency ${latency.toFixed(2)} ms`,
            volume.queue_length != null && `Queue length ${volume.queue_length.toFixed(1)}`].filter(Boolean).join(" · ") || "Waiting for Windows disk counters.";
        updateText(entry.kind, [volume.drive_type, volume.kind, volume.filesystem].filter(Boolean).join(" · "));
        if (entry.row !== cursor) container.insertBefore(entry.row, cursor);
        cursor = entry.row.nextElementSibling;
    }
    container.querySelector(".driver-text-node")?.remove();
}

let displays = [];

function renderDisplays(next) {
    const picker = byId("selMonitorPicker");
    const prior = picker.value;
    displays = next;
    const signature = JSON.stringify(next.map(({ id, name, primary }) => [id, name, primary]));
    if (picker.dataset.signature !== signature) {
        const options = next.map((display, index) => new Option(
            "Display " + (index + 1) + " – " + display.name + (display.primary ? " (Primary)" : ""), display.id
        ));
        picker.dataset.signature = signature;
        picker.replaceChildren(...(options.length ? options : [new Option("No displays detected", "")]));
        picker.disabled = !options.length;
        const selected = next.some((display) => display.id === prior) ? prior : next.find((display) => display.primary)?.id;
        if (selected) picker.value = selected;
    }
    renderSelectedDisplay();
}

function renderSelectedDisplay() {
    const display = displays.find((item) => item.id === byId("selMonitorPicker").value);
    show("lblMonResolution", display?.resolution);
    show("lblMonRefresh", display?.refresh_hz != null ? display.refresh_hz.toFixed(2).replace(/\.00$/, "") + " Hz" : null);
    show("lblMonOrientation", display?.orientation);
    show("lblMonScale", display?.scale != null ? display.scale + "%" : null);
    show("lblMonConnection", display?.connection);
    show("lblMonHdr", display?.advanced_color);
    tint("lblMonHdr", display?.advanced_color === "On" ? "diag-ok" : display?.advanced_color === "Off" ? "diag-crit" : "diag-neutral");
    byId("lblMonHdr").disabled = !["On", "Off"].includes(display?.advanced_color);
    for (const id of ["lblMonRefresh", "lblMonScale", "lblMonOrientation"]) byId(id).disabled = !display;
    show("lblMonColorProfile", display?.color_profile);
    byId("lblMonColorProfile").title = display?.color_profile ?? "";
}

let adapterSignature = "";

function renderAdapters(adapters, elevated) {
    const physical = adapters.filter((adapter) => adapter.physical);
    const signature = JSON.stringify([physical, elevated]);
    if (signature === adapterSignature) return;
    adapterSignature = signature;
    const nodes = physical.map((adapter) => {
        const item = element("span", "adapter-status-item");
        let state = adapterBadge(adapter);
        if (elevated && (!adapter.enabled || adapter.online)) {
            const badgeControl = actionButton(state.textContent, async () => {
                const enable = !adapter.enabled;
                if (!await confirmDashboardAction((enable ? "Enable " : "Disable ") + adapter.name,
                    enable ? "Enable this network adapter?" : "Disabling this adapter can disconnect the computer.")) return;
                badgeControl.disabled = true;
                await dashboardCommand("configure_network_adapter", {
                    index: adapter.index, alias: adapter.name, action: { kind: enable ? "enable" : "disable" }
                }, "Adapter state updated.");
                badgeControl.disabled = false;
            });
            badgeControl.className = state.className;
            badgeControl.setAttribute("aria-label", (adapter.enabled ? "Disable " : "Enable ") + adapter.name);
            state = badgeControl;
        }
        item.append(element("span", "", adapter.kind === "Wi-Fi" ? "📶" : "🌐"),
            element("span", "adapter-name", adapter.name + ":"), state);
        item.title = adapter.description;
        return item;
    });
    byId("adapterStatusContainer").replaceChildren(...(nodes.length ? nodes : [
        element("span", "adapter-status-item", "No adapters detected.")
    ]));
}

let temperatureUnit = "C";
let latestTemperature = {};
const btnGpuDriverCheck = byId("btnGpuDriverCheck");
const lblGpuDriverStatus = byId("lblGpuDriverStatus");
const btnGpuDriverInstall = byId("btnGpuDriverInstall");
let gpuDriverPendingUrl = "";
let gpuDriverPendingVersion = "";

btnGpuDriverInstall?.addEventListener("click", async () => {
    if (!gpuDriverPendingUrl) return;
    const isExe = /\.exe(\?|$)/i.test(gpuDriverPendingUrl);
    btnGpuDriverInstall.disabled = true;
    const prevText = btnGpuDriverInstall.textContent;
    btnGpuDriverInstall.textContent = isExe ? "⏳ Downloading…" : "Opening…";
    try {
        const call = invokeDashboard || window.__TAURI__?.core?.invoke;
        if (!call) throw new Error("CoreWatch backend unavailable.");
        const msg = await call("install_gpu_driver", {
            url: gpuDriverPendingUrl,
            version: gpuDriverPendingVersion || "latest"
        });
        showToast(msg, "ok", 4500);
    } catch (err) {
        showToast(String(err), "crit", 4500);
    } finally {
        btnGpuDriverInstall.disabled = false;
        btnGpuDriverInstall.textContent = prevText;
    }
});

btnGpuDriverCheck?.addEventListener("click", async () => {
    const gpuName = byId("lblGpuModel")?.textContent?.trim() || "";
    const driverVersion = byId("lblGpuDriver")?.textContent?.trim() || "";
    if (!gpuName || gpuName === "Display Adapter") {
        showToast("Display adapter telemetry is not ready yet.", "info");
        return;
    }
    btnGpuDriverCheck.disabled = true;
    btnGpuDriverCheck.textContent = "Checking…";
    try {
        const call = invokeDashboard || window.__TAURI__?.core?.invoke;
        if (!call) throw new Error("CoreWatch backend unavailable.");
        const res = await call("check_gpu_driver_update", { gpuName, driverVersion });
        btnGpuDriverCheck.dataset.checkedFor = `${gpuName}|${driverVersion}`;
        const dateNote = res.releaseDate ? ` · Released ${res.releaseDate}` : "";
        btnGpuDriverCheck.title = `${res.statusText}${dateNote}`;
        if (res.updateAvailable && res.latestVersion) {
            gpuDriverPendingUrl = res.downloadUrl || "";
            gpuDriverPendingVersion = res.latestVersion;
            if (lblGpuDriverStatus) {
                lblGpuDriverStatus.hidden = true;
                lblGpuDriverStatus.textContent = "";
            }
            if (btnGpuDriverInstall) {
                btnGpuDriverInstall.hidden = false;
                btnGpuDriverInstall.textContent = `⬇ Update ${res.latestVersion} (Install)`;
                btnGpuDriverInstall.title = `${res.statusText}${dateNote} · Click to download & install`;
            }
            showToast(res.statusText, "warn", 4200);
        } else if (res.latestVersion) {
            gpuDriverPendingUrl = "";
            gpuDriverPendingVersion = "";
            if (btnGpuDriverInstall) btnGpuDriverInstall.hidden = true;
            if (lblGpuDriverStatus) {
                lblGpuDriverStatus.hidden = false;
                lblGpuDriverStatus.className = "gpu-driver-status is-ok";
                lblGpuDriverStatus.textContent = `✓ Up to date (${res.installedDisplay})`;
                lblGpuDriverStatus.title = `${res.statusText}${dateNote}`;
            }
            showToast(res.statusText, "ok", 3000);
        } else {
            gpuDriverPendingUrl = res.downloadUrl || "";
            gpuDriverPendingVersion = "";
            if (lblGpuDriverStatus) {
                lblGpuDriverStatus.hidden = false;
                lblGpuDriverStatus.className = "gpu-driver-status";
                lblGpuDriverStatus.textContent = `Installed ${res.installedDisplay}`;
            }
            if (btnGpuDriverInstall) {
                btnGpuDriverInstall.hidden = !gpuDriverPendingUrl;
                btnGpuDriverInstall.textContent = "🌐 Driver Page";
                btnGpuDriverInstall.title = res.statusText;
            }
            showToast(res.statusText, "info", 3500);
        }
    } catch (err) {
        if (lblGpuDriverStatus) {
            lblGpuDriverStatus.hidden = false;
            lblGpuDriverStatus.className = "gpu-driver-status is-err";
            lblGpuDriverStatus.textContent = "Check failed";
            lblGpuDriverStatus.title = String(err);
        }
        showToast(String(err), "crit");
    } finally {
        btnGpuDriverCheck.disabled = false;
        btnGpuDriverCheck.textContent = "↻ Check";
    }
});

function formatTempDisplay(celsius) {
    const c = Number(celsius);
    if (!Number.isFinite(c)) return "—";
    const val = temperatureUnit === "F" ? c * 9 / 5 + 32 : c;
    return `${val.toFixed(1)} °${temperatureUnit}`;
}

function renderTemperatures() {
    for (const [reading, metric, unit, badge] of [
        ["cpuTemp", "lblCpuTemp", "lblCpuTempUnit", "badgeCpuTemp"],
        ["gpuTemp", "lblGpuTemp", "lblGpuTempUnit", "badgeGpuTemp"]
    ]) {
        const raw = latestTemperature[reading];
        const celsius = raw == null || raw === "" ? NaN : Number(raw);
        const available = Number.isFinite(celsius);
        const value = temperatureUnit === "F" ? celsius * 9 / 5 + 32 : celsius;
        show(metric, available ? Math.round(value) : null);
        show(unit, "°" + temperatureUnit);
        const node = byId(badge);
        node.classList.remove("therm-cool", "therm-warm", "therm-hot");
        node.classList.add(celsius >= 85 ? "therm-hot" : celsius >= 65 ? "therm-warm" : "therm-cool");
        const source = reading === "cpuTemp" ? latestTemperature.cpuTempSource : null;
        node.title = available ? [Math.round(value) + " °" + temperatureUnit, source].filter(Boolean).join(" · ")
            : reading === "cpuTemp"
                ? (latestTemperature.elevated === false
                    ? "CPU die temperature requires Administrator (PawnIO driver) — click to check status or restart elevated"
                    : "Click to inspect CPU temperature sensor status")
                : "GPU temperature is unavailable from the current sensor provider.";
    }
}

let latestCrash = null;
let crashReadout = null;
let diagnosticsAvailable = true;

function renderCrash() {
    const node = byId("lblLastCrash");
    const event = latestCrash;
    node.classList.remove("crash-recent", "crash-older", "crash-clean");
    node.disabled = !event || !diagnosticsAvailable;
    if (!event) {
        show("lblLastCrash", crashReadout);
        if (crashReadout) node.classList.add("crash-clean");
        node.title = crashReadout ? "No matching Kernel-Power or BugCheck events in the System log." : "Windows crash history is unavailable.";
        return;
    }
    const stamp = new Date(event.key.time_ms);
    const caption = stamp.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })
        + " " + stamp.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
    const tag = event.event_id === 41 ? "KP-41" : "BSOD 1001";
    show("lblLastCrash", `${caption} (${tag})`);
    node.classList.add(Date.now() - event.key.time_ms <= 14 * 86400000 ? "crash-recent" : "crash-older");
    node.title = [`${event.provider} · System record ${event.key.record}`, event.message?.split(/\r?\n/, 1)[0], diagnosticsAvailable && "Inspect this event in UltimaDiagX"]
        .filter(Boolean).join("\n");
}

function renderDetails(details, isSmoke = false) {
    const fields = details.fields;
    for (const [key, id] of Object.entries(detailsLabels)) show(id, fields[key]);
    const updEl = byId("lblUpdateLevel");
    if (updEl) {
        updEl.classList.toggle("text-state-warn", Boolean(fields.update?.includes("Reboot Pending")));
        updEl.classList.toggle("text-state-ok", Boolean(fields.update?.includes("Up to Date")));
    }
    latestCrash = details.last_crash;
    crashReadout = fields.lastCrash;
    renderCrash();
    latestGateway = fields.gateway;
    networkView?.setGateway(fields.gateway);
    dashboardNetwork?.update(details, isSmoke);
    dashboardControls?.update(details);
    tint("lblElevation", fields.elevation === "Administrator" ? "diag-ok" : "diag-purple");
    byId("lblElevation").disabled = fields.elevation === "Administrator";
    const usersEl = byId("lblLoggedInUsers");
    const usersLbl = byId("lblLoggedInUsersLabel");
    if (usersEl) {
        const users = Array.isArray(details.logged_in_users) ? details.logged_in_users : [];
        window.cwRegisterStreamerIdentity?.({
            hostname: fields.host,
            usernames: users.map((u) => u.username).filter(Boolean),
        });
        if (usersLbl) usersLbl.textContent = users.length > 1 ? "Users:" : "User:";
        if (!users.length) {
            usersEl.textContent = unavailable;
        } else {
            const frag = document.createDocumentFragment();
            users.forEach((u, idx) => {
                if (idx > 0) frag.append(document.createTextNode("·"));
                const nameEl = document.createElement("strong");
                nameEl.dataset.sensitive = "true";
                nameEl.textContent = u.username || unavailable;
                const rolePill = document.createElement("span");
                rolePill.className = "diag-pill " + (u.isAdmin ? "diag-ok" : "diag-purple");
                rolePill.textContent = u.role || "User";
                frag.append(nameEl, rolePill);
                if (u.sessionType === "RDP") {
                    const rdpTag = document.createElement("span");
                    rdpTag.className = "diag-pill diag-warn";
                    rdpTag.textContent = "RDP";
                    frag.append(rdpTag);
                }
            });
            usersEl.replaceChildren(frag);
        }
    }
    show("badgeThrottleState", "Throttle: " + (fields.throttle ?? unavailable));
    const throttleCrit = Boolean(fields.throttle && /thermal|prochot|critical/i.test(fields.throttle));
    tint("badgeThrottleState", fields.throttle === "None reported" ? "diag-ok" : throttleCrit ? "diag-crit" : fields.throttle ? "diag-warn" : "diag-neutral");
    byId("badgeThrottleState").title = fields.throttleDetail ?? (fields.throttle ? "Windows reported no active CPU limits." : "CPU limit counters are unavailable.");
    latestTemperature = {
        cpuTemp: fields.cpuTemp,
        cpuTempSource: fields.cpuTempSource,
        gpuTemp: fields.gpuTemp,
        elevated: fields.elevation === "Administrator"
    };
    renderTemperatures();
    rgbStudio?.updateThermal(
        fields.cpuTemp == null || fields.cpuTemp === "" ? null : Number(fields.cpuTemp),
        fields.gpuTemp == null || fields.gpuTemp === "" ? null : Number(fields.gpuTemp)
    );
    show("lblGpuModel", fields.gpuName);
    show("lblGpuDriver", fields.gpuDriver);
    if (btnGpuDriverCheck && fields.gpuName && fields.gpuDriver && btnGpuDriverCheck.dataset.checkedFor && btnGpuDriverCheck.dataset.checkedFor !== `${fields.gpuName}|${fields.gpuDriver}`) {
        gpuDriverPendingUrl = "";
        gpuDriverPendingVersion = "";
        if (lblGpuDriverStatus) lblGpuDriverStatus.hidden = true;
        if (btnGpuDriverInstall) btnGpuDriverInstall.hidden = true;
    }
    show("lblGpuLoad", fields.gpuLoad == null ? null : fields.gpuLoad + "%");
    bar("barGpuLoad", Number(fields.gpuLoad), true);
    if (fields.gpuLoad != null && Number.isFinite(Number(fields.gpuLoad))) {
        const g = Number(fields.gpuLoad);
        pushSpark("gpu", g);
        if (!document.hidden && !byId("viewDashboardGrid")?.hidden) {
            renderSingleSpark("sparkGpu", sparkBuffers.gpu, g >= 85 ? "#f56565" : g >= 65 ? "#ecc94b" : "#9f7aea");
            renderMetricViz("hw-gpu");
        }
    }
    show("lblGpuPower", fields.gpuPower == null ? null : fields.gpuPower + " W");
    const vram = fields.vramUsed == null ? null : Number(fields.vramUsed);
    const total = fields.vramTotal == null ? null : Number(fields.vramTotal);
    const vramPct = vram != null && total != null && total > 0 ? Math.round(percent(vram, total)) : null;
    show("lblGpuVram", vram != null || total != null
        ? (vram == null ? unavailable : gib(vram)) + " / " + (total == null ? unavailable : gib(total)) + (vramPct != null ? ` (${vramPct}%)` : "")
        : null);
    bar("barGpuVram", vram != null && total != null ? percent(vram, total) : 0, true);
    if (vramPct != null) {
        pushSpark("vram", vramPct);
        renderMetricViz("hw-vram");
    }
    const hasVCache = /\b\w*X3D\b/i.test(byId("lblCpuModel").textContent);
    const cpuCache = byId("cpuCacheContainer");
    const cacheSignature = JSON.stringify([fields.l1, fields.l2, fields.l3, hasVCache]);
    if (cpuCache.dataset.signature !== cacheSignature) {
        cpuCache.dataset.signature = cacheSignature;
        cpuCache.replaceChildren(...["L1", "L2", "L3"].map((level) => {
            const value = fields[level.toLowerCase()];
            const vCache = level === "L3" && hasVCache && value;
            return element("span", `cache-tag${vCache ? " highlight-x3d" : ""}`, level + ": " + (value ?? unavailable) + (vCache ? " (3D V-Cache)" : ""));
        }));
    }
    renderVolumes(details.volumes);
    renderDisplays(details.displays);
    renderAdapters(details.adapters, fields.elevation === "Administrator");
    renderAttentionBar(details);
}

let lastAttentionSig = "";
let lastAttentionCount = 0;
let lastRenderedDetails = null;
const isQuickHealthPresetActive = () => Boolean(document.querySelector('[data-layout-preset="quickhealth"]')?.classList.contains("active"));
function renderAttentionBar(details) {
    if (details) lastRenderedDetails = details;
    else details = lastRenderedDetails;
    const barEl = byId("dashboard-attention-bar");
    const itemsEl = byId("dashboard-attention-items");
    const titleEl = byId("attention-bar-title");
    if (!barEl || !itemsEl || !details) return;
    const fields = details.fields || {};
    const items = [];
    if (fields.throttle && fields.throttle !== "None reported") {
        const crit = /thermal|prochot|critical/i.test(fields.throttle);
        items.push({
            sev: crit ? "crit" : "warn",
            label: `🌡️ ${fields.throttle}`,
            tip: fields.throttleDetail || "Open Thermal & Cooling Lab",
            run: () => void window.cwApp?.selectView?.("thermal")
        });
    }
    if (fields.pendingReboot === "Yes") {
        items.push({
            sev: "warn",
            label: "🔄 Reboot Pending",
            tip: "Windows has updates or servicing waiting for a restart",
            run: () => byId("lblPendingReboot")?.click()
        });
    }
    if (details.dns_uplink === false) {
        items.push({
            sev: "crit",
            label: "📡 Connectivity Issue",
            tip: "No active DNS/gateway uplink detected — open Network Manager",
            run: () => void window.cwApp?.selectView?.("network")
        });
    }
    for (const vol of details.volumes || []) {
        if (vol.drive_type === "Local Volume" && vol.total > 0) {
            const usedPct = Math.round((vol.used / vol.total) * 100);
            if (usedPct >= 92) {
                items.push({
                    sev: usedPct >= 97 ? "crit" : "warn",
                    label: `💾 ${vol.mount} ${usedPct}% full`,
                    tip: "Inspect largest files in Disk Map",
                    run: () => void window.cwApp?.selectView?.("diskmap", vol.mount)
                });
            }
        }
        if (vol.health && !/healthy|ok|unknown/i.test(vol.health)) {
            items.push({
                sev: "crit",
                label: `⚠ ${vol.mount} Health: ${vol.health}`,
                tip: "Check drive SMART health and run diagnostics",
                run: () => void window.cwApp?.selectView?.("diagx")
            });
        }
    }
    if (latestCrash && latestCrash.timestamp) {
        const crashMs = Date.parse(latestCrash.timestamp);
        const within7Days = Number.isFinite(crashMs) && (Date.now() - crashMs) < 7 * 86400_000;
        if (within7Days) {
            items.push({
                sev: "crit",
                label: `🩺 Recent Crash: ${latestCrash.title || "Kernel Event"}`,
                tip: "Inspect crash record in UltimaDiagX",
                run: () => void window.cwApp?.selectView?.("diagx", latestCrash.key)
            });
        }
    }
    lastAttentionCount = items.length;
    const qhActive = isQuickHealthPresetActive();
    const sig = (qhActive ? "QH|" : "") + (items.map((i) => `${i.sev}:${i.label}`).join("|") || "NOMINAL");
    if (sig !== lastAttentionSig) {
        lastAttentionSig = sig;
        const hasCrit = items.some((i) => i.sev === "crit");
        barEl.classList.toggle("is-crit", hasCrit);
        barEl.classList.toggle("is-quick-health", qhActive && !items.length);
        if (titleEl) {
            titleEl.textContent = items.length ? "⚠ Needs Attention" : "🩺 Quick Health";
        }
        const renderNodes = items.length
            ? items.map((item) => {
                const btn = element("button", `attention-pill sev-${item.sev}`, item.label);
                btn.type = "button";
                btn.title = item.tip;
                btn.addEventListener("click", item.run);
                return btn;
            })
            : [element("span", "attention-pill", "✅ Core Systems Nominal")];
        itemsEl.replaceChildren(...renderNodes);
    }
    const onDash = !byId("viewDashboardGrid")?.hidden;
    barEl.hidden = !onDash || (items.length === 0 && !qhActive);
}

function tint(id, style) {
    const node = byId(id);
    if (!node) return;
    node.classList.remove("diag-neutral", "diag-ok", "diag-warn", "diag-crit", "diag-purple");
    node.classList.add(style);
}

function badge(id, caption, enabled, title, theme) {
    show(id, caption);
    byId(id).classList.add("diag-pill");
    tint(id, theme ?? (caption == null ? "diag-neutral" : enabled ? "diag-ok" : "diag-crit"));
    if (title) byId(id).title = title;
}

function consoleMaxRows() {
    return 250;
}

const pendingConsoleLogs = [];
function appendConsoleLine(box, message, tone = "") {
    const text = String(message);
    const stick = box.scrollHeight - box.scrollTop - box.clientHeight < 28;
    const cls = tone === "crit" || tone === "err" ? "log-err"
        : tone === "warn" ? "log-warn"
        : tone === "ok" ? "log-ok"
        : /fail|error|denied|unable|critical|cannot/i.test(text) ? "log-err"
        : /warn|timeout|throttl|paused|locked/i.test(text) ? "log-warn"
        : /saved|updated|connected|finished|copied|applied|restored|flushed|synced|imported|exported/i.test(text) ? "log-ok" : "";
    const glyph = tone === "ok" ? "✓ " : tone === "warn" ? "⚠ " : (tone === "crit" || tone === "err") ? "✕ " : tone === "info" ? "• " : "";
    const line = element("div", cls);
    const badge = element("span", "console-src-tag src-rcwatch", "RCWatch");
    line.append(
        document.createTextNode(`[${new Date().toLocaleTimeString()}] `),
        badge,
        document.createTextNode(`${glyph}${text}`)
    );
    box.append(line);
    const limit = consoleMaxRows();
    while (box.childElementCount > limit) box.firstElementChild.remove();
    if (stick) box.scrollTop = box.scrollHeight;
}
function flushPendingConsoleLogs() {
    const box = byId("console-box");
    if (!box || !pendingConsoleLogs.length) return;
    while (pendingConsoleLogs.length) {
        const { message, tone } = pendingConsoleLogs.shift();
        appendConsoleLine(box, message, tone);
    }
}
function log(message, tone = "", fromRemote = false) {
    const rawText = String(message);
    const text = (document.documentElement.dataset.streamerMode === "on" && typeof window.cwCensor === "function")
        ? window.cwCensor(rawText)
        : rawText;
    if (document.documentElement.dataset.popoutKind && !fromRemote) {
        window.__TAURI__?.event?.emit?.("cw-console-log", { message: text, tone })?.catch?.(() => {});
    }
    const box = byId("console-box");
    if (!box) {
        if (pendingConsoleLogs.length < 100) pendingConsoleLogs.push({ message: text, tone });
        return;
    }
    flushPendingConsoleLogs();
    appendConsoleLine(box, text, tone);
}
window.cwLog = log;

let consoleHomeParent = null;
let consoleHomePlaceholder = null;
window.cwMountMainConsole = (hostEl) => {
    const card = document.querySelector('[data-card-id="console"]');
    if (!card || !hostEl) return false;
    if (!consoleHomePlaceholder) {
        consoleHomeParent = card.parentNode;
        consoleHomePlaceholder = document.createComment("cw-console-home");
        consoleHomeParent?.insertBefore(consoleHomePlaceholder, card);
    }
    card.hidden = false;
    card.classList.remove("is-collapsed");
    hostEl.replaceChildren(card);
    return true;
};
window.cwRestoreMainConsole = () => {
    const card = document.querySelector('[data-card-id="console"]');
    if (!card || !consoleHomePlaceholder || !consoleHomePlaceholder.parentNode) return;
    if (card.parentNode !== consoleHomePlaceholder.parentNode) {
        consoleHomePlaceholder.parentNode.insertBefore(card, consoleHomePlaceholder.nextSibling);
    }
};

function appendLiveSystemLog(entry) {
    const box = byId("console-box");
    if (!box || !entry) return;
    const stick = box.scrollHeight - box.scrollTop - box.clientHeight < 28;
    const lvlCls = entry.level === "crit" || entry.level === "err" ? "log-err"
        : entry.level === "warn" ? "log-warn"
        : entry.level === "ok" ? "log-ok" : "";
    const kindCls = entry.external ? "log-ext" : "log-sys";
    const row = element("div", `${kindCls} ${lvlCls}`.trim());
    const ts = entry.timeMs ? new Date(entry.timeMs).toLocaleTimeString() : new Date().toLocaleTimeString();
    const src = String(entry.source || "SYS").toUpperCase();
    const badgeCls = entry.external ? "console-src-tag src-ext" : `console-src-tag src-${src.toLowerCase()}`;
    const badge = element("span", badgeCls, src);
    row.append(
        document.createTextNode(`[${ts}] `),
        badge,
        document.createTextNode(String(entry.message || ""))
    );
    box.append(row);
    const limit = consoleMaxRows();
    while (box.childElementCount > limit) box.firstElementChild.remove();
    if (stick) box.scrollTop = box.scrollHeight;
}

let networkView;
let dashboardNetwork;
let dashboardControls;
let rgbStudio;
let thermalLab;
let invokeDashboard;
let latestGateway = null;

// Lazy asset loader for secondary tab CSS/JS modules (keeps Dashboard startup lean).
const loadedStyles = new Map();
const loadedScripts = new Map();
function ensureStyle(href) {
    if (loadedStyles.has(href)) return loadedStyles.get(href);
    if (document.querySelector(`link[rel="stylesheet"][href="${href}"]`)) {
        const p = Promise.resolve();
        loadedStyles.set(href, p);
        return p;
    }
    const p = new Promise((resolve) => {
        const link = document.createElement("link");
        link.rel = "stylesheet";
        link.href = href;
        link.onload = () => resolve();
        link.onerror = () => resolve();
        document.head.append(link);
    });
    loadedStyles.set(href, p);
    return p;
}
function ensureScript(src) {
    if (loadedScripts.has(src)) return loadedScripts.get(src);
    if (document.querySelector(`script[src="${src}"]`)) {
        const p = Promise.resolve();
        loadedScripts.set(src, p);
        return p;
    }
    const p = new Promise((resolve, reject) => {
        const script = document.createElement("script");
        script.src = src;
        script.onload = () => resolve();
        script.onerror = () => reject(new Error(`Failed to load ${src}`));
        document.head.append(script);
    });
    loadedScripts.set(src, p);
    return p;
}
window.cwAssets = { ensureStyle, ensureScript };

async function dashboardCommand(name, args, success) {
    try {
        const result = await invokeDashboard(name, args);
        if (success) {
            log(success);
            showToast(success, "ok");
        }
        return result;
    } catch (error) {
        const msg = String(error);
        log(msg);
        show("status", "Action failed. See log.");
        showToast(msg, "crit", 4000);
        return undefined;
    }
}

function askDashboard(title, message, field, timeout = 0, confirmLabel = "Apply") {
    const dialog = byId("dashboard-dialog");
    if (dialog.open) return Promise.resolve(null);
    show("dialog-title", title);
    show("dialog-message", message);
    const confirm = dialog.querySelector('button[value="confirm"]');
    confirm.textContent = confirmLabel;
    dialog.querySelector('button[value="cancel"]').hidden = confirmLabel === "Close";
    byId("dialog-field").hidden = !field || Boolean(field.options);
    byId("dialog-options").hidden = !field?.options;
    const input = byId("dialog-input");
    const textarea = byId("dialog-textarea");
    const select = byId("dialog-select");
    const useMultiline = Boolean(field?.multiline && textarea);
    dialog.classList.toggle("dialog-wide", useMultiline);
    if (input) {
        input.hidden = useMultiline;
        input.value = useMultiline ? "" : (field?.value ?? "");
    }
    if (textarea) {
        textarea.hidden = !useMultiline;
        textarea.value = useMultiline ? (field?.value ?? "") : "";
        textarea.placeholder = field?.placeholder ?? "";
    }
    select.replaceChildren(...(field?.options ?? []).map((plan) => new Option(plan.name, plan.id, plan.active, plan.active)));
    if (field?.options && !select.value) select.selectedIndex = 0;
    if (field?.label) show("dialog-label", field.label);
    dialog.returnValue = "";
    return new Promise((resolve) => {
        let timer;
        dialog.addEventListener("close", () => {
            clearTimeout(timer);
            dialog.classList.remove("dialog-wide");
            resolve(dialog.returnValue === "confirm" ? field?.options ? select.value : useMultiline ? textarea.value : field ? input.value : true : null);
        }, { once: true });
        dialog.showModal();
        if (useMultiline) { textarea.focus(); }
        else if (field && !field.options) { input.focus(); input.select(); }
        if (timeout > 0) timer = setTimeout(() => dialog.close("cancel"), timeout);
    });
}

let inlineDropdownSession = null;
let inlineDropdownSeq = 0;

function closeInlineDropdown(restoreFocus = false) {
    const session = inlineDropdownSession;
    if (!session) return;
    session.finish(null, restoreFocus);
}

function positionInlineDropdown(menu, anchor, options = {}) {
    const point = options.point;
    const rect = point ? { left: point.x, right: point.x, top: point.y, bottom: point.y, width: 0 }
        : anchor.getBoundingClientRect();
    const minW = Math.max(Math.round(rect.width), options.minWidth || 156);
    menu.style.minWidth = minW + "px";
    menu.style.left = "0px";
    menu.style.top = "0px";
    const mw = menu.offsetWidth || minW;
    const mh = menu.offsetHeight || 120;
    const spaceBelow = window.innerHeight - rect.bottom - 10;
    const spaceAbove = rect.top - 10;
    let top;
    if (mh <= spaceBelow || spaceBelow >= spaceAbove) {
        top = Math.min(window.innerHeight - mh - 8, rect.bottom + 4);
        menu.style.maxHeight = Math.max(96, Math.min(320, spaceBelow)) + "px";
    } else {
        const clampedH = Math.max(96, Math.min(320, spaceAbove));
        menu.style.maxHeight = clampedH + "px";
        top = Math.max(8, rect.top - Math.min(mh, clampedH) - 4);
    }
    const rawLeft = options.align === "right" ? rect.right - mw : rect.left;
    const left = Math.max(8, Math.min(window.innerWidth - mw - 8, rawLeft));
    menu.style.left = Math.round(left) + "px";
    menu.style.top = Math.round(Math.max(8, top)) + "px";
}

function openInlineDropdown(anchor, itemsOrLoader, options = {}) {
    const menu = byId("cwInlineDropdown");
    if (!menu || !anchor) return Promise.resolve(null);
    if (inlineDropdownSession?.anchor === anchor && !inlineDropdownSession.context && !options.point) {
        closeInlineDropdown(true);
        return Promise.resolve(null);
    }
    closeInlineDropdown(false);
    const contextTarget = options.point ? (options.target ?? anchor) : null;
    const modal = contextTarget?.closest("dialog:modal");
    const home = menu.parentElement;
    if (modal) modal.append(menu);
    window.dispatchEvent(new CustomEvent("cw-close-overlays", {
        detail: {
            source: "inline-dropdown",
            except: (contextTarget ?? anchor)?.closest("[popover]:popover-open")?.id,
            keepNavigation: Boolean((contextTarget ?? anchor)?.closest(".nav-dropdown"))
        }
    }));

    const seq = ++inlineDropdownSeq;
    menu.setAttribute("aria-label", options.label || "Options");

    return new Promise((resolve) => {
        let settled = false;
        const finish = (value, restoreFocus = false) => {
            if (settled) return;
            settled = true;
            if (inlineDropdownSession?.seq === seq) inlineDropdownSession = null;
            cleanup();
            try {
                if (menu.matches(":popover-open")) menu.hidePopover();
            } catch { /* ignore */ }
            if (modal) home.append(menu);
            if (!options.point) anchor.setAttribute("aria-expanded", "false");
            if (restoreFocus && anchor.isConnected) anchor.focus({ preventScroll: true });
            resolve(value);
        };

        const onPointerDown = (ev) => {
            if (menu.contains(ev.target)) return;
            if (!options.point && anchor.contains(ev.target)) return;
            finish(null, false);
        };
        const onKeyDown = (ev) => {
            const buttons = [...menu.querySelectorAll(".cw-dd-item:not(:disabled)")];
            if (ev.key === "Escape") {
                ev.preventDefault();
                ev.stopPropagation();
                finish(null, true);
                return;
            }
            if (ev.key === "Tab") {
                finish(null, false);
                return;
            }
            if (!buttons.length) return;
            const current = buttons.indexOf(document.activeElement);
            if (ev.key === "ArrowDown") {
                ev.preventDefault();
                buttons[(current + 1 + buttons.length) % buttons.length].focus();
            } else if (ev.key === "ArrowUp") {
                ev.preventDefault();
                buttons[(current - 1 + buttons.length) % buttons.length].focus();
            } else if (ev.key === "Home") {
                ev.preventDefault();
                buttons[0].focus();
            } else if (ev.key === "End") {
                ev.preventDefault();
                buttons[buttons.length - 1].focus();
            }
        };
        const onCloseOverlay = (ev) => {
            if (ev.detail?.source !== "inline-dropdown") finish(null, false);
        };
        const onViewportChange = () => {
            if (options.point || !anchor.getClientRects().length) finish(null, false);
            else positionInlineDropdown(menu, anchor, options);
        };
        const onScroll = (ev) => {
            if (ev.target === menu || menu.contains(ev.target)) return;
            if (ev.target === document || ev.target === window || ev.target.contains?.(anchor)) {
                onViewportChange();
            }
        };

        const cleanup = () => {
            document.removeEventListener("pointerdown", onPointerDown, true);
            document.removeEventListener("keydown", onKeyDown, true);
            window.removeEventListener("cw-close-overlays", onCloseOverlay);
            window.removeEventListener("resize", onViewportChange);
            window.removeEventListener("scroll", onScroll, true);
        };

        inlineDropdownSession = { seq, anchor, finish, context: Boolean(options.point) };
        if (!options.point) anchor.setAttribute("aria-expanded", "true");
        document.addEventListener("pointerdown", onPointerDown, true);
        document.addEventListener("keydown", onKeyDown, true);
        window.addEventListener("cw-close-overlays", onCloseOverlay);
        window.addEventListener("resize", onViewportChange);
        window.addEventListener("scroll", onScroll, true);

        const renderItems = (items) => {
            if (settled || seq !== inlineDropdownSeq) return;
            menu.replaceChildren();
            if (!items || !items.length) {
                menu.append(element("div", "cw-dd-status", options.emptyText || "No options available."));
                positionInlineDropdown(menu, anchor, options);
                return;
            }
            let lastGroup = null;
            for (const item of items) {
                if (item.kind === "separator") {
                    menu.append(element("div", "cw-dd-sep"));
                    continue;
                }
                if (item.group && item.group !== lastGroup) {
                    if (lastGroup !== null) menu.append(element("div", "cw-dd-sep"));
                    menu.append(element("div", "cw-dd-header", item.group));
                    lastGroup = item.group;
                }
                const btn = document.createElement("button");
                btn.type = "button";
                btn.className = "cw-dd-item"
                    + (item.active ? " is-active" : "")
                    + (item.tone === "danger" ? " tone-danger" : "");
                btn.setAttribute("role", options.point ? "menuitem" : "menuitemradio");
                if (!options.point) btn.setAttribute("aria-checked", String(Boolean(item.active)));
                btn.dataset.dropdownValue = String(item.id);
                if (item.disabled) btn.disabled = true;
                if (item.title) btn.title = item.title;
                if (!options.point) {
                    const check = element("span", "cw-dd-check", item.active ? "✓" : "");
                    check.setAttribute("aria-hidden", "true");
                    btn.append(check);
                }
                const body = element("span", "cw-dd-body");
                body.append(element("span", "cw-dd-label", item.name));
                if (item.detail) body.append(element("span", "cw-dd-detail", item.detail));
                btn.append(body);
                if (item.shortcut) btn.append(element("span", "cw-dd-shortcut", item.shortcut));
                btn.addEventListener("click", () => finish(String(item.id), true));
                menu.append(btn);
            }
            positionInlineDropdown(menu, anchor, options);
            const focusTarget = menu.querySelector(".cw-dd-item.is-active:not(:disabled)")
                || menu.querySelector(".cw-dd-item:not(:disabled)");
            focusTarget?.focus({ preventScroll: true });
        };

        menu.replaceChildren(element("div", "cw-dd-status", options.loadingText || "Loading…"));
        menu.showPopover();
        positionInlineDropdown(menu, anchor, options);

        if (typeof itemsOrLoader === "function") {
            Promise.resolve()
                .then(() => itemsOrLoader())
                .then((items) => {
                    if (!items) finish(null, false);
                    else renderItems(items);
                })
                .catch((err) => {
                    if (!settled && seq === inlineDropdownSeq) {
                        menu.replaceChildren(element("div", "cw-dd-status", String(err)));
                        positionInlineDropdown(menu, anchor, options);
                    }
                });
        } else {
            renderItems(itemsOrLoader);
        }
    });
}

async function openContextMenu(anchor, label, items, point, target) {
    const choice = await openInlineDropdown(anchor, items, { label, point, target });
    await items.find((item) => item.id === choice)?.run();
}

function bindContextMenu(anchor, label, getItems, region = anchor) {
    const open = (point) => openContextMenu(anchor, label, getItems(), point);
    region.addEventListener("contextmenu", (event) => {
        const control = event.target.closest("button, a, input, textarea, select, [contenteditable]");
        if (control && control !== anchor) return;
        event.preventDefault();
        void open({ x: event.clientX, y: event.clientY });
    });
    anchor.addEventListener("keydown", (event) => {
        if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
        event.preventDefault();
        const rect = anchor.getBoundingClientRect();
        void open({ x: rect.left, y: rect.bottom });
    });
}

function openAppContextMenu(event) {
    if (event.defaultPrevented) return;
    event.preventDefault();
    const target = event.target instanceof Element ? event.target : document.body;
    if (target.closest("#cwInlineDropdown")) return;
    const anchor = target.closest("input, textarea, button, a[href], [tabindex]") ?? document.activeElement;
    const editor = target.closest("textarea, input");
    const selection = editor
        ? editor.type !== "password" && editor.selectionStart != null
            ? editor.value.slice(editor.selectionStart, editor.selectionEnd)
            : ""
        : window.getSelection()?.toString();
    const items = [];
    if (selection) items.push({
        id: "copy-selection", name: "Copy selection",
        run: async () => {
            try {
                await navigator.clipboard.writeText(selection);
                showToast("Selection copied", "ok");
            } catch { showToast("Clipboard unavailable", "warn"); }
        }
    });
    if (editor?.selectionStart != null) {
        items.push({ id: "select-all", name: "Select all", run: () => { editor.focus(); editor.select(); } });
    }
    if (target.closest("#console-box")) {
        items.push({ id: "copy-logs", name: "📋 Copy Displayed Logs", run: () => byId("copy-logs").click() });
    }
    const app = window.cwApp;
    const activeView = app?.getCurrentView?.() || "dashboard";
    const isPopout = Boolean(app?.isPopout?.());
    const streamerOn = document.documentElement.dataset.streamerMode === "on";
    if (isPopout) {
        items.push(
            { id: "popout-return-ctx", name: "↩ Return to Dashboard", run: () => byId("popout-return")?.click() },
            { id: "refresh", name: "↻ Refresh", run: () => app?.refreshCurrentTab?.() || byId("refresh")?.click() }
        );
    } else if (activeView !== "dashboard") {
        const activeEntry = views.find(([v]) => v === activeView);
        const activeMod = activeEntry?.[3];
        items.push(
            { id: "popout-active-ctx", name: "↗ Pop Out This Tab", run: () => app?.popoutTab?.(activeView) },
            { id: "refresh", name: "↻ Refresh Tab", run: () => app?.refreshCurrentTab?.() || byId("refresh")?.click() },
            { id: "go-dashboard-ctx", name: "🏠 Back to Dashboard", run: () => app?.selectView?.("dashboard") }
        );
        if (activeMod) {
            items.push({
                id: "hide-active-ctx",
                name: "🙈 Hide This Section",
                run: () => app?.hideModuleSection?.(activeMod, viewLabel(activeView))
            });
        }
        if (hiddenModules.length > 0) {
            items.push({
                id: "restore-hidden-ctx",
                name: `👁️ Restore Hidden Sections (${hiddenModules.length})…`,
                run: () => app?.openModuleHub?.()
            });
        }
        items.push(
            { id: "streamer-ctx", name: streamerOn ? "🎥 Streamer Mode: Turn Off" : "🎥 Streamer Mode: Turn On", run: () => byId("btnStreamerMode")?.click() },
            { id: "cmdk-ctx", name: "⌘ Command Palette (Ctrl+K)", run: () => app?.openCommandPalette?.() }
        );
    } else {
        items.push(
            { id: "refresh", name: "↻ Refresh Telemetry", run: () => byId("refresh")?.click() },
            { id: "edit-layout-ctx", name: "✏️ Edit Dashboard Layout", run: () => byId("layout-toggle")?.click() },
            { id: "theme-ctx", name: "🎨 Theme & Appearance", run: () => byId("appearance-toggle")?.click() },
            { id: "streamer-ctx", name: streamerOn ? "🎥 Streamer Mode: Turn Off" : "🎥 Streamer Mode: Turn On", run: () => byId("btnStreamerMode")?.click() },
            { id: "hud-ctx", name: "🖥️ Toggle Micro-HUD", run: () => byId("btnHeaderHud")?.click() },
            { id: "cmdk-ctx", name: "⌘ Command Palette (Ctrl+K)", run: () => app?.openCommandPalette?.() }
        );
    }

    const rect = target.getBoundingClientRect();
    const point = event.type === "contextmenu" && (event.clientX || event.clientY)
        ? { x: event.clientX, y: event.clientY }
        : { x: rect.left, y: rect.bottom };
    void openContextMenu(anchor || document.body, "CoreWatch actions", items, point, target);
}

document.addEventListener("contextmenu", openAppContextMenu);
document.addEventListener("keydown", (event) => {
    if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) openAppContextMenu(event);
});

function selectedDisplay() {
    return displays.find((display) => display.id === byId("selMonitorPicker").value);
}

async function changeDisplay(kind) {
    const display = selectedDisplay();
    if (!display) return;
    if (kind === "scale") {
        const anchor = byId("lblMonScale");
        let scaleData = null;
        const choice = await openInlineDropdown(anchor, async () => {
            scaleData = await dashboardCommand("display_scale_options", { id: display.id });
            if (!scaleData) return null;
            return scaleData.available.map((percent) => ({
                id: String(percent),
                name: `${percent}%`,
                active: percent === scaleData.current
            }));
        }, { align: "right", minWidth: 112, label: "Display scale", loadingText: "Loading scales…" });
        if (choice && scaleData && Number(choice) !== scaleData.current) {
            await dashboardCommand("apply_dashboard_change", { change: { kind: "display_scale", id: display.id, percent: Number(choice) } }, "Display scale updated.");
        }
        return;
    }
    const refresh = kind === "refresh";
    const anchor = byId(refresh ? "lblMonRefresh" : "lblMonOrientation");
    let currentVal = null;
    const choice = await openInlineDropdown(anchor, async () => {
        const modes = await dashboardCommand("display_modes", { id: display.id });
        if (!modes) return null;
        currentVal = refresh ? String(modes.current_rate) : String(modes.current_orientation);
        return refresh
            ? modes.rates.map((hz) => ({ id: String(hz), name: `${hz} Hz`, active: hz === modes.current_rate }))
            : ["Landscape", "Portrait", "Landscape (flipped)", "Portrait (flipped)"].map((name, index) => ({
                id: String(index), name, active: index === modes.current_orientation
            }));
    }, { align: "right", minWidth: refresh ? 124 : 168, label: refresh ? "Display refresh rate" : "Display orientation", loadingText: "Loading modes…" });
    if (choice == null || choice === "" || choice === currentVal) return;
    const change = refresh ? { kind, hz: Number(choice) } : { kind, orientation: Number(choice) };
    const token = await dashboardCommand("preview_display", { id: display.id, change });
    if (token == null) return;
    const keep = await askDashboard("Keep this display setting?", "Windows will restore the previous setting in 15 seconds unless you apply it.", null, 14500);
    await dashboardCommand("confirm_display", { token, keep: Boolean(keep) }, keep ? "Display setting saved." : "Previous display setting restored.");
}

async function start() {
    const tauri = window.__TAURI__;
    if (!tauri) {
        show("status", "Launch through CoreWatch");
        return;
    }
    const invoke = tauri.core.invoke;
    invokeDashboard = invoke;
    const nativeWindow = tauri.window.getCurrentWindow();
    const popout = nativeWindow.label.match(/^popout-(card|tab)-(.+)$/);
    const panels = {
        kind: popout?.[1],
        card: popout?.[1] === "card" ? popout[2] : null,
        tab: popout?.[1] === "tab" ? popout[2] : null,
        targets: new Set(),
        open: (target, title, subview) => invoke("open_dashboard_popout", { target, title, subview })
            .catch((error) => showToast(String(error), "warn")),
        close: (target) => invoke("close_dashboard_popout", { target })
    };
    if (panels.kind) {
        document.documentElement.dataset.popoutKind = panels.kind;
        if (panels.card) document.documentElement.dataset.popoutCard = panels.card;
        byId("popout-toolbar").hidden = false;
        const popoutTitle = window.__corewatchPopoutTitle || (panels.card
            ? document.querySelector(`#viewDashboardGrid > [data-card-id="${CSS.escape(panels.card)}"]`)?.dataset.cardTitle
            : null) || "RustCoreWatch";
        show("popout-title", popoutTitle);
        byId("popout-return").addEventListener("click", () => {
            const result = panels.tab
                ? invoke("navigate_main_dashboard", { view: panels.tab, returning: true })
                : nativeWindow.close();
            void result.catch((error) => showToast(String(error), "warn"));
        });
        let popoutPinned = false;
        const popoutPinBtn = byId("popout-pin");
        popoutPinBtn?.addEventListener("click", async () => {
            popoutPinned = !popoutPinned;
            try {
                await nativeWindow.setAlwaysOnTop(popoutPinned);
                popoutPinBtn.classList.toggle("active", popoutPinned);
                popoutPinBtn.setAttribute("aria-pressed", String(popoutPinned));
                popoutPinBtn.title = popoutPinned ? "Unpin pop-out from top" : "Keep pop-out on top";
            } catch (error) {
                popoutPinned = !popoutPinned;
                showToast(String(error), "warn");
            }
        });
    }

    byId("corewatch-project").addEventListener("click", () => dashboardCommand("settings_action", { action: { kind: "open_project" } }));
    byId("header-kofi-btn")?.addEventListener("click", () => {
        closeDropdowns();
        void dashboardCommand("settings_action", { action: { kind: "open_kofi" } });
    });
    initMetricVisualizers();
    dashboardNetwork = createDashboardNetwork(invoke, { autoDns: !panels.kind });
    dashboardControls = createDashboardControls();

    // Lazy <template> tab-panel mount/unmount manager: keeps live DOM to Dashboard + at most 1 active tab.
    const tabViewHost = byId("tabViewHost");
    const detachedPanels = new Map();
    function extractPanelNode(panelId) {
        const live = byId(panelId);
        if (live) return live;
        if (detachedPanels.has(panelId)) return detachedPanels.get(panelId);
        const tpl = byId("tpl-" + panelId);
        if (!tpl?.content) return null;
        const node = tpl.content.cloneNode(true).firstElementChild;
        tpl.remove();
        if (node) detachedPanels.set(panelId, node);
        return node;
    }
    let onPanelMounted = null;
    function mountPanel(panelId) {
        if (!panelId || panelId === "viewDashboardGrid") return byId("viewDashboardGrid");
        let node = byId(panelId);
        if (!node) {
            node = extractPanelNode(panelId);
            if (node && tabViewHost) {
                detachedPanels.delete(panelId);
                tabViewHost.append(node);
            }
        }
        if (node) {
            node.hidden = false;
            onPanelMounted?.(node);
        }
        return node;
    }
    function unmountPanel(panelId) {
        if (!panelId || panelId === "viewDashboardGrid") return;
        const node = byId(panelId);
        if (!node) return;
        node.hidden = true;
        node.remove();
        detachedPanels.set(panelId, node);
    }
    function withPanelsMounted(panelIds, fn) {
        const tempMounted = [];
        for (const pid of panelIds) {
            if (!byId(pid)) {
                const node = extractPanelNode(pid);
                if (node && tabViewHost) {
                    detachedPanels.delete(pid);
                    node.hidden = true;
                    tabViewHost.append(node);
                    tempMounted.push(pid);
                }
            }
        }
        try {
            return fn();
        } finally {
            for (const pid of tempMounted) unmountPanel(pid);
        }
    }

    // Lazy controllers — scripts, stylesheets & DOM bindings load on first open of each module.
    const MODULES_HUB_PANELS = [
        "viewProfilesPanel", "viewStartupPanel", "viewSmartAlertsPanel", "viewBatteryPanel",
        "viewSnapshotsPanel", "viewSshCertsPanel", "viewBackupSyncPanel", "viewSecurityRepairPanel",
        "viewDockerPanel", "viewInstalledAppsPanel", "viewHomelabPanel",
        "viewPluginsPanel"
    ];
    const EXTRA_MODULES_PANELS = [
        "viewWslManagerPanel", "viewSharingPanel", "viewSystemDevicesPanel", "viewFileOrganizerPanel",
        "viewInstalledAppsPanel", "viewGitHubPanel", "viewJiraPanel"
    ];
    const MODULES_HUB_VIEWS = new Set([
        "profiles", "startup", "alerts", "battery", "snapshots", "sshcerts",
        "backupsync", "security", "docker", "apps", "updates", "homelab", "plugins"
    ]);
    const EXTRA_MODULES_VIEWS = new Set([
        "wsl", "sharing", "devices", "organizer", "appstore", "github", "jira"
    ]);
    let tasks = null;
    let diskMap = null;
    let writeWatch = null;
    let diagnostics = null;
    let diskPartitionerCtrl = null;
    let modulesHub = null;
    let extraModules = null;
    let gamepadLab = null;
    let gameBlackbox = null;
    let gameProfiles = null;
    let steamProfile = null;
    let phoneLink = null;
    const inflightLoaders = new Map();
    function loadOnce(key, factory) {
        if (!inflightLoaders.has(key)) {
            inflightLoaders.set(key, Promise.resolve().then(factory).catch((err) => {
                inflightLoaders.delete(key);
                throw err;
            }));
        }
        return inflightLoaders.get(key);
    }
    const ensureNetworkView = () => networkView ? Promise.resolve(networkView) : loadOnce("network", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureScript("network.js")]);
        withPanelsMounted(["viewNetworkManagerPanel"], () => { networkView = createNetworkView(invoke); });
        if (latestGateway) networkView.setGateway(latestGateway);
        return networkView;
    });
    const ensureTasksView = () => tasks ? Promise.resolve(tasks) : loadOnce("tasks", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("tasks.css"), ensureScript("tasks.js")]);
        withPanelsMounted(["viewTasksPortsPanel"], () => { tasks = createTasksView(invoke); });
        return tasks;
    });
    const ensureDiskMap = () => diskMap ? Promise.resolve(diskMap) : loadOnce("diskmap", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("tasks.css"), ensureStyle("disk-map.css"), ensureScript("disk-map.js")]);
        withPanelsMounted(["viewDiskMapPanel"], () => { diskMap = createDiskMap(invoke); });
        return diskMap;
    });
    const ensureWriteWatch = () => writeWatch ? Promise.resolve(writeWatch) : loadOnce("writewatch", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("tasks.css"), ensureStyle("write-watch.css"), ensureScript("write-watch.js")]);
        withPanelsMounted(["viewWriteWatchPanel"], () => { writeWatch = createWriteWatch(invoke); });
        return writeWatch;
    });
    const ensureDiagnostics = () => diagnostics ? Promise.resolve(diagnostics) : loadOnce("diagx", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("tasks.css"), ensureStyle("diagnostics.css"), ensureScript("diagnostics.js")]);
        withPanelsMounted(["viewUltimaDiagXPanel"], () => { diagnostics = createDiagnosticsView(invoke); });
        return diagnostics;
    });
    const ensureDiskPartitioner = () => diskPartitionerCtrl ? Promise.resolve(diskPartitionerCtrl) : loadOnce("diskpart", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureScript("disk-partitioner.js")]);
        diskPartitionerCtrl = createDiskPartitioner(invoke);
        return diskPartitionerCtrl;
    });
    const diskPartitioner = {
        open: async () => (await ensureDiskPartitioner()).open(),
        close: async () => diskPartitionerCtrl?.close(),
        isBusy: () => Boolean(diskPartitionerCtrl?.isBusy?.())
    };
    byId("btnOpenDiskPartitioner")?.addEventListener("click", () => void diskPartitioner.open());
    const ensureRgbStudio = () => rgbStudio ? Promise.resolve(rgbStudio) : loadOnce("rgbstudio", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("rgb-studio.css"), ensureScript("rgb-studio.js")]);
        withPanelsMounted(["viewRgbStudioPanel"], () => { rgbStudio = createRgbStudio(invoke); });
        rgbStudio?.setTemperatureUnit?.(temperatureUnit);
        rgbStudio?.setEnabled?.(!hiddenModules.includes("rgbstudio"));
        return rgbStudio;
    });
    const ensureThermalLab = () => thermalLab ? Promise.resolve(thermalLab) : loadOnce("thermal", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("thermal-lab.css"), ensureScript("thermal-lab.js")]);
        withPanelsMounted(["viewThermalLabPanel"], () => { thermalLab = createThermalLab(invoke); });
        thermalLab?.setTemperatureUnit?.(temperatureUnit);
        const bmBtn = byId("thermal-board-map-btn");
        if (bmBtn) bmBtn.hidden = hiddenModules.includes("boardmap");
        return thermalLab;
    });
    const ensureGamepadLab = () => gamepadLab ? Promise.resolve(gamepadLab) : loadOnce("gamepad", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("gamepad-lab.css"), ensureScript("input-lab.js"), ensureScript("gamepad-lab.js")]);
        withPanelsMounted(["viewGamepadLabPanel", "viewGamingDevicesPanel"], () => {
            gamepadLab = typeof createGamepadLab === "function" ? createGamepadLab(invoke) : null;
        });
        return gamepadLab;
    });
    const ensureGameBlackbox = () => gameBlackbox ? Promise.resolve(gameBlackbox) : loadOnce("gameblackbox", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("game-blackbox.css"), ensureScript("game-blackbox.js")]);
        withPanelsMounted(["viewGameBlackboxPanel"], () => {
            gameBlackbox = typeof createGameBlackbox === "function"
                ? createGameBlackbox(invoke, { openView: (v) => void selectView(v) })
                : null;
        });
        return gameBlackbox;
    });
    const ensureGameProfiles = () => gameProfiles ? Promise.resolve(gameProfiles) : loadOnce("gameprofiles", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("game-profiles.css"), ensureScript("game-profiles.js")]);
        withPanelsMounted(["viewGameProfilesPanel"], () => {
            gameProfiles = typeof createGameProfiles === "function"
                ? createGameProfiles(invoke, { openView: (v) => void selectView(v) })
                : null;
        });
        return gameProfiles;
    });
    const ensureSteamProfile = () => steamProfile ? Promise.resolve(steamProfile) : loadOnce("steamprofile", async () => {
        await Promise.all([
            ensureStyle("style-modules.css"),
            ensureStyle("modules-hub.css"),
            ensureStyle("steam-profile.css"),
            ensureStyle("game-stores.css"),
            ensureScript("steam-profile.js"),
            ensureScript("game-stores.js")
        ]);
        withPanelsMounted(["viewSteamProfilePanel"], () => {
            const baseSteam = typeof createSteamProfile === "function"
                ? createSteamProfile(invoke, { openView: (v) => void selectView(v) })
                : null;
            const gameStores = typeof createGameStores === "function"
                ? createGameStores(invoke)
                : null;
            steamProfile = {
                show() {
                    gameStores?.show?.();
                    return baseSteam?.show?.();
                },
                leave() {
                    baseSteam?.leave?.();
                    gameStores?.leave?.();
                }
            };
        });
        return steamProfile;
    });
    const ensurePhoneLink = () => phoneLink ? Promise.resolve(phoneLink) : loadOnce("phonelink", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("phone-link.css"), ensureScript("phone-link.js")]);
        withPanelsMounted(["viewPhoneLinkPanel"], () => {
            phoneLink = typeof createPhoneLink === "function" ? createPhoneLink(invoke) : null;
        });
        return phoneLink;
    });
    const ensureModulesHub = () => modulesHub ? Promise.resolve(modulesHub) : loadOnce("moduleshub", async () => {
        await Promise.all([
            ensureStyle("style-modules.css"),
            ensureStyle("modules-hub.css"),
            ensureScript("proxmox-manager.js"),
            ensureScript("truenas-manager.js"),
            ensureScript("home-assistant.js"),
            ensureScript("opnsense-manager.js"),
            ensureScript("modules-hub.js")
        ]);
        withPanelsMounted(MODULES_HUB_PANELS, () => { modulesHub = createModulesHub(invoke, { closeDropdowns }); });
        return modulesHub;
    });
    const ensureExtraModules = () => extraModules ? Promise.resolve(extraModules) : loadOnce("extramodules", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureScript("modules-extra.js")]);
        withPanelsMounted(EXTRA_MODULES_PANELS, () => { extraModules = createExtraModules(invoke); });
        return extraModules;
    });

    let moduleHubCtrl = null;
    const ensureModuleHub = () => moduleHubCtrl ? Promise.resolve(moduleHubCtrl) : loadOnce("modulehub", async () => {
        await Promise.all([ensureStyle("module-hub.css"), ensureScript("module-hub.js")]);
        moduleHubCtrl = typeof createModuleHub === "function"
            ? createModuleHub({
                invoke,
                getModuleState: () => preferences.getModuleState(),
                setModuleState: (disabled, uninstalled) => preferences.setDisabledModules(disabled, uninstalled),
                quickRunModule: (viewName) => {
                    if (viewName === "boardmap") {
                        void window.openBoardMap?.(true);
                        return;
                    }
                    void selectView(viewName, null, false, true);
                },
                confirmAction: confirmDashboardAction,
                showToast
            })
            : null;
        return moduleHubCtrl;
    });
    const openModuleHub = () => {
        closeDropdowns();
        void ensureModuleHub().then((mh) => mh?.open?.());
    };
    byId("btnHeaderModuleHub")?.addEventListener("click", openModuleHub);

    let boardMapCtrl = null;
    let boardMapQuickRun = false;
    const ensureBoardMap = () => boardMapCtrl ? Promise.resolve(boardMapCtrl) : loadOnce("boardmap", async () => {
        await Promise.all([ensureStyle("board-map.css"), ensureScript("board-map.js")]);
        boardMapCtrl = typeof createBoardMap === "function"
            ? createBoardMap({
                invoke,
                byId,
                element,
                actionButton,
                onClose: () => {
                    if (boardMapQuickRun) {
                        boardMapQuickRun = false;
                        void invoke("set_quick_run_module", { module: null }).catch(() => {});
                    }
                }
            })
            : null;
        return boardMapCtrl;
    });
    window.openBoardMap = async (quickRun = false) => {
        if (!quickRun && hiddenModules.includes("boardmap")) {
            showToast("Motherboard Blueprint is hidden/uninstalled in Modules Hub.", "info");
            return;
        }
        if (quickRun) {
            boardMapQuickRun = true;
            await invoke("set_quick_run_module", { module: "boardmap" }).catch(() => {});
        }
        const m = await ensureBoardMap();
        await m?.open?.();
    };
    byId("btnOpenBoardMap")?.addEventListener("click", () => void window.openBoardMap?.(false));

    // Lightweight header-bar bindings (Mode Pill, Alert Bell, '/' search shortcut) so modules-hub.js stays lazy on boot.
    let lastAlertBellCount = 0;
    function updateHeaderAlertBell(count) {
        lastAlertBellCount = count;
        if (modulesHub?.updateAlertBell) {
            modulesHub.updateAlertBell(count);
            return;
        }
        const badgeEl = byId("lblHeaderAlertsCount");
        const bellBtn = byId("btnHeaderAlertsBell");
        if (bellBtn) bellBtn.classList.toggle("has-alerts", count > 0);
        if (!badgeEl) return;
        badgeEl.textContent = String(count);
        badgeEl.hidden = !count;
        badgeEl.style.display = count ? "inline-flex" : "none";
    }
    async function refreshHeaderModePill() {
        if (modulesHub?.refreshHeaderMode) {
            await modulesHub.refreshHeaderMode();
            return;
        }
        try {
            const data = await invoke("profiles_state");
            if (!data?.profiles?.length) return;
            const active = data.profiles.find((p) => p.id === data.activeId) || data.profiles[0];
            const pillBtn = byId("btnHeaderModePill");
            if (pillBtn) {
                pillBtn.classList.toggle("is-awake", Boolean(data.keepAwakeActive));
                pillBtn.title = active
                    ? `Active Mode: ${active.name}${data.keepAwakeActive ? " · ☕ Keep Awake ON" : ""}`
                    : "System Profile & Mode";
            }
            if (active) {
                const shortName = active.name.length > 14 ? active.name.split(" ")[0] : active.name;
                show("lblHeaderModeText", `${active.icon} ${shortName}${data.keepAwakeActive ? " ☕" : ""}`);
            }
            const menu = byId("navModePillMenu");
            if (!menu) return;
            menu.replaceChildren();
            for (const p of data.profiles) {
                const btn = document.createElement("button");
                btn.type = "button";
                btn.className = "nav-menu-item" + (p.id === data.activeId ? " active" : "");
                btn.setAttribute("role", "menuitem");
                const body = element("span", "nav-mi-body");
                body.append(element("strong", "", p.name), element("small", "", p.description));
                btn.append(element("span", "nav-mi-icon", p.icon), body);
                btn.addEventListener("click", () => {
                    closeDropdowns();
                    void invoke("profiles_action", { action: { kind: "activate", id: p.id } })
                        .then(([, msg]) => { showToast(msg || `Mode: ${p.name}`, "ok"); void refreshHeaderModePill(); })
                        .catch((err) => showToast(String(err), "crit"));
                });
                menu.append(btn);
            }
            if (data.hasBaseline) {
                const rev = document.createElement("button");
                rev.type = "button";
                rev.className = "nav-menu-item";
                rev.setAttribute("role", "menuitem");
                rev.append(element("span", "nav-mi-icon", "↩️"), element("span", "nav-mi-body", "Revert to Baseline"));
                rev.addEventListener("click", () => {
                    closeDropdowns();
                    void invoke("profiles_action", { action: { kind: "revert_baseline" } })
                        .then(([, msg]) => { showToast(msg || "Reverted to baseline", "ok"); void refreshHeaderModePill(); })
                        .catch((err) => showToast(String(err), "crit"));
                });
                menu.append(rev);
            }
            const mgr = document.createElement("button");
            mgr.type = "button";
            mgr.className = "nav-menu-item";
            mgr.setAttribute("role", "menuitem");
            mgr.style.borderTop = "1px solid var(--cw-border)";
            mgr.append(element("span", "nav-mi-icon", "⚙️"), element("span", "nav-mi-body", "Manage Profiles…"));
            mgr.addEventListener("click", () => {
                closeDropdowns();
                void selectView("profiles");
            });
            menu.append(mgr);
        } catch { /* ignore when profiles module is disabled */ }
    }
    let lastAntiCheatActive = false;
    let lastAntiCheatSummary = "Anti-Cheat Safe Mode ready.";
    async function refreshAntiCheatGuardrail() {
        try {
            const st = await invoke("anticheat_status");
            if (!st) return;
            const pill = byId("btnHeaderAntiCheatSafe");
            lastAntiCheatSummary = st.summary || lastAntiCheatSummary;
            if (pill) {
                pill.hidden = !st.active;
                pill.title = lastAntiCheatSummary;
            }
            if (st.active && !lastAntiCheatActive) {
                const extras = [];
                if (st.pausedInputLab) extras.push("Raw Input paused");
                if (st.pausedVigem) extras.push("ViGEmBus paused");
                const extraNote = extras.length ? ` (${extras.join(", ")})` : "";
                showToast(`🛡️ Anti-Cheat Safe Mode active (${st.detected || "Anti-Cheat"})${extraNote}`, "ok");
            } else if (st.pausedInputLab || st.pausedVigem) {
                showToast(lastAntiCheatSummary, "ok");
            }
            lastAntiCheatActive = Boolean(st.active);
            const meshPill = byId("hdrMeshPeerPill");
            if (meshPill) {
                const notice = await invoke("lan_mesh_active_peer").catch(() => null);
                meshPill.hidden = !notice;
                if (notice) {
                    meshPill.title = `LAN Mesh: ${notice.peerName} (${notice.action})`;
                    const lbl = meshPill.querySelector(".nav-btn-label");
                    if (lbl) lbl.textContent = ` Peer: ${notice.peerName}`;
                }
            }
            await refreshPendingShutdownBanner();
            await refreshPendingUpdateBanner();
        } catch { /* ignore when command unavailable */ }
    }

    let pendingShutdownInfo = null;
    let pendingShutdownTick = null;
    function formatShutdownCountdown(totalSec) {
        const s = Math.max(0, Math.ceil(Number(totalSec) || 0));
        const hrs = Math.floor(s / 3600);
        const mins = Math.floor((s % 3600) / 60);
        const secs = s % 60;
        const pad = (v) => String(v).padStart(2, "0");
        return hrs > 0 ? `${pad(hrs)}:${pad(mins)}:${pad(secs)}` : `${pad(mins)}:${pad(secs)}`;
    }
    function renderPendingShutdownBanner() {
        const banner = byId("meshShutdownBanner");
        const txt = byId("meshShutdownText");
        if (!banner || !txt) return;
        if (!pendingShutdownInfo) {
            banner.hidden = true;
            if (pendingShutdownTick) { clearInterval(pendingShutdownTick); pendingShutdownTick = null; }
            return;
        }
        const remSec = Math.max(0, Math.ceil((pendingShutdownInfo.executeAtMs - Date.now()) / 1000));
        if (remSec <= 0) {
            pendingShutdownInfo = null;
            banner.hidden = true;
            if (pendingShutdownTick) { clearInterval(pendingShutdownTick); pendingShutdownTick = null; }
            return;
        }
        const who = pendingShutdownInfo.requestedBy || "LAN Mesh Peer";
        txt.textContent = `Timed Shutdown scheduled by ${who} — Shutting down in ${formatShutdownCountdown(remSec)}`;
        banner.hidden = false;
        if (!pendingShutdownTick) {
            pendingShutdownTick = setInterval(renderPendingShutdownBanner, 1000);
        }
    }
    async function refreshPendingShutdownBanner() {
        const info = await invoke("lan_mesh_pending_shutdown").catch(() => null);
        if (info && Number(info.remainingSeconds) > 0) {
            pendingShutdownInfo = {
                requestedBy: info.requestedBy || "LAN Mesh Peer",
                executeAtMs: Date.now() + Number(info.remainingSeconds) * 1000
            };
        } else {
            pendingShutdownInfo = null;
        }
        renderPendingShutdownBanner();
    }
    byId("btnCancelLocalShutdown")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (btn) btn.disabled = true;
        try {
            const [, msg] = await invoke("lan_mesh_action", { action: { kind: "cancel_local_shutdown" } });
            pendingShutdownInfo = null;
            renderPendingShutdownBanner();
            showToast(`✅ ${msg || "Scheduled shutdown cancelled."}`, "ok", 4000);
        } catch (err) {
            showToast(`Cancel shutdown failed: ${String(err)}`, "crit", 5000);
        } finally {
            if (btn) btn.disabled = false;
        }
    });
    window.__TAURI__?.event?.listen("lan-mesh-shutdown-changed", () => {
        void refreshPendingShutdownBanner();
    }).catch(() => {});

    let pendingUpdateInfo = null;
    let pendingUpdateTick = null;
    function clearPendingUpdateTick() {
        if (pendingUpdateTick) {
            clearInterval(pendingUpdateTick);
            pendingUpdateTick = null;
        }
    }
    function renderPendingUpdateBanner() {
        const banner = byId("meshUpdateBanner");
        const txt = byId("meshUpdateText");
        if (!banner || !txt) return;
        if (!pendingUpdateInfo) {
            clearPendingUpdateTick();
            banner.hidden = true;
            return;
        }
        const who = pendingUpdateInfo.fromPeer || "LAN Mesh Peer";
        const fname = pendingUpdateInfo.filename || "RustCoreWatch-Setup.exe";
        const ver = pendingUpdateInfo.version ? ` (v${pendingUpdateInfo.version})` : "";
        const mb = Number(pendingUpdateInfo.sizeBytes || 0) / (1024 * 1024);
        const autoAt = Number(pendingUpdateInfo.autoApplyAtMs || 0);
        if (autoAt > 0) {
            const remSec = Math.max(0, Math.ceil((autoAt - Date.now()) / 1000));
            txt.textContent = remSec > 0
                ? `Update ready from ${who}: ${fname}${ver} · ${mb.toFixed(1)} MB — closing to install in ${remSec}s…`
                : `Update ready from ${who}: ${fname}${ver} · ${mb.toFixed(1)} MB — closing to install now…`;
            if (remSec > 0 && !pendingUpdateTick) {
                pendingUpdateTick = setInterval(renderPendingUpdateBanner, 1000);
            } else if (remSec <= 0) {
                clearPendingUpdateTick();
            }
        } else {
            clearPendingUpdateTick();
            txt.textContent = `Update ready from ${who}: ${fname}${ver} · ${mb.toFixed(1)} MB (SHA-256 verified)`;
        }
        const applyBtn = byId("btnApplyLanUpdate");
        if (applyBtn) applyBtn.disabled = false;
        banner.hidden = false;
    }
    async function refreshPendingUpdateBanner() {
        const info = await invoke("lan_mesh_pending_update").catch(() => null);
        pendingUpdateInfo = info && info.filename ? info : null;
        renderPendingUpdateBanner();
    }
    byId("btnApplyLanUpdate")?.addEventListener("click", async (ev) => {
        if (!pendingUpdateInfo) return;
        clearPendingUpdateTick();
        const btn = ev.currentTarget;
        if (btn) btn.disabled = true;
        try {
            const res = await invoke("lan_mesh_apply_update");
            pendingUpdateInfo = null;
            renderPendingUpdateBanner();
            showToast(`🚀 ${String(res || "Closing to install verified update…")}`, "ok", 5000);
        } catch (err) {
            showToast(`Update install failed: ${String(err)}`, "crit", 6000);
            if (btn) btn.disabled = false;
        }
    });
    byId("btnDismissLanUpdate")?.addEventListener("click", async (ev) => {
        clearPendingUpdateTick();
        const btn = ev.currentTarget;
        if (btn) btn.disabled = true;
        try {
            const [, msg] = await invoke("lan_mesh_action", { action: { kind: "dismiss_pending_update" } });
            pendingUpdateInfo = null;
            renderPendingUpdateBanner();
            showToast(`✓ ${msg || "Pending update cancelled."}`, "info", 3500);
        } catch (err) {
            showToast(`Cancel update failed: ${String(err)}`, "crit", 5000);
        } finally {
            if (btn) btn.disabled = false;
        }
    });
    window.__TAURI__?.event?.listen("lan-mesh-update-changed", () => {
        void refreshPendingUpdateBanner();
    }).catch(() => {});
    byId("btnHeaderAntiCheatSafe")?.addEventListener("click", () => {
        showToast(lastAntiCheatSummary, "ok");
    });
    // Reusable Show/Hide toggle for API token & secret password inputs
    document.addEventListener("click", (ev) => {
        const btn = ev.target?.closest?.("button[data-toggle-secret]");
        if (!btn) return;
        ev.preventDefault();
        const wrap = btn.closest(".secret-input-row");
        const inp = wrap?.querySelector("input");
        if (!inp) return;
        const reveal = inp.type === "password";
        if (reveal && document.documentElement.dataset.streamerMode === "on") {
            showToast("Secret reveal blocked in Streamer Mode", "warn", 1800);
            return;
        }
        inp.type = reveal ? "text" : "password";
        btn.textContent = reveal ? "Hide" : "Show";
        btn.setAttribute("aria-pressed", String(reveal));
        inp.focus();
    });
    document.addEventListener("reset", (ev) => {
        const form = ev.target;
        if (!(form instanceof HTMLFormElement)) return;
        for (const btn of form.querySelectorAll("button[data-toggle-secret]")) {
            const inp = btn.closest(".secret-input-row")?.querySelector("input");
            if (inp) inp.type = "password";
            btn.textContent = "Show";
            btn.setAttribute("aria-pressed", "false");
        }
    });
    let currentView = "dashboard";
    const viewHistory = [{ name: "dashboard", subview: undefined, quickRun: false }];
    let viewHistoryIndex = 0;
    let navigatingHistory = false;
    let hiddenModules = [];
    const views = [
        ["dashboard", "tabDashboard", "viewDashboardGrid", null, null],
        ["network", "tabNetwork", "viewNetworkManagerPanel", "netmanager", null],
        ["wifianalyzer", "tabWifiAnalyzer", "viewWifiAnalyzerPanel", "netmanager", null],
        ["creatorstudio", "tabCreatorStudio", "viewCreatorStudioPanel", "creatorstudio", "tabGamingMenu"],
        ["tasks", "tabTasksPorts", "viewTasksPortsPanel", "tasksports", null],
        ["diagx", "tabUltimaDiagX", "viewUltimaDiagXPanel", "diagx", null],
        ["github", "tabGitHubManager", "viewGitHubPanel", "github", "tabDevMenu"],
        ["jira", "tabJiraManager", "viewJiraPanel", "jira", "tabDevMenu"],
        ["wsl", "tabWslManager", "viewWslManagerPanel", "wsl", "tabDevMenu"],
        ["docker", "tabDockerServices", "viewDockerPanel", "docker", "tabDevMenu"],
        ["sshcerts", "tabSshCerts", "viewSshCertsPanel", "sshcerts", "tabDevMenu"],
        ["homelab", "tabHomelab", "viewHomelabPanel", "homelab", "tabDevMenu"],
        ["alerts", "tabSmartAlerts", "viewSmartAlertsPanel", "alerts", "tabOpsMenu"],
        ["updates", "tabInstalledApps", "viewInstalledAppsPanel", "apps", "tabSystemMenu"],
        ["snapshots", "tabSnapshots", "viewSnapshotsPanel", "snapshots", "tabOpsMenu"],
        ["backupsync", "tabBackupSync", "viewBackupSyncPanel", "backupsync", "tabOpsMenu"],
        ["battery", "tabBatteryPeripherals", "viewBatteryPanel", "battery", "tabOpsMenu"],
        ["security", "tabSecurityRepair", "viewSecurityRepairPanel", "security", "tabOpsMenu"],
        ["profiles", "tabProfiles", "viewProfilesPanel", "profiles", "tabSystemMenu"],
        ["startup", "tabStartup", "viewStartupPanel", "startup", "tabSystemMenu"],
        ["sharing", "tabSharing", "viewSharingPanel", "sharing", "tabSystemMenu"],
        ["apps", "tabInstalledApps", "viewInstalledAppsPanel", "apps", "tabSystemMenu"],
        ["appstore", "tabInstalledApps", "viewInstalledAppsPanel", "apps", "tabSystemMenu"],
        ["diskmap", "tabDiskMap", "viewDiskMapPanel", "diskmap", "tabSystemMenu"],
        ["writewatch", "tabWriteWatch", "viewWriteWatchPanel", "writewatch", "tabSystemMenu"],
        ["devices", "tabDevices", "viewSystemDevicesPanel", "devices", "tabSystemMenu"],
        ["organizer", "tabOrganizer", "viewFileOrganizerPanel", "organizer", "tabSystemMenu"],
        ["gamepad", "tabGamepadLab", "viewGamepadLabPanel", "gamepad", "tabGamingMenu"],
        ["gamingdevices", "tabGamingDevices", "viewGamingDevicesPanel", "gamingdevices", "tabGamingMenu"],
        ["rgbstudio", "tabRgbStudio", "viewRgbStudioPanel", "rgbstudio", "tabGamingMenu"],
        ["gameblackbox", "tabGameBlackbox", "viewGameBlackboxPanel", "gameblackbox", "tabGamingMenu"],
        ["gameprofiles", "tabGameProfiles", "viewGameProfilesPanel", "gameprofiles", "tabGamingMenu"],
        ["steamprofile", "tabSteamProfile", "viewSteamProfilePanel", "steamprofile", "tabGamingMenu"],
        ["phonelink", "tabPhoneLink", "viewPhoneLinkPanel", "phonelink", "tabOpsMenu"],
        ["thermal", "tabThermalLab", "viewThermalLabPanel", "thermal", "tabSystemMenu"],
        ["plugins", "tabPlugins", "viewPluginsPanel", "plugins", "tabSystemMenu"],
        ["winsystem", "tabWindowsSystem", "viewWindowsSystemPanel", "winsystem", "tabSystemMenu"]
    ];

    const dropdownPairs = [
        ["tabDevMenu", "navDevMenu"],
        ["tabOpsMenu", "navOpsMenu"],
        ["tabGamingMenu", "navGamingMenu"],
        ["tabSystemMenu", "navSystemMenu"],
        ["btnHeaderModePill", "navModePillMenu"],
        ["btnHeaderMore", "navHeaderMoreMenu"]
    ];
    function closeDropdowns(keepContaining = null) {
        for (const [triggerId, menuId] of dropdownPairs) {
            const trigger = byId(triggerId);
            const menu = byId(menuId);
            if (keepContaining && menu && menu !== keepContaining && menu.contains(keepContaining)) continue;
            menu?.classList.remove("open", "align-left");
            trigger?.closest(".nav-dropdown")?.classList.remove("open");
            trigger?.setAttribute("aria-expanded", "false");
        }
    }
    for (const [triggerId, menuId] of dropdownPairs) {
        byId(triggerId)?.addEventListener("click", (ev) => {
            ev.stopPropagation();
            const trigger = byId(triggerId);
            const menu = byId(menuId);
            if (!menu) return;
            const willOpen = !menu.classList.contains("open");
            closeDropdowns(menu);
            if (willOpen) {
                window.dispatchEvent(new CustomEvent("cw-close-overlays", { detail: { source: "dropdown" } }));
                menu.classList.add("open");
                trigger?.closest(".nav-dropdown")?.classList.add("open");
                trigger?.setAttribute("aria-expanded", "true");
                menu.classList.remove("align-left");
                menu.style.transform = "";
                if (getComputedStyle(menu).position !== "static") {
                    const rect = menu.getBoundingClientRect();
                    if (rect.left < 8) menu.classList.add("align-left");
                    const afterLeft = menu.getBoundingClientRect();
                    if (afterLeft.right > window.innerWidth - 8) {
                        menu.classList.remove("align-left");
                        const afterRight = menu.getBoundingClientRect();
                        if (afterRight.left < 8) {
                            menu.style.transform = `translateX(${Math.round(8 - afterRight.left)}px)`;
                        }
                    }
                }
            }
        });
    }
    document.addEventListener("click", (ev) => {
        if (!ev.target.closest(".nav-dropdown")) closeDropdowns();
    });
    window.addEventListener("cw-close-overlays", (ev) => {
        if (ev.detail?.source !== "dropdown" && !ev.detail?.keepNavigation) closeDropdowns();
    });
    document.addEventListener("keydown", (ev) => {
        if (ev.key === "Escape" && !document.querySelector("dialog[open]")) {
            closeDropdowns();
        }
    });

    let scheduleHeaderFit = () => {};
    const headerDeck = document.querySelector(".app-header-deck");
    if (headerDeck) {
        let lastHeaderBottom = 0;
        const syncHeaderHeight = () => {
            const bottom = Math.ceil(headerDeck.getBoundingClientRect().bottom);
            if (bottom > 0 && bottom !== lastHeaderBottom) {
                lastHeaderBottom = bottom;
                document.documentElement.style.setProperty("--cw-header-height", bottom + "px");
            }
        };
        let clockSyncRaf = 0;
        let isCentered = false;
        let lastStagePadRight = "";
        let lastFitWidth = 0;
        let lastDensity = "";
        let fittingHeader = false;
        const setStagePadRight = (stageEl, value) => {
            if (!stageEl || value === lastStagePadRight) return;
            lastStagePadRight = value;
            stageEl.style.paddingRight = value;
        };
        const sameHeaderRow = (a, b) =>
            a.height > 0 && b.height > 0 && a.top < b.bottom - 4 && a.bottom > b.top + 4;
        const quickSlot = byId("headerQuickSlot");
        const overflowSlot = byId("navHeaderMoreOverflow");
        const overflowWrap = byId("navHeaderMoreOverflowWrap");
        const quickControls = ["navModePillDropdown", "btnHeaderHud", "btnStreamerMode", "dock-toggle", "popout-active-tab", "refresh"]
            .map((id) => byId(id))
            .filter(Boolean);
        let quickOverflowed = null;
        const setQuickOverflow = (overflow) => {
            if (!quickSlot || !overflowSlot || !overflowWrap || quickOverflowed === overflow) return;
            quickOverflowed = overflow;
            const target = overflow ? overflowSlot : quickSlot;
            for (const el of quickControls) target.append(el);
            overflowWrap.hidden = !overflow;
            window.cwSyncMoreActiveDot?.();
        };
        const row1ClockFitsCentered = (clockEl, leftEl, rightEl) => {
            if (!clockEl || !leftEl || !rightEl) return true;
            const deckRect = headerDeck.getBoundingClientRect();
            const leftRect = leftEl.getBoundingClientRect();
            const rightRect = rightEl.getBoundingClientRect();
            const clockW = Math.max(clockEl.offsetWidth, clockEl.scrollWidth);
            const centerX = deckRect.left + deckRect.width * 0.5;
            const halfW = clockW * 0.5 + 8;
            return clockW > 0 && (centerX - halfW) >= leftRect.right && (centerX + halfW) <= rightRect.left;
        };
        const fitHeaderDensity = (force = false) => {
            if (fittingHeader) return;
            const deckWidth = Math.floor(headerDeck.clientWidth);
            if (deckWidth <= 0) return;
            if (!force && lastDensity && Math.abs(deckWidth - lastFitWidth) < 4) return;
            fittingHeader = true;
            try {
                lastFitWidth = deckWidth;
                const clockEl = byId("headerClockMarquee");
                const stageEl = headerDeck.querySelector(".header-center-stage");
                const leftEl = headerDeck.querySelector(".header-left-group");
                const tabsEl = headerDeck.querySelector(".modular-tabs");
                const rightEl = headerDeck.querySelector(".header-right-group");
                if (clockEl) {
                    clockEl.classList.remove("is-true-center", "is-true-center-top");
                }
                setStagePadRight(stageEl, "");
                const candidates = [
                    { mode: "full", overflow: false, needCenteredClock: true },
                    { mode: "compact", overflow: false, needCenteredClock: true },
                    { mode: "abbreviated", overflow: true, needCenteredClock: true },
                    { mode: "minimal", overflow: true, needCenteredClock: false }
                ];
                let chosen = candidates[candidates.length - 1];
                for (const spec of candidates) {
                    headerDeck.dataset.headerDensity = spec.mode;
                    setQuickOverflow(spec.overflow);
                    const leftRect = leftEl?.getBoundingClientRect();
                    const rightRect = rightEl?.getBoundingClientRect();
                    const row1Wrapped = leftRect && rightRect && !sameHeaderRow(leftRect, rightRect);
                    const clockClipped = clockEl && stageEl && clockEl.scrollWidth > stageEl.clientWidth + 1;
                    const tabsWrapped = spec.mode !== "minimal" && tabsEl && tabsEl.scrollWidth > tabsEl.clientWidth + 1;
                    const rowOverflow = headerDeck.scrollWidth > headerDeck.clientWidth + 1;
                    const clockOk = !spec.needCenteredClock || row1ClockFitsCentered(clockEl, leftEl, rightEl);
                    if (!row1Wrapped && !clockClipped && !tabsWrapped && !rowOverflow && clockOk) {
                        chosen = spec;
                        break;
                    }
                }
                if (headerDeck.dataset.headerDensity !== chosen.mode) {
                    headerDeck.dataset.headerDensity = chosen.mode;
                }
                setQuickOverflow(chosen.overflow);
                lastDensity = chosen.mode;
            } finally {
                fittingHeader = false;
            }
        };
        const syncClockCenter = () => {
            clockSyncRaf = 0;
            const clockEl = byId("headerClockMarquee");
            const stageEl = headerDeck.querySelector(".header-center-stage");
            const leftEl = headerDeck.querySelector(".header-left-group");
            const tabsEl = headerDeck.querySelector(".modular-tabs");
            const rightEl = headerDeck.querySelector(".header-right-group");
            if (!clockEl || !stageEl || !leftEl || !rightEl) return;
            const deckRect = headerDeck.getBoundingClientRect();
            if (deckRect.width <= 0) return;
            const leftRect = leftEl.getBoundingClientRect();
            const tabsRect = tabsEl?.getBoundingClientRect() || null;
            const rightRect = rightEl.getBoundingClientRect();
            const clockW = Math.max(clockEl.offsetWidth, clockEl.scrollWidth);
            const tabsOnRow1 = tabsRect ? sameHeaderRow(tabsRect, leftRect) : false;
            const rightOnRow1 = sameHeaderRow(rightRect, leftRect);

            if (!rightOnRow1) {
                // Right controls wrapped onto a lower tier: keep clock in Row 1 flow
                // (prevents row-wrap oscillation) and balance right padding so it sits at true 50% center.
                isCentered = false;
                clockEl.classList.remove("is-true-center", "is-true-center-top");
                const canRejoinRow1 = (leftRect.width + clockW + rightRect.width + 56) <= deckRect.width;
                if (canRejoinRow1) {
                    if (lastStagePadRight !== "") {
                        setStagePadRight(stageEl, "");
                        scheduleClockSync();
                    }
                    return;
                }
                const stageRect = stageEl.getBoundingClientRect();
                const basePad = 6;
                const idealPadRight = Math.round(
                    (stageRect.left - deckRect.left) - (deckRect.right - stageRect.right) + basePad
                );
                const maxPadRight = Math.max(basePad, Math.floor(stageRect.width - basePad - clockW - 4));
                const padRight = Math.max(basePad, Math.min(idealPadRight, maxPadRight));
                setStagePadRight(stageEl, `${padRight}px`);
                return;
            }

            setStagePadRight(stageEl, "");
            const centerX = deckRect.left + deckRect.width * 0.5;
            const compact = window.innerWidth <= 1120;
            // 16px hysteresis prevents oscillation at boundary widths
            const pad = (compact ? 6 : 10) + (isCentered ? 0 : 8);
            const halfW = clockW * 0.5 + pad;
            const leftBound = tabsOnRow1
                ? Math.max(leftRect.right, tabsRect.right)
                : leftRect.right;
            const rightBound = rightRect.left;
            const fitsCenter = clockW > 0 && (centerX - halfW) >= leftBound && (centerX + halfW) <= rightBound;
            isCentered = fitsCenter;
            const multiRow = !tabsOnRow1;
            if (fitsCenter && multiRow) {
                const rowMidY = (leftRect.top - deckRect.top) + leftRect.height * 0.5;
                clockEl.style.setProperty("--hcm-top-y", `${Math.round(rowMidY)}px`);
            }
            clockEl.classList.toggle("is-true-center", fitsCenter && !multiRow);
            clockEl.classList.toggle("is-true-center-top", fitsCenter && multiRow);
        };
        const scheduleClockSync = () => {
            if (!clockSyncRaf) clockSyncRaf = requestAnimationFrame(syncClockCenter);
        };
        let headerFitRaf = 0;
        let pendingForceFit = false;
        scheduleHeaderFit = (force = false) => {
            if (force) pendingForceFit = true;
            if (headerFitRaf) return;
            headerFitRaf = requestAnimationFrame(() => {
                headerFitRaf = 0;
                const shouldForce = pendingForceFit;
                pendingForceFit = false;
                fitHeaderDensity(shouldForce);
                syncHeaderHeight();
                syncClockCenter();
            });
        };
        fitHeaderDensity(true);
        syncHeaderHeight();
        syncClockCenter();
        window.addEventListener("resize", () => scheduleHeaderFit(false));
        if (typeof ResizeObserver !== "undefined") {
            new ResizeObserver(() => scheduleHeaderFit(false)).observe(headerDeck);
        }
        if (typeof MutationObserver !== "undefined") {
            new MutationObserver((mutations) => {
                if (fittingHeader) return;
                const relevant = mutations.some((m) =>
                    m.target !== overflowWrap && m.attributeName === "hidden"
                );
                if (relevant) scheduleHeaderFit(true);
            }).observe(headerDeck, { attributes: true, attributeFilter: ["hidden"], subtree: true });
            new MutationObserver(() => scheduleHeaderFit(true))
                .observe(document.documentElement, { attributes: true, attributeFilter: ["data-font-size", "style"] });
        }
    }

    byId("dialog-cancel-btn")?.addEventListener("click", () => {
        const dialog = byId("dashboard-dialog");
        if (dialog?.open) dialog.close("cancel");
    });

    let liveConsoleActive = false;
    let liveConsoleTimer = null;
    let liveConsoleBusy = false;
    async function pollLiveConsole(seed) {
        if (!liveConsoleActive || liveConsoleBusy) return;
        liveConsoleBusy = true;
        try {
            const entries = await invoke("live_system_logs", { seed: Boolean(seed) });
            if (liveConsoleActive && Array.isArray(entries)) {
                for (const entry of entries) appendLiveSystemLog(entry);
            }
        } catch (err) {
            if (seed) log("Live System Console: " + String(err));
        } finally {
            liveConsoleBusy = false;
        }
    }
    let externalLogSources = [];
    let externalLogTimer = null;
    let externalLogBusy = false;

    async function pollExternalLogSources() {
        if (liveConsoleActive || externalLogBusy) return;
        if (!externalLogSources.some((s) => s.enabled)) return;
        externalLogBusy = true;
        try {
            const entries = await invoke("console_poll_external_logs");
            if (Array.isArray(entries)) {
                for (const entry of entries) appendLiveSystemLog(entry);
            }
        } catch { /* ignore transient poll errors */ }
        finally { externalLogBusy = false; }
    }

    function syncExternalLogTimer() {
        clearInterval(externalLogTimer);
        externalLogTimer = null;
        const activeCount = externalLogSources.filter((s) => s.enabled).length;
        const countEl = byId("console-sources-count");
        if (countEl) countEl.textContent = activeCount ? ` (${activeCount})` : "";
        window.cwApp?.syncAdaptiveLabels?.(true);
        if (!liveConsoleActive && activeCount > 0 && !document.hidden && (currentView === "dashboard" || panels.card === "console")) {
            externalLogTimer = setInterval(() => {
                if (!liveConsoleActive && !document.hidden && (currentView === "dashboard" || panels.card === "console")) {
                    void pollExternalLogSources();
                }
            }, 2500);
        }
    }

    function syncLiveConsoleTimer() {
        clearInterval(liveConsoleTimer);
        liveConsoleTimer = null;
        if (liveConsoleActive && !document.hidden && (currentView === "dashboard" || panels.card === "console")) {
            liveConsoleTimer = setInterval(() => {
                if (liveConsoleActive && !document.hidden && (currentView === "dashboard" || panels.card === "console")) {
                    void pollLiveConsole(false);
                }
            }, 2500);
        }
        syncExternalLogTimer();
    }
    async function setLiveSystemConsole(enabled, persist = true) {
        const next = Boolean(enabled);
        const changed = next !== liveConsoleActive;
        liveConsoleActive = next;
        const btn = byId("console-live-toggle");
        const lbl = byId("console-live-label");
        if (btn) {
            btn.classList.toggle("is-on", next);
            btn.setAttribute("aria-pressed", String(next));
        }
        if (lbl) {
            lbl.dataset.abbr = next
                ? "Live System: ON|Live: ON|Live|ON"
                : "Live System: OFF|Live: OFF|Live|OFF";
            lbl.textContent = next ? "Live System: ON" : "Live System: OFF";
            window.cwApp?.syncAdaptiveLabels?.(true);
        }
        clearInterval(liveConsoleTimer);
        liveConsoleTimer = null;
        if (next) {
            if (changed) await pollLiveConsole(true);
            syncLiveConsoleTimer();
        } else if (changed) {
            void invoke("live_system_logs_reset").catch(() => {});
            log("Live System Console mode paused.");
        }
        if (persist && changed) {
            void preferences.setLiveSystemConsole(next).catch((e) => log(String(e)));
        }
    }
    const preferences = createDashboardPreferences(tauri.core, nativeWindow, (unit) => {
        temperatureUnit = unit;
        renderTemperatures();
        rgbStudio?.setTemperatureUnit?.(unit);
        thermalLab?.setTemperatureUnit?.(unit);
    }, (disabled, privacy) => {
        hiddenModules = disabled;
        autoPublicIp = privacy.autoPublicIp;
        diskMapAvailable = !disabled.includes("diskmap");
        diagnosticsAvailable = !disabled.includes("diagx");
        const alertsBell = byId("btnHeaderAlertsBell");
        if (alertsBell) alertsBell.hidden = disabled.includes("alerts");
        const boardMapHidden = disabled.includes("boardmap");
        const dashBoardMapBtn = byId("btnOpenBoardMap");
        if (dashBoardMapBtn) dashBoardMapBtn.hidden = boardMapHidden;
        const thermalBoardMapBtn = byId("thermal-board-map-btn");
        if (thermalBoardMapBtn) thermalBoardMapBtn.hidden = boardMapHidden;
        const modeDropdown = byId("navModePillDropdown");
        if (modeDropdown) modeDropdown.hidden = disabled.includes("profiles");
        const netAssign = byId("lblNetAssignment");
        if (netAssign) {
            const netHidden = disabled.includes("netmanager");
            netAssign.disabled = netHidden;
            netAssign.title = netHidden ? "Network Manager module is hidden" : "Open Network Adapters";
        }
        const rgbDisabled = disabled.includes("rgbstudio");
        const themeSyncRgb = byId("theme-sync-rgb");
        if (themeSyncRgb) themeSyncRgb.hidden = rgbDisabled;
        rgbStudio?.setEnabled?.(!rgbDisabled);
        renderCrash();
        for (const entry of volumeRows.values()) entry.map.hidden = !diskMapAvailable || !mapEligible(entry.volume);
        for (const [, button, , module] of views) {
            const el = byId(button);
            if (module && el) el.hidden = disabled.includes(module);
        }
        const netDisabled = disabled.includes("netmanager");
        for (const subBtn of document.querySelectorAll("#cwSidebar [data-net-sub]")) {
            subBtn.hidden = netDisabled;
        }
        for (const [triggerId, menuId] of dropdownPairs.slice(0, 4)) {
            const menuEl = byId(menuId);
            const trigEl = byId(triggerId);
            if (!menuEl || !trigEl?.parentElement) continue;
            const anyVisible = [...menuEl.querySelectorAll(".nav-menu-item")].some((b) => !b.hidden);
            trigEl.parentElement.hidden = !anyVisible;
        }
        syncSidebarGroupVisibility();
        if (views.some(([view, , , module]) => view === currentView && disabled.includes(module))) {
            if (panels.tab) void nativeWindow.close().catch((error) => log(String(error)));
            else void selectView("dashboard");
        }
    }, panels);

    const dropdownDefaults = {
        tabDevMenu: ["lblDevMenuText", "💻 Dev & Work", "💻 Dev"],
        tabOpsMenu: ["lblOpsMenuText", "🛡️ Ops & Guard", "🛡️ Ops"],
        tabGamingMenu: ["lblGamingMenuText", "🎮 Gaming", "🎮 Game"],
        tabSystemMenu: ["lblSystemMenuText", "🧰 System", "🧰 Sys"]
    };
    const shortMenuNames = {
        diagx: "🩺 Crash & Event Logs",
        github: "🐙 GitHub", jira: "📋 Jira", wsl: "🐧 WSL", docker: "🐳 Docker", sshcerts: "🔐 SSH", homelab: "🌐 Homelab",
        alerts: "🔔 Alerts", updates: "📦 App Center", snapshots: "📸 System Snapshots", backupsync: "💾 Backup", battery: "🔋 Battery", phonelink: "📱 Phone Link", security: "🛡️ Security",
        creatorstudio: "🎙️ Creator Studio", gamepad: "🕹️ Input Lab", gamingdevices: "🎧 Bluetooth Devices", rgbstudio: "🌈 RGB Studio", gameblackbox: "📈 Game Capture & Compare", gameprofiles: "🎮 Game Profiles", steamprofile: "🎲 Gaming Library",
        profiles: "⚡ Profiles & Scenes", startup: "🚀 Startup", sharing: "📂 Sharing", apps: "📦 App Center", appstore: "⬇️ Installer",
        diskmap: "🗺️ Disk Map & Cleaner", writewatch: "✍️ SSD Write Monitor", devices: "🔧 Devices & Drivers", organizer: "🗂️ Organizer", thermal: "🌡️ Thermal Lab", plugins: "🧩 Plugins", winsystem: "🪟 Windows System"
    };

    function viewLabel(name) {
        const entry = views.find(([id]) => id === name);
        const btn = entry ? byId(entry[1]) : null;
        return btn?.querySelector("strong")?.textContent?.trim()
            || shortMenuNames[name]
            || btn?.textContent?.trim()
            || name;
    }

    let viewSeq = 0;
    let quickRunView = null;
    let quickRunModuleId = null;
    const updateQuickRunBanner = () => {
        const banner = byId("quickRunBanner");
        if (!banner) return;
        const active = Boolean(quickRunView && currentView === quickRunView);
        banner.hidden = !active;
        if (active) {
            const label = viewLabel(quickRunView);
            show("quickRunBannerText", `⚡ Quick Run: ${label} — stays hidden from your top bar and unmounts when closed.`);
        }
    };
    byId("btnQuickRunClose")?.addEventListener("click", () => {
        void selectView("dashboard");
    });
    byId("btnQuickRunPin")?.addEventListener("click", async () => {
        if (!quickRunModuleId) return;
        const modId = quickRunModuleId;
        const nextDisabled = hiddenModules.filter((id) => id !== modId);
        await preferences.setDisabledModules(nextDisabled);
        quickRunView = null;
        quickRunModuleId = null;
        void invoke("set_quick_run_module", { module: null }).catch(() => {});
        updateQuickRunBanner();
        showToast(`${viewLabel(currentView)} pinned to navigation.`, "ok");
    });
    async function popoutTab(name, subview) {
        const view = views.find(([id]) => id === name);
        if (!view?.[3]) return;
        const button = byId(view[1]);
        return panels.open("tab-" + name, button.querySelector("strong")?.textContent || button.textContent, subview);
    }

    byId("popout-active-tab").addEventListener("click", () => {
        closeDropdowns();
        void popoutTab(currentView);
    });

    async function selectView(name, subview, inline = false, quickRun = false) {
        const targetEntry = views.find(([view]) => view === name);
        if (!targetEntry) return;
        const targetMod = targetEntry[3];
        if (!quickRun && targetMod && hiddenModules.includes(targetMod)) return;
        if (quickRun && (targetMod === "rgbstudio" || targetMod === "thermal")) {
            showToast("Hardware engines (RGB Studio / Thermal Lab) must be enabled in Module Hub so their background driver bus can initialize.", "warn", 3200);
            return;
        }
        if (panels.kind && (panels.tab || "dashboard") !== name) {
            await invoke("navigate_main_dashboard", { view: name, subview }).catch((error) => showToast(String(error), "warn"));
            return;
        }
        if (!panels.kind && !inline && panels.targets.has("tab-" + name)) {
            await popoutTab(name, subview);
            return;
        }
        if (quickRun && targetMod && hiddenModules.includes(targetMod)) {
            quickRunView = name;
            quickRunModuleId = targetMod;
            await invoke("set_quick_run_module", { module: targetMod }).catch(() => {});
        } else if (quickRunView && name !== quickRunView) {
            quickRunView = null;
            quickRunModuleId = null;
            void invoke("set_quick_run_module", { module: null }).catch(() => {});
        }
        if (name === "dashboard") {
            window.cwRestoreMainConsole?.();
        }
        const seq = ++viewSeq;
        const prevView = currentView;
        const prevPanel = views.find(([view]) => view === prevView)?.[2];
        const activePanel = views.find(([view]) => view === name)?.[2];
        closeDropdowns();
        if (prevView && prevView !== name) {
            if (prevView === "network") networkView?.leave?.();
            if (prevView === "wifianalyzer") wifiAnalyzer?.leave?.();
        if (prevView === "creatorstudio") creatorStudio?.leave?.();
            if (prevView === "winsystem") windowsSystem?.leave?.();
            if (prevView === "diskmap") diskMap?.leave?.();
            if (prevView === "writewatch") writeWatch?.leave?.();
            if (prevView === "thermal") thermalLab?.leave?.();
            if (prevView === "gamepad") gamepadLab?.showGamepad(false);
            if (prevView === "gamingdevices") gamepadLab?.leaveGamingDevices?.();
            if (prevView === "gameblackbox") gameBlackbox?.leave?.();
            if (prevView === "gameprofiles") gameProfiles?.leave?.();
            if (prevView === "steamprofile") steamProfile?.leave?.();
            if (prevView === "phonelink") phoneLink?.leave?.();
            modulesHub?.leave?.(prevView);
            extraModules?.leave?.(prevView);
            if (prevView === "tasks") tasks?.show(false);
            if (prevView === "diagx") diagnostics?.show(false);
            if (prevPanel && prevPanel !== activePanel && prevPanel !== "viewDashboardGrid") {
                unmountPanel(prevPanel);
            }
        }
        currentView = name;
        if (!panels.kind && prevView != null) {
            const netSubBtnMap = {
                diagnostics: "tabNetDiag",
                wifiroutes: "tabNetWifiRoutes",
                traffic: "tabNetTraffic",
                hosts: "tabNetHosts",
            };
            const usageBtnId = (name === "network" && subview && netSubBtnMap[subview]) || targetEntry[1];
            if (usageBtnId && usageBtnId !== "tabDashboard") {
                recordSidebarUsage(usageBtnId);
            }
        }
        if (!navigatingHistory && !panels.kind) {
            const subKey = subview == null ? "" : typeof subview === "string" ? subview : JSON.stringify(subview);
            const cur = viewHistory[viewHistoryIndex];
            const curKey = cur?.subview == null ? "" : typeof cur.subview === "string" ? cur.subview : JSON.stringify(cur.subview);
            if (!cur || cur.name !== name || curKey !== subKey) {
                viewHistory.length = viewHistoryIndex + 1;
                viewHistory.push({ name, subview, quickRun });
                if (viewHistory.length > 50) viewHistory.shift();
                viewHistoryIndex = viewHistory.length - 1;
            }
        }
        updateQuickRunBanner();
        const attBar = byId("dashboard-attention-bar");
        if (attBar) attBar.hidden = name !== "dashboard" || (lastAttentionCount === 0 && !isQuickHealthPresetActive());
        byId("popout-active-tab").hidden = Boolean(panels.kind) || name === "dashboard";
        syncLiveConsoleTimer();
        preferences.viewChanged(name === "dashboard");
        const activeDropdowns = new Set();
        byId("viewDashboardGrid").hidden = activePanel !== "viewDashboardGrid";
        if (activePanel && activePanel !== "viewDashboardGrid") {
            mountPanel(activePanel);
        }
        for (const [view, button, panel, , parentDropdown] of views) {
            const active = view === name;
            const panelActive = panel === activePanel;
            const btn = byId(button);
            if (btn) {
                const isNetMain = button === "tabNetwork" && name === "network" && subview && subview !== "adapters";
                btn.classList.toggle("active", panelActive && !isNetMain);
                if (btn.getAttribute("role") !== "menuitem") {
                    btn.setAttribute("aria-pressed", String(panelActive && !isNetMain));
                }
            }
            if (active && parentDropdown) activeDropdowns.add(parentDropdown);
        }
        for (const subBtn of document.querySelectorAll("#cwSidebar [data-net-sub]")) {
            const subActive = name === "network" && subview === subBtn.dataset.netSub;
            subBtn.classList.toggle("active", subActive);
        }
        const crumbEl = byId("hdrBreadcrumb");
        if (crumbEl) {
            const subNames = { adapters: "Network Adapters", diagnostics: "Network Diagnostics", wifiroutes: "Network Routes & ARP", traffic: "Network Traffic & Firewall", hosts: "Hosts File" };
            crumbEl.textContent = name === "network" && subview && subNames[subview]
                ? `📡 Network › ${subNames[subview]}`
                : (name === "wifianalyzer" ? "📶 Network › Wi-Fi Analyzer" : name === "creatorstudio" ? "🎙️ Gaming & Creator › Creator Studio" : name === "winsystem" ? "🪟 System › Windows System" : viewLabel(name));
        }
        syncHistoryButtons();
        renderPinnedSidebar();
        window.cwApp?.syncAdaptiveLabels?.(true);
        for (const [triggerId, [labelId, fallbackFull, fallbackShort]] of Object.entries(dropdownDefaults)) {
            const active = activeDropdowns.has(triggerId);
            byId(triggerId)?.classList.toggle("active", active);
            const labelEl = byId(labelId);
            if (labelEl) {
                const activeFull = active && shortMenuNames[name] ? shortMenuNames[name] : fallbackFull;
                const activeShort = active && shortMenuNames[name]
                    ? shortMenuNames[name].replace(/^(\S+\s+\S+).*$/, "$1")
                    : fallbackShort;
                const fullSpan = labelEl.querySelector(".nav-label-full");
                const shortSpan = labelEl.querySelector(".nav-label-short");
                if (fullSpan && shortSpan) {
                    fullSpan.textContent = activeFull;
                    shortSpan.textContent = activeShort;
                } else {
                    labelEl.textContent = activeFull;
                }
            }
        }
        scheduleHeaderFit(true);
        try {
            if (name === "tasks") {
                const t = await ensureTasksView();
                if (seq !== viewSeq) return;
                await t.show(true);
                if (seq !== viewSeq) return;
                if (subview?.pid != null) t.inspect(subview.pid);
                if (["service", "socket"].includes(subview?.pane)) {
                    document.querySelector(`[data-task-pane="${subview.pane}"]`)?.click();
                }
            } else if (name === "diagx") {
                const d = await ensureDiagnostics();
                if (seq !== viewSeq) return;
                await d.show(true, subview);
            } else if (name === "network") {
                const nv = await ensureNetworkView();
                if (seq !== viewSeq) return;
                await nv.select(subview ?? "adapters");
            } else if (name === "wifianalyzer") {
                const wa = await ensureWifiAnalyzer();
                if (seq !== viewSeq) return;
                await wa.show();
            } else if (name === "creatorstudio") {
                const cs = await ensureCreatorStudio();
                if (seq !== viewSeq) return;
                await cs.show();
            } else if (name === "winsystem") {
                const ws = await ensureWindowsSystem();
                if (seq !== viewSeq) return;
                await ws.show();
            } else if (name === "diskmap") {
                const dm = await ensureDiskMap();
                if (seq !== viewSeq) return;
                await dm.show(subview);
            } else if (name === "writewatch") {
                const ww = await ensureWriteWatch();
                if (seq !== viewSeq) return;
                await ww.show();
            } else if (name === "rgbstudio") {
                const rs = await ensureRgbStudio();
                if (seq !== viewSeq) return;
                await rs.show(true);
            } else if (name === "thermal") {
                const tl = await ensureThermalLab();
                if (seq !== viewSeq) return;
                await tl.show();
            } else if (name === "gamepad") {
                const gp = await ensureGamepadLab();
                if (seq !== viewSeq) return;
                gp?.showGamepad(true);
            } else if (name === "gamingdevices") {
                const gp = await ensureGamepadLab();
                if (seq !== viewSeq) return;
                await gp?.loadGamingDevices();
            } else if (name === "gameblackbox") {
                const bb = await ensureGameBlackbox();
                if (seq !== viewSeq) return;
                await bb?.show();
            } else if (name === "gameprofiles") {
                const gp2 = await ensureGameProfiles();
                if (seq !== viewSeq) return;
                await gp2?.show();
            } else if (name === "steamprofile") {
                const sp = await ensureSteamProfile();
                if (seq !== viewSeq) return;
                await sp?.show();
            } else if (name === "phonelink") {
                const pl = await ensurePhoneLink();
                if (seq !== viewSeq) return;
                await pl?.show();
            } else if (name === "appstore") {
                const [, em] = await Promise.all([ensureModulesHub(), ensureExtraModules()]);
                if (seq !== viewSeq) return;
                await em.show("appstore");
            } else if (name === "apps" || name === "updates") {
                const [mh] = await Promise.all([ensureModulesHub(), ensureExtraModules()]);
                if (seq !== viewSeq) return;
                await mh.show(name);
            } else if (MODULES_HUB_VIEWS.has(name)) {
                const mh = await ensureModulesHub();
                if (seq !== viewSeq) return;
                await mh.show(name);
            } else if (EXTRA_MODULES_VIEWS.has(name)) {
                const em = await ensureExtraModules();
                if (seq !== viewSeq) return;
                await em.show(name);
            }
        } catch (error) {
            log(`View switch (${name}): ${String(error)}`);
        }
    }

    function syncHistoryButtons() {
        const backBtn = byId("btnNavBack");
        const fwdBtn = byId("btnNavForward");
        if (backBtn) backBtn.disabled = viewHistoryIndex <= 0;
        if (fwdBtn) fwdBtn.disabled = viewHistoryIndex >= viewHistory.length - 1;
    }
    byId("btnNavBack")?.addEventListener("click", () => void navigateViewHistory(-1));
    byId("btnNavForward")?.addEventListener("click", () => void navigateViewHistory(1));

    // Standalone Native Win32 Wi-Fi Analyzer (lazy CSS + JS loader)
    let wifiAnalyzer = null;
    const ensureWifiAnalyzer = () => wifiAnalyzer ? Promise.resolve(wifiAnalyzer) : loadOnce("wifianalyzer", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureScript("wifi-analyzer.js")]);
        withPanelsMounted(["viewWifiAnalyzerPanel"], () => {
            wifiAnalyzer = typeof createWifiAnalyzer === "function" ? createWifiAnalyzer(invoke) : { show: () => {}, leave: () => {} };
        });
        return wifiAnalyzer;
    });

    // Creator Studio (OBS WebSocket v5, WASAPI Mixer, USB Map, Studio Lights, Media Pipeline)
    let creatorStudio = null;
    const ensureCreatorStudio = () => creatorStudio ? Promise.resolve(creatorStudio) : loadOnce("creatorstudio", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("creator-studio.css"), ensureScript("creator-studio.js")]);
        withPanelsMounted(["viewCreatorStudioPanel"], () => {
            creatorStudio = typeof createCreatorStudio === "function"
                ? createCreatorStudio(invoke, { openView: (v) => void selectView(v) })
                : { show: () => {}, leave: () => {} };
        });
        return creatorStudio;
    });

    // Windows System (Native Reversible Post-Install Preferences & Lockout Safety)
    let windowsSystem = null;
    const ensureWindowsSystem = () => windowsSystem ? Promise.resolve(windowsSystem) : loadOnce("winsystem", async () => {
        await Promise.all([ensureStyle("style-modules.css"), ensureStyle("modules-hub.css"), ensureStyle("windows-system.css"), ensureScript("windows-system.js")]);
        withPanelsMounted(["viewWindowsSystemPanel"], () => {
            windowsSystem = typeof createWindowsSystem === "function"
                ? createWindowsSystem(invoke, { confirmAction: confirmDashboardAction })
                : { show: () => {}, leave: () => {} };
        });
        return windowsSystem;
    });

    const SB_COLLAPSE_KEY = "cw.sidebar.collapsed.v1";
    const SB_PINNED_KEY = "cw.sidebar.pinned.v1";
    const SB_FOLDED_KEY = "cw.sidebar.folded.v1";
    const SB_LAYOUT_KEY = "cw.sidebar.layout.v1";
    const SB_SORT_KEY = "cw.sidebar.sort.v1";
    const SB_USAGE_KEY = "cw.sidebar.usage.v1";
    const SB_SORT_MODES = ["categories", "alpha", "most_used"];
    const sidebarEl = byId("cwSidebar");
    const sidebarToggleBtn = byId("btnSidebarToggle");
    const sidebarSortSelect = byId("cwSidebarSortMode");
    let sidebarSortMode = (() => {
        try {
            const raw = localStorage.getItem(SB_SORT_KEY);
            const saved = raw === "cat_alpha" ? "categories" : raw;
            return SB_SORT_MODES.includes(saved) ? saved : "categories";
        } catch {
            return "categories";
        }
    })();
    const sidebarUsage = (() => {
        try {
            const parsed = JSON.parse(localStorage.getItem(SB_USAGE_KEY) || "{}");
            return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
        } catch {
            return {};
        }
    })();
    const sidebarSortEntries = [];
    if (sidebarEl) {
        let origIdx = 0;
        for (const grp of sidebarEl.querySelectorAll('.cw-sb-group[data-sb-group]:not([data-sb-group="overview"])')) {
            const groupKey = grp.dataset.sbGroup;
            const itemsEl = grp.querySelector(".cw-sb-items");
            if (!itemsEl) continue;
            for (const btn of itemsEl.querySelectorAll(".cw-sb-item")) {
                const label = (btn.querySelector(".cw-sb-lbl")?.textContent || btn.textContent || "").trim();
                const usageKey = btn.id || label;
                sidebarSortEntries.push({ btn, groupEl: grp, groupKey, itemsEl, origIdx: origIdx++, usageKey, label });
            }
        }
    }
    let sidebarLayout = (() => {
        try {
            const parsed = JSON.parse(localStorage.getItem(SB_LAYOUT_KEY) || "{}");
            return {
                density: ["compact", "normal", "roomy"].includes(parsed?.density) ? parsed.density : "normal",
                width: ["narrow", "standard", "wide"].includes(parsed?.width) ? parsed.width : "standard",
            };
        } catch {
            return { density: "normal", width: "standard" };
        }
    })();
    function applySidebarLayout(next, persist = true) {
        sidebarLayout = {
            density: ["compact", "normal", "roomy"].includes(next?.density) ? next.density : "normal",
            width: ["narrow", "standard", "wide"].includes(next?.width) ? next.width : "standard",
        };
        if (sidebarEl) {
            sidebarEl.dataset.sbDensity = sidebarLayout.density;
            sidebarEl.dataset.sbWidth = sidebarLayout.width;
        }
        if (persist) {
            try { localStorage.setItem(SB_LAYOUT_KEY, JSON.stringify(sidebarLayout)); } catch { /* ignore */ }
        }
    }
    applySidebarLayout(sidebarLayout, false);
    if (sidebarEl) {
        bindContextMenu(sidebarEl, "Sidebar layout", () => {
            const collapsed = sidebarEl.classList.contains("is-collapsed");
            return [
                {
                    id: "sb-toggle-collapse",
                    name: collapsed ? "Expand sidebar" : "Collapse sidebar",
                    run: () => setSidebarCollapsed(!collapsed, true),
                },
                { separator: true },
                ...[
                    ["compact", "Density: Compact"],
                    ["normal", "Density: Normal"],
                    ["roomy", "Density: Roomy"],
                ].map(([d, label]) => ({
                    id: `sb-density-${d}`,
                    name: `${sidebarLayout.density === d ? "✓ " : "  "}${label}`,
                    run: () => applySidebarLayout({ ...sidebarLayout, density: d }, true),
                })),
                { separator: true },
                ...[
                    ["narrow", "Width: Narrow (176px)"],
                    ["standard", "Width: Standard (214px)"],
                    ["wide", "Width: Wide (264px)"],
                ].map(([w, label]) => ({
                    id: `sb-width-${w}`,
                    name: `${sidebarLayout.width === w ? "✓ " : "  "}${label}`,
                    run: () => applySidebarLayout({ ...sidebarLayout, width: w }, true),
                })),
                { separator: true },
                {
                    id: "sb-reset-layout",
                    name: "Reset sidebar layout",
                    run: () => {
                        setSidebarCollapsed(false, true);
                        applySidebarLayout({ density: "normal", width: "standard" }, true);
                        applySidebarSortMode("categories", true);
                    },
                },
            ];
        });
    }
    let pinnedViews = (() => {
        try { const a = JSON.parse(localStorage.getItem(SB_PINNED_KEY) || "[]"); return Array.isArray(a) ? a : []; }
        catch { return []; }
    })();
    const foldedGroups = new Set((() => {
        try { return JSON.parse(localStorage.getItem(SB_FOLDED_KEY) || "[]"); }
        catch { return []; }
    })());

    function setSidebarCollapsed(collapsed, persist = true) {
        if (!sidebarEl) return;
        sidebarEl.classList.toggle("is-collapsed", collapsed);
        sidebarToggleBtn?.setAttribute("aria-expanded", String(!collapsed));
        if (persist) {
            try { localStorage.setItem(SB_COLLAPSE_KEY, collapsed ? "1" : "0"); } catch { /* ignore */ }
        }
    }
    if (sidebarEl) {
        if (panels.kind) {
            sidebarEl.hidden = true;
            if (sidebarToggleBtn) sidebarToggleBtn.hidden = true;
        } else {
            const savedCol = (() => { try { return localStorage.getItem(SB_COLLAPSE_KEY); } catch { return null; } })();
            setSidebarCollapsed(savedCol === "1" || (savedCol == null && window.innerWidth < 920), false);
        }
    }
    sidebarToggleBtn?.addEventListener("click", () => {
        if (!sidebarEl) return;
        setSidebarCollapsed(!sidebarEl.classList.contains("is-collapsed"), true);
    });

    function syncSidebarGroupVisibility() {
        if (!sidebarEl) return;
        const sortMode = sidebarEl.dataset.sbSort || "categories";
        const isFlat = sortMode === "alpha" || sortMode === "most_used";
        for (const grp of sidebarEl.querySelectorAll(".cw-sb-group[data-sb-group]")) {
            if (grp.dataset.sbGroup === "overview") {
                const items = [...grp.querySelectorAll(".cw-sb-item")];
                if (items.length) grp.hidden = !items.some((b) => !b.hidden);
                continue;
            }
            if (isFlat) {
                grp.hidden = true;
                continue;
            }
            const items = [...grp.querySelectorAll(".cw-sb-item")];
            if (!items.length) continue;
            grp.hidden = !items.some((b) => !b.hidden);
        }
        const flatWrap = byId("cwSidebarFlatWrap");
        if (flatWrap) {
            const flatItems = [...flatWrap.querySelectorAll(".cw-sb-item")];
            flatWrap.hidden = !isFlat || !flatItems.some((b) => !b.hidden);
        }
        renderPinnedSidebar();
    }

    function applySidebarSortMode(mode, persist = true) {
        const normalized = mode === "cat_alpha" ? "categories" : mode;
        const nextMode = SB_SORT_MODES.includes(normalized) ? normalized : "categories";
        sidebarSortMode = nextMode;
        if (sidebarEl) sidebarEl.dataset.sbSort = nextMode;
        if (sidebarSortSelect) sidebarSortSelect.value = nextMode;
        const flatList = byId("cwSidebarFlatList");
        if (nextMode === "categories") {
            const byGroup = new Map();
            for (const entry of sidebarSortEntries) {
                if (!byGroup.has(entry.groupKey)) byGroup.set(entry.groupKey, []);
                byGroup.get(entry.groupKey).push(entry);
            }
            for (const entries of byGroup.values()) {
                entries.sort((a, b) => a.label.localeCompare(b.label, undefined, { sensitivity: "base" }));
                const target = entries[0]?.itemsEl;
                if (target) {
                    for (const entry of entries) target.appendChild(entry.btn);
                }
            }
        } else if (flatList) {
            const flatHdrSpan = byId("cwSidebarFlatHdr")?.querySelector("span");
            if (flatHdrSpan) {
                flatHdrSpan.textContent = nextMode === "most_used" ? "MOST USED" : "ALL SECTIONS (A–Z)";
            }
            const sorted = [...sidebarSortEntries].sort((a, b) => {
                if (nextMode === "most_used") {
                    const diff = (Number(sidebarUsage[b.usageKey]) || 0) - (Number(sidebarUsage[a.usageKey]) || 0);
                    if (diff !== 0) return diff;
                }
                return a.label.localeCompare(b.label, undefined, { sensitivity: "base" });
            });
            for (const entry of sorted) flatList.appendChild(entry.btn);
        }
        syncSidebarGroupVisibility();
        if (persist) {
            try { localStorage.setItem(SB_SORT_KEY, nextMode); } catch { /* ignore */ }
        }
    }

    function recordSidebarUsage(btnId) {
        const entry = sidebarSortEntries.find((e) => e.btn.id === btnId);
        if (!entry) return;
        sidebarUsage[entry.usageKey] = (Number(sidebarUsage[entry.usageKey]) || 0) + 1;
        try { localStorage.setItem(SB_USAGE_KEY, JSON.stringify(sidebarUsage)); } catch { /* ignore */ }
        if (sidebarSortMode === "most_used") {
            applySidebarSortMode("most_used", false);
        }
    }

    sidebarSortSelect?.addEventListener("change", (ev) => {
        applySidebarSortMode(ev.target.value, true);
    });

    function renderPinnedSidebar() {
        const wrap = byId("cwSidebarPinnedWrap");
        const list = byId("cwSidebarPinnedList");
        if (!wrap || !list) return;
        const valid = pinnedViews.filter((v) => {
            const entry = views.find(([name]) => name === v);
            return entry && (!entry[3] || !hiddenModules.includes(entry[3]));
        });
        wrap.hidden = !valid.length;
        list.replaceChildren(...valid.map((v, idx) => {
            const srcBtn = byId(views.find(([name]) => name === v)?.[1]);
            const ico = srcBtn?.querySelector(".cw-sb-ico")?.textContent || "⭐";
            const lbl = srcBtn?.querySelector(".cw-sb-lbl")?.textContent || v;
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "cw-sb-item" + (currentView === v ? " active" : "");
            btn.title = `${lbl} (Ctrl+${idx + 1})`;
            btn.append(element("span", "cw-sb-ico", ico), element("span", "cw-sb-lbl", lbl));
            btn.addEventListener("click", () => void selectView(v));
            bindContextMenu(btn, `${lbl} favorite`, () => [
                { id: "open", name: "📂 Open", run: () => selectView(v) },
                { id: "unpin", name: "✕ Unpin from Favorites", tone: "danger", run: () => togglePinnedView(v) }
            ]);
            return btn;
        }));
    }

    function togglePinnedView(view) {
        if (pinnedViews.includes(view)) pinnedViews = pinnedViews.filter((v) => v !== view);
        else pinnedViews = [...pinnedViews.slice(0, 8), view];
        try { localStorage.setItem(SB_PINNED_KEY, JSON.stringify(pinnedViews)); } catch { /* ignore */ }
        renderPinnedSidebar();
    }

    for (const grp of document.querySelectorAll("#cwSidebar .cw-sb-group[data-sb-group]")) {
        const key = grp.dataset.sbGroup;
        const hdr = grp.querySelector(".cw-sb-group-hdr");
        if (!hdr) continue;
        if (foldedGroups.has(key)) {
            grp.classList.add("is-folded");
            hdr.setAttribute("aria-expanded", "false");
        }
        hdr.addEventListener("click", () => {
            const folded = grp.classList.toggle("is-folded");
            hdr.setAttribute("aria-expanded", String(!folded));
            if (folded) foldedGroups.add(key);
            else foldedGroups.delete(key);
            try { localStorage.setItem(SB_FOLDED_KEY, JSON.stringify([...foldedGroups])); } catch { /* ignore */ }
        });
    }
    for (const subBtn of document.querySelectorAll("#cwSidebar [data-net-sub]")) {
        subBtn.addEventListener("click", () => void selectView("network", subBtn.dataset.netSub));
    }
    renderPinnedSidebar();
    applySidebarSortMode(sidebarSortMode, false);

    async function navigateViewHistory(delta) {
        if (panels.kind || document.querySelector("dialog[open]")) return false;
        const nextIdx = viewHistoryIndex + delta;
        if (nextIdx < 0 || nextIdx >= viewHistory.length) return false;
        const target = viewHistory[nextIdx];
        if (!target) return false;
        viewHistoryIndex = nextIdx;
        navigatingHistory = true;
        try {
            await selectView(target.name, target.subview, false, target.quickRun);
        } finally {
            navigatingHistory = false;
            syncHistoryButtons();
        }
        return true;
    }

    // Browser-style Mouse4/Mouse5 (Back/Forward) and Alt+Arrow / media key navigation
    window.addEventListener("mousedown", (ev) => {
        if (ev.button !== 3 && ev.button !== 4) return;
        if (currentView === "gamepad" && ev.target?.closest?.("#il-mouse-svg-host, #il-mouse-trail, #il-mouse-pane")) return;
        ev.preventDefault();
    }, true);

    window.addEventListener("mouseup", (ev) => {
        if (ev.button !== 3 && ev.button !== 4) return;
        if (currentView === "gamepad" && ev.target?.closest?.("#il-mouse-svg-host, #il-mouse-trail, #il-mouse-pane")) return;
        ev.preventDefault();
        ev.stopPropagation();
        void navigateViewHistory(ev.button === 3 ? -1 : 1);
    }, true);

    window.addEventListener("auxclick", (ev) => {
        if (ev.button === 3 || ev.button === 4) {
            if (currentView === "gamepad" && ev.target?.closest?.("#il-mouse-svg-host, #il-mouse-trail, #il-mouse-pane")) return;
            ev.preventDefault();
        }
    }, true);

    window.addEventListener("keydown", (ev) => {
        if (window.cwIsKeyboardTestLocked?.()) return;
        if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && ev.key.toLowerCase() === "b") {
            if (ev.target?.closest?.("input, textarea, select, [contenteditable='true']")) return;
            ev.preventDefault();
            sidebarToggleBtn?.click();
            return;
        }
        if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && /^[1-9]$/.test(ev.key)) {
            if (ev.target?.closest?.("input, textarea, select, [contenteditable='true']")) return;
            const target = pinnedViews[Number(ev.key) - 1];
            if (target) {
                ev.preventDefault();
                void selectView(target);
                return;
            }
        }
        if (!ev.ctrlKey && !ev.metaKey && !ev.altKey && ev.key === "/") {
            if (ev.target?.closest?.("input, textarea, select, [contenteditable='true']") || document.querySelector("dialog[open]")) return;
            const visibleSearch = [...document.querySelectorAll('#cwMainStage input[type="search"], #cwMainStage .tab-search-input')]
                .find((el) => !el.disabled && el.offsetParent !== null);
            if (visibleSearch) {
                ev.preventDefault();
                visibleSearch.focus();
                visibleSearch.select?.();
                return;
            }
        }
        if (ev.key === "BrowserBack" || (ev.altKey && !ev.ctrlKey && !ev.shiftKey && ev.key === "ArrowLeft")) {
            if (ev.key !== "BrowserBack" && ev.target?.closest?.("input, textarea, select, [contenteditable='true']")) return;
            ev.preventDefault();
            void navigateViewHistory(-1);
        } else if (ev.key === "BrowserForward" || (ev.altKey && !ev.ctrlKey && !ev.shiftKey && ev.key === "ArrowRight")) {
            if (ev.key !== "BrowserForward" && ev.target?.closest?.("input, textarea, select, [contenteditable='true']")) return;
            ev.preventDefault();
            void navigateViewHistory(1);
        }
    }, true);

    function refreshTabView(name) {
        if (name === "dashboard") {
            byId("refresh")?.click();
            return;
        }
        const entry = views.find(([v]) => v === name);
        const panel = entry ? byId(entry[2]) : null;
        if (panel && !panel.hidden) {
            const refreshBtn = panel.querySelector(
                'button[id*="refresh"], button[id*="rescan"], button[id*="scan"]:not([id*="hw"])'
            );
            if (refreshBtn && !refreshBtn.disabled) {
                refreshBtn.click();
                return;
            }
        }
        void selectView(name, undefined, true);
    }

    const adaptiveLastW = new WeakMap();
    const adaptiveRows = new Set();
    let adaptiveRaf = 0;
    function fitAdaptiveRow(row, force = false) {
        const width = Math.round(row.clientWidth);
        if (width <= 0 || row.offsetParent === null) return;
        if (!force && adaptiveLastW.get(row) === width) return;
        adaptiveLastW.set(row, width);
        const targets = [...row.querySelectorAll("[data-abbr]")];
        if (!targets.length) return;
        const tiersList = targets.map((el) => ({
            el,
            tiers: (el.dataset.abbr || "").split("|").map((s) => s.trim()).filter(Boolean)
        }));
        const maxTier = Math.max(0, ...tiersList.map((t) => t.tiers.length - 1));
        const applyTier = (tier) => {
            for (const { el, tiers } of tiersList) {
                if (!tiers.length) continue;
                const idx = Math.min(tier, tiers.length - 1);
                const nextText = tiers[idx];
                if (el.textContent !== nextText) el.textContent = nextText;
                const tipHost = el.closest("button, h2") || el;
                if (!tipHost.dataset.origTitle && tipHost.title) tipHost.dataset.origTitle = tipHost.title;
                if (idx > 0) tipHost.title = tipHost.dataset.origTitle || tiers[0];
                else if (tipHost.dataset.origTitle) tipHost.title = tipHost.dataset.origTitle;
                else if (tipHost === el) tipHost.removeAttribute("title");
            }
        };
        row.classList.remove("is-abbr-wrap");
        row.classList.add("is-measuring-abbr");
        let fits = false;
        for (let t = 0; t <= maxTier; t++) {
            applyTier(t);
            if (row.scrollWidth <= row.clientWidth + 1) {
                fits = true;
                break;
            }
        }
        row.classList.remove("is-measuring-abbr");
        row.classList.toggle("is-abbr-wrap", !fits);
    }
    function syncAdaptiveLabels(force = false) {
        if (adaptiveRaf) cancelAnimationFrame(adaptiveRaf);
        adaptiveRaf = requestAnimationFrame(() => {
            adaptiveRaf = 0;
            for (const row of adaptiveRows) fitAdaptiveRow(row, force);
        });
    }
    const adaptivePending = new Set();
    let adaptiveObsRaf = 0;
    const adaptiveObserver = typeof ResizeObserver !== "undefined"
        ? new ResizeObserver((entries) => {
            for (const entry of entries) adaptivePending.add(entry.target);
            if (!adaptiveObsRaf) {
                adaptiveObsRaf = requestAnimationFrame(() => {
                    adaptiveObsRaf = 0;
                    for (const row of adaptivePending) fitAdaptiveRow(row, false);
                    adaptivePending.clear();
                });
            }
        })
        : null;
    function registerAdaptiveScope(root = document) {
        for (const row of root.querySelectorAll(".console-header-row, .card-header-bar, .mod-head, .panel-actions")) {
            if (adaptiveRows.has(row) || !row.querySelector("[data-abbr]")) continue;
            adaptiveRows.add(row);
            adaptiveObserver?.observe(row);
        }
    }
    function initAdaptiveLabels() {
        registerAdaptiveScope(document);
        window.addEventListener("resize", () => syncAdaptiveLabels(false));
        syncAdaptiveLabels(true);
    }

    const SUBSEC_KEY = "cw-collapsed-subsections-v1";
    let collapsedSubsecs = new Set();
    try {
        const saved = JSON.parse(localStorage.getItem(SUBSEC_KEY) || "[]");
        if (Array.isArray(saved)) collapsedSubsecs = new Set(saved);
    } catch {}
    const persistSubsecs = () => {
        try { localStorage.setItem(SUBSEC_KEY, JSON.stringify([...collapsedSubsecs])); } catch {}
    };
    function initCollapsibleSubsections(root = document) {
        for (const hdr of root.querySelectorAll(".net-subsection-header[data-subsec]")) {
            if (hdr.dataset.subsecBound === "1") continue;
            const id = hdr.dataset.subsec;
            if (!id) continue;
            const bodies = [...root.querySelectorAll(`[data-subsec-body="${CSS.escape(id)}"]`)];
            if (!bodies.length) continue;
            hdr.dataset.subsecBound = "1";
            hdr.setAttribute("role", "button");
            hdr.tabIndex = 0;
            const applyState = (isCollapsed) => {
                hdr.classList.toggle("is-collapsed", isCollapsed);
                hdr.setAttribute("aria-expanded", String(!isCollapsed));
                for (const body of bodies) body.classList.toggle("subsec-collapsed", isCollapsed);
            };
            applyState(collapsedSubsecs.has(id));
            const toggleSubsec = () => {
                const next = !hdr.classList.contains("is-collapsed");
                if (next) collapsedSubsecs.add(id);
                else collapsedSubsecs.delete(id);
                applyState(next);
                persistSubsecs();
                if (!next) syncAdaptiveLabels(true);
            };
            hdr.addEventListener("click", toggleSubsec);
            hdr.addEventListener("keydown", (ev) => {
                if (ev.key === "Enter" || ev.key === " ") {
                    ev.preventDefault();
                    toggleSubsec();
                }
            });
        }
    }
    onPanelMounted = (node) => {
        registerAdaptiveScope(node);
        initCollapsibleSubsections(node);
    };
    initAdaptiveLabels();
    initCollapsibleSubsections(document);

    window.cwApp = {
        selectView,
        popoutTab,
        syncAdaptiveLabels,
        scheduleHeaderFit: (force = true) => scheduleHeaderFit(force),
        getCurrentView: () => currentView,
        isPopout: () => Boolean(panels.kind),
        refreshCurrentTab: () => refreshTabView(currentView),
        openCommandPalette: () => byId("cmd-palette-toggle")?.click(),
        hideModuleSection,
        openModuleHub,
        openSlowdownCheck: (recheck = false) => openSlowdownCheck(recheck),
        applyLayoutPreset: (name) => Boolean(document.querySelector(`[data-layout-preset="${String(name || "").toLowerCase()}"]`)?.click(), document.querySelector(`[data-layout-preset="${String(name || "").toLowerCase()}"]`)),
        showToast,
        openSetupWizard: () => preferences.openSetupWizard(0),
        inspectPid: async (pid) => {
            if (hiddenModules.includes("tasksports")) return;
            await selectView("tasks", { pid });
        },
        openTaskSockets: async () => {
            if (hiddenModules.includes("tasksports")) return;
            await selectView("tasks", { pane: "socket" });
        },
        syncRgbAccent: async (hex) => {
            if (hiddenModules.includes("rgbstudio")) return false;
            const rs = await ensureRgbStudio();
            if (rs?.syncThemeAccent) {
                const ok = await rs.syncThemeAccent(hex);
                showToast(ok ? `RGB synced to ${hex}` : "RGB accent sync failed", ok ? "ok" : "crit");
                return ok;
            }
            return false;
        }
    };

    async function hideModuleSection(modId, label) {
        if (!modId || hiddenModules.includes(modId)) return;
        const nextDisabled = [...new Set([...hiddenModules, modId])];
        await preferences.setDisabledModules(nextDisabled);
        const activeEntry = views.find(([v]) => v === currentView);
        if (activeEntry && activeEntry[3] === modId) {
            await selectView("dashboard");
        }
        showToast(`Hidden "${label}" — restore anytime in 🧩 Modules.`, "info", 4200);
    }

    const boundTabButtons = new Set();
    for (const [view, button, , module] of views) {
        const tab = byId(button);
        if (!tab || boundTabButtons.has(button)) continue;
        boundTabButtons.add(button);
        tab.addEventListener("click", () => void selectView(view));
        bindContextMenu(tab, viewLabel(view) + " actions", () => {
            const streamerOn = document.documentElement.dataset.streamerMode === "on";
            if (!module) {
                const items = [];
                if (currentView !== "dashboard") {
                    items.push({ id: "open-tab", name: "🏠 Open Dashboard", run: () => selectView("dashboard") });
                }
                items.push(
                    { id: "refresh", name: "↻ Refresh Telemetry", run: () => byId("refresh")?.click() },
                    { id: "edit-layout", name: "✏️ Edit Dashboard Layout", run: () => byId("layout-toggle")?.click() },
                    { id: "theme-studio", name: "🎨 Theme & Appearance", run: () => byId("appearance-toggle")?.click() },
                    { id: "streamer-toggle", name: streamerOn ? "🎥 Streamer Mode: Turn Off" : "🎥 Streamer Mode: Turn On", run: () => byId("btnStreamerMode")?.click() },
                    { id: "hud-toggle", name: "🖥️ Toggle Micro-HUD", run: () => byId("btnHeaderHud")?.click() }
                );
                if (hiddenModules.length > 0) {
                    items.push(
                        { separator: true },
                        {
                            id: "restore-hidden",
                            name: `👁️ Restore Hidden Sections (${hiddenModules.length})…`,
                            run: openModuleHub
                        }
                    );
                }
                return items;
            }
            const popped = panels.targets.has("tab-" + view);
            const lbl = viewLabel(view);
            const items = [];
            if (popped) {
                items.push(
                    { id: "focus-tab", name: "🪟 Focus Pop-Out Window", run: () => popoutTab(view, undefined, true) },
                    {
                        id: "return-tab",
                        name: "↩ Return Tab to Main Window",
                        run: async () => {
                            await panels.close("tab-" + view).catch(() => {});
                            await selectView(view, undefined, true);
                        }
                    }
                );
            } else {
                if (currentView !== view) {
                    items.push({ id: "open-tab", name: "📂 Open in Main Window", run: () => selectView(view) });
                }
                items.push({ id: "popout-tab", name: "↗ Pop Out into Window", run: () => popoutTab(view) });
            }
            if (currentView === view) {
                items.push({ id: "refresh-tab", name: "↻ Refresh Tab", run: () => refreshTabView(view) });
                items.push({ id: "go-dashboard", name: "🏠 Back to Dashboard", run: () => selectView("dashboard") });
            }
            items.push(
                { id: "pin-fav", name: pinnedViews.includes(view) ? "✕ Unpin from Favorites" : "📌 Pin to Favorites", run: () => togglePinnedView(view) },
                { id: "hide-section", name: `🙈 Hide "${lbl}"`, run: () => void hideModuleSection(module, lbl) },
                { separator: true }
            );
            if (hiddenModules.length > 0) {
                items.push({
                    id: "restore-hidden",
                    name: `👁️ Restore Hidden Sections (${hiddenModules.length})…`,
                    run: openModuleHub
                });
            }
            items.push({
                id: "manage-modules",
                name: "🧩 Manage Modules…",
                run: openModuleHub
            });
            return items;
        });
    }
    for (const [triggerId, menuId] of dropdownPairs.slice(0, 4)) {
        const trigger = byId(triggerId);
        if (!trigger) continue;
        bindContextMenu(trigger, trigger.textContent.trim() + " actions", () => {
            const activeInGroup = views.find(([v, , , , parent]) => parent === triggerId && v === currentView);
            const items = [
                { id: "open-menu", name: "▾ Open Category Menu", run: () => trigger.click() }
            ];
            if (activeInGroup) {
                const v = activeInGroup[0];
                const lbl = viewLabel(v);
                items.push(
                    { id: "popout-tab", name: `↗ Pop Out ${lbl}`, run: () => popoutTab(v) },
                    { id: "refresh-tab", name: `↻ Refresh ${lbl}`, run: () => refreshTabView(v) },
                    { id: "go-dashboard", name: "🏠 Back to Dashboard", run: () => selectView("dashboard") }
                );
            }
            items.push(
                { id: "pin-fav", name: pinnedViews.includes(view) ? "✕ Unpin from Favorites" : "📌 Pin to Favorites", run: () => togglePinnedView(view) },
                { kind: "separator" },
                {
                    id: "manage-modules",
                    name: "⚙️ Manage Modules in Settings…",
                    run: () => {
                        byId("preferences-toggle")?.click();
                        setTimeout(() => document.querySelector('[data-settings-tab="modules"]')?.click(), 30);
                    }
                }
            );
            return items;
        });
    }
    byId("btnHeaderAlertsBell")?.addEventListener("click", () => void selectView("alerts"));
    byId("lblLastCrash").addEventListener("click", () => { if (latestCrash) void selectView("diagx", latestCrash.key); });
    openStorageMap = (mount) => selectView("diskmap", mount);

    // Quick Health 1-click drill-downs + Needs Attention Quick Checks + On-Demand Slowdown Check modal
    window.addEventListener("cw-layout-changed", () => renderAttentionBar(null));
    const slowdownModal = byId("cwSlowdownModal");
    let slowdownBaseline = null;
    let lastSlowdownReport = null;
    let slowdownBusy = false;
    function formatSlowdownBrief(rep) {
        const lines = [
            `# RustCoreWatch Slowdown Check — Score ${rep.score}/100 (${rep.verdict})`,
            rep.summary,
            `Live: CPU ${rep.baseline.cpuPct.toFixed(0)}% · RAM ${rep.baseline.ramPct.toFixed(0)}% · Startup Enabled ${rep.baseline.startupEnabled} · Throttle ${rep.baseline.throttleState} · Plan ${rep.baseline.powerPlan}`,
            `24h Historian: ${rep.historianNote}`,
            ""
        ];
        if (rep.diffs?.length) {
            lines.push("## Before vs After");
            for (const d of rep.diffs) lines.push(`- ${d.label}: ${d.before} -> ${d.after} (${d.delta})`);
            lines.push("");
        }
        if (rep.findings?.length) {
            lines.push("## Findings");
            for (const f of rep.findings) lines.push(`- [${f.severity.toUpperCase()}] ${f.title}: ${f.detail}`);
        }
        const userMatch = (rep.startupEnabledNames || []).join(", ");
        if (userMatch) lines.push("", `Startup Enabled (${rep.baseline.startupEnabled}): ${userMatch}`);
        return lines.join("\n").replace(/\\Users\\[^\\\s]+/gi, "\\Users\\<USER>");
    }
    function renderSlowdownReport(rep) {
        lastSlowdownReport = rep;
        const scoreEl = byId("sd-score");
        const verdictEl = byId("sd-verdict-banner");
        const kpisEl = byId("sd-kpis");
        const diffsWrap = byId("sd-diffs-wrap");
        const diffsEl = byId("sd-diffs");
        const findingsEl = byId("sd-findings");
        const procsEl = byId("sd-processes");
        const histEl = byId("sd-historian");
        const startupEl = byId("sd-startup");
        if (scoreEl) {
            scoreEl.textContent = `Score: ${rep.score}/100`;
            scoreEl.className = "diag-pill " + (rep.severity === "crit" ? "diag-crit" : rep.severity === "warn" ? "diag-warn" : "diag-ok");
        }
        if (verdictEl) {
            verdictEl.textContent = rep.verdict;
            verdictEl.className = "slowdown-verdict is-" + (rep.severity || "ok");
        }
        show("sd-summary", rep.summary);
        if (kpisEl) {
            const b = rep.baseline || {};
            const kpis = [
                ["CPU Load", `${(b.cpuPct ?? 0).toFixed(0)}%`],
                ["RAM Usage", `${(b.ramPct ?? 0).toFixed(0)}%`],
                ["Commit", b.commitPct != null ? `${b.commitPct.toFixed(0)}%` : "—"],
                ["CPU Temp", b.cpuTempC != null ? formatTempDisplay(b.cpuTempC) : "—"],
                ["Startup Enabled", String(b.startupEnabled ?? 0)],
                ["Throttle", b.throttleState || "None"]
            ];
            kpisEl.replaceChildren(...kpis.map(([lbl, val]) => {
                const box = element("div", "slowdown-kpi");
                box.append(element("span", "", lbl), element("strong", "", val));
                return box;
            }));
        }
        if (diffsWrap && diffsEl) {
            const diffs = rep.diffs || [];
            diffsWrap.hidden = !diffs.length;
            diffsEl.replaceChildren(...diffs.map((d) => {
                const card = element("div", "slowdown-diff-card" + (d.improved ? " is-improved" : ""));
                card.append(
                    element("strong", "", `${d.label}: ${d.delta}`),
                    element("span", "dashboard-hint", `${d.before} → ${d.after}`)
                );
                return card;
            }));
        }
        if (findingsEl) {
            const list = rep.findings || [];
            findingsEl.replaceChildren(...(list.length ? list.map((f) => {
                const row = element("div", `slowdown-finding sev-${f.severity}`);
                const body = element("div", "");
                body.append(element("strong", "", `[${f.category}] ${f.title}`), element("p", "dashboard-hint", f.detail));
                const btn = actionButton(f.actionLabel || "Inspect →", () => {
                    if (slowdownModal?.open) slowdownModal.close();
                    if (f.drillView) void selectView(f.drillView, f.drillArg ?? undefined);
                });
                row.append(body, btn);
                return row;
            }) : [element("div", "dashboard-hint", "✅ No active CPU, memory, thermal, startup, storage, or network bottlenecks detected.")]));
        }
        if (procsEl) {
            const rows = [];
            for (const p of (rep.topCpu || []).slice(0, 3)) {
                rows.push({ left: `🔥 ${p.name} (PID ${p.pid})`, right: `${p.cpuPct.toFixed(1)}% CPU · ${p.ramMb} MiB` });
            }
            for (const p of (rep.topRam || []).slice(0, 3)) {
                if ((rep.topCpu || []).slice(0, 3).some((c) => c.pid === p.pid)) continue;
                rows.push({ left: `📟 ${p.name} (PID ${p.pid})`, right: `${p.ramMb} MiB RAM` });
            }
            procsEl.replaceChildren(...(rows.length ? rows.map((r) => {
                const div = element("div", "slowdown-mini-row");
                div.append(element("span", "", r.left), element("strong", "", r.right));
                return div;
            }) : [element("div", "dashboard-hint", "No high resource consumers sampled.")]));
        }
        if (histEl) histEl.textContent = rep.historianNote || "Collecting 24h baseline…";
        if (startupEl) {
            const names = rep.startupEnabledNames || [];
            startupEl.replaceChildren(...(names.length ? names.slice(0, 6).map((n) => {
                const div = element("div", "slowdown-mini-row");
                div.append(element("span", "", n), element("span", "dashboard-hint", "Enabled"));
                return div;
            }) : [element("div", "dashboard-hint", "No enabled startup entries found.")]));
        }
    }
    async function openSlowdownCheck(recheck = false) {
        if (!slowdownModal || slowdownBusy) return;
        slowdownBusy = true;
        if (!recheck) slowdownBaseline = null;
        if (!slowdownModal.open) slowdownModal.showModal();
        const verdictEl = byId("sd-verdict-banner");
        const recheckBtn = byId("sd-recheck-btn");
        if (verdictEl) verdictEl.textContent = recheck ? "Re-measuring to compute Before vs After diff…" : "Sampling live CPU, RAM, startup & throttling…";
        if (recheckBtn) recheckBtn.disabled = true;
        try {
            const report = await invoke("slowdown_check", { baseline: recheck ? slowdownBaseline : null });
            if (!recheck || !slowdownBaseline) slowdownBaseline = report.baseline;
            renderSlowdownReport(report);
        } catch (err) {
            if (verdictEl) verdictEl.textContent = `Slowdown check failed: ${err}`;
        } finally {
            slowdownBusy = false;
            if (recheckBtn) recheckBtn.disabled = false;
        }
    }
    byId("sd-close-x")?.addEventListener("click", () => slowdownModal?.close());
    byId("sd-close-btn")?.addEventListener("click", () => slowdownModal?.close());
    byId("sd-recheck-btn")?.addEventListener("click", () => void openSlowdownCheck(true));
    byId("sd-copy-btn")?.addEventListener("click", async () => {
        if (!lastSlowdownReport) return;
        try {
            await navigator.clipboard.writeText(formatSlowdownBrief(lastSlowdownReport));
            showToast("Copied redacted Slowdown Check brief", "ok", 2200);
        } catch (err) {
            showToast(String(err), "warn");
        }
    });
    byId("sd-net-btn")?.addEventListener("click", () => {
        if (slowdownModal?.open) slowdownModal.close();
        if (!hiddenModules.includes("netmanager")) void selectView("network", "diagnostics").then(() => byId("btnNetOrderedCheck")?.click());
    });
    byId("sd-disk-btn")?.addEventListener("click", () => {
        if (slowdownModal?.open) slowdownModal.close();
        if (!hiddenModules.includes("diskmap")) void selectView("diskmap");
    });
    byId("btnAttSlowdownCheck")?.addEventListener("click", () => void openSlowdownCheck(false));
    byId("btnAttNetCheck")?.addEventListener("click", () => {
        if (!hiddenModules.includes("netmanager")) void selectView("network", "diagnostics").then(() => byId("btnNetOrderedCheck")?.click());
    });
    byId("btnAttDiskCheck")?.addEventListener("click", () => {
        if (!hiddenModules.includes("diskmap")) void selectView("diskmap");
    });
    const configDoctorModal = byId("cwConfigDoctorModal");
    let configDoctorBusy = false;
    function renderConfigDoctor(rep) {
        const badge = byId("cd-badge");
        const box = byId("cd-findings");
        if (badge) {
            badge.textContent = rep.issueCount > 0 ? `${rep.issueCount} Issue${rep.issueCount === 1 ? "" : "s"}` : "Clean";
            badge.className = "diag-pill " + (rep.issueCount > 0 ? "diag-warn" : "diag-ok");
        }
        show("cd-summary", rep.summary);
        if (box) {
            const list = rep.findings || [];
            box.replaceChildren(...(list.length ? list.map((f) => {
                const row = element("div", `slowdown-finding sev-${f.status}`);
                const body = element("div", "");
                const meta = `Current: ${f.current} · Expected: ${f.expected}`;
                body.append(
                    element("strong", "", `[${f.category.toUpperCase()}] ${f.title}`),
                    element("p", "dashboard-hint", meta),
                    element("p", "dashboard-hint", `${f.detail}${f.status === "ok" ? "" : " " + f.recommendation}`)
                );
                const pill = element("span", `diag-pill ${f.status === "ok" ? "diag-ok" : f.status === "warn" ? "diag-warn" : "diag-neutral"}`,
                    f.status === "ok" ? "OK" : f.status === "warn" ? "Check" : "Info");
                row.append(body, pill);
                return row;
            }) : [element("div", "dashboard-hint", "No checks returned.")]));
        }
    }
    async function openConfigDoctor() {
        if (!configDoctorModal || configDoctorBusy) return;
        configDoctorBusy = true;
        if (!configDoctorModal.open) configDoctorModal.showModal();
        const badge = byId("cd-badge");
        const rescanBtn = byId("cd-rescan-btn");
        if (badge) { badge.textContent = "Scanning…"; badge.className = "diag-pill diag-neutral"; }
        show("cd-summary", "Inspecting SMBIOS memory, display modes, NVML PCIe/BAR1 & power policy…");
        if (rescanBtn) rescanBtn.disabled = true;
        try {
            const rep = await invoke("config_doctor_scan");
            renderConfigDoctor(rep);
        } catch (err) {
            show("cd-summary", `Config Doctor failed: ${err}`);
        } finally {
            configDoctorBusy = false;
            if (rescanBtn) rescanBtn.disabled = false;
        }
    }
    byId("btnAttConfigDoctor")?.addEventListener("click", () => void openConfigDoctor());
    async function copyRedactedDiagnosticSummary() {
        closeDropdowns();
        try {
            const text = await invoke("build_diagnostic_summary");
            await navigator.clipboard.writeText(text);
            showToast("Copied redacted diagnostic summary to clipboard", "ok", 2600);
        } catch (err) {
            showToast(`Could not copy diagnostic summary: ${err}`, "crit", 3200);
        }
    }
    byId("btnCopyDiagSummary")?.addEventListener("click", () => void copyRedactedDiagnosticSummary());
    byId("cd-rescan-btn")?.addEventListener("click", () => void openConfigDoctor());
    byId("cd-close-x")?.addEventListener("click", () => configDoctorModal?.close());
    byId("cd-close-btn")?.addEventListener("click", () => configDoctorModal?.close());
    configDoctorModal?.addEventListener("click", (ev) => {
        if (ev.target === configDoctorModal) configDoctorModal.close();
    });
    byId("tabViewHost")?.addEventListener("click", (ev) => {
        const btn = ev.target instanceof Element ? ev.target.closest("#tasks-slowdown-btn, #disk-map-slowdown-btn, #startup-slowdown-btn, #thermal-slowdown-btn") : null;
        if (btn) void openSlowdownCheck(false);
    });
    for (const [id, view, sub, title] of [
        ["lblCpuLoad", "tasks", undefined, "Click to inspect active CPU processes in Tasks & Ports"],
        ["lblRamUsage", "tasks", undefined, "Click to inspect memory consumers in Tasks & Ports"],
        ["lblGpuLoad", "thermal", undefined, "Click to open Thermal & Cooling Lab"],
        ["badgeThrottleState", "slowdown", undefined, "Click to run on-demand Slowdown Check"]
    ]) {
        const el = byId(id);
        if (!el) continue;
        el.classList.add("cw-metric-drillable");
        el.title = title;
        el.addEventListener("click", () => {
            if (view === "slowdown") void openSlowdownCheck(false);
            else if (!hiddenModules.includes(view === "tasks" ? "tasksports" : view)) void selectView(view, sub);
        });
    }

    // Supercharged Quick Command Palette (Ctrl+K)
    const cmdModal = byId("cwCommandPaletteModal");
    const cmdInput = byId("cmdkSearchInput");
    const cmdResults = byId("cmdkResults");
    const switchProfile = async (id, label) => {
        try {
            await invoke("profiles_action", { action: { kind: "activate", id } });
            showToast(`Profile switched → ${label}`, "ok");
            log(`System profile activated: ${label}`);
            void refreshHeaderModePill();
        } catch (err) {
            showToast(String(err), "crit");
        }
    };
    const cmdkViewCats = {
        dashboard: "Overview",
        network: "Network", wifianalyzer: "Network", homelab: "Network", sharing: "Network",
        diagx: "Diagnostics", tasks: "Diagnostics", alerts: "Diagnostics", snapshots: "Diagnostics", security: "Diagnostics",
        diskmap: "Storage", writewatch: "Storage", organizer: "Storage", backupsync: "Storage",
        creatorstudio: "Gaming", gameprofiles: "Gaming", gameblackbox: "Gaming", steamprofile: "Gaming", gamepad: "Gaming", rgbstudio: "Gaming",
        thermal: "System", apps: "System", startup: "System", devices: "System", gamingdevices: "System", battery: "System", phonelink: "System", profiles: "System", winsystem: "System",
        github: "Dev & Infra", jira: "Dev & Infra", wsl: "Dev & Infra", docker: "Dev & Infra", sshcerts: "Dev & Infra", plugins: "Dev & Infra"
    };
    const cmdkViewKeywords = {
        dashboard: "home overview metrics cpu gpu ram storage network",
        network: "adapters ip dns dhcp ipv4 ethernet",
        wifianalyzer: "wifi spectrum channel signal survey wlan",
        homelab: "proxmox truenas opnsense home assistant lan mesh fleet",
        sharing: "smb share folder permissions lan",
        diagx: "ultimadiagx event log bsod crash reliability",
        tasks: "processes services ports sockets pid kill",
        alerts: "watchdog rules threshold notifications",
        snapshots: "diff what changed restore point",
        security: "defender anticheat vanguard sfc dism repair posture",
        diskmap: "treemap cleaner cache partitioner space offenders",
        writewatch: "ssd wear tbw burn rate writes hot file",
        organizer: "duplicates sort files cleanup",
        backupsync: "robocopy mirror sync backup",
        creatorstudio: "obs audio guard mic usb key light deck cache premiere resolve",
        gameprofiles: "x3d ccd p-core e-core ecoqos routing",
        gameblackbox: "fps frametime stutter capture compare etw",
        steamprofile: "steam epic gog ea ubisoft roulette games library",
        gamepad: "controller keyboard mouse hid dpi polling latency",
        rgbstudio: "lighting led aura mystic icue nvapi smbus",
        thermal: "temps cooling fans aio pump curve rpm",
        apps: "installed winget choco scoop updates uninstall bundles",
        startup: "boot autostart run keys",
        devices: "drivers pnp hardware tree",
        gamingdevices: "bluetooth headset earbuds wireless audio",
        battery: "power wear laptop peripheral",
        phonelink: "android adb scrcpy sms rcs mirror clipboard",
        profiles: "modes normal work gaming streaming night scenes",
        winsystem: "tweaks privacy telemetry lockout pin classic menu explorer hags usb suspend",
        github: "git repo clone releases vscode",
        jira: "issues tickets sprint worklog",
        wsl: "linux distro vhdx wslconfig",
        docker: "containers compose stacks dev services",
        sshcerts: "ssh config terminal certificates tls",
        plugins: "extensions sdk rust powershell"
    };
    const commandCatalog = [
        ...views
            .filter(([view]) => view !== "updates" && view !== "appstore")
            .map(([view, btnId, , modId]) => {
                const btn = byId(btnId);
                const ico = btn?.querySelector(".cw-sb-ico")?.textContent?.trim() || "";
                const lbl = btn?.querySelector(".cw-sb-lbl")?.textContent?.trim() || viewLabel(view);
                return {
                    cat: cmdkViewCats[view] || "System",
                    label: ico ? `${ico} ${lbl}` : lbl,
                    desc: btn?.title || `Open ${lbl}`,
                    keywords: cmdkViewKeywords[view] || view,
                    hidden: () => modId && hiddenModules.includes(modId),
                    run: () => void selectView(view)
                };
            }),
        // Sub-view deep links (not top-level views)
        { cat: "Network", label: "🧪 Network Diagnostics", desc: "Ordered 4-stage check, Dropout Recorder, Ping & DNS", keywords: "ping trace dns dropout 4-stage", hidden: () => hiddenModules.includes("netmanager"), run: () => void selectView("network", "diagnostics") },
        { cat: "Network", label: "🌐 Network Routes & ARP", desc: "Wi-Fi interfaces, routing table & ARP neighbors", keywords: "route table arp gateway neighbor", hidden: () => hiddenModules.includes("netmanager"), run: () => void selectView("network", "wifiroutes") },
        { cat: "Network", label: "📊 Network Traffic & Firewall", desc: "Per-app active connections & firewall rules", keywords: "app traffic bandwidth firewall block", hidden: () => hiddenModules.includes("netmanager"), run: () => void selectView("network", "traffic") },
        { cat: "Network", label: "📝 Hosts File", desc: "Edit Windows hosts entries safely with backup", keywords: "hosts dns override", hidden: () => hiddenModules.includes("netmanager"), run: () => void selectView("network", "hosts") },
        { cat: "Diagnostics", label: "⚙️ Windows Services", desc: "Inspect & control Windows services", keywords: "tasks services start stop restart", hidden: () => hiddenModules.includes("tasksports"), run: () => void selectView("tasks", { pane: "service" }) },
        { cat: "Diagnostics", label: "🔌 Active Sockets & Ports", desc: "TCP/UDP listeners & connections", keywords: "tasks tcp udp ports sockets netstat", hidden: () => hiddenModules.includes("tasksports"), run: () => void selectView("tasks", { pane: "socket" }) },
        // Quick Checks & Actions
        { cat: "Diagnostics", label: "🐢 Why is my PC slow?", desc: "Slowdown check with live spikes, startup & throttling diff", keywords: "slowdown lag cpu ram throttling", run: () => void openSlowdownCheck(false) },
        { cat: "Diagnostics", label: "⚙️ Run Config Doctor", desc: "Check RAM XMP/EXPO, 60 Hz reset, ReBAR & PCIe width", keywords: "xmp expo 60hz rebar pcie power plan", run: () => void openConfigDoctor() },
        { cat: "Diagnostics", label: "📋 Copy Redacted Diagnostic Summary", desc: "Copy anonymized bug-report brief", keywords: "bug report redacted copy summary", run: () => void copyRedactedDiagnosticSummary() },
        { cat: "Diagnostics", label: "📑 Toggle Live System Console", desc: "Stream live Windows Event Logs, processes & services", keywords: "console logs live stream", run: () => { void selectView("dashboard").then(() => void setLiveSystemConsole(!liveConsoleActive, true)); } },
        { cat: "Diagnostics", label: "📋 Copy System Logs", desc: "Copy console output to clipboard", keywords: "logs copy clipboard", run: () => byId("copy-logs").click() },
        { cat: "Network", label: "🌐 Connection Health Check", desc: "Run ordered Adapter → Gateway → DNS → Internet check", keywords: "4-stage pipeline internet check", hidden: () => hiddenModules.includes("netmanager"), run: () => void selectView("network", "diagnostics").then(() => byId("btnNetOrderedCheck")?.click()) },
        { cat: "Network", label: "🧹 Flush Windows DNS Cache", desc: "Native DnsFlushResolverCache", keywords: "dns flush cache clear", run: () => void dashboardCommand("check_dns", { flush: true }, "Windows DNS cache flushed.") },
        { cat: "Network", label: "🌐 Test Network Mesh Speed", desc: "Cloudflare latency, jitter & speed test", keywords: "speed test cloudflare latency jitter", run: () => { void selectView("dashboard").then(() => byId("test-network").click()); } },
        { cat: "Dev & Infra", label: "🌐 Probe All Homelab Nodes", desc: "Check reachability across all configured hosts", keywords: "homelab proxmox opnsense truenas ping probe", hidden: () => hiddenModules.includes("homelab"), run: () => void selectView("homelab").then(() => byId("homelab-probe-all")?.click()) },
        { cat: "Storage", label: "💿 Disk Partitioner (Floating)", desc: "Inspect & manage partitions (pauses live telemetry)", keywords: "disk partition format resize", run: () => void diskPartitioner.open() },
        { cat: "System", label: "🔄 Scan All Updates (WinGet + PS)", desc: "Open App Center Updates and scan", keywords: "winget powershell updates upgrade", hidden: () => hiddenModules.includes("apps"), run: () => void selectView("updates") },
        { cat: "System", label: "🗺️ Motherboard Blueprint", desc: "Interactive PCB map of headers, AIO pump & sensors", keywords: "board map pcb diagram headers", hidden: () => hiddenModules.includes("boardmap"), run: () => void window.openBoardMap?.(false) },
        { cat: "System", label: "🩺 Run Fan & Pump Health Check", desc: "Verify PWM response & fan bearings", keywords: "thermal fan pump health rpm", hidden: () => hiddenModules.includes("thermal"), run: () => { void selectView("thermal").then(() => byId("thermal-run-check")?.click()); } },
        { cat: "System", label: "↩ Reset All Fans to Auto", desc: "Restore BIOS/firmware fan curves immediately", keywords: "thermal fan auto bios reset", hidden: () => hiddenModules.includes("thermal"), run: () => void invoke("thermal_action", { action: { kind: "reset_all_auto" } }).then(() => showToast("All fans restored to Auto", "ok")).catch((e) => showToast(String(e), "crit")) },
        { cat: "System", label: "↻ Refresh Telemetry Now", desc: "Force immediate sensor & metric poll", keywords: "refresh poll update metrics", run: () => byId("refresh").click() },
        // Gaming & RGB Quick Actions
        { cat: "Gaming", label: "📌 Save Last 90s Game Snapshot", desc: "Freeze rolling telemetry & rank stutter causes", shortcut: "Ctrl+Shift+F9", keywords: "capture blackbox stutter fps snapshot", hidden: () => hiddenModules.includes("gameblackbox"), run: () => void ensureGameBlackbox().then((bb) => bb?.stampHotkey?.()) },
        { cat: "Gaming", label: "⬛ RGB Stealth Blackout", desc: "Turn off all connected RGB LEDs", keywords: "rgb blackout off dark stealth", hidden: () => hiddenModules.includes("rgbstudio"), run: () => void ensureRgbStudio().then((rs) => rs.blackout()).then((ok) => showToast(ok ? "RGB Stealth Blackout active" : "RGB blackout failed", ok ? "info" : "crit")) },
        { cat: "Gaming", label: "🎨 Sync RGB to Theme Accent", desc: "Match RGB hardware to current UI accent", keywords: "rgb theme accent color sync", hidden: () => hiddenModules.includes("rgbstudio"), run: () => void window.cwApp.syncRgbAccent(getComputedStyle(document.documentElement).getPropertyValue("--cw-accent").trim() || "#3182ce") },
        { cat: "Gaming", label: "💙 RGB Preset: CoreWatch Cyber", desc: "Apply CoreWatch Cyber dual pulse", keywords: "rgb preset cyber blue", hidden: () => hiddenModules.includes("rgbstudio"), run: () => void ensureRgbStudio().then((rs) => rs.applyPreset?.("corewatch-cyber")).then((ok) => showToast(ok ? "RGB: CoreWatch Cyber" : "RGB preset failed", ok ? "ok" : "crit")) },
        { cat: "Gaming", label: "💚 RGB Preset: Emerald Breathe", desc: "Apply Emerald Breathe lighting", keywords: "rgb preset emerald green", hidden: () => hiddenModules.includes("rgbstudio"), run: () => void ensureRgbStudio().then((rs) => rs.applyPreset?.("emerald-pulse")).then((ok) => showToast(ok ? "RGB: Emerald Breathe" : "RGB preset failed", ok ? "ok" : "crit")) },
        { cat: "Gaming", label: "🌡️ RGB Preset: Thermal GPU Guard", desc: "Color hardware by live GPU temperature", keywords: "rgb preset thermal gpu temp", hidden: () => hiddenModules.includes("rgbstudio"), run: () => void ensureRgbStudio().then((rs) => rs.applyPreset?.("thermal-gpu")).then((ok) => showToast(ok ? "RGB: Thermal GPU Guard" : "RGB preset failed", ok ? "ok" : "crit")) },
        { cat: "Gaming", label: "🌈 RGB Preset: Rainbow Wave", desc: "Smooth 15 Hz spectrum wave", keywords: "rgb preset rainbow wave", hidden: () => hiddenModules.includes("rgbstudio"), run: () => void ensureRgbStudio().then((rs) => rs.applyPreset?.("rainbow-wave")).then((ok) => showToast(ok ? "RGB: Rainbow Wave" : "RGB preset failed", ok ? "ok" : "crit")) },
        // Modes & Scenes
        { cat: "Modes", label: "🖥️ Mode: Normal", desc: "Balanced power & default apps", keywords: "profile mode normal balanced", hidden: () => hiddenModules.includes("profiles"), run: () => void switchProfile("normal", "Normal") },
        { cat: "Modes", label: "💼 Mode: Work / Focus", desc: "Balanced power + stay awake", keywords: "profile mode work focus", hidden: () => hiddenModules.includes("profiles"), run: () => void switchProfile("work", "Work") },
        { cat: "Modes", label: "🎮 Mode: Gaming", desc: "High performance + RGB sync", keywords: "profile mode gaming", hidden: () => hiddenModules.includes("profiles"), run: () => void switchProfile("gaming", "Gaming") },
        { cat: "Modes", label: "🎥 Mode: Streaming", desc: "High performance + stay awake", keywords: "profile mode streaming", hidden: () => hiddenModules.includes("profiles"), run: () => void switchProfile("streaming", "Streaming") },
        { cat: "Modes", label: "🌙 Mode: Night / Quiet", desc: "Power saver + Night Light", keywords: "profile mode night quiet", hidden: () => hiddenModules.includes("profiles"), run: () => void switchProfile("night", "Night") },
        { cat: "Modes", label: "↩ Revert System Mode Baseline", desc: "Restore previous power & display state", keywords: "profile mode revert baseline", hidden: () => hiddenModules.includes("profiles"), run: () => void invoke("profiles_action", { action: { kind: "revert_baseline" } }).then(() => { showToast("Reverted to baseline", "ok"); void refreshHeaderModePill(); }).catch((e) => showToast(String(e), "crit")) },
        { cat: "Modes", label: "🎮 Scene: Gaming Overdrive", desc: "High Power + Performance Cooling + Crimson RGB + HUD ON", keywords: "scene gaming overdrive", run: () => void invoke("scenes_action", { action: { kind: "activate", id: "gaming-overdrive" } }).then(([, m]) => showToast(m, "ok")).catch((e) => showToast(String(e), "crit")) },
        { cat: "Modes", label: "🌙 Scene: Silent Night / Stealth", desc: "Quiet Power + Silent Cooling + RGB Blackout + HUD OFF", keywords: "scene silent night stealth", run: () => void invoke("scenes_action", { action: { kind: "activate", id: "silent-night" } }).then(([, m]) => showToast(m, "ok")).catch((e) => showToast(String(e), "crit")) },
        { cat: "Modes", label: "💼 Scene: Focus Workstation", desc: "Balanced Power + Balanced Cooling + Theme-Sync RGB", keywords: "scene focus workstation", run: () => void invoke("scenes_action", { action: { kind: "activate", id: "focus-workstation" } }).then(([, m]) => showToast(m, "ok")).catch((e) => showToast(String(e), "crit")) },
        // Window & Controls
        { cat: "Window", label: "☰ Toggle Navigation Sidebar", desc: "Expand or collapse the left sidebar", shortcut: "Ctrl+B", keywords: "sidebar collapse expand toggle", run: () => byId("btnSidebarToggle")?.click() },
        { cat: "Window", label: "🖥️ Toggle Micro-HUD Overlay", desc: "Always-on-top compact sensor overlay", keywords: "hud overlay fps toggle", run: () => byId("btnHeaderHud")?.click() },
        { cat: "Window", label: "⚙️ Configure Micro-HUD", desc: "Customize HUD tiles, FPS counter, layout & opacity", keywords: "hud config fps tiles opacity", run: () => void openHudSetup() },
        { cat: "Window", label: "🔓 Unlock Micro-HUD Click-Through", desc: "Restore mouse interaction on Micro-HUD", keywords: "hud click through unlock", run: () => void invoke("hud_action", { action: { kind: "set_click_through", enabled: false } }).then(() => showToast("Micro-HUD click-through unlocked", "info")).catch(() => {}) },
        { cat: "Window", label: "🧩 Open Module Hub", desc: "Role presets, quick run & shareable stack codes", keywords: "modules hub enable hide bundles stack", run: () => void ensureModuleHub().then((mh) => mh?.open?.()) },
        { cat: "Window", label: "✨ First-Launch Setup Wizard", desc: "Theme, Layout, Telemetry, Privilege Mode & Tabs", keywords: "wizard setup onboarding", run: () => preferences.openSetupWizard(0) },
        { cat: "Window", label: "⚙️ Application Settings", desc: "General, Font Size, Directories, Modules", shortcut: "Ctrl+,", keywords: "settings preferences config", run: () => preferences.openPanel("preferences") },
        { cat: "Window", label: "✏️ Customize Dashboard Layout", desc: "Cards, Dock, Opacity & Quick Health preset", keywords: "layout cards reorder size", run: () => { void selectView("dashboard").then(() => preferences.openPanel("layout")); } },
        { cat: "Window", label: "🩺 Layout Preset: Quick Health", desc: "Compact view of CPU, GPU, RAM, Storage & Network", keywords: "layout quick health compact", run: () => { void selectView("dashboard").then(() => document.querySelector('[data-layout-preset="quickhealth"]')?.click()); } },
        { cat: "Window", label: "🔒 Cycle Window Lock Mode", desc: "Unlocked → Position → Position & Size", keywords: "window lock position size", run: () => void preferences.cycleLockMode() },
        { cat: "Window", label: "📌 Toggle Always on Top", desc: "Pin or unpin CoreWatch above other windows", keywords: "pin top window always", run: () => void preferences.togglePin() },
        { cat: "Window", label: "⛶ Toggle Full Screen", desc: "Borderless fullscreen mode", shortcut: "F11", keywords: "fullscreen borderless", run: () => void toggleWindowFullscreen() },
        { cat: "Window", label: "◫ Toggle Telemetry Dock", desc: "Open/close right-edge docked frames drawer", keywords: "dock drawer sidebar frames", run: () => preferences.toggleDock() },
        // Appearance (Themes & Fonts)
        { cat: "Appearance", label: "🎨 Theme & Appearance Studio", desc: "Presets, Colors, Wallpaper & Opacity", keywords: "appearance theme wallpaper color studio", run: () => preferences.openPanel("appearance") },
        { cat: "Appearance", label: "Aa Font Size: Small (88%)", desc: "Compact high-density typography", keywords: "font size small compact", run: () => preferences.setFontSize("small") },
        { cat: "Appearance", label: "Aa Font Size: Normal (100%)", desc: "Default balanced typography", keywords: "font size normal default", run: () => preferences.setFontSize("normal") },
        { cat: "Appearance", label: "Aa Font Size: Large (112%)", desc: "Easier reading on high-DPI displays", keywords: "font size large big", run: () => preferences.setFontSize("large") },
        { cat: "Appearance", label: "Aa Font Size: Extra Large (124%)", desc: "Maximum legibility typography", keywords: "font size xlarge extra large", run: () => preferences.setFontSize("xlarge") },
        { cat: "Appearance", label: "🎨 Theme: CoreWatch Classic", desc: "Default dark slate blue", keywords: "theme preset classic dark", run: () => preferences.applyThemePreset("classic") },
        { cat: "Appearance", label: "🎨 Theme: Midnight OLED", desc: "Deep true-black contrast", keywords: "theme preset midnight oled black", run: () => preferences.applyThemePreset("midnight") },
        { cat: "Appearance", label: "🎨 Theme: Cyberpunk Neon", desc: "Magenta & cyan neon accents", keywords: "theme preset cyberpunk neon", run: () => preferences.applyThemePreset("cyberpunk") },
        { cat: "Appearance", label: "🎨 Theme: Emerald Matrix", desc: "Deep forest green palette", keywords: "theme preset emerald green matrix", run: () => preferences.applyThemePreset("emerald") },
        { cat: "Appearance", label: "🎨 Theme: Aurora Borealis", desc: "Teal & northern lights purple", keywords: "theme preset aurora teal purple", run: () => preferences.applyThemePreset("aurora") },
        { cat: "Appearance", label: "🎨 Theme: Blossom Pulse", desc: "Obsidian black, soft sakura pink & electric blue", keywords: "theme preset blossom pink blue", run: () => preferences.applyThemePreset("blossom") },
        { cat: "Appearance", label: "🎨 Theme: Gilded Plum", desc: "Royal plum velvet, champagne gold & sage mint", keywords: "theme preset gilded plum gold", run: () => preferences.applyThemePreset("gildedplum") },
        { cat: "Appearance", label: "☀️ Theme: Daylight Slate", desc: "Crisp light mode theme", keywords: "theme preset daylight light", run: () => preferences.applyThemePreset("daylight") }
    ];
    let cmdVisible = [];
    let cmdIndex = 0;
    function renderCommandPalette() {
        const q = cmdInput.value.trim().toLowerCase();
        cmdVisible = commandCatalog.filter((c) => {
            if (c.hidden && c.hidden()) return false;
            if (!q) return true;
            return c.label.toLowerCase().includes(q)
                || (c.cat || "").toLowerCase().includes(q)
                || (c.keywords || "").toLowerCase().includes(q)
                || (c.shortcut || "").toLowerCase().includes(q);
        });
        cmdIndex = Math.min(cmdIndex, Math.max(0, cmdVisible.length - 1));
        const countEl = byId("cmdkCount");
        if (countEl) countEl.textContent = `${cmdVisible.length} command${cmdVisible.length === 1 ? "" : "s"}`;
        cmdResults.replaceChildren();
        if (!cmdVisible.length) {
            cmdResults.append(element("div", "cmdk-empty", `No commands match "${cmdInput.value.trim()}".`));
            return;
        }
        cmdVisible.forEach((item, idx) => {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "cmdk-item" + (idx === cmdIndex ? " is-active" : "");
            btn.title = item.desc || item.label;
            const left = element("span", "cmdk-item-label", item.label);
            const right = element("span", "cmdk-item-meta");
            if (item.shortcut) right.append(element("kbd", "cmdk-shortcut", item.shortcut));
            if (item.cat) {
                const catPill = element("span", "cmdk-cat", item.cat);
                catPill.dataset.cat = item.cat.toLowerCase().replace(/[^a-z0-9]+/g, "-");
                right.append(catPill);
            }
            btn.append(left, right);
            btn.addEventListener("click", () => { cmdModal.close(); item.run(); });
            cmdResults.append(btn);
        });
        cmdResults.children[cmdIndex]?.scrollIntoView({ block: "nearest" });
    }
    function openCommandPalette() {
        if (cmdModal.open) {
            cmdModal.close();
            return;
        }
        if (byId("diskPartitionerModal")?.matches(":popover-open")) return;
        window.dispatchEvent(new CustomEvent("cw-close-overlays", { detail: { source: "cmdk" } }));
        closeDropdowns();
        cmdInput.value = "";
        cmdIndex = 0;
        renderCommandPalette();
        cmdModal.showModal();
        cmdInput.focus();
    }
    cmdModal?.addEventListener("click", (ev) => {
        if (ev.target === cmdModal) cmdModal.close();
    });
    byId("cmd-palette-toggle")?.addEventListener("click", openCommandPalette);
    byId("cmdkCloseBtn")?.addEventListener("click", () => cmdModal.close());
    cmdInput?.addEventListener("input", () => { cmdIndex = 0; renderCommandPalette(); });
    cmdInput?.addEventListener("keydown", (ev) => {
        if (ev.key === "ArrowDown") { ev.preventDefault(); cmdIndex = (cmdIndex + 1) % Math.max(1, cmdVisible.length); renderCommandPalette(); }
        else if (ev.key === "ArrowUp") { ev.preventDefault(); cmdIndex = (cmdIndex - 1 + Math.max(1, cmdVisible.length)) % Math.max(1, cmdVisible.length); renderCommandPalette(); }
        else if (ev.key === "Enter" && cmdVisible[cmdIndex]) { ev.preventDefault(); const chosen = cmdVisible[cmdIndex]; cmdModal.close(); chosen.run(); }
    });
    document.addEventListener("keydown", (ev) => {
        if (ev.ctrlKey && ev.shiftKey && ev.key === "F9" && !hiddenModules.includes("gameblackbox")) {
            ev.preventDefault();
            void ensureGameBlackbox().then((bb) => bb?.stampHotkey?.());
            return;
        }
        if (ev.ctrlKey && ev.key.toLowerCase() === "k" && !byId("diskPartitionerModal")?.matches(":popover-open")) {
            const otherDialog = document.querySelector("dialog[open]");
            if (otherDialog && otherDialog !== cmdModal) return;
            ev.preventDefault();
            openCommandPalette();
        }
    });
    void refreshHeaderModePill();
    window.__TAURI__?.event?.listen("profiles-changed", () => void refreshHeaderModePill()).catch(() => {});
    setTimeout(() => void refreshAntiCheatGuardrail(), 2000);
    setInterval(() => void refreshAntiCheatGuardrail(), 6000);
    document.addEventListener("keydown", (ev) => {
        if (ev.key !== "/" || ev.ctrlKey || ev.metaKey || ev.altKey) return;
        const activeEl = document.activeElement;
        if (activeEl && (["INPUT", "TEXTAREA", "SELECT"].includes(activeEl.tagName) || activeEl.isContentEditable)) return;
        if (document.querySelector("dialog[open], [popover]:popover-open")) return;
        const activePanel = document.querySelector(".tab-view-panel:not([hidden])");
        const search = activePanel?.querySelector('input[type="search"]');
        if (search && search.getClientRects().length) {
            ev.preventDefault();
            search.focus();
            search.select();
        }
    });
    byId("lblTopProcess").addEventListener("click", async () => {
        const process = latestTopProcess;
        if (!process) return;
        const options = [];
        if (!hiddenModules.includes("tasksports")) options.push({ id: "inspect", name: "Inspect in Tasks & Ports", active: true });
        if (process.token) options.push({ id: "end", name: "End process" });
        const title = process.name;
        const detail = processDetails(process);
        const action = await askDashboard(title, detail, options.length ? { options } : null, 0, options.length ? "Continue" : "Close");
        if (action === "inspect") {
            await selectView("tasks", { pid: process.pid });
        } else if (action === "end" && await confirmDashboardAction(`End ${process.name}?`, `Windows will terminate PID ${process.pid}. Unsaved work in this process may be lost.`, "End process")) {
            const result = await dashboardCommand("tasks_action", { action: { kind: "terminate", pid: process.pid, token: process.token } }, `Ended ${process.name} (PID ${process.pid}).`);
            if (result !== undefined) await dashboardCommand("refresh");
        }
    });
    byId("lblNetAssignment").addEventListener("click", () => selectView("network", "adapters"));
    let autoPublicIp = false;
    let extIpBusy = false;
    let lastExtIpUplink = "";
    let lastExtIpAt = 0;
    async function refreshExternalIpv4(silent = false) {
        if (extIpBusy) return;
        const button = byId("lblExtIPv4");
        const refreshBtn = byId("btnRefreshExtIpv4");
        extIpBusy = true;
        if (button) button.disabled = true;
        if (refreshBtn) refreshBtn.disabled = true;
        if (!silent || button.textContent === unavailable) show("lblExtIPv4", "Resolving…");
        try {
            const value = await invoke("external_ipv4", { automatic: silent });
            show("lblExtIPv4", value || null);
            lastExtIpAt = Date.now();
            if (!value && !silent) log("No public IPv4 was returned.");
        } catch (error) {
            show("lblExtIPv4", null);
            lastExtIpAt = Date.now() - 240000; // Back off 60s on offline/resolver failures
            if (!silent) log("Ext IPv4: " + String(error));
        } finally {
            extIpBusy = false;
            if (button) button.disabled = false;
            if (refreshBtn) refreshBtn.disabled = false;
        }
    }
    const copyValue = async (el) => {
        const value = el?.textContent;
        if (!value || value === unavailable) return;
        try {
            await navigator.clipboard.writeText(value);
            el.classList.add("copied-flash");
            setTimeout(() => el.classList.remove("copied-flash"), 900);
            showToast(`Copied: ${value}`, "ok");
        } catch {
            showToast("Clipboard unavailable", "warn");
        }
    };
    byId("btnRefreshExtIpv4")?.addEventListener("click", () => void refreshExternalIpv4(false));
    for (const id of ["lblIntIPv4", "lblGateway", "lblExtIPv4", "lblMacAddress"]) {
        byId(id)?.addEventListener("click", async () => {
            const el = byId(id);
            const value = el.textContent;
            if (id === "lblExtIPv4" && (value === unavailable || value === "Resolving…")) {
                await refreshExternalIpv4(false);
                return;
            }
            await copyValue(el);
        });
    }
    byId("lblHostName")?.addEventListener("click", async () => {
        const current = byId("lblHostName")?.textContent?.trim() || "";
        const next = await askDashboard(
            "Rename Computer",
            "Enter new Windows computer name (1–15 chars, letters/digits/hyphens). Requires Admin & restart:",
            { label: "Computer Name", value: current === unavailable ? "" : current, okLabel: "Rename" }
        );
        if (!next || next.trim() === current) return;
        try {
            const msg = await invoke("rename_computer", { name: next.trim() });
            showToast(msg, "ok");
            schedulePoll(0);
        } catch (err) {
            showToast(String(err), "crit");
        }
    });
    byId("lblWorkgroup")?.addEventListener("click", async () => {
        const current = byId("lblWorkgroup")?.textContent?.trim() || "";
        const next = await askDashboard(
            "Change Workgroup",
            "Enter new Windows Workgroup name (1–15 chars). Requires Admin & restart:",
            { label: "Workgroup", value: current === unavailable ? "WORKGROUP" : current, okLabel: "Apply" }
        );
        if (!next || next.trim() === current) return;
        try {
            const msg = await invoke("change_workgroup", { workgroup: next.trim() });
            showToast(msg, "ok");
            schedulePoll(0);
        } catch (err) {
            showToast(String(err), "crit");
        }
    });
    for (const id of ["lblHostName", "lblWorkgroup"]) {
        byId(id)?.addEventListener("contextmenu", (ev) => {
            ev.preventDefault();
            void copyValue(byId(id));
        });
    }
    byId("lblMonRefresh").addEventListener("click", () => changeDisplay("refresh"));
    byId("lblMonScale").addEventListener("click", () => changeDisplay("scale"));
    byId("lblMonOrientation").addEventListener("click", () => changeDisplay("orientation"));
    byId("lblMonHdr").addEventListener("click", async () => {
        const display = selectedDisplay();
        if (!display || !["On", "Off"].includes(display.advanced_color)) return;
        const enabled = display.advanced_color === "Off";
        if (await askDashboard("Advanced Color", (enabled ? "Enable" : "Disable") + " Advanced Color on " + display.name + "?")) {
            await dashboardCommand("set_advanced_color", { id: display.id, enabled }, "Advanced Color updated.");
        }
    });
    byId("identify-displays").addEventListener("click", async () => {
        const button = byId("identify-displays");
        button.disabled = true;
        await dashboardCommand("identify_displays");
        setTimeout(() => { button.disabled = false; }, 2300);
    });
    const layoutDialog = byId("display-layout-dialog");
    const layoutStage = byId("display-layout-stage");
    let layoutDraft = [];
    let layoutSelectedId = null;
    let layoutScale = 0.08;
    let layoutOffsetX = 0;
    let layoutOffsetY = 0;

    function computeStageTransform() {
        if (!layoutDraft.length) return;
        const w = Math.max(300, layoutStage.clientWidth || 660);
        const h = Math.max(200, layoutStage.clientHeight || 310);
        const minX = Math.min(...layoutDraft.map((m) => m.x));
        const minY = Math.min(...layoutDraft.map((m) => m.y));
        const maxX = Math.max(...layoutDraft.map((m) => m.x + m.w));
        const maxY = Math.max(...layoutDraft.map((m) => m.y + m.h));
        const spanW = Math.max(1920, maxX - minX);
        const spanH = Math.max(1080, maxY - minY);
        layoutScale = Math.min((w - 84) / spanW, (h - 72) / spanH, 0.14);
        layoutOffsetX = (w - spanW * layoutScale) / 2 - minX * layoutScale;
        layoutOffsetY = (h - spanH * layoutScale) / 2 - minY * layoutScale;
    }

    function snapMonitorPosition(moving, rawX, rawY) {
        const others = layoutDraft.filter((m) => m.id !== moving.id);
        if (!others.length) return { x: Math.round(rawX), y: Math.round(rawY) };
        const threshold = Math.round(18 / Math.max(layoutScale, 0.03));
        let bestX = rawX;
        let bestY = rawY;
        let dxMin = threshold + 1;
        let dyMin = threshold + 1;
        for (const o of others) {
            const xCandidates = [o.x - moving.w, o.x + o.w, o.x, o.x + o.w - moving.w];
            const yCandidates = [o.y - moving.h, o.y + o.h, o.y, o.y + o.h - moving.h];
            for (const cx of xCandidates) {
                const d = Math.abs(rawX - cx);
                if (d < dxMin) { dxMin = d; bestX = cx; }
            }
            for (const cy of yCandidates) {
                const d = Math.abs(rawY - cy);
                if (d < dyMin) { dyMin = d; bestY = cy; }
            }
        }
        return { x: Math.round(bestX), y: Math.round(bestY) };
    }

    function renderDisplayLayoutStage(recompute = false) {
        if (recompute) computeStageTransform();
        layoutStage.replaceChildren();
        for (const m of layoutDraft) {
            const tile = element("div", "display-layout-tile");
            tile.classList.toggle("is-selected", m.id === layoutSelectedId);
            tile.classList.toggle("is-primary", m.primary);
            tile.style.left = Math.round(m.x * layoutScale + layoutOffsetX) + "px";
            tile.style.top = Math.round(m.y * layoutScale + layoutOffsetY) + "px";
            tile.style.width = Math.max(66, Math.round(m.w * layoutScale)) + "px";
            tile.style.height = Math.max(46, Math.round(m.h * layoutScale)) + "px";
            tile.append(
                element("span", "display-layout-num", String(m.num)),
                element("span", "display-layout-name", m.name),
                element("span", "display-layout-res", `${m.w}×${m.h}`)
            );
            if (m.primary) tile.append(element("span", "display-layout-badge", "PRIMARY"));
            tile.addEventListener("pointerdown", (ev) => {
                if (ev.button !== 0) return;
                ev.preventDefault();
                layoutSelectedId = m.id;
                renderDisplayLayoutMeta();
                for (const other of layoutStage.querySelectorAll(".display-layout-tile")) {
                    other.classList.toggle("is-selected", other === tile);
                }
                const startX = ev.clientX;
                const startY = ev.clientY;
                const origX = m.x;
                const origY = m.y;
                try { tile.setPointerCapture(ev.pointerId); } catch {}
                const onMove = (moveEv) => {
                    const dx = (moveEv.clientX - startX) / layoutScale;
                    const dy = (moveEv.clientY - startY) / layoutScale;
                    const snapped = snapMonitorPosition(m, origX + dx, origY + dy);
                    m.x = snapped.x;
                    m.y = snapped.y;
                    tile.style.left = Math.round(m.x * layoutScale + layoutOffsetX) + "px";
                    tile.style.top = Math.round(m.y * layoutScale + layoutOffsetY) + "px";
                    renderDisplayLayoutMeta();
                };
                const onUp = () => {
                    tile.removeEventListener("pointermove", onMove);
                    tile.removeEventListener("pointerup", onUp);
                    tile.removeEventListener("lostpointercapture", onUp);
                    renderDisplayLayoutStage(true);
                };
                tile.addEventListener("pointermove", onMove);
                tile.addEventListener("pointerup", onUp);
                tile.addEventListener("lostpointercapture", onUp);
            });
            layoutStage.append(tile);
        }
        renderDisplayLayoutMeta();
    }

    function renderDisplayLayoutMeta() {
        const sel = layoutDraft.find((m) => m.id === layoutSelectedId);
        const primaryBtn = byId("display-layout-primary");
        if (sel) {
            show("display-layout-selected",
                `Display ${sel.num}: ${sel.name} (${sel.w}×${sel.h}) · Position (${sel.x}, ${sel.y})${sel.primary ? " · Primary" : ""}`);
            primaryBtn.disabled = sel.primary;
        } else {
            show("display-layout-selected", "Click and drag a monitor to arrange your display layout.");
            primaryBtn.disabled = true;
        }
    }

    function loadDisplayLayoutDraft() {
        layoutDraft = displays.map((d, i) => ({
            id: d.id,
            num: i + 1,
            name: d.name,
            w: d.width || 1920,
            h: d.height || 1080,
            x: Array.isArray(d.position) ? d.position[0] : 0,
            y: Array.isArray(d.position) ? d.position[1] : 0,
            primary: Boolean(d.primary)
        }));
        layoutSelectedId = layoutDraft.find((m) => m.primary)?.id ?? layoutDraft[0]?.id ?? null;
        show("display-layout-status", "");
    }

    byId("organize-displays")?.addEventListener("click", () => {
        if (!displays.length) {
            showToast("No active displays detected.", "warn");
            return;
        }
        loadDisplayLayoutDraft();
        layoutDialog.showModal();
        renderDisplayLayoutStage(true);
    });
    byId("display-layout-close-x")?.addEventListener("click", () => layoutDialog.close());
    byId("display-layout-cancel")?.addEventListener("click", () => layoutDialog.close());
    byId("display-layout-reset")?.addEventListener("click", () => {
        loadDisplayLayoutDraft();
        renderDisplayLayoutStage(true);
        show("display-layout-status", "Reset to current Windows layout.");
    });
    byId("display-layout-identify")?.addEventListener("click", () => void dashboardCommand("identify_displays"));
    byId("display-layout-primary")?.addEventListener("click", () => {
        if (!layoutSelectedId) return;
        for (const m of layoutDraft) m.primary = m.id === layoutSelectedId;
        renderDisplayLayoutStage(false);
    });
    byId("display-layout-apply")?.addEventListener("click", async () => {
        const btn = byId("display-layout-apply");
        btn.disabled = true;
        show("display-layout-status", "Applying display layout…");
        const placements = layoutDraft.map((m) => ({ id: m.id, x: m.x, y: m.y, primary: m.primary }));
        const msg = await dashboardCommand("apply_display_layout", { placements });
        btn.disabled = false;
        if (msg) {
            showToast(msg, "ok");
            layoutDialog.close();
        } else {
            show("display-layout-status", "Windows rejected the layout. Check monitor alignment and try again.");
        }
    });

    // Native Virtual Memory / Pagefile Manager dialog
    const pagefileDialog = byId("pagefile-dialog");
    const pagefileAutoCheck = byId("pagefile-auto-check");
    const pagefileRows = byId("pagefile-rows");
    const pagefileApplyBtn = byId("pagefile-apply");
    const pagefileElevateBtn = byId("pagefile-elevate-btn");
    let pagefileState = null;

    function syncPagefileInputs() {
        const auto = Boolean(pagefileAutoCheck?.checked);
        const elevated = Boolean(pagefileState?.elevated);
        if (pagefileAutoCheck) pagefileAutoCheck.disabled = !elevated;
        for (const tr of pagefileRows.querySelectorAll("tr")) {
            const sel = tr.querySelector("select");
            const initIn = tr.querySelector('[data-pf="initial"]');
            const maxIn = tr.querySelector('[data-pf="max"]');
            const custom = !auto && sel.value === "custom";
            sel.disabled = auto || !elevated;
            initIn.disabled = !custom || !elevated;
            maxIn.disabled = !custom || !elevated;
        }
        if (pagefileApplyBtn) pagefileApplyBtn.disabled = !elevated;
        if (pagefileElevateBtn) pagefileElevateBtn.hidden = elevated;
    }

    async function openPagefileDialog() {
        if (!pagefileDialog || pagefileDialog.open) return;
        show("pagefile-status", "Reading Windows pagefile configuration…");
        pagefileRows.replaceChildren();
        pagefileDialog.showModal();
        try {
            const cfg = await invoke("pagefile_config");
            pagefileState = cfg;
            pagefileAutoCheck.checked = Boolean(cfg.automatic);
            const kpi = byId("pagefile-kpi");
            if (kpi) {
                kpi.replaceChildren(
                    element("span", "diag-pill diag-info", `RAM: ${(cfg.totalRamMb / 1024).toFixed(1)} GiB`),
                    element("span", "diag-pill diag-ok", `Recommended: ${cfg.recommendedMb} MB`),
                    element("span", "diag-pill " + (cfg.elevated ? "diag-ok" : "diag-warn"),
                        cfg.elevated ? "Administrator" : "Read-only (Admin required)")
                );
            }
            for (const d of cfg.drives) {
                const tr = document.createElement("tr");
                tr.dataset.drive = d.drive;
                const sel = document.createElement("select");
                sel.className = "tab-sort-select";
                for (const [val, lbl] of [["system", "System Managed"], ["custom", "Custom Size"], ["none", "No Pagefile"]]) {
                    sel.append(new Option(lbl, val));
                }
                sel.value = d.mode || "none";
                const initIn = document.createElement("input");
                initIn.type = "number";
                initIn.min = "16";
                initIn.step = "256";
                initIn.dataset.pf = "initial";
                initIn.value = String(d.initialMb || cfg.recommendedMb);
                const maxIn = document.createElement("input");
                maxIn.type = "number";
                maxIn.min = "16";
                maxIn.step = "256";
                maxIn.dataset.pf = "max";
                maxIn.value = String(d.maxMb || Math.min(d.totalMb, cfg.recommendedMb * 2));
                sel.addEventListener("change", syncPagefileInputs);
                const driveLabel = d.label ? `${d.drive} (${d.label})` : d.drive;
                const freeStr = `${(d.freeMb / 1024).toFixed(1)} / ${(d.totalMb / 1024).toFixed(0)} GB`;
                const allocStr = d.allocatedMb > 0 ? `${d.allocatedMb} MB (${d.currentUsageMb} used)` : "None";
                const tdMode = document.createElement("td"); tdMode.append(sel);
                const tdInit = document.createElement("td"); tdInit.append(initIn);
                const tdMax = document.createElement("td"); tdMax.append(maxIn);
                tr.append(
                    element("td", "", driveLabel),
                    element("td", "mod-mono", freeStr),
                    element("td", "mod-mono", allocStr),
                    tdMode,
                    tdInit,
                    tdMax
                );
                pagefileRows.append(tr);
            }
            syncPagefileInputs();
            show("pagefile-status", cfg.elevated
                ? "Changes are written directly to Windows Registry (PagingFiles) and apply after reboot."
                : "Restart CoreWatch as Administrator to edit Windows pagefile settings.");
        } catch (err) {
            show("pagefile-status", String(err));
        }
    }
    byId("btnOpenPagefile")?.addEventListener("click", () => void openPagefileDialog());
    byId("lblPagefileUsage")?.addEventListener("click", () => void openPagefileDialog());
    pagefileAutoCheck?.addEventListener("change", syncPagefileInputs);
    byId("pagefile-close-x")?.addEventListener("click", () => pagefileDialog.close());
    byId("pagefile-cancel")?.addEventListener("click", () => pagefileDialog.close());
    pagefileElevateBtn?.addEventListener("click", () => {
        pagefileDialog.close();
        void elevate();
    });
    pagefileApplyBtn?.addEventListener("click", async () => {
        if (!pagefileState?.elevated) return;
        const automatic = Boolean(pagefileAutoCheck.checked);
        const drives = [...pagefileRows.querySelectorAll("tr")].map((tr) => ({
            drive: tr.dataset.drive,
            mode: tr.querySelector("select").value,
            initialMb: Math.max(0, Math.round(Number(tr.querySelector('[data-pf="initial"]').value) || 0)),
            maxMb: Math.max(0, Math.round(Number(tr.querySelector('[data-pf="max"]').value) || 0))
        }));
        pagefileApplyBtn.disabled = true;
        show("pagefile-status", "Saving pagefile settings to Windows Registry…");
        try {
            const msg = await invoke("set_pagefile_config", { automatic, drives });
            log(msg);
            showToast(msg, "ok", 4000);
            show("pagefile-status", msg);
            pagefileDialog.close();
        } catch (err) {
            show("pagefile-status", String(err));
            showToast(String(err), "crit", 3600);
        } finally {
            syncPagefileInputs();
        }
    });
    const elevate = async () => {
        if (await askDashboard("Restart as administrator", "Windows will ask for permission to reopen CoreWatch.")) {
            await dashboardCommand("elevate");
        }
    };
    byId("lblElevation").addEventListener("click", elevate);
    const sensorDialog = byId("cpu-sensor-dialog");
    byId("cpu-sensor-elevate").addEventListener("click", () => {
        sensorDialog.close();
        void elevate();
    });
    byId("badgeCpuTemp").addEventListener("click", async () => {
        if (sensorDialog.open) return;
        show("cpu-sensor-source", latestTemperature.cpuTempSource ?? "Checking…");
        for (const id of ["cpu-sensor-helper", "cpu-sensor-pawnio", "cpu-sensor-privilege", "cpu-sensor-message"]) {
            show(id, "Checking…");
        }
        byId("cpu-sensor-elevate").hidden = true;
        sensorDialog.showModal();
        try {
            const status = await invoke("cpu_sensor_status");
            show("cpu-sensor-helper", status.helper_available ? "Available" : "Not staged");
            show("cpu-sensor-pawnio", status.pawn_io);
            show("cpu-sensor-privilege", status.elevated ? "Administrator" : "Standard user");
            const direct = status.reading?.cpuTemp != null;
            show("cpu-sensor-source", latestTemperature.cpuTempSource
                ?? (direct ? "LibreHardwareMonitor helper · " + (status.reading.sensor || "CPU die") : "No CPU reading"));
            const message = direct || latestTemperature.cpuTempSource ? "A CPU temperature reading is available."
                : !status.helper_available ? "Optional Hardware CPU Sensor Helper is not installed. Re-run RustCoreWatch Setup and select Hardware CPU Sensor Helper to enable CPU die temperatures."
                : status.pawn_io !== "Running" ? "Check the PawnIO installation and driver status."
                : !status.elevated ? "Try restarting RustCoreWatch as administrator to read the CPU die sensor."
                : "The helper has not reported a CPU die temperature for this hardware.";
            show("cpu-sensor-message", status.error ?? message);
            byId("cpu-sensor-elevate").hidden = status.elevated || !status.helper_available || status.pawn_io !== "Running";
        } catch (error) {
            show("cpu-sensor-message", String(error));
        }
    });
    byId("lblPowerPlan").addEventListener("click", async () => {
        const anchor = byId("lblPowerPlan");
        let activeId = null;
        const id = await openInlineDropdown(anchor, async () => {
            const plans = await dashboardCommand("power_plans");
            if (!plans?.length) return null;
            activeId = plans.find((p) => p.active)?.id ?? null;
            const items = plans.map((plan) => ({ id: plan.id, name: plan.name, active: plan.active }));
            const hasUltimate = plans.some((p) =>
                p.id.toLowerCase() === "e9a42b02-d5df-448d-aa00-03f14749eb61"
                || p.name.trim().toLowerCase() === "ultimate performance"
            );
            if (!hasUltimate) {
                items.push({
                    id: "__unlock_ultimate_performance__",
                    name: "⚡ Unlock & Activate Ultimate Performance",
                    active: false
                });
            }
            return items;
        }, { align: "right", minWidth: 220, label: "Windows power plan", loadingText: "Loading power plans…" });
        if (id && id !== activeId) {
            const okMsg = id === "__unlock_ultimate_performance__"
                ? "Ultimate Performance unlocked and activated."
                : "Power plan updated.";
            await dashboardCommand("set_power_plan", { id }, okMsg);
        }
    });
    const maxBtn = byId("maximize");
    const popoutMaxBtn = byId("popout-maximize");
    const fsBtn = byId("fullscreen");
    const popoutFsBtn = byId("popout-fullscreen");
    let isWindowFullscreen = false;
    const syncFullscreenUi = async (forced) => {
        try {
            const active = typeof forced === "boolean"
                ? forced
                : await invoke("window_is_fullscreen").catch(() =>
                    nativeWindow.isFullscreen?.().catch(() => Boolean(document.fullscreenElement))
                );
            isWindowFullscreen = Boolean(active);
            document.documentElement.dataset.fullscreen = isWindowFullscreen ? "on" : "off";
            if (!panels.kind && isWindowFullscreen) {
                document.documentElement.dataset.dashboardMaximized = "on";
            }
            for (const btn of [fsBtn, popoutFsBtn]) {
                if (!btn) continue;
                btn.setAttribute("aria-pressed", String(isWindowFullscreen));
                btn.title = isWindowFullscreen ? "Exit Full Screen (F11 / Esc)" : "Full Screen (F11)";
                updateText(btn, "⛶");
            }
        } catch { /* ignore */ }
    };
    const toggleWindowFullscreen = async (targetState) => {
        try {
            const nextState = await invoke(
                "toggle_window_fullscreen",
                targetState === undefined ? {} : { fullscreen: Boolean(targetState) }
            ).catch(async () => {
                const current = await nativeWindow.isFullscreen?.().catch(() => isWindowFullscreen);
                const next = targetState === undefined ? !current : Boolean(targetState);
                await nativeWindow.setFullscreen?.(next);
                return next;
            });
            await syncFullscreenUi(Boolean(nextState));
            await syncMaxGlyph();
        } catch (error) {
            showToast("Full Screen toggle failed: " + String(error), "warn");
        }
    };
    fsBtn?.addEventListener("click", () => void toggleWindowFullscreen());
    popoutFsBtn?.addEventListener("click", () => void toggleWindowFullscreen());
    document.addEventListener("keydown", (event) => {
        if (event.key === "F11" && !event.ctrlKey && !event.altKey && !event.metaKey) {
            event.preventDefault();
            if (!event.repeat) void toggleWindowFullscreen();
            return;
        }
        if (
            event.key === "Escape"
            && isWindowFullscreen
            && !event.defaultPrevented
            && !event.repeat
            && !document.querySelector("dialog[open], [popover]:popover-open, .nav-dropdown.open")
        ) {
            event.preventDefault();
            void toggleWindowFullscreen(false);
        }
    });
    const syncMaxGlyph = async () => {
        if (!nativeWindow.isMaximized) return;
        try {
            const maximized = await nativeWindow.isMaximized();
            if (!panels.kind) {
                document.documentElement.dataset.dashboardMaximized = maximized || isWindowFullscreen || document.fullscreenElement ? "on" : "off";
            }
            for (const btn of [maxBtn, popoutMaxBtn]) {
                if (!btn) continue;
                updateText(btn, maximized ? "❐" : "□");
                btn.title = maximized ? "Restore window" : "Maximize window";
            }
        } catch { /* ignore */ }
    };
    byId("minimize").title = "Minimize window";
    // Center Header System Local Time & Zero-Idle-FPS Cycling Ticker (12h/24h toggle, zero-IPC, pauses when hidden)
    (() => {
        const btn = byId("headerClockMarquee");
        const timeEl = byId("hcmTime");
        const slotEl = byId("hcmTickerSlot");
        if (!btn || !timeEl) return;
        const CLOCK_24H_KEY = "cw-header-clock-24h";
        let use24h = false;
        try { use24h = localStorage.getItem(CLOCK_24H_KEY) === "1"; } catch {}
        let lastDateKey = "";
        let tickerSlides = ["LOCAL SYSTEM TIME"];
        let slideIndex = 0;

        const formatTz = (now) => {
            const offsetMin = -now.getTimezoneOffset();
            const sign = offsetMin >= 0 ? "+" : "-";
            const absMin = Math.abs(offsetMin);
            const hh = Math.floor(absMin / 60);
            const mm = absMin % 60;
            const utc = `UTC${sign}${hh}${mm ? ":" + String(mm).padStart(2, "0") : ""}`;
            try {
                const parts = new Intl.DateTimeFormat(undefined, { timeZoneName: "short" }).formatToParts(now);
                const shortTz = parts.find((p) => p.type === "timeZoneName")?.value || "";
                return shortTz && !shortTz.startsWith("GMT") ? `${shortTz} (${utc})` : utc;
            } catch {
                return utc;
            }
        };

        const timeDigits = document.createTextNode("--:--:--");
        const ampmSpan = document.createElement("span");
        ampmSpan.className = "hcm-ampm";
        timeEl.replaceChildren(timeDigits, ampmSpan);

        const renderClock = () => {
            const now = new Date();
            const h24 = now.getHours();
            const m = String(now.getMinutes()).padStart(2, "0");
            const s = String(now.getSeconds()).padStart(2, "0");
            if (use24h) {
                timeDigits.nodeValue = `${String(h24).padStart(2, "0")}:${m}:${s}`;
                ampmSpan.textContent = "";
            } else {
                const h12 = h24 % 12 || 12;
                timeDigits.nodeValue = `${String(h12).padStart(2, "0")}:${m}:${s}`;
                ampmSpan.textContent = h24 >= 12 ? "PM" : "AM";
            }
            const dateKey = `${now.getFullYear()}-${now.getMonth()}-${now.getDate()}-${now.getTimezoneOffset()}`;
            if (dateKey !== lastDateKey && slotEl) {
                lastDateKey = dateKey;
                const dateStr = now.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric", year: "numeric" });
                const tzStr = formatTz(now);
                tickerSlides = [dateStr, tzStr, "LOCAL SYSTEM TIME"];
                slideIndex = 0;
                slotEl.textContent = tickerSlides[0];
            }
        };

        let tickerTimer = 0;
        let fadeTimer = 0;
        let hovered = false;
        btn.addEventListener("mouseenter", () => { hovered = true; });
        btn.addEventListener("mouseleave", () => { hovered = false; });

        const advanceTicker = () => {
            if (!slotEl || hovered || document.hidden || tickerSlides.length < 2) return;
            slotEl.classList.add("is-fading");
            clearTimeout(fadeTimer);
            fadeTimer = setTimeout(() => {
                slideIndex = (slideIndex + 1) % tickerSlides.length;
                slotEl.textContent = tickerSlides[slideIndex];
                slotEl.classList.remove("is-fading");
            }, 240);
        };

        let calPopover = null;
        let calYear = new Date().getFullYear();
        let calMonth = new Date().getMonth();

        const renderCalendar = () => {
            if (!calPopover) return;
            const now = new Date();
            const monthLabel = new Date(calYear, calMonth, 1).toLocaleDateString(undefined, { month: "long", year: "numeric" });
            const titleEl = calPopover.querySelector(".hcal-title");
            const gridEl = calPopover.querySelector(".hcal-grid");
            const footEl = calPopover.querySelector(".hcal-foot");
            if (titleEl) titleEl.textContent = monthLabel;
            if (footEl) {
                const fullDate = now.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric", year: "numeric" });
                footEl.textContent = `${fullDate} · ${formatTz(now)}`;
            }
            if (!gridEl) return;
            gridEl.replaceChildren();
            const firstDow = new Date(calYear, calMonth, 1).getDay();
            const daysInMonth = new Date(calYear, calMonth + 1, 0).getDate();
            const prevMonthDays = new Date(calYear, calMonth, 0).getDate();
            for (let i = 0; i < 42; i++) {
                const cell = document.createElement("span");
                cell.className = "hcal-day";
                let dayNum;
                if (i < firstDow) {
                    dayNum = prevMonthDays - firstDow + i + 1;
                    cell.classList.add("is-other");
                } else if (i >= firstDow + daysInMonth) {
                    dayNum = i - firstDow - daysInMonth + 1;
                    cell.classList.add("is-other");
                } else {
                    dayNum = i - firstDow + 1;
                    if (calYear === now.getFullYear() && calMonth === now.getMonth() && dayNum === now.getDate()) {
                        cell.classList.add("is-today");
                    }
                }
                cell.textContent = String(dayNum);
                gridEl.append(cell);
            }
        };

        const positionCalendar = () => {
            if (!calPopover || calPopover.hidden) return;
            const r = btn.getBoundingClientRect();
            const popW = calPopover.offsetWidth || 256;
            const left = Math.max(8, Math.min(window.innerWidth - popW - 8, r.left + r.width / 2 - popW / 2));
            calPopover.style.left = `${Math.round(left)}px`;
            calPopover.style.top = `${Math.round(r.bottom + 6)}px`;
        };

        const closeCalendar = () => {
            if (!calPopover || calPopover.hidden) return;
            calPopover.hidden = true;
            btn.setAttribute("aria-expanded", "false");
        };

        const ensureCalendar = () => {
            if (calPopover) return calPopover;
            calPopover = document.createElement("div");
            calPopover.id = "headerCalendarPopover";
            calPopover.className = "header-calendar-popover";
            calPopover.hidden = true;
            calPopover.setAttribute("role", "dialog");
            calPopover.setAttribute("aria-label", "Calendar");

            const head = element("div", "hcal-head");
            const prevBtn = actionButton("‹", () => {
                calMonth -= 1;
                if (calMonth < 0) { calMonth = 11; calYear -= 1; }
                renderCalendar();
            }, "Previous month");
            prevBtn.className = "hcal-nav";
            const titleEl = element("strong", "hcal-title", "");
            const todayBtn = actionButton("Today", () => {
                const n = new Date();
                calYear = n.getFullYear();
                calMonth = n.getMonth();
                renderCalendar();
            }, "Jump to current month");
            todayBtn.className = "hcal-today-btn";
            const nextBtn = actionButton("›", () => {
                calMonth += 1;
                if (calMonth > 11) { calMonth = 0; calYear += 1; }
                renderCalendar();
            }, "Next month");
            nextBtn.className = "hcal-nav";
            head.append(prevBtn, titleEl, todayBtn, nextBtn);

            const weekdays = element("div", "hcal-weekdays");
            for (const wd of ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]) {
                weekdays.append(element("span", "", wd));
            }
            const grid = element("div", "hcal-grid");
            const foot = element("div", "hcal-foot");
            calPopover.append(head, weekdays, grid, foot);
            document.body.append(calPopover);

            document.addEventListener("pointerdown", (ev) => {
                if (!calPopover || calPopover.hidden) return;
                if (!calPopover.contains(ev.target) && !btn.contains(ev.target)) closeCalendar();
            });
            document.addEventListener("keydown", (ev) => {
                if (ev.key === "Escape") closeCalendar();
            });
            window.addEventListener("resize", positionCalendar);
            return calPopover;
        };

        btn.addEventListener("click", (ev) => {
            ev.stopPropagation();
            const pop = ensureCalendar();
            if (pop.hidden) {
                const n = new Date();
                calYear = n.getFullYear();
                calMonth = n.getMonth();
                renderCalendar();
                pop.hidden = false;
                btn.setAttribute("aria-expanded", "true");
                positionCalendar();
            } else {
                closeCalendar();
            }
        });

        btn.addEventListener("contextmenu", (ev) => {
            ev.preventDefault();
            use24h = !use24h;
            try { localStorage.setItem(CLOCK_24H_KEY, use24h ? "1" : "0"); } catch {}
            renderClock();
            showToast(`Header clock set to ${use24h ? "24-hour" : "12-hour"} format.`, "info", 1800);
        });

        let clockTimer = 0;
        const startClockTimer = () => {
            if (clockTimer || document.hidden) return;
            renderClock();
            clockTimer = setInterval(renderClock, 1000);
            if (!tickerTimer) tickerTimer = setInterval(advanceTicker, 5500);
        };
        const stopClockTimer = () => {
            if (clockTimer) { clearInterval(clockTimer); clockTimer = 0; }
            if (tickerTimer) { clearInterval(tickerTimer); tickerTimer = 0; }
            clearTimeout(fadeTimer);
        };
        startClockTimer();
        document.addEventListener("visibilitychange", () => {
            if (document.hidden) stopClockTimer();
            else startClockTimer();
        });
    })();

    const hudBtn = byId("btnHeaderHud");
    let hudSetupCtrl = null;
    const syncHudBtn = (st) => {
        if (!hudBtn) return;
        hudBtn.classList.toggle("active", Boolean(st?.open));
        hudBtn.setAttribute("aria-pressed", String(Boolean(st?.open)));
        window.cwSyncMoreActiveDot?.();
        hudSetupCtrl?.sync?.(st);
    };
    const ensureHudSetup = () => hudSetupCtrl ? Promise.resolve(hudSetupCtrl) : loadOnce("hudsetup", async () => {
        await Promise.all([ensureStyle("hud-setup.css"), ensureScript("hud-setup.js")]);
        hudSetupCtrl = createHudSetup(invoke, syncHudBtn);
        return hudSetupCtrl;
    });
    async function openHudSetup() {
        if (panels.kind) return;
        window.dispatchEvent(new CustomEvent("cw-close-overlays", { detail: { except: "hudSetupDialog" } }));
        const ctrl = await ensureHudSetup();
        await ctrl.open();
    }
    byId("settings-open-hud-setup")?.addEventListener("click", () => void openHudSetup());
    window.__TAURI__?.event?.listen("open-hud-setup", () => void openHudSetup()).catch(() => {});
    window.__TAURI__?.event?.listen("hud-state-changed", (ev) => syncHudBtn(ev.payload)).catch(() => {});
    if (hudBtn) {
        hudBtn.addEventListener("click", async () => {
            try {
                const st = await invoke("hud_action", { action: { kind: "toggle" } });
                syncHudBtn(st);
                showToast(st.open ? "Micro-HUD overlay opened" : "Micro-HUD overlay closed", "info", 1800);
            } catch (err) { showToast(String(err), "crit"); }
        });
        bindContextMenu(hudBtn, "Micro-HUD actions", () => [
            {
                id: "toggle-hud",
                name: hudBtn.classList.contains("active") ? "⏹ Hide Micro-HUD" : "🖥️ Show Micro-HUD",
                run: () => hudBtn.click()
            },
            {
                id: "setup-hud",
                name: "⚙️ Configure Micro-HUD (FPS & Metrics)…",
                run: () => void openHudSetup()
            },
            {
                id: "unlock-hud",
                name: "🔓 Unlock HUD Click-Through",
                run: async () => {
                    try {
                        const st = await invoke("hud_action", { action: { kind: "set_click_through", enabled: false } });
                        syncHudBtn(st);
                        showToast("Micro-HUD click-through unlocked", "info", 1800);
                    } catch (err) { showToast(String(err), "crit"); }
                }
            }
        ]);
    }
    const STREAMER_KEY = "cw-streamer-mode-v1";
    const streamerBtns = [byId("btnStreamerMode"), byId("popout-streamer")].filter(Boolean);
    function applyStreamerMode(enabled, persist = false) {
        const on = Boolean(enabled);
        document.documentElement.dataset.streamerMode = on ? "on" : "off";
        for (const btn of streamerBtns) {
            btn.classList.toggle("is-streamer-on", on);
            btn.classList.toggle("active", on);
            btn.setAttribute("aria-pressed", String(on));
            btn.title = on
                ? "Streamer Mode ON — sensitive info censored across all pages (click to disable)"
                : "Streamer Mode OFF — click to censor sensitive info across all pages";
        }
        window.cwApplyStreamerRedaction?.(on);
        window.cwSyncMoreActiveDot?.();
        if (on) {
            for (const sbtn of document.querySelectorAll("button[data-toggle-secret]")) {
                const sinp = sbtn.closest(".secret-input-row")?.querySelector("input");
                if (sinp && sinp.type !== "password") sinp.type = "password";
                sbtn.textContent = "Show";
                sbtn.setAttribute("aria-pressed", "false");
            }
        }
        if (persist) {
            try { localStorage.setItem(STREAMER_KEY, on ? "1" : "0"); } catch {}
        }
    }
    window.cwSetStreamerMode = (enabled) => applyStreamerMode(enabled, true);
    try { applyStreamerMode(localStorage.getItem(STREAMER_KEY) === "1", false); } catch { applyStreamerMode(false, false); }
    for (const btn of streamerBtns) {
        btn.addEventListener("click", () => {
            const next = document.documentElement.dataset.streamerMode !== "on";
            applyStreamerMode(next, true);
            const msg = next
                ? "Streamer Mode ON — sensitive data censored across all pages"
                : "Streamer Mode OFF";
            showToast(msg, next ? "ok" : "info", 2400);
        });
    }
    window.addEventListener("storage", (ev) => {
        if (ev.key === STREAMER_KEY) applyStreamerMode(ev.newValue === "1", false);
    });
    if (!panels.kind) {
        void window.__TAURI__?.event?.listen?.("lan-mesh-chat", (ev) => {
            const p = ev?.payload;
            if (!p?.from || !p?.text) return;
            const toastMsg = document.documentElement.dataset.streamerMode === "on"
                ? "💬 New encrypted LAN Mesh message"
                : `💬 ${p.from}: ${p.text}`;
            showToast(toastMsg, "info", 8000, {
                label: "Reply",
                onClick: () => {
                    void selectView("homelab").then(() => {
                        byId("homelab-tab-mesh")?.click();
                        setTimeout(() => byId("mesh-chat-input")?.focus(), 120);
                    });
                }
            });
        });
    }
    document.addEventListener("click", (ev) => {
        if (document.documentElement.dataset.streamerMode !== "on") return;
        const el = ev.target instanceof Element ? ev.target : null;
        const sensitive = el?.closest('[data-sensitive="true"], .cw-sensitive');
        if (!sensitive) return;
        ev.preventDefault();
        ev.stopPropagation();
        showToast("Censored in Streamer Mode", "warn", 1500);
    }, true);
    void syncFullscreenUi();
    void syncMaxGlyph();
    document.addEventListener("fullscreenchange", () => {
        void syncFullscreenUi();
        void syncMaxGlyph();
    });
    let maxGlyphTimer = 0;
    window.addEventListener("resize", () => {
        clearTimeout(maxGlyphTimer);
        maxGlyphTimer = setTimeout(() => {
            void syncFullscreenUi();
            void syncMaxGlyph();
        }, 120);
    });
    let exitInProgress = false;
    let exitClickedAt = 0;
    const exitBtn = byId("exit");
    function resetExitButton() {
        exitInProgress = false;
        if (exitBtn) exitBtn.disabled = false;
    }
    document.addEventListener("visibilitychange", () => {
        if (!document.hidden && exitInProgress) resetExitButton();
    });
    window.addEventListener("focus", () => {
        if (exitInProgress && Date.now() - exitClickedAt > 1500) resetExitButton();
    });
    exitBtn?.addEventListener("click", async () => {
        if (exitInProgress) return;
        exitInProgress = true;
        exitClickedAt = Date.now();
        exitBtn.disabled = true;
        try {
            // Flush any pending settings/theme saves, but never let a slow save block exiting.
            await Promise.race([
                Promise.resolve().then(() => preferences.flush()).catch((error) => log(String(error))),
                new Promise((resolve) => setTimeout(resolve, 800))
            ]);
            const outcome = await Promise.race([
                invoke("request_app_exit"),
                new Promise((_, reject) => setTimeout(() => reject(new Error("Exit IPC timeout")), 2000))
            ]);
            if (outcome === "exiting") {
                show("status", "Exiting RustCoreWatch…");
                setTimeout(resetExitButton, 3000);
                return;
            }
        } catch (error) {
            log("Exit command fallback: " + String(error));
            try {
                await nativeWindow.close();
            } catch (closeErr) {
                log(String(closeErr));
            }
        }
        // Restored/minimized to tray or fallback recovered — keep EXIT clickable.
        resetExitButton();
    });
    for (const [id, action] of [
        ["minimize", "minimize"],
        ["maximize", "toggleMaximize"],
        ["popout-minimize", "minimize"],
        ["popout-maximize", "toggleMaximize"],
        ["popout-close", "close"]
    ]) {
        byId(id)?.addEventListener("click", async () => {
            try {
                await nativeWindow[action]();
                if (id === "maximize" || id === "popout-maximize") setTimeout(() => void syncMaxGlyph(), 60);
            } catch (error) { log(String(error)); }
        });
    }
    const setStatus = (message) => {
        show("status", message);
        scheduleHeaderFit(true);
    };
    let telemetryMode = "live";
    let partitionerPaused = false;
    let telemetryLiveConsoleResume = false;
    function statusLabelForTelemetry() {
        if (partitionerPaused) return "Paused (Partitioner)";
        if (telemetryMode === "paused") return "Telemetry paused";
        if (telemetryMode === "off") return "Telemetry off";
        return "Live telemetry";
    }
    function syncStatusTooltip() {
        const el = byId("status");
        if (!el) return;
        if (partitionerPaused) {
            el.title = "Telemetry is paused automatically while Disk Partitioner is open";
            return;
        }
        el.title = telemetryMode === "live"
            ? "Telemetry ON (Live) — Left-click: Pause (freeze UI, instant resume) · Right-click: Choose Live / Pause / Off"
            : telemetryMode === "paused"
                ? "Telemetry PAUSED (0% collector CPU, sensor warm) — Left-click: Turn OFF (stop sensors & free RAM) · Right-click: Choose mode"
                : "Telemetry OFF (lowest CPU & RAM) — Left-click: Resume Live Telemetry · Right-click: Choose mode";
    }
    async function applyTelemetryMode(nextMode, announce = true) {
        if (partitionerPaused) {
            if (announce) showToast("Telemetry is paused while Disk Partitioner is open.", "warn", 2200);
            return;
        }
        const statusBtn = byId("status");
        if (statusBtn) statusBtn.disabled = true;
        try {
            const applied = await invoke("set_telemetry_mode", { mode: nextMode });
            telemetryMode = applied || nextMode;
            setStatus(statusLabelForTelemetry());
            syncStatusTooltip();
            if (telemetryMode === "live") {
                if (telemetryLiveConsoleResume) {
                    telemetryLiveConsoleResume = false;
                    void setLiveSystemConsole(true, false);
                }
                schedulePoll(0);
                if (announce) showToast("Live telemetry resumed", "ok", 1600);
            } else {
                clearTimeout(pollTimer);
                pollTimer = 0;
                if (telemetryMode === "off" && liveConsoleActive) {
                    telemetryLiveConsoleResume = true;
                    void setLiveSystemConsole(false, false);
                }
                if (announce) {
                    showToast(
                        telemetryMode === "paused"
                            ? "Telemetry paused — gauges frozen, collectors parked (instant resume)"
                            : "Telemetry OFF — collectors & sensors stopped, caches & RAM trimmed",
                        telemetryMode === "paused" ? "warn" : "info",
                        2400
                    );
                }
            }
        } catch (error) {
            log("Telemetry mode: " + String(error));
            if (announce) showToast("Could not change telemetry state: " + String(error), "crit", 2600);
        } finally {
            if (statusBtn) statusBtn.disabled = false;
        }
    }
    const statusPill = byId("status");
    if (statusPill) {
        statusPill.addEventListener("click", () => {
            if (partitionerPaused) {
                showToast("Telemetry is paused while Disk Partitioner is open.", "warn", 2200);
                return;
            }
            const next = telemetryMode === "live" ? "paused" : telemetryMode === "paused" ? "off" : "live";
            void applyTelemetryMode(next, true);
        });
        bindContextMenu(statusPill, "Telemetry Engine Mode", () => [
            {
                id: "tel-live",
                name: (telemetryMode === "live" && !partitionerPaused ? "● " : "   ") + "🟢 Live Telemetry (ON)",
                disabled: partitionerPaused || telemetryMode === "live",
                run: () => void applyTelemetryMode("live", true)
            },
            {
                id: "tel-paused",
                name: (telemetryMode === "paused" && !partitionerPaused ? "● " : "   ") + "🟡 Pause Telemetry (Freeze UI · Instant Resume)",
                disabled: partitionerPaused || telemetryMode === "paused",
                run: () => void applyTelemetryMode("paused", true)
            },
            {
                id: "tel-off",
                name: (telemetryMode === "off" && !partitionerPaused ? "● " : "   ") + "🔴 Telemetry OFF (Stop Sensors & Free RAM)",
                disabled: partitionerPaused || telemetryMode === "off",
                run: () => void applyTelemetryMode("off", true)
            }
        ]);
    }
    byId("selMonitorPicker").addEventListener("change", renderSelectedDisplay);
    byId("console-live-toggle")?.addEventListener("click", () => {
        void setLiveSystemConsole(!liveConsoleActive, true);
    });
    let currentLogFilter = "all";
    const logFilterLabels = { all: "Options", system: "System", external: "Sources", errors: "Errors" };
    const applyLogFilter = (mode) => {
        currentLogFilter = logFilterLabels[mode] ? mode : "all";
        const box = byId("console-box");
        box.classList.toggle("filter-errors", currentLogFilter === "errors");
        box.classList.toggle("filter-system", currentLogFilter === "system");
        box.classList.toggle("filter-external", currentLogFilter === "external");
        for (const other of document.querySelectorAll("[data-log-filter]")) {
            other.classList.toggle("active", other.dataset.logFilter === currentLogFilter);
        }
        const optBtn = byId("console-options-btn");
        const optLabel = byId("console-options-label");
        if (optLabel) optLabel.textContent = logFilterLabels[currentLogFilter];
        if (optBtn) optBtn.classList.toggle("has-filter", currentLogFilter !== "all");
    };
    for (const btn of document.querySelectorAll("[data-log-filter]")) {
        btn.addEventListener("click", () => applyLogFilter(btn.dataset.logFilter));
    }
    byId("console-options-btn")?.addEventListener("click", async () => {
        const optBtn = byId("console-options-btn");
        const srcCount = byId("console-sources-count")?.textContent?.trim();
        const items = [
            {
                id: "live-toggle",
                group: "Stream",
                name: liveConsoleActive ? "🟢 Live System Stream: ON" : "🔴 Live System Stream: OFF",
                active: liveConsoleActive,
                run: () => setLiveSystemConsole(!liveConsoleActive, true)
            },
            { id: "filter-all", group: "Log Filter", name: "All Logs", active: currentLogFilter === "all", run: () => applyLogFilter("all") },
            { id: "filter-system", group: "Log Filter", name: "System", active: currentLogFilter === "system", run: () => applyLogFilter("system") },
            { id: "filter-external", group: "Log Filter", name: "Sources", active: currentLogFilter === "external", run: () => applyLogFilter("external") },
            { id: "filter-errors", group: "Log Filter", name: "Errors", active: currentLogFilter === "errors", run: () => applyLogFilter("errors") },
            { id: "sources", group: "Actions", name: srcCount ? `📎 External Sources ${srcCount}` : "📎 External Sources…", run: () => byId("console-sources-btn")?.click() },
            { id: "copy-logs", group: "Actions", name: "📋 Copy Logs", run: () => byId("copy-logs")?.click() },
            { id: "clear-logs", group: "Actions", name: "✕ Clear Logs", run: () => byId("clear-logs")?.click() }
        ];
        const choice = await openInlineDropdown(optBtn, items, { label: "Log Console Options", align: "right", minWidth: 215 });
        await items.find((item) => item.id === choice)?.run?.();
    });
    const sourcesDialog = byId("console-sources-dialog");
    const sourcesRows = byId("console-sources-rows");
    const sourceKindSel = byId("console-source-kind");
    const sourceNameIn = byId("console-source-name");
    const sourceTargetIn = byId("console-source-target");
    const sourceBrowseBtn = byId("console-source-browse");
    const channelPresets = byId("console-channel-presets");

    function syncSourceKindUi() {
        const kind = sourceKindSel?.value || "file";
        if (sourceBrowseBtn) sourceBrowseBtn.hidden = kind !== "file";
        if (channelPresets) channelPresets.hidden = kind !== "event_channel";
        if (sourceTargetIn) {
            sourceTargetIn.placeholder = kind === "file"
                ? "C:\\path\\to\\app.log"
                : kind === "event_channel"
                    ? "Microsoft-Windows-WindowsUpdateClient/Operational"
                    : "https://host/path/to/live.log";
        }
    }

    function renderExternalSources(list) {
        externalLogSources = Array.isArray(list) ? list : [];
        syncExternalLogTimer();
        if (!sourcesRows) return;
        sourcesRows.replaceChildren();
        if (!externalLogSources.length) {
            const tr = document.createElement("tr");
            const td = element("td", "dashboard-hint", "No external log sources linked yet. Add a local log file, Windows Event Log channel, or URL above.");
            td.colSpan = 5;
            tr.append(td);
            sourcesRows.append(tr);
            return;
        }
        for (const src of externalLogSources) {
            const tr = document.createElement("tr");
            const kindLabel = src.kind === "event_channel" ? "Event Log" : src.kind === "url" ? "HTTP URL" : "Log File";
            const targetTd = element("td", "mod-card-sub mod-mono", src.target);
            targetTd.dataset.sensitive = "true";
            targetTd.title = src.target;
            const statusTd = document.createElement("td");
            const stPill = element("span", "diag-pill " + (src.enabled ? "diag-ok" : "diag-crit"),
                src.enabled ? (src.status || "Watching") : "Paused");
            statusTd.append(stPill);
            const acts = element("div", "panel-actions");
            const toggleBtn = actionButton(src.enabled ? "ON" : "OFF", async () => {
                try {
                    const updated = await invoke("console_toggle_log_source", { id: src.id, enabled: !src.enabled });
                    renderExternalSources(updated);
                    if (!src.enabled) void pollExternalLogSources();
                } catch (err) { show("console-sources-status", String(err)); }
            });
            toggleBtn.className = "diag-pill clickable-pill " + (src.enabled ? "diag-ok" : "diag-crit");
            const remBtn = actionButton("Remove", async () => {
                try {
                    const updated = await invoke("console_remove_log_source", { id: src.id });
                    renderExternalSources(updated);
                    show("console-sources-status", `Unlinked ${src.name}.`);
                } catch (err) { show("console-sources-status", String(err)); }
            });
            remBtn.className = "console-clear-btn btn-danger";
            acts.append(toggleBtn, remBtn);
            const actTd = document.createElement("td");
            actTd.append(acts);
            tr.append(
                element("td", "", src.name),
                element("td", "mod-card-sub", kindLabel),
                targetTd,
                statusTd,
                actTd
            );
            sourcesRows.append(tr);
        }
    }

    async function loadExternalSources(andPoll = false) {
        try {
            const list = await invoke("console_log_sources");
            renderExternalSources(list);
            if (andPoll && list.some((s) => s.enabled)) {
                void pollExternalLogSources();
            }
        } catch { /* ignore */ }
    }

    sourceKindSel?.addEventListener("change", syncSourceKindUi);
    syncSourceKindUi();
    for (const btn of document.querySelectorAll("[data-channel-preset]")) {
        btn.addEventListener("click", () => {
            const [tag, channel] = btn.dataset.channelPreset.split("|");
            if (sourceNameIn) sourceNameIn.value = tag;
            if (sourceTargetIn) sourceTargetIn.value = channel;
        });
    }
    sourceBrowseBtn?.addEventListener("click", async () => {
        try {
            const picked = await invoke("console_pick_log_file");
            if (picked && sourceTargetIn) {
                sourceTargetIn.value = picked;
                if (sourceNameIn && !sourceNameIn.value.trim()) {
                    const base = picked.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") || "";
                    sourceNameIn.value = base.slice(0, 12);
                }
            }
        } catch (err) { show("console-sources-status", String(err)); }
    });
    byId("console-add-source-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const kind = sourceKindSel?.value || "file";
        const name = sourceNameIn?.value.trim() || "";
        const target = sourceTargetIn?.value.trim() || "";
        if (!target) return;
        show("console-sources-status", "Linking log source…");
        try {
            const updated = await invoke("console_add_log_source", { name, kind, target });
            renderExternalSources(updated);
            if (sourceNameIn) sourceNameIn.value = "";
            if (sourceTargetIn) sourceTargetIn.value = "";
            show("console-sources-status", "Linked — live tailing new log entries.");
            showToast("External log source linked", "ok", 2000);
            void pollExternalLogSources();
        } catch (err) {
            show("console-sources-status", String(err));
            showToast(String(err), "crit", 3200);
        }
    });
    byId("console-sources-btn")?.addEventListener("click", async () => {
        if (!sourcesDialog || sourcesDialog.open) return;
        show("console-sources-status", "");
        syncSourceKindUi();
        sourcesDialog.showModal();
        await loadExternalSources(false);
    });
    byId("console-sources-close-x")?.addEventListener("click", () => sourcesDialog.close());
    byId("console-sources-done")?.addEventListener("click", () => sourcesDialog.close());
    if (!panels.kind || panels.card === "console") {
        void loadExternalSources(true);
    }
    byId("clear-logs").addEventListener("click", () => {
        byId("console-box").replaceChildren();
        showToast("Console cleared", "info", 1500);
    });
    byId("copy-logs").addEventListener("click", async () => {
        const text = byId("console-box").innerText;
        try {
            await navigator.clipboard.writeText(text);
            log("Logs copied.");
            showToast("System logs copied", "ok", 1800);
        } catch {
            log("Clipboard access is unavailable.");
            showToast("Clipboard unavailable", "warn");
        }
    });
    byId("refresh").addEventListener("click", async () => {
        closeDropdowns();
        if (telemetryMode !== "live" && !partitionerPaused) {
            showToast(
                telemetryMode === "paused"
                    ? "Telemetry is paused — click Telemetry paused to resume."
                    : "Telemetry is OFF — click Telemetry off to start.",
                "warn",
                2200
            );
            return;
        }
        try {
            await invoke("refresh");
            log("Refresh requested.");
            showToast("Telemetry refreshed", "info", 1500);
        } catch (error) {
            log(String(error));
        }
    });
    byId("test-network").addEventListener("click", async (event) => {
        const button = event.currentTarget;
        button.disabled = true;
        button.textContent = "Testing…";
        log("Running DNS, ICMP, and HTTPS checks against Cloudflare.");
        try {
            const result = await invoke("test_network");
            show("lblExtIPv4", result.public_ipv4);
            show("net-failures", result.packet_loss?.toFixed(0));
            show("net-latency", result.latency_ms?.toFixed(1));
            show("net-jitter", result.jitter_ms?.toFixed(1));
            show("net-download", result.download_mbps?.toFixed(1));
            show("net-upload", result.upload_mbps?.toFixed(1));
            const emptyNote = byId("speed-metrics-empty");
            const metricsPanel = byId("speed-metrics-panel");
            if (emptyNote) emptyNote.hidden = true;
            if (metricsPanel) metricsPanel.hidden = false;
            const tintSpeed = (id, v, warn, crit) => {
                const el = byId(id);
                if (!el) return;
                el.classList.toggle("speed-crit", v != null && v >= crit);
                el.classList.toggle("speed-warn", v != null && v >= warn && v < crit);
            };
            tintSpeed("net-latency", result.latency_ms, 50, 100);
            tintSpeed("net-jitter", result.jitter_ms, 15, 30);
            tintSpeed("net-failures", result.packet_loss, 0.1, 10);
            for (const error of result.errors) log(error);
            log("Network check finished.");
            showToast(`Mesh test: ${result.latency_ms != null ? result.latency_ms.toFixed(0) + "ms · " : ""}${result.download_mbps != null ? result.download_mbps.toFixed(1) + " Mbps" : "done"}`, "ok");
        } catch (error) {
            log(String(error));
            showToast("Network mesh test failed", "crit");
        } finally {
            button.disabled = false;
            button.textContent = "Run connection test";
        }
    });

    async function showWindowMenu(point) {
        const state = await dashboardCommand("window_menu_state");
        if (!state) return;
        const commands = [
            ["restore", "Restore"],
            ["move_window", "Move"],
            ["size", "Size"],
            ["minimize", "Minimize"],
            ["maximize", "Maximize"]
        ];
        const items = commands.map(([id, name]) => ({
            id, name, disabled: !state[id],
            run: () => dashboardCommand("window_menu_action", { action: id })
        }));
        items.push({
            id: "fullscreen",
            name: isWindowFullscreen ? "Exit Full Screen (F11)" : "Full Screen (F11)",
            run: () => void toggleWindowFullscreen()
        });
        items.push({
            id: "close-window", name: "Close",
            run: () => panels.kind ? nativeWindow.close() : byId("exit").click()
        });
        const anchor = document.activeElement || document.body;
        void openContextMenu(anchor, "Window commands", items, point ?? { x: 10, y: 10 });
    }
    await tauri.event.listen("corewatch-window-menu", ({ payload }) => {
        void showWindowMenu(payload ? { x: payload.x / devicePixelRatio, y: payload.y / devicePixelRatio } : null);
    });
    document.addEventListener("keydown", (event) => {
        if (!event.altKey || event.ctrlKey || event.code !== "Space" || event.defaultPrevented) return;
        event.preventDefault();
        if (!event.repeat) void showWindowMenu();
    });
    for (const region of [headerDeck, byId("popout-toolbar")]) {
        region.addEventListener("contextmenu", (event) => {
            const control = event.target.closest("button, a, input, select, textarea");
            if (event.defaultPrevented || (control && !["minimize", "maximize", "fullscreen", "exit", "popout-minimize", "popout-maximize", "popout-fullscreen", "popout-close"].includes(control.id))) return;
            event.preventDefault();
            void showWindowMenu({ x: event.clientX, y: event.clientY });
        });
    }

    await preferences.restore();
    const updatePopouts = (targets) => {
        panels.targets = new Set(targets);
        preferences.syncPopouts();
        if (!panels.kind && panels.targets.has("tab-" + currentView)) void selectView("dashboard");
    };
    await tauri.event.listen("dashboard-popouts", (event) => updatePopouts(event.payload));
    await tauri.event.listen("dashboard-popout-navigate", (event) => {
        const { view, subview, returning } = event.payload;
        void selectView(view, subview, returning);
    });
    if (panels.kind) {
        await tauri.event.listen("dashboard-presentation-changed", () => void preferences.restore());
        const activation = panels.tab ? selectView(panels.tab, window.__corewatchPopoutSubview) : null;
        const currentPanel = panels.tab ? byId(views.find(([view]) => view === panels.tab)[2])
            : document.querySelector(`#viewDashboardGrid > [data-card-id="${CSS.escape(panels.card)}"]`);
        if (!currentPanel || currentPanel.hidden) {
            await nativeWindow.close();
            return;
        }
        await invoke("dashboard_popout_ready");
        await activation;
    } else {
        flushPendingConsoleLogs();
        await tauri.event.listen("cw-console-log", ({ payload }) => {
            if (payload?.message) log(payload.message, payload.tone || "", true);
        });
        updatePopouts(await invoke("dashboard_popouts"));
    }
    if ((!panels.kind || panels.card === "console") && preferences.isLiveSystemConsoleEnabled?.()) {
        void setLiveSystemConsole(true, false);
    }
    let revision = 0;
    let connected = false;
    let notes = new Set();
    let smokeSent = false;
    let benchmarkSent = false;
    let pollInterval = 500;
    let pollTimer = 0;
    let pollInFlight = false;
    function schedulePoll(delay) {
        clearTimeout(pollTimer);
        pollTimer = 0;
        if (!document.hidden && !pollInFlight && (telemetryMode === "live" || partitionerPaused)) {
            // Keep the native collectors at the configured rate and give the maximized
            // Dashboard's WebView extra time for input and painting between refreshes.
            const maximizedDashboard = document.documentElement.dataset.dashboardMaximized === "on"
                && !byId("viewDashboardGrid").hidden;
            pollTimer = setTimeout(() => {
                pollTimer = 0;
                void poll();
            }, delay ?? Math.max(pollInterval, maximizedDashboard ? 500 : 0));
        }
    }
    document.addEventListener("visibilitychange", () => {
        document.documentElement.dataset.pageHidden = document.hidden ? "on" : "off";
        syncLiveConsoleTimer();
        if (document.hidden) {
            clearTimeout(pollTimer);
            pollTimer = 0;
        } else if (telemetryMode === "live" || partitionerPaused) {
            schedulePoll(0);
        }
    });
    async function poll() {
        if (document.hidden || pollInFlight) return;
        pollInFlight = true;
        try {
            const sample = await invoke("snapshot", { after: revision });
            if (!panels.kind && sample.smokeTest) smokeModeActive = true;
            if (sample.pollIntervalMs !== pollInterval) {
                pollInterval = sample.pollIntervalMs;
                document.documentElement.style.setProperty("--cw-bar-transition", Math.round(pollInterval * 0.88) + "ms");
            }
            updateHeaderAlertBell(sample.unreadAlerts || 0);
            if (sample.live) renderLive(sample.live);
            if (sample.details) {
                renderDetails(sample.details, sample.smokeTest);
                revision = sample.revision;
                if (!panels.kind && autoPublicIp && !sample.smokeTest && sample.details.dns_uplink) {
                    const uplinkKey = `${sample.details.fields.ipv4 || ""}|${sample.details.fields.gateway || ""}`;
                    if (uplinkKey !== lastExtIpUplink || Date.now() - lastExtIpAt > 300000) {
                        lastExtIpUplink = uplinkKey;
                        void refreshExternalIpv4(true);
                    }
                }
                for (const note of sample.details.notes) {
                    if (!notes.has(note)) log(note);
                }
                notes = new Set(sample.details.notes);
            }
            if (sample.telemetryMode) telemetryMode = sample.telemetryMode;
            partitionerPaused = Boolean(sample.partitionerPaused);
            if (!connected && sample.live) {
                connected = true;
                setStatus(statusLabelForTelemetry());
                syncStatusTooltip();
                log("RustCoreWatch native telemetry engine connected.");
            } else if (connected) {
                const desired = statusLabelForTelemetry();
                const showingTransientError = byId("status").textContent === "Action failed. See log." && Date.now() < statusErrorUntil;
                if (byId("status").textContent !== desired && !showingTransientError) {
                    setStatus(desired);
                    syncStatusTooltip();
                }
            }
            if (!panels.kind && sample.benchmarkIdle && !benchmarkSent && sample.live && revision) {
                benchmarkSent = true;
                const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
                const measureP95FrameMs = (durationMs) => new Promise((resolve) => {
                    const deltas = [];
                    let prev = performance.now();
                    const end = prev + durationMs;
                    function step(now) {
                        deltas.push(now - prev);
                        prev = now;
                        if (now < end) requestAnimationFrame(step);
                        else {
                            deltas.sort((a, b) => a - b);
                            const idx = Math.min(deltas.length - 1, Math.floor(deltas.length * 0.95));
                            resolve(deltas.length ? deltas[idx] : 0);
                        }
                    }
                    requestAnimationFrame(step);
                });
                const stages = [];
                try {
                    for (const [stageName, settleMs, sampleMs] of [
                        ["windowed", 1500, 2200],
                        ["maximized", 1000, 2200],
                        ["micro_hud", 1000, 2000]
                    ]) {
                        await invoke("benchmark_idle_prepare", { stage: stageName });
                        await sleep(settleMs);
                        const domNodes = document.getElementsByTagName("*").length;
                        const [p95FrameMs, res] = await Promise.all([
                            measureP95FrameMs(sampleMs),
                            invoke("benchmark_idle_sample", {
                                stage: stageName,
                                durationMs: sampleMs,
                                domNodes,
                                p95FrameMs: null
                            })
                        ]);
                        res.p95FrameMs = Math.round(p95FrameMs * 100) / 100;
                        stages.push(res);
                    }
                    await invoke("benchmark_idle_finish", { stages, error: null });
                } catch (err) {
                    await invoke("benchmark_idle_finish", { stages, error: String(err) });
                }
            }
            if (!panels.kind && sample.smokeTest && !smokeSent && sample.details && revision && sample.live?.cpu_percent != null
                && byId("lblRamUsage").textContent.includes("GiB")
                && byId("lblHostName").textContent !== unavailable
                && document.querySelectorAll("[data-card-id]").length === fullDashboardLayout.order.length
                && byId("storageVolumeContainer").querySelector(".storage-tight-row")) {
                smokeSent = true;
                try {
                    const maximized = await nativeWindow.isMaximized();
                    if (maximized) {
                        await syncMaxGlyph();
                        const root = document.documentElement;
                        const previousBlur = root.dataset.cardBlur;
                        root.dataset.cardBlur = "on";
                        try {
                            const card = byId("viewDashboardGrid").querySelector(".dashboard-card");
                            if (root.dataset.dashboardMaximized !== "on" || getComputedStyle(card).backdropFilter !== "none"
                                || getComputedStyle(byId("barCpuLoad")).transitionDuration !== "0s") {
                                throw new Error("Maximized Dashboard did not reduce rendering effects.");
                            }
                        } finally {
                            if (previousBlur === undefined) delete root.dataset.cardBlur;
                            else root.dataset.cardBlur = previousBlur;
                        }
                    }
                    await verifyDashboardPreferences(tauri.core, preferences, tauri.event, maximized);
                    const initialWidth = document.body.style.width;
                    document.body.style.width = "2800px";
                    try {
                        if (document.body.getBoundingClientRect().width < 2800 || getComputedStyle(document.body).maxHeight !== "none") {
                            throw new Error("Dashboard body could not expand beyond its former size limit.");
                        }
                    } finally {
                        document.body.style.width = initialWidth;
                    }
                    const { details: full } = await invoke("snapshot", { after: 0 });
                    byId("lblDnsServers").click();
                    if (!byId("dashboard-dns-dialog").open
                        || byId("dashboard-dns-adapter").textContent !== (full.dns_uplink?.name ?? "No active IPv4 adapter")
                        || byId("dashboard-dns-ipv4").textContent !== (full.dns_uplink?.ipv4.join(", ") || "None reported")
                        || byId("dashboard-dns-apply").disabled !== true) {
                        throw new Error("Dashboard DNS dialog did not render the active adapter and IPv4 preset controls.");
                    }
                    byId("dashboard-dns-close").click();
                    for (const [field, id, label] of [["discovery", "lblDiscovery", "Network Discovery"],
                        ["sharing", "lblSharing", "File and Printer Sharing"]]) {
                        const button = byId(id);
                        const state = full.fields[field];
                        const pressed = { On: "true", Off: "false", Mixed: "mixed" }[state] ?? null;
                        if (button.textContent !== (state?.toUpperCase() ?? unavailable)
                            || button.disabled !== !state || button.getAttribute("aria-pressed") !== pressed) {
                            throw new Error(`${label} did not render its Windows firewall group state.`);
                        }
                        if (!state) continue;
                        const confirmation = byId("dashboard-dialog");
                        button.click();
                        const expected = full.fields.elevation === "Administrator" ? "all profiles, including Public" : "administrator access";
                        if (!confirmation.open || !byId("dialog-message").textContent.includes(expected)
                            || !byId("dialog-message").textContent.includes(label)) {
                            throw new Error(`${label} did not open its confirmation dialog.`);
                        }
                        confirmation.close("cancel");
                    }
                    if (full.fields.elevation === "Standard user") {
                        let rejection;
                        try {
                            await invoke("set_discovery_sharing", { group: "discovery", enabled: false });
                        } catch (error) {
                            rejection = String(error);
                        }
                        if (!rejection?.includes("Restart CoreWatch as administrator")) {
                            throw new Error("Windows Firewall controls did not report the administrator requirement.");
                        }
                    }
                    const current = full.fields;
                    if (current.nightLight && current.nightKelvin) {
                        const nightActive = current.nightLight === "On";
                        const expectedWarmth = `${nightActive ? `${current.nightWarmth}%` : "Off"} (${current.nightKelvin}K)`;
                        if (byId("night-warmth-value").textContent !== expectedWarmth || byId("night-warmth").disabled === nightActive) {
                            throw new Error("Night Light strength did not match its live Windows state.");
                        }
                    }
                    const versionEl = document.querySelector(".rust-version");
                    const versionExpectedVisible = headerDeck.dataset.headerDensity !== "minimal";
                    if (!versionEl?.textContent?.trim()
                        || (versionExpectedVisible && !versionEl.getClientRects().length)
                        || byId("lblPendingReboot").textContent !== current.pendingReboot
                        || byId("lblPendingReboot").disabled !== (current.pendingReboot !== "Yes")
                        || byId("lblPsVersion").textContent !== (current.powershell ?? "Check")
                        || byId("night-light-settings").textContent !== (current.nightLight?.toUpperCase() ?? unavailable)) {
                        throw new Error("System and display controls did not render their live readouts.");
                    }
                    const confirm = byId("dashboard-dialog");
                    if (current.telemetry) {
                        byId("lblTelemetry").click();
                        await new Promise((resolve) => setTimeout(resolve, 0));
                        if (!confirm.open || !byId("dialog-title").textContent.includes(current.elevation === "Administrator" ? "telemetry" : "administrator")) {
                            throw new Error("The telemetry control did not offer its in-app action.");
                        }
                        const closed = new Promise((resolve) => confirm.addEventListener("close", resolve, { once: true }));
                        confirm.close("cancel");
                        await closed;
                    }
                    const inlineMenu = byId("cwInlineDropdown");
                    const javaOption = byId("lblJavaVersion");
                    javaOption.scrollIntoView({ block: "nearest" });
                    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
                    javaOption.click();
                    for (let i = 0; !inlineMenu.querySelector('[data-dropdown-value="install-25"]') && i < 100; i++) {
                        await new Promise((resolve) => setTimeout(resolve, 25));
                    }
                    if (!inlineMenu.matches(":popover-open") || confirm.open || !inlineMenu.querySelector('[data-dropdown-value="install-25"]')) {
                        throw new Error(`The Java inline dropdown did not show the App Installer catalog options (open: ${inlineMenu.matches(":popover-open")}, dialog: ${confirm.open}, content: ${inlineMenu.textContent}).`);
                    }
                    closeInlineDropdown(false);
                    const sensorStatus = await invoke("cpu_sensor_status");
                    if (typeof sensorStatus.helper_available !== "boolean" || typeof sensorStatus.pawn_io !== "string") {
                        throw new Error("CPU sensor diagnostic did not report helper and driver state.");
                    }
                    const display = selectedDisplay();
                    if (display) {
                        const modes = await invoke("display_modes", { id: display.id });
                        if (modes.current_orientation > 3) throw new Error("Invalid display mode");
                        const scale = await invoke("display_scale_options", { id: display.id }).catch(() => null);
                        if (scale && !scale.available.includes(scale.current)) throw new Error("Invalid display scale options");
                        byId("lblMonOrientation").click();
                        for (let i = 0; !inlineMenu.querySelector('[data-dropdown-value="0"]') && i < 80; i++) {
                            await new Promise((resolve) => setTimeout(resolve, 25));
                        }
                        if (!inlineMenu.matches(":popover-open") || confirm.open) {
                            throw new Error("Monitor orientation did not open as an inline dropdown.");
                        }
                        closeInlineDropdown(false);
                        byId("lblMonRefresh").click();
                        for (let i = 0; !inlineMenu.querySelector(".cw-dd-item") && i < 80; i++) {
                            await new Promise((resolve) => setTimeout(resolve, 25));
                        }
                        if (!inlineMenu.matches(":popover-open") || confirm.open) {
                            throw new Error("Monitor refresh rate did not open as an inline dropdown.");
                        }
                        closeInlineDropdown(false);
                        if (scale) {
                            byId("lblMonScale").click();
                            for (let i = 0; !inlineMenu.querySelector(".cw-dd-item") && i < 80; i++) {
                                await new Promise((resolve) => setTimeout(resolve, 25));
                            }
                            if (!inlineMenu.matches(":popover-open") || confirm.open) {
                                throw new Error("Monitor scale did not open as an inline dropdown.");
                            }
                            closeInlineDropdown(false);
                        }
                    }
                    byId("lblPowerPlan").click();
                    for (let i = 0; !inlineMenu.querySelector(".cw-dd-item") && i < 80; i++) {
                        await new Promise((resolve) => setTimeout(resolve, 25));
                    }
                    if (!inlineMenu.matches(":popover-open") || confirm.open) {
                        throw new Error("Power plan did not open as an inline dropdown.");
                    }
                    closeInlineDropdown(false);
                    // Verify UltimaDiagX, WriteWatch, and Disk Map before Tasks & Ports loads tasks.css so standalone lazy CSS stays self-contained
                    await selectView("diagx");
                    const diagCounts = byId("diag-counts");
                    const diagPanelRect = byId("viewUltimaDiagXPanel")?.getBoundingClientRect();
                    if (!diagPanelRect || diagPanelRect.height < 100 || !diagCounts || getComputedStyle(diagCounts).display !== "flex") {
                        throw new Error("UltimaDiagX did not load tasks.css / diagnostics.css cleanly when opened standalone.");
                    }
                    const testCatalog = await invoke("settings_action", { action: { kind: "catalog" } });
                    await selectView("writewatch");
                    const wwRect = byId("viewWriteWatchPanel")?.getBoundingClientRect();
                    if (!wwRect || wwRect.height < 100 || !byId("ww-kpi-rate")?.textContent || !byId("ww-drives-strip")?.children.length) {
                        throw new Error("WriteWatch rendered blank or failed to render KPIs/drive strip when opened first.");
                    }
                    await selectView("diskmap", testCatalog.smokeDiskRoot);
                    const dmRect = byId("viewDiskMapPanel")?.getBoundingClientRect();
                    const dmCanvas = byId("disk-map-canvas");
                    if (!dmRect || dmRect.height < 100 || !dmCanvas || dmCanvas.width === 0
                        || Number(byId("disk-map-treemap").dataset.tileCount || 0) === 0
                        || !byId("disk-map-rows").querySelector("tr") || !byId("disk-map-status").textContent.includes("items shown")) {
                        throw new Error("Disk Map rendered blank or failed to render totals, rows, and Canvas treemap when opened first.");
                    }
                    const dmInsights = byId("disk-map-insights");
                    if (!dmInsights || dmInsights.hidden
                        || dmInsights.getBoundingClientRect().bottom > byId("disk-map-treemap").getBoundingClientRect().top + 2) {
                        throw new Error("Disk Map Largest Offenders card did not lead above the treemap.");
                    }
                    document.querySelector('[data-disk-mode="extensions"]').click();
                    if (!byId("disk-map-rows").textContent.includes(".js") || !byId("disk-map-treemap").hidden) {
                        throw new Error("Disk Map did not switch to the extension breakdown.");
                    }
                    await selectView("network", "adapters");
                    const adapters = byId("adapterInterfaceContainer");
                    if (!adapters.querySelector(".network-adapter-card, .driver-text-node")) {
                        throw new Error("Network adapter UI did not render");
                    }
                    const [first, second] = adapters.querySelectorAll(".network-adapter-card");
                    if (second && second.getBoundingClientRect().top < first.getBoundingClientRect().bottom) {
                        throw new Error("Network adapter cards did not use separate rows.");
                    }
                    if (adapters.scrollWidth > adapters.clientWidth + 1) {
                        throw new Error("Network adapter cards overflowed horizontally.");
                    }
                    await selectView("network", "diagnostics");
                    await networkView.runOrderedCheck();
                    if (byId("netOrderedStages").querySelectorAll(".net-stage-card.is-pass").length !== 4) {
                        throw new Error("Ordered 4-stage network check did not render 4 passing stage cards.");
                    }
                    await invoke("network_dropout_start", { windowMins: 5, intervalMs: 1000, target: "127.0.0.1" });
                    await new Promise((r) => setTimeout(r, 150));
                    const dropSnap = await invoke("network_dropout_status");
                    const dropExport = await invoke("network_dropout_export", { redacted: true });
                    await invoke("network_dropout_stop");
                    if (!dropSnap.target || !dropExport.includes("Intermittent Dropout Report")) {
                        throw new Error("Network Dropout Recorder did not capture or export redacted report.");
                    }
                    await selectView("network", "wifiroutes");
                    if (!byId("netRoutesContainer").querySelector("pre")) throw new Error("Routes pane did not render");
                    const diagnostic = await invoke("run_network_diagnostic", { request: { kind: "ping", target: "127.0.0.1" } });
                    renderDiagnostic(diagnostic);
                    if (!diagnostic.replies.some((reply) => reply.status === 0)) throw new Error("Loopback ICMP failed");
                    await selectView("tasks");
                    if (!byId("viewTasksPortsPanel").getClientRects().length || !byId("tasks-rows").querySelector("tr")) throw new Error("Tasks & Ports did not render local processes.");
                    document.querySelector('[data-task-pane="service"]').click();
                    if (!byId("tasks-rows").querySelector("tr select")) throw new Error("Tasks & Ports did not render Windows services.");
                    document.querySelector('[data-task-pane="socket"]').click();
                    if (!byId("tasks-rows").querySelector("tr") || !byId("tasks-status").textContent.includes("sockets")) throw new Error("Tasks & Ports did not render sockets.");
                    await selectView("dashboard");
                    if (latestTopProcess) {
                        byId("lblTopProcess").click();
                        if (!byId("dashboard-dialog").open || !byId("dialog-message").textContent.includes("Top RAM")) {
                            throw new Error("The Top Process action did not open its sampled details.");
                        }
                        byId("dashboard-dialog").close("cancel");
                    }
                    await selectView("diagx", latestCrash?.key);
                    if (!byId("viewUltimaDiagXPanel").getClientRects().length || byId("diag-channels").childElementCount !== 10
                        || !byId("diag-status").textContent.includes("events")) {
                        throw new Error("UltimaDiagX did not render its live channel report.");
                    }
                    const code = await invoke("diagnostics_code", { input: "0x80070005" });
                    if (code.family !== "Win32 HRESULT" || !code.message) throw new Error("Windows code translation failed.");
                    if (latestCrash) {
                        const record = await invoke("diagnostics_event", { key: latestCrash.key });
                        if (record?.key.record !== latestCrash.key.record || byId("diag-detail").hidden
                            || !byId("diag-detail-facts").textContent.includes(`Record ${record.key.record}`)) {
                            throw new Error("UltimaDiagX did not resolve the dashboard's exact crash record.");
                        }
                        const marked = await invoke("diagnostics_mark", { key: record.key, solved: true });
                        if (!marked.some((key) => key.record === record.key.record && key.channel === record.key.channel)) throw new Error("Solving the event did not persist.");
                        const restored = await invoke("diagnostics_mark", { key: record.key, solved: false });
                        if (restored.length) throw new Error("Restoring the event did not clear the saved mark.");
                    }
                    await selectView("dashboard");
                    // Verify Disk Partitioner trigger button lazy-loads, pauses, and resumes live telemetry cleanly
                    byId("btnOpenDiskPartitioner").click();
                    for (let i = 0; i < 240 && (!byId("diskPartitionerModal").matches(":popover-open") || diskPartitioner.isBusy()); i++) {
                        await new Promise((r) => setTimeout(r, 50));
                    }
                    const pausedSnap = await invoke("snapshot", { after: revision });
                    const dpModal = byId("diskPartitionerModal");
                    if (!pausedSnap.telemetryPaused || !dpModal.matches(":popover-open")) {
                        throw new Error("Disk Partitioner button did not lazy-load and pause live telemetry while open.");
                    }
                    const dpRect = dpModal.getBoundingClientRect();
                    if (window.innerWidth >= 900 && dpRect.width < 700) {
                        throw new Error(`Disk Partitioner opened too narrow (${Math.round(dpRect.width)}px) — modules-hub.css failed to apply.`);
                    }
                    if (!dpModal.querySelector(".dp-resize-se") || !byId("dpMaximizeBtn")) {
                        throw new Error("Disk Partitioner resize handle or Expand button missing.");
                    }
                    byId("dpMaximizeBtn").click();
                    if (!dpModal.classList.contains("is-maximized")) {
                        throw new Error("Disk Partitioner Expand button did not maximize modal.");
                    }
                    byId("dpMaximizeBtn").click();
                    await diskPartitioner.close();
                    const resumedSnap = await invoke("snapshot", { after: revision });
                    if (resumedSnap.telemetryPaused) {
                        throw new Error("Disk Partitioner did not resume live telemetry when closed.");
                    }
                    // Verify Live Telemetry pill cycles Live (green) -> Paused (yellow) -> Off (red) -> Live (green)
                    await applyTelemetryMode("paused", false);
                    const telPaused = await invoke("snapshot", { after: revision });
                    if (telPaused.telemetryMode !== "paused" || !byId("status").classList.contains("is-paused")) {
                        throw new Error("Telemetry pill did not enter Paused (yellow) state.");
                    }
                    await applyTelemetryMode("off", false);
                    const telOff = await invoke("snapshot", { after: revision });
                    if (telOff.telemetryMode !== "off" || !byId("status").classList.contains("is-off")) {
                        throw new Error("Telemetry pill did not enter Off (red) state.");
                    }
                    await applyTelemetryMode("live", false);
                    const telLive = await invoke("snapshot", { after: revision });
                    if (telLive.telemetryMode !== "live" || !byId("status").classList.contains("is-live")) {
                        throw new Error("Telemetry pill did not resume Live (green) state.");
                    }
                    // Verify Sidebar collapse/expand + Header More menu Escape close + window lock round-trip
                    const sbEl = byId("cwSidebar");
                    const sbBtn = byId("btnSidebarToggle");
                    if (sbEl && sbBtn) {
                        const wasCol = sbEl.classList.contains("is-collapsed");
                        sbBtn.click();
                        if (sbEl.classList.contains("is-collapsed") === wasCol) {
                            throw new Error("Sidebar toggle button did not toggle collapsed state.");
                        }
                        sbBtn.click();
                    }
                    byId("btnHeaderMore")?.click();
                    if (!byId("navHeaderMoreMenu")?.classList.contains("open")) {
                        throw new Error("Header More dropdown menu did not open properly.");
                    }
                    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
                    if (byId("navHeaderMoreMenu")?.classList.contains("open")) {
                        throw new Error("Header More dropdown menu did not close on Escape.");
                    }
                    await invoke("set_window_lock_mode", { mode: "position" });
                    await invoke("set_window_lock_mode", { mode: "all" });
                    await invoke("set_window_lock_mode", { mode: "none" });
                    // Verify newly translated native Rust module views (lazy templates + dynamic JS/CSS)
                    const viewPanels = new Map(views.map(([v, , p]) => [v, p]));
                    for (const viewName of ["wifianalyzer", "creatorstudio", "profiles", "startup", "alerts", "snapshots", "backupsync", "battery", "security", "docker", "wsl", "sshcerts", "homelab", "apps", "appstore", "devices", "organizer", "writewatch", "github", "jira", "sharing", "gamepad", "gamingdevices", "rgbstudio", "thermal", "plugins", "winsystem"]) {
                        await selectView(viewName);
                        const panelEl = byId(viewPanels.get(viewName));
                        if (!panelEl || !panelEl.getClientRects().length) {
                            throw new Error(`Module view '${viewName}' panel did not become visible.`);
                        }
                        if (viewName === "winsystem") {
                            if (!byId("ws-grid")?.children.length) {
                                throw new Error("Windows System did not render preference cards.");
                            }
                        }
                        if (viewName === "creatorstudio") {
                            if (!byId("cs-readiness-grid")?.children.length || !byId("cs-deck-grid")?.children.length) {
                                throw new Error("Creator Studio did not render Go-Live readiness checks and Virtual Control Deck.");
                            }
                        }
                        if (viewName === "wifianalyzer") {
                            const waRows = byId("wifi-rows");
                            const waPill = panelEl.querySelector(".mod-filter-pill");
                            if (!waRows || !waRows.children.length) {
                                throw new Error("Wi-Fi Analyzer did not initialize or render its table state.");
                            }
                            if (!waPill || parseFloat(getComputedStyle(waPill).borderTopLeftRadius || "0") < 10) {
                                throw new Error("Wi-Fi Analyzer stylesheet (modules-hub.css) did not apply to filter pills.");
                            }
                        }
                        if (viewName === "homelab") {
                            for (const [tabId, paneId, label] of [
                                ["homelab-tab-proxmox", "homelab-pane-proxmox", "Proxmox VE"],
                                ["homelab-tab-truenas", "homelab-pane-truenas", "TrueNAS"],
                                ["homelab-tab-ha", "homelab-pane-ha", "Home Assistant"],
                                ["homelab-tab-opnsense", "homelab-pane-opnsense", "OPNsense"]
                            ]) {
                                byId(tabId)?.click();
                                if (!byId(paneId) || byId(paneId).hidden) {
                                    throw new Error(`Homelab ${label} workspace sub-tab did not activate.`);
                                }
                            }
                            byId("homelab-tab-mesh")?.click();
                        }
                        if (viewName === "devices") {
                            const devWrap = panelEl.querySelector(".mod-table-wrap");
                            const devH = devWrap?.getBoundingClientRect().height || 0;
                            if (!devWrap || devH < Math.floor(window.innerHeight * 0.45)) {
                                throw new Error(`Devices & Drivers table wrap did not expand to fill viewport height (${Math.round(devH)}px of ${window.innerHeight}px).`);
                            }
                        }
                        if (viewName === "writewatch" && (!byId("ww-kpi-rate")?.textContent || !byId("ww-drives-strip")?.children.length)) {
                            throw new Error("WriteWatch did not render live write KPIs and drive wear strip.");
                        }
                        if (viewName === "rgbstudio" && (!byId("rgb-presets-list")?.querySelector(".rgb-preset-chip") || !byId("rgb-effects-grid")?.querySelector(".rgb-effect-btn"))) {
                            throw new Error("RGB Studio did not render its effects and lighting presets.");
                        }
                        if (viewName === "thermal" && (!byId("thermal-overall-pill") || !byId("thermal-aio-strip")?.textContent.includes("AIO")
                            || byId("thermal-providers-bar").querySelectorAll(".thermal-provider-pill").length !== 6)) {
                            throw new Error("Thermal & Cooling Lab did not render its health, AIO, and 6 hybrid provider badges.");
                        }
                    }
                    await selectView("dashboard");
                    if (byId("tabViewHost")?.childElementCount !== 0) {
                        throw new Error("Lazy tab host did not unmount inactive tab panels when returning to Dashboard.");
                    }
                    // Verify vertical-only resize handles on all frames, Network sub-sections & MAC cell, and Live System Console toggle
                    if (document.querySelectorAll("#viewDashboardGrid > .dashboard-card > .card-resize-handle").length !== fullDashboardLayout.order.length) {
                        throw new Error("Vertical resize handles were not attached to all dashboard cards.");
                    }
                    await setLiveSystemConsole(true, false);
                    if (!byId("console-live-toggle").classList.contains("is-on") || !byId("console-box").querySelector(".log-sys")) {
                        throw new Error("Live System Console mode did not activate and append live entries.");
                    }
                    await setLiveSystemConsole(false, false);
                    if (byId("console-live-toggle").classList.contains("is-on")) {
                        throw new Error("Live System Console mode did not turn off cleanly.");
                    }
                    // Verify Launch Privilege Mode setting round-trip and First-Launch Setup Wizard all 4 steps
                    byId("preferences-toggle").click();
                    byId("settings-tab-general").click();
                    const adminPrivRadio = document.querySelector('input[name="cwLaunchPrivilege"][value="admin"]');
                    const userPrivRadio = document.querySelector('input[name="cwLaunchPrivilege"][value="user"]');
                    if (!adminPrivRadio || !userPrivRadio) {
                        throw new Error("Launch Privilege Mode radios were missing from Settings -> General.");
                    }
                    adminPrivRadio.click();
                    await preferences.settled();
                    if (!(await invoke("dashboard_preferences")).settings.general.runAsAdmin) {
                        throw new Error("Launch Privilege Mode (Administrator) did not round-trip through IPC.");
                    }
                    userPrivRadio.click();
                    await preferences.settled();
                    if ((await invoke("dashboard_preferences")).settings.general.runAsAdmin) {
                        throw new Error("Launch Privilege Mode (Standard User) did not restore through IPC.");
                    }
                    await preferences.openSetupWizard(0);
                    const wizard = byId("cwSetupWizard");
                    if (!wizard.open || wizard.querySelectorAll("[data-wizard-theme]").length !== appearancePalettes.length) {
                        throw new Error(`Setup Wizard Step 1 did not render all ${appearancePalettes.length} theme presets.`);
                    }
                    byId("cwWizardNext").click();
                    if (wizard.querySelectorAll("[data-wizard-layout]").length !== 5 || wizard.querySelectorAll(".cw-wizard-card-row").length !== fullDashboardLayout.order.length) {
                        throw new Error("Setup Wizard Step 2 did not render all 5 layout presets and telemetry cards.");
                    }
                    byId("cwWizardNext").click();
                    if (wizard.querySelectorAll("[data-wizard-priv]").length !== 2 || wizard.querySelectorAll("[data-wizard-poll]").length !== 3) {
                        throw new Error("Setup Wizard Step 3 did not render privilege mode and telemetry options.");
                    }
                    byId("cwWizardNext").click();
                    if (wizard.querySelectorAll("[data-wizard-module]").length !== testCatalog.modules.length) {
                        throw new Error("Setup Wizard Step 4 did not render every module in the catalog.");
                    }
                    preferences.closeSetupWizardWithoutSave();
                    if (wizard.open) {
                        throw new Error("Setup Wizard did not close cleanly.");
                    }
                    // Verify lazy-loaded Micro-HUD Configurator dialog & HUD-only FPS metric
                    await openHudSetup();
                    const hudDlg = byId("hudSetupDialog");
                    if (!hudDlg?.open || hudDlg.querySelectorAll(".hud-metric-row").length !== 9
                        || !hudDlg.textContent.includes("HUD-ONLY")) {
                        throw new Error("Micro-HUD Setup screen did not render all 9 modular metrics and HUD-ONLY FPS badge.");
                    }
                    hudDlg.close();
                    // Verify optional Quick Health layout preset & On-Demand Slowdown Check + Before/After diff
                    document.querySelector('[data-layout-preset="quickhealth"]')?.click();
                    const qhBar = byId("dashboard-attention-bar");
                    if (!qhBar || qhBar.hidden || !byId("layout-toggle")) {
                        throw new Error("Quick Health layout preset did not surface Needs Attention / Quick Health bar.");
                    }
                    document.querySelector('[data-layout-preset="full"]')?.click();
                    await openSlowdownCheck(false);
                    if (!slowdownModal?.open || !byId("sd-score")?.textContent.includes("/100")) {
                        throw new Error("On-Demand Slowdown Check modal did not open and score live system state.");
                    }
                    await openSlowdownCheck(true);
                    if (byId("sd-diffs-wrap")?.hidden || !byId("sd-diffs")?.children.length) {
                        throw new Error("Slowdown Check Re-check did not render Before vs After verification deltas.");
                    }
                    renderSlowdownReport({
                        ...lastSlowdownReport,
                        baseline: { ...lastSlowdownReport.baseline, cpuTempC: 54.5 }
                    });
                    if (!byId("sd-kpis")?.textContent.includes(formatTempDisplay(54.5))) {
                        throw new Error("Slowdown Check KPI grid did not format non-null CPU temperature.");
                    }
                    slowdownModal.close();
                    if (smokeErrors.length) {
                        throw new Error("Runtime JS/console errors detected: " + smokeErrors.join(" | "));
                    }
                    await invoke("finish_dashboard_smoke", { error: null });
                } catch (error) {
                    await invoke("finish_dashboard_smoke", { error: String(error) });
                }
            }
        } catch (error) {
            if (connected || byId("status").textContent !== "Telemetry connection error") log(String(error));
            connected = false;
            setStatus("Telemetry connection error");
            if (smokeModeActive) {
                invoke("finish_dashboard_smoke", { error: "poll() error: " + String(error) }).catch(() => {});
            }
        } finally {
            pollInFlight = false;
        }
        schedulePoll();
    }
    await poll();
}

document.addEventListener("DOMContentLoaded", () => {
    start().catch((err) => {
        const msg = `start() failed: ${String(err)}`;
        smokeErrors.push(msg);
        const api = window.__TAURI__;
        if (document.documentElement.dataset.popoutKind) {
            void api?.window?.getCurrentWindow().close().catch(() => {});
        } else {
            void api?.core?.invoke("finish_dashboard_smoke", { error: msg }).catch(() => {});
        }
    });
});
