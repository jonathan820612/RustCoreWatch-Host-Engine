"use strict";

function createWifiAnalyzer(invoke) {
    let report = null;
    let spectrumBand = "2.4";
    let tableBand = "all";
    let sortCol = "rssi";
    let sortDir = "desc";
    let liveOn = false;
    let liveTimer = null;
    let scanning = false;
    let redrawRaf = 0;
    let trackedBssid = "";
    let trackedSsid = "";
    const surveyHistory = []; // { ts, rssi, ssid }

    const COLORS = [
        "#38bdf8", "#a78bfa", "#34d399", "#fbbf24", "#f472b6",
        "#fb7185", "#22d3ee", "#c084fc", "#4ade80", "#fb923c"
    ];
    const hashColor = (str) => {
        let h = 0;
        for (let i = 0; i < str.length; i++) h = ((h << 5) - h + str.charCodeAt(i)) | 0;
        return COLORS[Math.abs(h) % COLORS.length];
    };
    const pill = (text, tone = "neutral") => element("span", `diag-pill diag-${tone}`, text);
    const isStreamer = () => document.documentElement.dataset.streamerMode === "on";
    const safeSsid = (n, idx = 0) => (isStreamer() ? (n?.connected ? "Connected Wi-Fi" : `Wi-Fi #${idx + 1}`) : (n?.ssid || "(Hidden SSID)"));
    const safeBssid = (bssid) => (isStreamer() ? "••:••:••:••:••:••" : (bssid || "—"));
    const kpiChip = (label, val, tone = "") => {
        const chip = element("span", "mod-kpi-chip" + (tone ? ` tone-${tone}` : ""));
        chip.append(document.createTextNode(label + ": "), element("strong", "", String(val)));
        return chip;
    };

    function readThemeColors() {
        const cs = getComputedStyle(document.documentElement);
        const pick = (name, fallback) => cs.getPropertyValue(name).trim() || fallback;
        return {
            textPrimary: pick("--cw-text-primary", "#e2e8f0"),
            textMuted: pick("--cw-text-muted", "#94a3b8"),
            border: pick("--cw-border", "rgba(148, 163, 184, 0.22)"),
            accent: pick("--cw-accent-light", "#38bdf8"),
            accentRgb: pick("--cw-accent-rgb", "56, 189, 248")
        };
    }

    function syncLiveUi() {
        const btn = byId("wifi-live-btn");
        const lbl = byId("wifi-live-label");
        if (btn) {
            btn.classList.toggle("is-on", liveOn);
            btn.classList.toggle("is-live", liveOn);
            btn.setAttribute("aria-pressed", String(liveOn));
        }
        if (lbl) lbl.textContent = liveOn ? "Live Survey: ON" : "Live Survey: OFF";
    }

    function stopLive() {
        liveOn = false;
        if (liveTimer) {
            clearInterval(liveTimer);
            liveTimer = null;
        }
        syncLiveUi();
    }

    function drawSpectrum() {
        const canvas = byId("wifi-spectrum-canvas");
        if (!canvas || !canvas.clientWidth) return;
        const theme = readThemeColors();
        const ctx = canvas.getContext("2d");
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const w = Math.max(300, canvas.clientWidth);
        const h = Math.max(180, canvas.clientHeight || 215);
        if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
            canvas.width = Math.round(w * dpr);
            canvas.height = Math.round(h * dpr);
        }
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, w, h);

        const padL = 46, padR = 16, padT = 20, padB = 26;
        const plotW = w - padL - padR;
        const plotH = h - padT - padB;
        const minDbm = -100, maxDbm = -25;
        const yForDbm = (dbm) => {
            const clamped = Math.max(minDbm, Math.min(maxDbm, dbm));
            return padT + plotH * (1 - (clamped - minDbm) / (maxDbm - minDbm));
        };

        // Horizontal dBm grid
        ctx.strokeStyle = theme.border;
        ctx.lineWidth = 1;
        ctx.fillStyle = theme.textMuted;
        ctx.font = "10px Consolas, monospace";
        ctx.textAlign = "right";
        for (const dbm of [-30, -50, -70, -90]) {
            const y = Math.round(yForDbm(dbm)) + 0.5;
            ctx.beginPath();
            ctx.moveTo(padL, y);
            ctx.lineTo(w - padR, y);
            ctx.stroke();
            ctx.fillText(`${dbm}`, padL - 7, y + 3);
        }
        ctx.fillText("dBm", padL - 7, padT - 6);

        const bandRange = spectrumBand === "2.4"
            ? { minCh: 0, maxCh: 15, ticks: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] }
            : spectrumBand === "5"
                ? { minCh: 30, maxCh: 173, ticks: [36, 44, 52, 60, 100, 116, 132, 149, 157, 165] }
                : { minCh: 1, maxCh: 233, ticks: [1, 33, 65, 97, 129, 161, 193, 225] };
        const xForCh = (ch) => padL + plotW * ((ch - bandRange.minCh) / (bandRange.maxCh - bandRange.minCh));

        // Channel ticks
        ctx.textAlign = "center";
        for (const ch of bandRange.ticks) {
            const x = Math.round(xForCh(ch)) + 0.5;
            ctx.beginPath();
            ctx.moveTo(x, padT);
            ctx.lineTo(x, padT + plotH);
            ctx.stroke();
            ctx.fillText(String(ch), x, h - 8);
        }

        const nets = (report?.networks || []).filter((n) => n.band === spectrumBand && n.channel > 0);
        if (!nets.length) {
            ctx.fillStyle = theme.textMuted;
            ctx.font = "12px 'Segoe UI', system-ui, sans-serif";
            ctx.textAlign = "center";
            ctx.fillText(
                report ? `No ${spectrumBand} GHz access points detected` : "Waiting for Wi-Fi scan…",
                padL + plotW / 2,
                padT + plotH / 2
            );
        } else {
            const baseY = padT + plotH;
            // Draw weakest first so connected & strongest sit on top
            const ordered = [...nets].sort((a, b) => (a.connected ? 1 : 0) - (b.connected ? 1 : 0) || a.rssiDbm - b.rssiDbm);
            for (const n of ordered) {
                const halfSpan = spectrumBand === "2.4"
                    ? (n.widthMhz >= 40 ? 4 : 2.1)
                    : Math.max(2, (n.widthMhz / 20) * 2);
                const x1 = Math.max(padL, xForCh(n.channel - halfSpan));
                const x2 = Math.min(w - padR, xForCh(n.channel + halfSpan));
                const cx = xForCh(n.channel);
                const topY = yForDbm(n.rssiDbm);
                const color = n.connected ? "#22c55e" : hashColor(n.bssid);

                ctx.beginPath();
                ctx.moveTo(x1, baseY);
                ctx.quadraticCurveTo(x1 + (cx - x1) * 0.25, topY, cx, topY);
                ctx.quadraticCurveTo(x2 - (x2 - cx) * 0.25, topY, x2, baseY);
                ctx.closePath();
                const grad = ctx.createLinearGradient(0, topY, 0, baseY);
                grad.addColorStop(0, color + (n.connected ? "4d" : "30"));
                grad.addColorStop(1, color + "06");
                ctx.fillStyle = grad;
                ctx.fill();
                ctx.strokeStyle = color;
                ctx.lineWidth = n.connected ? 2.4 : 1.4;
                ctx.stroke();

                if (n.connected || n.rssiDbm >= -75) {
                    ctx.fillStyle = n.connected ? "#4ade80" : color;
                    ctx.font = (n.connected ? "bold " : "") + "10px Consolas, monospace";
                    ctx.textAlign = "center";
                    const shownName = safeSsid(n, ordered.indexOf(n));
                    const lbl = shownName.length > 16 ? shownName.slice(0, 15) + "…" : shownName;
                    ctx.fillText(lbl, cx, Math.max(padT + 10, topY - 5));
                }
            }
        }

        const recEl = byId("wifi-best-channels");
        if (recEl) {
            const bandRecs = (report?.recommendations || [])
                .filter((r) => r.band === spectrumBand)
                .sort((a, b) => b.score - a.score)
                .slice(0, 5);
            recEl.replaceChildren(...bandRecs.map((r) =>
                kpiChip(`Ch ${r.channel}`, `${r.label} (${r.score})`, r.score >= 80 ? "ok" : r.score >= 50 ? "warn" : "crit")
            ));
        }
    }

    function drawSurvey() {
        const canvas = byId("wifi-survey-canvas");
        if (!canvas || !canvas.clientWidth) return;
        const theme = readThemeColors();
        const ctx = canvas.getContext("2d");
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const w = Math.max(240, canvas.clientWidth);
        const h = Math.max(180, canvas.clientHeight || 215);
        if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
            canvas.width = Math.round(w * dpr);
            canvas.height = Math.round(h * dpr);
        }
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, w, h);

        const padL = 46, padR = 16, padT = 20, padB = 22;
        const plotW = w - padL - padR;
        const plotH = h - padT - padB;
        const minDbm = -100, maxDbm = -25;
        const yForDbm = (dbm) => padT + plotH * (1 - (Math.max(minDbm, Math.min(maxDbm, dbm)) - minDbm) / (maxDbm - minDbm));

        ctx.strokeStyle = theme.border;
        ctx.lineWidth = 1;
        ctx.fillStyle = theme.textMuted;
        ctx.font = "10px Consolas, monospace";
        ctx.textAlign = "right";
        for (const dbm of [-30, -50, -70, -90]) {
            const y = Math.round(yForDbm(dbm)) + 0.5;
            ctx.beginPath();
            ctx.moveTo(padL, y);
            ctx.lineTo(w - padR, y);
            ctx.stroke();
            ctx.fillText(`${dbm}`, padL - 7, y + 3);
        }
        ctx.fillText("dBm", padL - 7, padT - 6);

        if (!surveyHistory.length) {
            ctx.fillStyle = theme.textMuted;
            ctx.textAlign = "center";
            ctx.font = "11.5px 'Segoe UI', system-ui, sans-serif";
            if (!report?.active) {
                ctx.fillText("Wi-Fi adapter is not connected to an AP", padL + plotW / 2, padT + plotH / 2 - 8);
                ctx.font = "10.5px 'Segoe UI', system-ui, sans-serif";
                ctx.fillText("Click any AP below or turn Live Survey ON to track a nearby signal", padL + plotW / 2, padT + plotH / 2 + 10);
            } else {
                ctx.fillText("Turn on Live Survey or click Scan Wi-Fi to plot connected AP RSSI over time", padL + plotW / 2, padT + plotH / 2);
            }
            return;
        }

        const n = surveyHistory.length;
        const baseY = padT + plotH;
        const xForIdx = (i) => padL + (n === 1 ? plotW * 0.5 : (plotW * i) / (n - 1));

        // Translucent area fill under the line
        if (n > 1) {
            ctx.beginPath();
            surveyHistory.forEach((pt, i) => {
                const x = xForIdx(i);
                const y = yForDbm(pt.rssi);
                if (i === 0) ctx.moveTo(x, y);
                else ctx.lineTo(x, y);
            });
            ctx.lineTo(xForIdx(n - 1), baseY);
            ctx.lineTo(xForIdx(0), baseY);
            ctx.closePath();
            const grad = ctx.createLinearGradient(0, padT, 0, baseY);
            grad.addColorStop(0, `rgba(${theme.accentRgb}, 0.34)`);
            grad.addColorStop(1, `rgba(${theme.accentRgb}, 0.02)`);
            ctx.fillStyle = grad;
            ctx.fill();
        }

        // Line path
        ctx.beginPath();
        surveyHistory.forEach((pt, i) => {
            const x = xForIdx(i);
            const y = yForDbm(pt.rssi);
            if (i === 0) ctx.moveTo(x, y);
            else ctx.lineTo(x, y);
        });
        ctx.strokeStyle = theme.accent;
        ctx.lineWidth = 2;
        ctx.stroke();

        // Live endpoint dot + current dBm callout
        const last = surveyHistory[n - 1];
        const lx = xForIdx(n - 1);
        const ly = yForDbm(last.rssi);
        ctx.beginPath();
        ctx.arc(lx, ly, 4, 0, Math.PI * 2);
        ctx.fillStyle = theme.accent;
        ctx.fill();
        ctx.fillStyle = theme.textPrimary;
        ctx.font = "bold 10px Consolas, monospace";
        ctx.textAlign = lx > w - 70 ? "right" : "left";
        ctx.fillText(`${last.rssi} dBm`, lx + (lx > w - 70 ? -8 : 8), Math.max(padT + 10, ly - 5));

        const minR = Math.min(...surveyHistory.map((p) => p.rssi));
        const maxR = Math.max(...surveyHistory.map((p) => p.rssi));
        const sub = byId("wifi-survey-sub");
        if (sub) sub.textContent = `${last.ssid || "Active AP"} · Now ${last.rssi} dBm (Min ${minR} / Max ${maxR} dBm · ${n} sample${n === 1 ? "" : "s"})`;
    }

    function scheduleRedraw() {
        if (redrawRaf) return;
        redrawRaf = requestAnimationFrame(() => {
            redrawRaf = 0;
            drawSpectrum();
            drawSurvey();
        });
    }

    function compareNetworks(a, b) {
        const mult = sortDir === "asc" ? 1 : -1;
        if (sortCol === "rssi") {
            if (a.connected !== b.connected) return a.connected ? -1 : 1;
            return (a.rssiDbm - b.rssiDbm) * mult;
        }
        if (sortCol === "channel") return (a.channel - b.channel) * mult;
        if (sortCol === "band") return (parseFloat(a.band || "0") - parseFloat(b.band || "0")) * mult;
        const field = sortCol === "bssid" ? "bssid" : sortCol === "phy" ? "phy" : sortCol === "security" ? "security" : "ssid";
        return String(a[field] || "").localeCompare(String(b[field] || ""), undefined, { sensitivity: "base" }) * mult;
    }

    function syncSortHeaders() {
        const ths = document.querySelectorAll("#wifi-ap-table thead th[data-sort]");
        for (const th of ths) {
            const match = th.dataset.sort === sortCol;
            th.classList.toggle("sort-asc", match && sortDir === "asc");
            th.classList.toggle("sort-desc", match && sortDir === "desc");
        }
    }

    function renderTable() {
        const tbody = byId("wifi-rows");
        if (!tbody) return;
        const q = (byId("wifi-search")?.value || "").trim().toLowerCase();
        const allNets = report?.networks || [];
        const rows = allNets.filter((n) => {
            if (tableBand !== "all" && n.band !== tableBand) return false;
            return !q
                || n.ssid.toLowerCase().includes(q)
                || n.bssid.toLowerCase().includes(q)
                || n.vendor.toLowerCase().includes(q)
                || String(n.channel).includes(q)
                || n.security.toLowerCase().includes(q);
        }).sort(compareNetworks);

        const countEl = byId("wifi-ap-count");
        if (countEl) {
            countEl.textContent = allNets.length
                ? `Showing ${rows.length} of ${allNets.length} AP${allNets.length === 1 ? "" : "s"}`
                : "";
        }

        tbody.replaceChildren();
        if (!rows.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", report ? "No matching Wi-Fi access points." : "Click Scan Wi-Fi to enumerate nearby networks.");
            td.colSpan = 7;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (let rIdx = 0; rIdx < rows.length; rIdx++) {
            const n = rows[rIdx];
            const tr = document.createElement("tr");
            if (n.connected) tr.className = "wifi-row-connected";

            const dispSsid = safeSsid(n, rIdx);
            const dispBssid = safeBssid(n.bssid);
            const ssidTd = document.createElement("td");
            const ssidWrap = element("div", "wifi-ssid-cell");
            ssidWrap.append(element("strong", "", dispSsid));
            if (n.connected) ssidWrap.append(pill("CONNECTED", "ok"));
            ssidTd.append(ssidWrap);

            const bssidTd = document.createElement("td");
            bssidTd.append(
                element("div", "mod-mono", dispBssid),
                element("div", "mod-card-sub", n.vendor || "Unknown")
            );

            const sigTone = n.rssiDbm >= -60 ? "ok" : n.rssiDbm >= -75 ? "warn" : "crit";
            const sigTd = document.createElement("td");
            const sigWrap = element("div", "wifi-sig-cell");
            const bar = element("span", "wifi-sig-bar");
            const fill = element("span", `wifi-sig-fill tone-${sigTone}`);
            fill.style.width = `${Math.max(4, Math.min(100, Number(n.signalPct) || 0))}%`;
            bar.append(fill);
            sigWrap.append(bar, pill(`${n.rssiDbm} dBm (${n.signalPct}%)`, sigTone));
            sigTd.append(sigWrap);

            const secTd = document.createElement("td");
            secTd.append(pill(n.security, n.securityRisk ? "crit" : "neutral"));

            tr.append(
                ssidTd,
                bssidTd,
                element("td", "", n.band === "—" ? "—" : `${n.band} GHz`),
                element("td", "mod-mono", n.channel ? `Ch ${n.channel} (${n.widthMhz} MHz)` : "—"),
                sigTd,
                element("td", "mod-card-sub", n.phy),
                secTd
            );
            tr.style.cursor = "pointer";
            tr.title = "Click to track this AP in Live Signal Survey";
            tr.addEventListener("click", (ev) => {
                if (ev.target.closest("button, a, input")) return;
                trackedBssid = n.bssid;
                trackedSsid = n.ssid;
                surveyHistory.length = 0;
                surveyHistory.push({ ts: Date.now(), rssi: n.rssiDbm, ssid: n.ssid });
                drawSurvey();
                window.showToast?.(`Tracking ${dispSsid} in Live Signal Survey`, "ok");
            });
            if (typeof bindContextMenu === "function") {
                bindContextMenu(tr, `${dispSsid} actions`, () => [
                    {
                        id: "track-ap",
                        name: "📡 Track in Live Survey",
                        run: () => {
                            trackedBssid = n.bssid;
                            trackedSsid = n.ssid;
                            surveyHistory.length = 0;
                            surveyHistory.push({ ts: Date.now(), rssi: n.rssiDbm, ssid: n.ssid });
                            drawSurvey();
                            window.showToast?.(`Tracking ${dispSsid} in Live Signal Survey`, "ok");
                        }
                    },
                    { id: "copy-bssid", name: "📋 Copy BSSID", run: () => { if (isStreamer()) { window.showToast?.("Censored in Streamer Mode", "warn"); return; } navigator.clipboard?.writeText(n.bssid).then(() => window.showToast?.(`Copied ${n.bssid}`, "ok")); } },
                    { id: "filter-ch", name: `🔎 Filter by Channel ${n.channel}`, run: () => { const s = byId("wifi-search"); if (s) { s.value = String(n.channel); renderTable(); } } },
                    { separator: true },
                    { id: "copy-sum", name: "📋 Copy AP Summary", run: () => { if (isStreamer()) { window.showToast?.("Censored in Streamer Mode", "warn"); return; } navigator.clipboard?.writeText(`${n.ssid} | ${n.bssid} (${n.vendor}) | ${n.band} GHz Ch ${n.channel} (${n.widthMhz} MHz) | ${n.rssiDbm} dBm | ${n.security}`).then(() => window.showToast?.("Copied AP summary", "ok")); } }
                ]);
            }
            tbody.append(tr);
        }
    }

    function renderAll() {
        const privacyBanner = byId("wifi-privacy-banner");
        if (privacyBanner) privacyBanner.hidden = !report?.locationRestricted;
        show("wifi-status", report?.message || "Ready.");

        const kpi = byId("wifi-kpi");
        if (kpi && report) {
            const nets = report.networks || [];
            const c24 = nets.filter((n) => n.band === "2.4").length;
            const c5 = nets.filter((n) => n.band === "5").length;
            const c6 = nets.filter((n) => n.band === "6").length;
            const openCnt = nets.filter((n) => n.securityRisk).length;
            kpi.replaceChildren(
                kpiChip("Nearby APs", nets.length),
                kpiChip("2.4 GHz", c24),
                kpiChip("5 GHz", c5),
                kpiChip("6 GHz", c6),
                kpiChip("Open / Weak", openCnt, openCnt ? "warn" : "ok")
            );
        }

        const actCard = byId("wifi-active-card");
        if (actCard) {
            actCard.replaceChildren();
            const a = report?.active;
            actCard.classList.toggle("is-connected", Boolean(a));
            if (!a) {
                actCard.append(element("div", "mod-card-sub", report?.available ? "Wi-Fi adapter is not currently connected to an access point." : (report?.message || "No Wi-Fi adapter detected.")));
            } else {
                const head = element("div", "mod-card-head");
                const left = element("div", "wifi-ssid-cell");
                const activeName = element("strong", "", `📶 Connected: ${safeSsid(a, 0)}`);
                if (isStreamer()) activeName.dataset.sensitive = "true";
                left.append(
                    activeName,
                    pill(`${a.rssiDbm} dBm (${a.signalPct}%)`, a.rssiDbm >= -60 ? "ok" : a.rssiDbm >= -75 ? "warn" : "crit"),
                    pill(a.security, "neutral")
                );
                head.append(left, element("span", "mod-card-sub", a.interfaceName));
                const strip = element("div", "mod-kpi-strip");
                strip.append(
                    kpiChip("BSSID", safeBssid(a.bssid)),
                    kpiChip("Vendor", a.vendor),
                    kpiChip("Channel", a.channel ? `${a.band} GHz · Ch ${a.channel} (${a.widthMhz} MHz)` : "—"),
                    kpiChip("Link Speed", `↓ ${a.rxMbps} / ↑ ${a.txMbps} Mbps`),
                    kpiChip("PHY", a.phy)
                );
                actCard.append(head, strip);
            }
        }

        syncSortHeaders();
        drawSpectrum();
        drawSurvey();
        renderTable();
    }

    async function doScan(activeScan = true) {
        if (scanning) return;
        scanning = true;
        const btn = byId("wifi-scan-btn");
        if (btn && activeScan) btn.disabled = true;
        if (activeScan) show("wifi-status", "Scanning nearby 2.4 / 5 / 6 GHz Wi-Fi networks via native wlanapi.dll…");
        try {
            report = await invoke("wifi_analyzer_scan", { activeScan });
            if (report?.active && (!trackedBssid || trackedBssid === report.active.bssid)) {
                trackedBssid = "";
                trackedSsid = "";
                surveyHistory.push({ ts: Date.now(), rssi: report.active.rssiDbm, ssid: report.active.ssid });
                if (surveyHistory.length > 60) surveyHistory.shift();
                if (activeScan && ["2.4", "5", "6"].includes(report.active.band) && spectrumBand === "2.4" && report.active.band !== "2.4") {
                    spectrumBand = report.active.band;
                    for (const b of document.querySelectorAll("[data-wifi-band]")) {
                        b.classList.toggle("active", b.dataset.wifiBand === spectrumBand);
                    }
                }
            } else if (report?.networks?.length) {
                let target = trackedBssid
                    ? report.networks.find((n) => n.bssid === trackedBssid)
                    : null;
                if (!target && liveOn && !report?.active) {
                    target = report.networks.reduce((best, n) => (!best || n.rssiDbm > best.rssiDbm ? n : best), null);
                    if (target) {
                        trackedBssid = target.bssid;
                        trackedSsid = target.ssid;
                    }
                }
                if (target) {
                    surveyHistory.push({ ts: Date.now(), rssi: target.rssiDbm, ssid: target.ssid || trackedSsid });
                    if (surveyHistory.length > 60) surveyHistory.shift();
                }
            }
            renderAll();
        } catch (err) {
            show("wifi-status", String(err));
        } finally {
            scanning = false;
            if (btn) btn.disabled = false;
        }
    }

    byId("wifi-scan-btn")?.addEventListener("click", () => void doScan(true));
    byId("wifi-live-btn")?.addEventListener("click", () => {
        if (liveOn) {
            stopLive();
        } else {
            liveOn = true;
            syncLiveUi();
            void doScan(false);
            liveTimer = setInterval(() => void doScan(false), 2000);
        }
    });
    byId("wifi-survey-clear")?.addEventListener("click", () => {
        surveyHistory.length = 0;
        trackedBssid = "";
        trackedSsid = "";
        const sub = byId("wifi-survey-sub");
        if (sub) sub.textContent = "Connected AP RSSI (dBm) over time";
        drawSurvey();
    });
    byId("wifi-open-location-btn")?.addEventListener("click", () => {
        void invoke("wifi_open_location_settings").catch((e) => show("wifi-status", String(e)));
    });
    byId("wifi-search")?.addEventListener("input", renderTable);
    for (const btn of document.querySelectorAll("[data-wifi-band]")) {
        btn.addEventListener("click", () => {
            spectrumBand = btn.dataset.wifiBand;
            for (const b of document.querySelectorAll("[data-wifi-band]")) b.classList.toggle("active", b === btn);
            drawSpectrum();
        });
    }
    for (const btn of document.querySelectorAll("[data-wifi-tbl-band]")) {
        btn.addEventListener("click", () => {
            tableBand = btn.dataset.wifiTblBand;
            for (const b of document.querySelectorAll("[data-wifi-tbl-band]")) b.classList.toggle("active", b === btn);
            renderTable();
        });
    }
    for (const th of document.querySelectorAll("#wifi-ap-table thead th[data-sort]")) {
        th.addEventListener("click", () => {
            const col = th.dataset.sort;
            if (sortCol === col) sortDir = sortDir === "asc" ? "desc" : "asc";
            else {
                sortCol = col;
                sortDir = col === "rssi" ? "desc" : "asc";
            }
            syncSortHeaders();
            renderTable();
        });
    }

    window.addEventListener("cw-streamer-mode-change", () => {
        if (report) renderAll();
    });

    const panelEl = byId("viewWifiAnalyzerPanel");
    if (panelEl && typeof ResizeObserver === "function") {
        const ro = new ResizeObserver(() => {
            if (!panelEl.hidden) scheduleRedraw();
        });
        ro.observe(panelEl);
    }

    return {
        async show() {
            if (!report) await doScan(true);
            else {
                renderAll();
                scheduleRedraw();
            }
        },
        leave() {
            stopLive();
        }
    };
}
