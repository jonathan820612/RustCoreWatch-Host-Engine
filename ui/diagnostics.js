"use strict";

function createDiagnosticsView(invoke) {
    const panel = byId("viewUltimaDiagXPanel");
    const header = panel?.querySelector(":scope > header");
    const synopsisEl = panel?.querySelector(".diag-synopsis");
    const crashBriefEl = byId("diag-crash-brief");
    const hours = byId("diag-hours");
    const warnings = byId("diag-warnings");
    const benign = byId("diag-benign");
    const collapseBursts = byId("diag-collapse-bursts");
    const benignRulesChip = byId("diag-benign-rules-chip");
    const solved = byId("diag-solved");
    const channel = byId("diag-channel");
    const level = byId("diag-level");
    const search = byId("diag-search");
    const status = byId("diag-status");
    const refresh = byId("diag-refresh");
    const copyBriefButton = byId("diag-copy-brief");
    const exportButton = byId("diag-export");
    const liveButton = byId("diag-live");
    const restoreAllBtn = byId("diag-restore-all");
    const nearbyChip = byId("diag-nearby-chip");
    const subsysChip = byId("diag-subsys-chip");
    const matrixEl = byId("diag-matrix");
    const findingsEl = byId("diag-findings");
    const histEl = byId("diag-histogram");
    const thead = byId("diag-thead");
    const eventRows = byId("diag-rows");
    const detail = byId("diag-detail");
    const mark = byId("diag-detail-mark");

    let report;
    let selected;
    let marks = new Set();
    let markKeys = [];
    let active = false;
    let running;
    let live = false;
    let timer;
    let subsystemFilter = "";
    let nearbyCenterMs = null;
    let bucketFilter = null;
    let sortKey = "time";
    let sortDir = -1;
    let lastShownEvents = [];
    const dismissedFindings = new Set();
    const expandedBursts = new Set();
    const BENIGN_STORAGE_KEY = "cw.diagx.benignRules.v1";
    const userBenignRules = new Set((() => {
        try { return JSON.parse(localStorage.getItem(BENIGN_STORAGE_KEY) || "[]"); }
        catch { return []; }
    })());

    const ruleKey = (event) => `${String(event.provider || "").toLowerCase()}|${event.event_id}`;
    const isEffectiveBenign = (event) => Boolean(event?.benign || userBenignRules.has(ruleKey(event)));
    function saveUserBenignRules() {
        try { localStorage.setItem(BENIGN_STORAGE_KEY, JSON.stringify([...userBenignRules])); } catch { /* ignore */ }
        if (benignRulesChip) {
            benignRulesChip.hidden = userBenignRules.size === 0;
            if (userBenignRules.size) benignRulesChip.textContent = `Custom Benign (${userBenignRules.size}) ✕`;
        }
    }
    function toggleUserBenignRule(event) {
        const key = ruleKey(event);
        const added = !userBenignRules.has(key);
        if (added) userBenignRules.add(key);
        else userBenignRules.delete(key);
        saveUserBenignRules();
        if (report) {
            renderSummary();
            renderEvents();
            if (selected) inspect(selected);
        }
        window.showToast?.(
            added ? `Marked ${title(event)} as always benign` : `Removed custom benign rule for ${title(event)}`,
            "ok",
            2600
        );
    }
    saveUserBenignRules();

    function redactText(str) {
        return String(str || "")
            .replace(/\\Users\\[^\\\s"']+/gi, "\\Users\\<user>")
            .replace(/\b(?!127\.0\.0\.1\b)(?:\d{1,3}\.){3}\d{1,3}\b/g, "<ip>");
    }

    function parseCrashFields(event) {
        const msg = String(event?.message || "");
        const app = msg.match(/Faulting application name:\s*([^,\r\n]+)/i)?.[1]?.trim() || "";
        const mod = msg.match(/Faulting module name:\s*([^,\r\n]+)/i)?.[1]?.trim() || "";
        const exc = msg.match(/Exception code:\s*(0x[0-9a-fA-F]+)/i)?.[1]?.trim() || "";
        return (app || mod || exc) ? { app, mod, exc } : null;
    }

    function parseServiceName(event) {
        const msg = String(event?.message || "");
        return msg.match(/waiting for the (.+?) service/i)?.[1]?.trim()
            || msg.match(/The (.+?) service (?:terminated|failed|hung|entered)/i)?.[1]?.trim()
            || "";
    }

    async function copyCompactSupportBrief() {
        if (!report) return;
        const liveScore = computeLiveScore();
        const lines = [
            `### RustCoreWatch · UltimaDiagX Support Brief`,
            `- **Window:** Last ${report.hours}h · **Health:** ${liveScore.score ?? "—"} (${liveScore.grade})`,
            `- **Counts:** ${liveScore.crit} critical · ${liveScore.err} errors · ${liveScore.warn} warnings · ${liveScore.benignCount} benign · ${liveScore.solvedCount} solved`
        ];
        if (report.crash_brief) {
            lines.push(`- **Crash Brief:** ${report.crash_brief.headline} (${report.crash_brief.evidence_strength} evidence) — ${report.crash_brief.culprit}`);
        }
        const openErrs = new Map();
        for (const ev of report.events) {
            if (ev.level > 2 || isEffectiveBenign(ev) || marks.has(signature(ev.key))) continue;
            const k = `${ev.provider} · ${ev.event_id}`;
            const cur = openErrs.get(k) || { ev, count: 0 };
            cur.count += 1;
            openErrs.set(k, cur);
        }
        if (openErrs.size) {
            lines.push("", "**Top Open Errors:**");
            for (const [k, { ev, count }] of [...openErrs.entries()].sort((a, b) => b[1].count - a[1].count).slice(0, 6)) {
                const crash = parseCrashFields(ev);
                const extra = crash ? ` (${crash.app || "app"} → ${crash.mod || "module"} ${crash.exc || ""})`.trim() : "";
                lines.push(`- \`${k}\` ×${count} [${ev.subsystem || ev.category}]${extra ? " " + extra : ""}`);
            }
        }
        if (report.dumps?.length) {
            lines.push("", "**Crash Dumps:**");
            for (const d of report.dumps.slice(0, 4)) {
                lines.push(`- \`${redactText(d.path)}\` (${d.stop_code || d.stop_hex || d.kind})`);
            }
        }
        if (report.recent_changes?.length) {
            lines.push("", "**Recent Driver / Update Changes:**");
            for (const ch of report.recent_changes.slice(0, 4)) {
                lines.push(`- [${ch.kind}] ${shortTime(ch.time_ms)} — ${redactText(ch.title)}`);
            }
        }
        await copyText(lines.join("\n"), "Compact redacted Support Brief copied");
    }

    const signature = (key) => `${key.channel}|${key.record}|${key.time_ms}`;
    const title = (event) => `${event.provider} · ${event.event_id}`;
    const time = (value) => value == null ? "—" : new Date(value).toLocaleString();
    const shortTime = (value) => {
        if (value == null) return "—";
        const d = new Date(value);
        return d.toLocaleString([], { month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" });
    };
    const shortChannel = (ch) => {
        if (!ch) return "";
        if (!ch.includes("/")) return ch;
        const head = ch.split("/")[0].replace(/^Microsoft-Windows-/, "");
        return head || ch;
    };
    const eventPreview = (event) => {
        if (event.summary) return event.summary;
        const line = String(event.message || "").split(/\r?\n/).map((s) => s.trim()).find(Boolean) || "";
        return line.length > 120 ? `${line.slice(0, 117)}…` : line;
    };
    const severity = (value) => ({ 1: "Critical", 2: "Error", 3: "Warning" }[value] ?? "Information");
    const color = (value) => value <= 2 ? "diag-crit" : value === 3 ? "diag-warn" : "diag-neutral";

    function setMarks(keys) {
        markKeys = keys || [];
        marks = new Set(markKeys.map(signature));
        if (restoreAllBtn) {
            restoreAllBtn.hidden = !markKeys.length;
            if (markKeys.length) {
                restoreAllBtn.textContent = `↩ Restore Solved (${markKeys.length})`;
                restoreAllBtn.title = "Restore all solved events (solved issues are automatically purged after 72 hours)";
            }
        }
    }

    function closeDetail() {
        selected = null;
        detail.hidden = true;
        for (const tr of eventRows.querySelectorAll("tr.is-selected")) tr.classList.remove("is-selected");
    }

    async function copyText(text, label = "Copied to clipboard") {
        try {
            await navigator.clipboard.writeText(text);
            status.textContent = label + ".";
            window.showToast?.(label, "ok", 1700);
        } catch {
            status.textContent = "The clipboard is unavailable.";
        }
    }

    async function markBatch(keys, solvedState, toastMsg) {
        if (!keys.length) return;
        try {
            const next = await invoke("diagnostics_mark_batch", { keys, solved: solvedState });
            setMarks(next);
            renderSummary();
            renderEvents();
            if (selected) inspect(selected);
            if (toastMsg) window.showToast?.(toastMsg, "ok", 2200);
        } catch (err) {
            status.textContent = String(err);
            window.showToast?.(String(err), "crit");
        }
    }

    async function restoreAllSolved() {
        if (!markKeys.length) return;
        if (restoreAllBtn) restoreAllBtn.disabled = true;
        try {
            const next = await invoke("diagnostics_restore_all");
            setMarks(next);
            renderSummary();
            renderEvents();
            if (selected) inspect(selected);
            window.showToast?.("All solved events restored", "ok", 2000);
        } catch (err) {
            status.textContent = String(err);
        } finally {
            if (restoreAllBtn) restoreAllBtn.disabled = false;
        }
    }

    async function exportReport(redacted = false) {
        if (!report) return;
        exportButton.disabled = true;
        try {
            const saved = await invoke("diagnostics_export", { redacted });
            if (saved) {
                status.textContent = `${redacted ? "Redacted report" : "Report"} saved to ${saved}`;
                window.showToast?.(redacted ? "Redacted diagnostics report exported" : "Diagnostics report exported", "ok");
            }
        } catch (error) {
            status.textContent = String(error);
        } finally {
            exportButton.disabled = false;
        }
    }

    function resetAllFilters() {
        search.value = "";
        level.value = "";
        channel.value = "";
        subsystemFilter = "";
        nearbyCenterMs = null;
        renderMatrix();
        renderEvents();
    }

    function evictCacheNow() {
        if (running) return;
        report = null;
        lastShownEvents = [];
        closeDetail();
        if (crashBriefEl) { crashBriefEl.hidden = true; crashBriefEl.replaceChildren(); }
        exportButton.disabled = true;
        eventRows.replaceChildren();
        status.textContent = "Diagnostics cache cleared. Click Run Scan to collect fresh Windows events.";
        invoke("diagnostics_clear").catch(() => {});
        window.showToast?.("Diagnostics cache cleared", "info", 1600);
    }

    async function translateAndReveal(codeText) {
        const details = byId("diag-code-details");
        const input = byId("diag-code-input");
        if (details) details.open = true;
        if (input) input.value = codeText;
        try {
            const code = await invoke("diagnostics_code", { input: codeText });
            show("diag-code-result", `${code.hex} · ${code.family} · ${code.message ?? "Windows has no description for this code."}`);
            const fixEl = byId("diag-code-fix");
            if (fixEl) {
                fixEl.hidden = !code.fix;
                fixEl.textContent = code.fix ? `💡 Fix: ${code.fix}` : "";
            }
        } catch (error) {
            show("diag-code-result", String(error));
            const fixEl = byId("diag-code-fix");
            if (fixEl) fixEl.hidden = true;
        }
    }

    function inspect(event, focus = false) {
        selected = event;
        detail.hidden = false;
        const sig = signature(event.key);
        for (const tr of eventRows.querySelectorAll("tr")) {
            tr.classList.toggle("is-selected", tr.dataset.eventSig === sig);
        }
        show("diag-detail-title", title(event));
        show("diag-detail-facts", `${time(event.key.time_ms)} · ${event.key.channel} · ${severity(event.level)} · Record ${event.key.record}`);
        show("diag-detail-summary", event.summary ?? "");
        byId("diag-detail-summary").hidden = !event.summary;
        const fixEl = byId("diag-detail-fix");
        if (fixEl) {
            fixEl.hidden = !event.recommended_fix;
            fixEl.textContent = event.recommended_fix ? `💡 Recommended Fix: ${event.recommended_fix}` : "";
        }
        const parsedEl = byId("diag-detail-parsed");
        const crash = parseCrashFields(event);
        if (parsedEl) {
            parsedEl.hidden = !crash;
            parsedEl.replaceChildren();
            if (crash) {
                if (crash.app) parsedEl.append(element("span", "diag-pill diag-crit", `App: ${crash.app}`));
                if (crash.mod) parsedEl.append(element("span", "diag-pill diag-warn", `Module: ${crash.mod}`));
                if (crash.exc) parsedEl.append(element("span", "diag-pill diag-neutral", `Code: ${crash.exc}`));
            }
        }
        const codesEl = byId("diag-detail-codes");
        if (codesEl) {
            const codes = event.extracted_codes || [];
            codesEl.hidden = !codes.length;
            codesEl.replaceChildren(...codes.map((hex) => {
                const btn = actionButton(`🔎 ${hex}`, () => void translateAndReveal(hex));
                btn.className = "diagx-code-btn";
                btn.title = `Translate ${hex} in Windows Code Translator`;
                return btn;
            }));
        }
        const jumpsEl = byId("diag-detail-jumps");
        if (jumpsEl) {
            const btns = [];
            const provLow = String(event.provider || "").toLowerCase();
            if (provLow.includes("service control manager")) {
                const svc = parseServiceName(event);
                const btn = actionButton(svc ? `🛠 Inspect Service (${svc.slice(0, 28)})` : "🛠 Open Windows Services", () => {
                    void Promise.resolve(window.cwApp?.selectView?.("tasks", { pane: "service" })).then(() => {
                        const sInput = byId("tasks-search");
                        if (sInput && svc) { sInput.value = svc; sInput.dispatchEvent(new Event("input", { bubbles: true })); }
                    });
                });
                btn.className = "console-clear-btn btn-accent-action";
                btns.push(btn);
            }
            if (crash) {
                const sigBtn = actionButton("📋 Copy Crash Signature", () => void copyText(`${crash.app} | ${crash.mod} | ${crash.exc} (${title(event)})`, "Crash signature copied"));
                sigBtn.className = "console-clear-btn";
                btns.push(sigBtn);
                const dumpHit = (report?.dumps || []).find((d) => crash.app && d.path.toLowerCase().includes(crash.app.toLowerCase()));
                if (dumpHit) {
                    const dumpBtn = actionButton("📂 Reveal Crash Dump", () => void invoke("diagnostics_open_dump", { path: dumpHit.path }).catch((e) => { status.textContent = String(e); }));
                    dumpBtn.className = "console-clear-btn btn-accent-action";
                    btns.push(dumpBtn);
                }
            }
            if (/kernel-pnp|e2fnexpress|netwtw|nvlddmkm|amdkmdag|stornvme|storahci|display/i.test(provLow)) {
                const devHint = provLow.includes("nvlddmkm") ? "nvidia"
                    : provLow.includes("amdkmdag") ? "amd"
                    : provLow.includes("netwtw") || provLow.includes("e2fnexpress") ? "intel" : "";
                const devBtn = actionButton("🧩 Inspect in Devices & Drivers", () => {
                    void Promise.resolve(window.cwApp?.selectView?.("devices")).then(() => {
                        const dInput = byId("devices-search");
                        if (dInput && devHint) { dInput.value = devHint; dInput.dispatchEvent(new Event("input", { bubbles: true })); }
                    });
                });
                devBtn.className = "console-clear-btn";
                btns.push(devBtn);
            }
            const isMuted = userBenignRules.has(ruleKey(event));
            const muteBtn = actionButton(isMuted ? "🔊 Remove Benign Rule" : "🔇 Always Benign", () => toggleUserBenignRule(event));
            muteBtn.className = "console-clear-btn";
            btns.push(muteBtn);
            jumpsEl.hidden = !btns.length;
            jumpsEl.replaceChildren(...btns);
        }
        show("diag-detail-message", event.message ?? "Windows has no formatted message for this event.");
        mark.textContent = marks.has(sig) ? "Restore Event" : "Mark Solved";
        if (focus) byId("diag-detail-close").focus({ preventScroll: true });
    }

    function computeLiveScore() {
        const available = report.channels.some((ch) => !ch.error || ch.count > 0);
        if (!available) return { score: null, grade: "Unavailable", crit: 0, err: 0, warn: 0, benignCount: 0, solvedCount: 0, formula: "Event log unavailable" };
        let crit = 0, err = 0, warn = 0, benignCount = 0, solvedCount = 0;
        let hasWhea = false, hasStorage = false;
        for (const ev of report.events) {
            if (marks.has(signature(ev.key))) { solvedCount++; continue; }
            if (isEffectiveBenign(ev)) { benignCount++; continue; }
            if (ev.level === 1) crit++;
            else if (ev.level === 2) err++;
            else if (ev.level === 3) warn++;
            if (ev.subsystem === "Hardware / WHEA") hasWhea = true;
            if (ev.subsystem === "Storage & Disk") hasStorage = true;
        }
        const cDed = Math.min(45, crit * 15);
        const eDed = Math.min(30, err * 2);
        const wDed = Math.min(12, Math.floor(warn / 4));
        const hwPen = (hasWhea ? 12 : 0) + (hasStorage ? 12 : 0);
        const relPen = report.reliability_index != null && report.reliability_index < 7.0
            ? Math.round((7.0 - report.reliability_index) * 4.0) : 0;
        const score = Math.max(5, 100 - (cDed + eDed + wDed + hwPen + relPen));
        const grade = score >= 85 && crit === 0 ? "Healthy" : score >= 65 ? "Advisory" : score >= 40 ? "Degraded" : "Critical";
        const parts = ["100"];
        if (cDed) parts.push(`−${cDed} crit`);
        if (eDed) parts.push(`−${eDed} err`);
        if (wDed) parts.push(`−${wDed} warn`);
        if (hwPen) parts.push(`−${hwPen} hw/disk`);
        if (relPen) parts.push(`−${relPen} rel`);
        const formula = `Score breakdown: ${parts.join(" ")} = ${score}${solvedCount ? ` (${solvedCount} solved excluded)` : ""}`;
        return { score, grade, crit, err, warn, benignCount, solvedCount, formula };
    }

    function renderCrashBrief() {
        if (!crashBriefEl) return;
        const brief = report?.crash_brief;
        const solvedCrash = brief?.crash_key && marks.has(signature(brief.crash_key));
        if (!brief || (solvedCrash && !solved.checked)) {
            crashBriefEl.hidden = true;
            crashBriefEl.replaceChildren();
            return;
        }
        const evLow = brief.evidence_strength === "Low";
        const evHigh = brief.evidence_strength === "High";
        crashBriefEl.hidden = false;
        crashBriefEl.className = "diag-crash-brief" + (evLow ? " ev-low" : "");

        const head = element("div", "diag-crash-brief-head");
        const h3 = element("h3", "", `💥 Why Did My PC Restart? — ${brief.headline}`);
        const badges = element("div", "diag-crash-brief-badges");
        badges.append(
            element("span", `diag-pill ${evHigh ? "diag-crit" : evLow ? "diag-neutral" : "diag-warn"}`, `Evidence: ${brief.evidence_strength}`),
            element("span", "diag-pill diag-neutral", brief.subsystem)
        );
        head.append(h3, badges);

        const meta = element("div", "diag-crash-brief-meta",
            `Culprit: ${brief.culprit}${brief.time_ms ? ` · ${time(brief.time_ms)}` : ""}`);
        const verdict = element("p", "diag-crash-brief-verdict", brief.verdict);
        const steps = element("ol", "diag-crash-brief-steps");
        for (const step of brief.next_steps || []) steps.append(element("li", "", step));

        const acts = element("div", "panel-actions");
        if (brief.crash_key) {
            acts.append(actionButton("🔍 Inspect Crash Event", () => void focusCrash(brief.crash_key)));
        }
        if (brief.time_ms) {
            acts.append(actionButton("🕐 Nearby (±5m)", () => {
                nearbyCenterMs = brief.time_ms;
                subsystemFilter = "";
                channel.value = "";
                level.value = "";
                renderMatrix();
                renderEvents();
            }));
        }
        if (brief.stop_hex || brief.stop_code) {
            acts.append(actionButton(`📖 Translate ${brief.stop_code || brief.stop_hex}`, () => void translateAndReveal(brief.stop_hex || brief.stop_code)));
        }
        acts.append(actionButton("📋 Copy Brief", () => {
            const text = [
                `RustCoreWatch UltimaDiagX Crash Brief`,
                `Headline: ${brief.headline}`,
                `Evidence: ${brief.evidence_strength} · Subsystem: ${brief.subsystem}`,
                `Culprit: ${brief.culprit}`,
                `Verdict: ${brief.verdict}`,
                ...(brief.next_steps || []).map((s, i) => `${i + 1}. ${s}`)
            ].join("\n");
            void copyText(text, "Crash brief copied");
        }));
        if (brief.crash_key && !solvedCrash) {
            acts.append(actionButton("✓ Mark Crash Solved", () => void markBatch([brief.crash_key], true, "Crash event marked as solved")));
        }

        crashBriefEl.replaceChildren(head, meta, verdict, steps, acts);
    }

    function renderHistogram() {
        if (!histEl || !report) return;
        const buckets = Array.from({ length: 24 }, () => ({ c: 0, e: 0, w: 0, events: [] }));
        const endMs = report.time_ms || Date.now();
        const spanMs = Math.max(1, report.hours * 3600000);
        const startMs = endMs - spanMs;
        for (const ev of report.events) {
            if (ev.benign || marks.has(signature(ev.key))) continue;
            const pos = Math.floor(((ev.key.time_ms - startMs) / spanMs) * 24);
            if (pos < 0 || pos >= 24) continue;
            if (ev.level === 1) buckets[pos].c++;
            else if (ev.level === 2) buckets[pos].e++;
            else if (ev.level === 3) buckets[pos].w++;
            if (ev.level >= 1 && ev.level <= 3) buckets[pos].events.push(ev);
        }
        const maxBucket = Math.max(1, ...buckets.map((b) => b.c + b.e + b.w));
        histEl.replaceChildren(...buckets.map((b, i) => {
            const total = b.c + b.e + b.w;
            const bStart = startMs + (i * spanMs) / 24;
            const bEnd = startMs + ((i + 1) * spanMs) / 24;
            const t0 = new Date(bStart).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
            const t1 = new Date(bEnd).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
            const isActive = bucketFilter?.index === i;
            const col = element(
                "div",
                ["diag-hist-bar", total > 0 ? "has-events" : "", isActive ? "is-active" : ""].filter(Boolean).join(" ")
            );
            col.title = `${t0}–${t1} · ${b.c} crit · ${b.e} err · ${b.w} warn${total > 0 ? " · Click to inspect" : ""}`;
            if (total > 0) {
                col.setAttribute("role", "button");
                col.tabIndex = 0;
                const activateBucket = () => {
                    if (bucketFilter?.index === i) {
                        bucketFilter = null;
                        renderHistogram();
                        renderEvents();
                        return;
                    }
                    bucketFilter = { index: i, startMs: bStart, endMs: bEnd, label: `${t0}–${t1}` };
                    subsystemFilter = "";
                    nearbyCenterMs = null;
                    channel.value = "";
                    level.value = "";
                    search.value = "";
                    renderHistogram();
                    renderMatrix();
                    renderEvents();
                    const topEv = [...b.events].sort((a, bEv) => (a.level - bEv.level) || (bEv.key.time_ms - a.key.time_ms))[0];
                    if (topEv) inspect(topEv, true);
                };
                col.addEventListener("click", activateBucket);
                col.addEventListener("keydown", (ev) => {
                    if (ev.key === "Enter" || ev.key === " ") {
                        ev.preventDefault();
                        activateBucket();
                    }
                });
                for (const [cnt, cls] of [[b.c, "diag-hist-seg-c"], [b.e, "diag-hist-seg-e"], [b.w, "diag-hist-seg-w"]]) {
                    if (!cnt) continue;
                    const seg = element("div", cls);
                    seg.style.height = `${Math.max(12, Math.round((cnt / maxBucket) * 100))}%`;
                    col.append(seg);
                }
            }
            return col;
        }));
    }

    function renderMatrix() {
        if (!matrixEl || !report) return;
        const subs = report.subsystems || [];
        // Recompute live counts excluding solved & benign events so solving immediately heals the tile.
        const liveCounts = new Map(subs.map((s) => [s.name, { critical: 0, errors: 0, warnings: 0, solved: 0 }]));
        for (const ev of report.events) {
            const name = ev.subsystem || ev.category;
            const bucket = liveCounts.get(name);
            if (!bucket) continue;
            if (marks.has(signature(ev.key))) { bucket.solved++; continue; }
            if (ev.benign) continue;
            if (ev.level === 1) bucket.critical++;
            else if (ev.level === 2) bucket.errors++;
            else if (ev.level === 3) bucket.warnings++;
        }

        matrixEl.replaceChildren(...subs.map((s) => {
            const c = liveCounts.get(s.name) || { critical: 0, errors: 0, warnings: 0, solved: 0 };
            const st = c.critical > 0 ? "Critical" : c.errors >= 3 ? "Degraded" : (c.errors > 0 || c.warnings >= 4) ? "Advisory" : "Healthy";
            const tile = document.createElement("button");
            tile.type = "button";
            tile.className = `diag-subsys-tile st-${st.toLowerCase()}` + (subsystemFilter === s.name ? " active" : "");
            const top = element("div", "diag-subsys-top");
            top.append(element("span", "", `${s.icon} ${s.name}`), element("span", "", st));
            const meta = element("div", "diag-subsys-meta", `${c.critical}C · ${c.errors}E · ${c.warnings}W${c.solved ? ` · ${c.solved}✓` : ""}`);
            tile.append(top, meta);
            tile.title = `Left-click: Filter timeline to ${s.name} · Right-click: Bulk solve or restore`;
            tile.addEventListener("click", () => {
                subsystemFilter = subsystemFilter === s.name ? "" : s.name;
                renderMatrix();
                renderEvents();
            });
            if (typeof bindContextMenu === "function") {
                bindContextMenu(tile, `${s.name} subsystem actions`, () => {
                    const openKeys = report.events
                        .filter((e) => !e.benign && (e.subsystem || e.category) === s.name && !marks.has(signature(e.key)))
                        .map((e) => e.key);
                    const solvedKeys = report.events
                        .filter((e) => (e.subsystem || e.category) === s.name && marks.has(signature(e.key)))
                        .map((e) => e.key);
                    const items = [
                        {
                            id: "filter-sub",
                            name: subsystemFilter === s.name ? `✕ Clear ${s.name} Filter` : `🔎 Filter Timeline to ${s.name}`,
                            run: () => {
                                subsystemFilter = subsystemFilter === s.name ? "" : s.name;
                                renderMatrix();
                                renderEvents();
                            }
                        }
                    ];
                    if (openKeys.length) {
                        items.push({
                            id: "solve-sub",
                            name: `✓ Mark All ${s.name} Issues Solved (${openKeys.length})`,
                            run: () => void markBatch(openKeys, true, `Marked ${openKeys.length} ${s.name} issue(s) solved`)
                        });
                    }
                    if (solvedKeys.length) {
                        items.push({
                            id: "restore-sub",
                            name: `↩ Restore Solved in ${s.name} (${solvedKeys.length})`,
                            run: () => void markBatch(solvedKeys, false, `Restored ${solvedKeys.length} ${s.name} event(s)`)
                        });
                    }
                    return items;
                });
            }
            return tile;
        }));
    }

    function renderFindings() {
        if (!findingsEl || !report) return;
        const visible = (report.findings || []).filter((f) => !dismissedFindings.has(f.id));
        findingsEl.hidden = !visible.length;
        findingsEl.replaceChildren(...visible.map((f) => {
            const card = element("div", `diag-finding-card sev-${f.severity}`);
            const head = element("div", "diag-finding-head");
            head.append(
                element("strong", "", (f.severity === "critical" ? "🔴 " : "⚠️ ") + f.title),
                element("span", `diag-pill ${f.severity === "critical" ? "diag-crit" : "diag-warn"}`, f.subsystem)
            );
            const actions = element("div", "panel-actions");
            const filterBtn = actionButton("Filter Subsystem", () => {
                subsystemFilter = f.subsystem;
                renderMatrix();
                renderEvents();
            });
            filterBtn.className = "console-clear-btn";
            const dismissBtn = actionButton("Dismiss", () => {
                dismissedFindings.add(f.id);
                renderFindings();
            });
            dismissBtn.className = "console-clear-btn";
            actions.append(filterBtn, dismissBtn);
            card.append(
                head,
                element("p", "dashboard-hint", f.detail),
                element("p", "diag-fix-box", `💡 ${f.recommended_fix}`),
                actions
            );
            if (typeof bindContextMenu === "function") {
                bindContextMenu(card, `${f.title} actions`, () => {
                    const subKeys = report.events
                        .filter((e) => !e.benign && (e.subsystem || e.category) === f.subsystem && !marks.has(signature(e.key)))
                        .map((e) => e.key);
                    const items = [
                        { id: "flt", name: `🔎 Filter to ${f.subsystem}`, run: () => { subsystemFilter = f.subsystem; renderMatrix(); renderEvents(); } }
                    ];
                    if (subKeys.length) {
                        items.push({
                            id: "solve-rel",
                            name: `✓ Mark Related ${f.subsystem} Events Solved (${subKeys.length})`,
                            run: () => void markBatch(subKeys, true, `Marked ${subKeys.length} related event(s) solved`)
                        });
                    }
                    items.push(
                        { id: "copy", name: "📋 Copy Finding & Fix", run: () => void copyText(`${f.title} (${f.subsystem})\n${f.detail}\nRecommended Fix: ${f.recommended_fix}`, "Finding copied") },
                        { id: "dismiss", name: "🙈 Dismiss Finding Card", run: () => { dismissedFindings.add(f.id); renderFindings(); } }
                    );
                    return items;
                });
            }
            return card;
        }));
    }

    function renderSummary() {
        if (!report) return;
        const liveScore = computeLiveScore();
        const read = report.channels.filter((entry) => !entry.error || entry.count > 0).length;
        const partial = report.channels.filter((entry) => entry.error || entry.limited).length;
        show("diag-score", liveScore.score);
        show("diag-grade", liveScore.grade);
        byId("diag-score").parentElement.dataset.grade = liveScore.grade.toLowerCase();
        const suffix = partial ? ` Coverage limited in ${partial} ${partial === 1 ? "channel" : "channels"}.` : "";
        show("diag-summary", `Scanned ${read} of ${report.channels.length} Windows channels in parallel for the last ${report.hours} hours.${suffix}`);
        show("diag-formula", liveScore.formula);
        const rows = [
            ["Events", report.events.length],
            ["Critical", liveScore.crit],
            ["Errors", liveScore.err],
            ["Warnings", liveScore.warn],
            ["Benign", liveScore.benignCount],
            ["Solved", liveScore.solvedCount],
            ["Reliability", report.reliability_index == null ? "—" : `${report.reliability_index.toFixed(1)} / 10`],
            ["WER · 7d", report.wer_recent ?? "—"]
        ];
        byId("diag-counts").replaceChildren(...rows.map(([label, value]) => {
            const chip = element("span", "tasks-stat", label);
            chip.append(element("strong", "", value));
            return chip;
        }));

        byId("diag-channels").replaceChildren(...report.channels.map((entry) => {
            const li = element("li", "", `${entry.name} · ${entry.count} records${entry.error ? ` · ${entry.error}` : entry.limited ? " · Record limit reached" : ""}`);
            if (typeof bindContextMenu === "function") {
                bindContextMenu(li, `${entry.name} channel actions`, () => {
                    const chKeys = report.events
                        .filter((e) => !e.benign && e.key.channel === entry.name && !marks.has(signature(e.key)))
                        .map((e) => e.key);
                    const items = [
                        { id: "flt-ch", name: `🔎 Filter to ${entry.name}`, run: () => { channel.value = entry.name; renderEvents(); } },
                        { id: "all-ch", name: "Show All Channels", run: () => { channel.value = ""; renderEvents(); } }
                    ];
                    if (chKeys.length) {
                        items.push({
                            id: "solve-ch",
                            name: `✓ Mark All Open in Channel Solved (${chKeys.length})`,
                            run: () => void markBatch(chKeys, true, `Marked ${chKeys.length} event(s) in ${entry.name} solved`)
                        });
                    }
                    return items;
                });
            }
            return li;
        }));

        const recItems = report.recurring.length ? report.recurring.map((entry) => {
            const li = element("li", "");
            const btn = actionButton(`${entry.provider} · ${entry.event_id} (${entry.count}×)`, () => {
                search.value = `${entry.provider} ${entry.event_id}`;
                renderEvents();
            });
            btn.className = "diag-event-link";
            li.append(btn);
            if (typeof bindContextMenu === "function") {
                bindContextMenu(li, `${entry.provider} · ${entry.event_id} actions`, () => {
                    const matchKeys = report.events
                        .filter((e) => e.provider === entry.provider && e.event_id === entry.event_id && !marks.has(signature(e.key)))
                        .map((e) => e.key);
                    const items = [
                        { id: "flt-rec", name: `🔎 Filter to ${entry.provider} · ${entry.event_id}`, run: () => { search.value = `${entry.provider} ${entry.event_id}`; renderEvents(); } }
                    ];
                    if (matchKeys.length) {
                        items.push({
                            id: "solve-rec",
                            name: `✓ Mark All ${matchKeys.length} Occurrences Solved`,
                            run: () => void markBatch(matchKeys, true, `Marked ${matchKeys.length} occurrence(s) solved`)
                        });
                    }
                    items.push({
                        id: "copy-rec",
                        name: "📋 Copy Signature",
                        run: () => void copyText(`${entry.provider} · Event ${entry.event_id} (${entry.count}×) — ${entry.summary}`, "Recurring signature copied")
                    });
                    return items;
                });
            }
            return li;
        }) : [element("li", "", "No repeated event signatures.")];
        byId("diag-recurring").replaceChildren(...recItems);

        const dumpItems = report.dumps.length ? report.dumps.map((dump) => {
            const li = element("li", "diag-dump-item");
            li.append(element("span", "", `${dump.kind} · ${time(dump.time_ms)} · ${(dump.size / 1024 ** 2).toFixed(1)} MiB · ${dump.name}`));
            if (dump.stop_code) {
                const stopBtn = actionButton(`💥 ${dump.stop_code}`, () => void translateAndReveal(dump.stop_hex || dump.stop_code));
                stopBtn.className = "diagx-code-btn";
                li.append(stopBtn);
            }
            const locBtn = actionButton("📁 Locate", async () => {
                try { await invoke("diagnostics_open_dump", { path: dump.path }); }
                catch (err) { status.textContent = String(err); }
            });
            locBtn.className = "console-clear-btn";
            li.append(locBtn);
            if (typeof bindContextMenu === "function") {
                bindContextMenu(li, `${dump.name} dump actions`, () => {
                    const items = [
                        {
                            id: "open-dump",
                            name: "📁 Locate Dump in Explorer",
                            run: () => void invoke("diagnostics_open_dump", { path: dump.path }).catch((err) => { status.textContent = String(err); })
                        }
                    ];
                    if (dump.stop_hex || dump.stop_code) {
                        items.push({
                            id: "xlate-stop",
                            name: `📖 Translate Stop Code (${dump.stop_code || dump.stop_hex})`,
                            run: () => void translateAndReveal(dump.stop_hex || dump.stop_code)
                        });
                    }
                    items.push({ id: "copy-path", name: "📋 Copy Dump Path", run: () => void copyText(dump.path, "Dump path copied") });
                    return items;
                });
            }
            return li;
        }) : [element("li", "", "No accessible crash dumps found.")];
        byId("diag-dumps").replaceChildren(...dumpItems);

        const changesList = byId("diag-changes");
        if (changesList) {
            const changes = report.recent_changes || [];
            const changeItems = changes.length ? changes.map((ch) => {
                const li = element("li", "");
                const badge = element("span", "diag-change-kind", ch.kind);
                const btn = actionButton(`${shortTime(ch.time_ms)} · ${ch.title}`, () => {
                    nearbyCenterMs = ch.time_ms;
                    bucketFilter = null;
                    subsystemFilter = "";
                    channel.value = "";
                    level.value = "";
                    renderHistogram();
                    renderMatrix();
                    renderEvents();
                });
                btn.className = "diag-event-link";
                btn.title = `${ch.detail || ch.title} — Click to filter events within ±5m of this change`;
                li.append(badge, btn);
                return li;
            }) : [element("li", "", "No driver, Windows Update, or app installs recorded in this window.")];
            changesList.replaceChildren(...changeItems);
        }

        const choice = channel.value;
        channel.replaceChildren(new Option("All channels", ""), ...report.channels.map((entry) => new Option(entry.name, entry.name)));
        channel.value = choice;
        renderCrashBrief();
        renderHistogram();
        renderMatrix();
        renderFindings();
    }

    function updateSortHeaders() {
        if (!thead) return;
        const labels = { time: "Time", level: "Severity", provider: "Provider / Event", subsystem: "Subsystem" };
        for (const th of thead.querySelectorAll("th[data-sort]")) {
            const key = th.dataset.sort;
            th.textContent = labels[key] + (key === sortKey ? (sortDir < 0 ? " ▼" : " ▲") : "");
        }
    }

    function buildEventContextMenu(event) {
        const sig = signature(event.key);
        const isSolved = marks.has(sig);
        const subName = event.subsystem || event.category;
        const matchingOpen = report.events
            .filter((e) => e.provider === event.provider && e.event_id === event.event_id && !marks.has(signature(e.key)))
            .map((e) => e.key);
        const matchingSolved = report.events
            .filter((e) => e.provider === event.provider && e.event_id === event.event_id && marks.has(signature(e.key)))
            .map((e) => e.key);
        const subOpen = report.events
            .filter((e) => !e.benign && (e.subsystem || e.category) === subName && !marks.has(signature(e.key)))
            .map((e) => e.key);

        const items = [
            { id: "inspect", name: "🔍 Inspect Full Event Details", run: () => inspect(event, true) },
            {
                id: "toggle-solve",
                name: isSolved ? "↩ Restore Solved Event" : "✓ Mark Event as Solved",
                run: () => void markBatch([event.key], !isSolved, isSolved ? "Event restored" : "Event marked as solved")
            }
        ];
        if (!isSolved && matchingOpen.length > 1) {
            items.push({
                id: "solve-matching",
                name: `✓ Solve All Matching (${event.provider} · ${event.event_id}) (${matchingOpen.length})`,
                run: () => void markBatch(matchingOpen, true, `Marked ${matchingOpen.length} matching events solved`)
            });
        } else if (isSolved && matchingSolved.length > 1) {
            items.push({
                id: "restore-matching",
                name: `↩ Restore All Matching (${matchingSolved.length})`,
                run: () => void markBatch(matchingSolved, false, `Restored ${matchingSolved.length} matching events`)
            });
        }
        if (subOpen.length > 1) {
            items.push({
                id: "solve-sub",
                name: `✓ Solve All in ${subName} (${subOpen.length})`,
                run: () => void markBatch(subOpen, true, `Marked ${subOpen.length} ${subName} events solved`)
            });
        }
        items.push(
            {
                id: "nearby",
                name: "🕐 Show Nearby Events (±5m)",
                run: () => {
                    nearbyCenterMs = event.key.time_ms;
                    subsystemFilter = "";
                    channel.value = "";
                    level.value = "";
                    renderMatrix();
                    renderEvents();
                }
            },
            {
                id: "filter-prov",
                name: `🔎 Filter by Provider (${event.provider})`,
                run: () => { search.value = event.provider; renderEvents(); }
            },
            {
                id: "filter-id",
                name: `🔎 Filter by Event ID (${event.event_id})`,
                run: () => { search.value = String(event.event_id); renderEvents(); }
            },
            {
                id: "toggle-benign-rule",
                name: userBenignRules.has(ruleKey(event))
                    ? `🔊 Remove Custom Benign Rule (${event.provider} · ${event.event_id})`
                    : `🔇 Always Treat as Benign (${event.provider} · ${event.event_id})`,
                run: () => toggleUserBenignRule(event)
            }
        );
        for (const hex of (event.extracted_codes || []).slice(0, 2)) {
            items.push({
                id: `xlate-${hex}`,
                name: `📖 Translate Code ${hex}`,
                run: () => void translateAndReveal(hex)
            });
        }
        items.push(
            {
                id: "copy-sum",
                name: "📋 Copy Event Summary",
                run: () => void copyText(`${title(event)} · ${severity(event.level)} · ${time(event.key.time_ms)} · ${event.summary || ""}`, "Event summary copied")
            },
            {
                id: "copy-full",
                name: "📋 Copy Full Event Details",
                run: () => void copyText(`${title(event)}\n${time(event.key.time_ms)} · ${event.key.channel} · ${severity(event.level)} · Record ${event.key.record}\n${event.message ?? event.summary ?? ""}`, "Full event details copied")
            }
        );
        return items;
    }

    function renderEvents() {
        if (!report) return;
        if (nearbyChip) {
            nearbyChip.hidden = nearbyCenterMs == null && !bucketFilter;
            if (nearbyCenterMs != null) nearbyChip.textContent = `±5m around ${new Date(nearbyCenterMs).toLocaleTimeString()} ✕`;
            else if (bucketFilter) nearbyChip.textContent = `Timeline: ${bucketFilter.label} ✕`;
        }
        if (subsysChip) {
            subsysChip.hidden = !subsystemFilter;
            if (subsystemFilter) subsysChip.textContent = `Subsystem: ${subsystemFilter} ✕`;
        }
        updateSortHeaders();
        const scroll = eventRows.closest(".tasks-scroll");
        const scrollTop = scroll ? scroll.scrollTop : 0;
        const query = search.value.trim().toLowerCase();
        const shown = report.events.filter((event) => {
            if (!solved.checked && marks.has(signature(event.key))) return false;
            if (benign.checked && isEffectiveBenign(event)) return false;
            if (channel.value && channel.value !== event.key.channel) return false;
            if (level.value && Number(level.value) !== event.level) return false;
            if (subsystemFilter && (event.subsystem || event.category) !== subsystemFilter) return false;
            if (nearbyCenterMs != null && Math.abs(event.key.time_ms - nearbyCenterMs) > 300000) return false;
            if (bucketFilter) {
                const inEnd = bucketFilter.index === 23 ? event.key.time_ms <= bucketFilter.endMs : event.key.time_ms < bucketFilter.endMs;
                if (event.key.time_ms < bucketFilter.startMs || !inEnd) return false;
            }
            return `${event.event_id} ${event.provider} ${event.subsystem || event.category} ${event.message ?? ""}`.toLowerCase().includes(query);
        });
        shown.sort((a, b) => {
            if (sortKey === "level") return sortDir * (a.level - b.level) || (b.key.time_ms - a.key.time_ms);
            if (sortKey === "provider") return sortDir * a.provider.localeCompare(b.provider);
            if (sortKey === "subsystem") return sortDir * (a.subsystem || a.category).localeCompare(b.subsystem || b.category);
            return sortDir * (a.key.time_ms - b.key.time_ms);
        });
        lastShownEvents = shown;
        const selectedSig = selected ? signature(selected.key) : null;

        // Collapse consecutive identical Provider + EventID + Level bursts within 60s when enabled
        const displayEntries = [];
        const doCollapse = Boolean(collapseBursts?.checked) && sortKey === "time";
        if (doCollapse) {
            for (const ev of shown) {
                const prev = displayEntries[displayEntries.length - 1];
                if (prev
                    && prev.lead.provider === ev.provider
                    && prev.lead.event_id === ev.event_id
                    && prev.lead.level === ev.level
                    && Math.abs(prev.lead.key.time_ms - ev.key.time_ms) <= 60_000) {
                    prev.items.push(ev);
                } else {
                    displayEntries.push({ lead: ev, items: [ev] });
                }
            }
        } else {
            for (const ev of shown) displayEntries.push({ lead: ev, items: [ev] });
        }

        const buildEventTr = (event, burstCount = 1, burstKey = "") => {
            const sig = signature(event.key);
            const cls = [marks.has(sig) ? "diag-solved" : "", selectedSig === sig ? "is-selected" : ""].filter(Boolean).join(" ");
            const tr = element("tr", cls);
            tr.dataset.eventSig = sig;
            tr.style.cursor = "pointer";
            tr.title = `${title(event)} — Click row to inspect`;
            tr.addEventListener("click", (ev) => {
                if (ev.target.closest("button, a")) return;
                inspect(event);
            });
            const timeCell = element("td", "diag-time-cell", shortTime(event.key.time_ms));
            timeCell.title = time(event.key.time_ms);
            const tone = element("td", "diag-sev-cell");
            tone.append(element("span", `diag-pill ${color(event.level)}`, severity(event.level)));
            const provider = element("td", "tasks-main-cell diag-event-cell");
            const eventHead = element("div", "diag-event-head");
            const eventButton = actionButton(title(event), () => inspect(event));
            eventButton.className = "diag-event-link clickable-value";
            eventButton.title = `${title(event)} — Click to inspect`;
            const chPill = element("span", "diag-channel-pill", shortChannel(event.key.channel));
            chPill.title = event.key.channel;
            eventHead.append(eventButton, chPill);
            if (burstCount > 1 && burstKey) {
                const isExp = expandedBursts.has(burstKey);
                const burstBtn = actionButton(isExp ? `▾ ×${burstCount} burst` : `▸ ×${burstCount} burst`, () => {
                    if (expandedBursts.has(burstKey)) expandedBursts.delete(burstKey);
                    else expandedBursts.add(burstKey);
                    renderEvents();
                });
                burstBtn.className = "diag-burst-pill";
                burstBtn.title = isExp ? "Collapse burst" : `Expand all ${burstCount} identical events in this 60s burst`;
                eventHead.append(burstBtn);
            }
            const previewText = eventPreview(event);
            const snippet = element("span", "diag-event-snippet", previewText);
            if (previewText) snippet.title = previewText;
            provider.append(eventHead, snippet);
            const subsysCell = element("td", "diag-subsys-cell", event.subsystem || event.category);
            tr.append(timeCell, tone, provider, subsysCell);
            if (typeof bindContextMenu === "function") {
                bindContextMenu(tr, `${title(event)} actions`, () => buildEventContextMenu(event));
            }
            return tr;
        };

        const rowNodes = [];
        for (const entry of displayEntries) {
            const bKey = entry.items.length > 1
                ? `${entry.lead.provider}|${entry.lead.event_id}|${entry.lead.key.time_ms}`
                : "";
            rowNodes.push(buildEventTr(entry.lead, entry.items.length, bKey));
            if (bKey && expandedBursts.has(bKey)) {
                for (const child of entry.items.slice(1)) {
                    rowNodes.push(buildEventTr(child, 1, ""));
                }
            }
        }
        eventRows.replaceChildren(...rowNodes);
        if (scroll) scroll.scrollTop = scrollTop;
        const collapsedNote = doCollapse && displayEntries.length < shown.length ? ` (${displayEntries.length} rows collapsed)` : "";
        status.textContent = `${shown.length} of ${report.events.length} events${collapsedNote} · Scanned ${time(report.time_ms)} · Click any row to inspect · Right-click to solve, mute, or copy`;
    }

    function bindPanelContextMenus() {
        if (typeof bindContextMenu !== "function") return;
        const panelMenu = () => {
            const items = [{ id: "rescan", name: "↻ Run Diagnostic Scan Now", run: () => void scan() }];
            const hasFilters = Boolean(search.value || level.value || channel.value || subsystemFilter || nearbyCenterMs != null);
            if (hasFilters) {
                items.push({ id: "reset-flt", name: "🧹 Reset All Filters", run: resetAllFilters });
            }
            if (report) {
                const openVisible = lastShownEvents
                    .filter((e) => !e.benign && !marks.has(signature(e.key)))
                    .map((e) => e.key);
                const openWarnings = report.events
                    .filter((e) => !e.benign && e.level === 3 && !marks.has(signature(e.key)))
                    .map((e) => e.key);
                if (openVisible.length) {
                    items.push({
                        id: "solve-visible",
                        name: `✓ Mark All Visible Issues Solved (${openVisible.length})`,
                        run: () => void markBatch(openVisible, true, `Marked ${openVisible.length} visible issue(s) solved`)
                    });
                }
                if (openWarnings.length) {
                    items.push({
                        id: "solve-warnings",
                        name: `✓ Dismiss All Warnings (${openWarnings.length})`,
                        run: () => void markBatch(openWarnings, true, `Dismissed ${openWarnings.length} warning(s)`)
                    });
                }
                if (markKeys.length) {
                    items.push({
                        id: "restore-all",
                        name: `↩ Restore All Solved Marks (${markKeys.length})`,
                        run: () => void restoreAllSolved()
                    });
                }
                items.push(
                    { id: "exp-full", name: "📄 Export Full Markdown Report…", run: () => void exportReport(false) },
                    { id: "exp-redacted", name: "🔒 Export Redacted Report (Safe to Share)…", run: () => void exportReport(true) },
                    { id: "evict", name: "🗑️ Clear & Evict Cached Scan", run: evictCacheNow }
                );
            }
            return items;
        };
        if (header) bindContextMenu(header, "UltimaDiagX actions", panelMenu);
        if (synopsisEl) bindContextMenu(synopsisEl, "UltimaDiagX synopsis actions", panelMenu);
    }
    bindPanelContextMenus();

    function schedule() {
        clearTimeout(timer);
        if (active && live && !document.hidden) timer = setTimeout(scan, 20000);
    }

    function scan() {
        if (running) return running;
        clearTimeout(timer);
        refresh.disabled = hours.disabled = warnings.disabled = true;
        status.textContent = "Reading 10 Windows event channels in parallel…";
        const options = { hours: Number(hours.value), warnings: warnings.checked };
        running = invoke("diagnostics_scan", { options }).then((frame) => {
            report = frame.report;
            setMarks(frame.dismissed);
            exportButton.disabled = false;
            if (copyBriefButton) copyBriefButton.disabled = false;
            renderSummary();
            renderEvents();
        }).catch((error) => { status.textContent = String(error); }).finally(() => {
            running = null;
            refresh.disabled = hours.disabled = warnings.disabled = false;
            schedule();
        });
        return running;
    }

    let focusSeq = 0;
    async function focusCrash(key) {
        if (!key || !active) return;
        const seq = ++focusSeq;
        const id = signature(key);
        let event = report?.events.find((candidate) => signature(candidate.key) === id);
        if (!event && report?.last_crash && signature(report.last_crash.key) === id) event = report.last_crash;
        try {
            event ??= await invoke("diagnostics_event", { key });
            if (!active || seq !== focusSeq) return;
            if (event) inspect(event, true);
            else status.textContent = "The crash record is no longer available in Windows Event Log.";
        } catch (error) { if (active && seq === focusSeq) status.textContent = String(error); }
    }

    for (const input of [hours, warnings]) input.addEventListener("change", scan);
    for (const input of [level, channel, benign, solved, collapseBursts].filter(Boolean)) input.addEventListener("change", () => {
        renderCrashBrief();
        renderEvents();
    });
    copyBriefButton?.addEventListener("click", () => void copyCompactSupportBrief());
    benignRulesChip?.addEventListener("click", async () => {
        if (!userBenignRules.size) return;
        if (!(await confirmDashboardAction("Clear Custom Benign Rules?", `Remove all ${userBenignRules.size} custom benign Provider + Event ID rule(s)?`, "Clear Rules"))) return;
        userBenignRules.clear();
        saveUserBenignRules();
        if (report) { renderSummary(); renderEvents(); if (selected) inspect(selected); }
    });
    search.addEventListener("input", renderEvents);
    refresh.addEventListener("click", scan);
    byId("diag-open-ev")?.addEventListener("click", () => void invoke("diagnostics_launch_tool", { kind: "eventvwr" }).catch((e) => { status.textContent = String(e); }));
    byId("diag-open-rel")?.addEventListener("click", () => void invoke("diagnostics_launch_tool", { kind: "reliability" }).catch((e) => { status.textContent = String(e); }));
    nearbyChip?.addEventListener("click", () => { nearbyCenterMs = null; bucketFilter = null; renderHistogram(); renderEvents(); });
    subsysChip?.addEventListener("click", () => { subsystemFilter = ""; renderMatrix(); renderEvents(); });
    byId("diag-detail-nearby")?.addEventListener("click", () => {
        if (!selected) return;
        nearbyCenterMs = selected.key.time_ms;
        subsystemFilter = "";
        channel.value = "";
        level.value = "";
        renderMatrix();
        renderEvents();
    });
    thead?.addEventListener("click", (ev) => {
        const th = ev.target.closest("th[data-sort]");
        if (!th) return;
        const key = th.dataset.sort;
        if (sortKey === key) sortDir = -sortDir;
        else { sortKey = key; sortDir = key === "time" ? -1 : 1; }
        renderEvents();
    });
    restoreAllBtn?.addEventListener("click", () => void restoreAllSolved());
    byId("diag-detail-close").addEventListener("click", closeDetail);
    const liveLabel = byId("diag-live-label");
    liveButton.addEventListener("click", () => {
        live = !live;
        liveButton.classList.toggle("is-on", live);
        liveButton.setAttribute("aria-pressed", String(live));
        const stateText = live ? "ON" : "OFF";
        if (liveLabel) {
            liveLabel.dataset.abbr = `Live Watch: ${stateText}|Live: ${stateText}|${stateText}`;
            liveLabel.textContent = `Live Watch: ${stateText}`;
        } else {
            liveButton.textContent = `Live Watch: ${stateText}`;
        }
        window.cwApp?.syncAdaptiveLabels?.(true);
        if (live) void scan();
        else schedule();
    });
    document.addEventListener("visibilitychange", schedule);
    byId("diag-detail-copy").addEventListener("click", () => {
        if (!selected) return;
        void copyText(`${title(selected)}\n${time(selected.key.time_ms)} · ${selected.key.channel}\n${selected.message ?? selected.summary ?? ""}`, "Event details copied");
    });
    mark.addEventListener("click", async () => {
        if (!selected || mark.disabled) return;
        const event = selected;
        mark.disabled = true;
        try {
            setMarks(await invoke("diagnostics_mark", { key: event.key, solved: !marks.has(signature(event.key)) }));
            renderSummary();
            renderEvents();
            if (selected === event) inspect(event);
        } catch (error) { status.textContent = String(error); }
        finally { mark.disabled = false; }
    });
    exportButton.addEventListener("click", () => void exportReport(false));
    byId("diag-code-form").addEventListener("submit", async (event) => {
        event.preventDefault();
        await translateAndReveal(byId("diag-code-input").value);
    });

    let evictTimer = 0;
    function cancelEvict() {
        if (evictTimer) {
            clearTimeout(evictTimer);
            evictTimer = 0;
        }
    }

    return { async show(visible, key) {
        active = visible;
        schedule();
        if (!visible) {
            cancelEvict();
            if (!live && report) {
                const evictDelayMs = document.documentElement.dataset.lowMemory === "on" ? 3000 : 30000;
                evictTimer = setTimeout(() => {
                    evictTimer = 0;
                    if (active || live || running) return;
                    report = null;
                    lastShownEvents = [];
                    closeDetail();
                    if (crashBriefEl) { crashBriefEl.hidden = true; crashBriefEl.replaceChildren(); }
                    exportButton.disabled = true;
                    eventRows.replaceChildren();
                    invoke("diagnostics_clear").catch(() => {});
                }, evictDelayMs);
            }
            return;
        }
        cancelEvict();
        if (!report) await scan();
        if (key) await focusCrash(key);
    } };
}
