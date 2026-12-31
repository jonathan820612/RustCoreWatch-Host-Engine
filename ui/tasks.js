"use strict";

function createTasksView(invoke) {
    const search = byId("tasks-search");
    const sort = byId("tasks-sort");
    const graphToggle = byId("tasks-graph-toggle");
    const telemetryStrip = byId("tasks-telemetry-strip");
    const graphCanvas = byId("tasks-graph-canvas");
    const coreBarsEl = byId("tasks-core-bars");
    const footerBar = byId("tasks-footer-bar");
    const liveButton = byId("tasks-live");
    const refreshButton = byId("tasks-refresh");
    const filters = byId("tasks-filters");
    const status = byId("tasks-status");
    const table = byId("tasks-rows");
    const columnsEl = byId("tasks-columns");
    const locale = new Intl.NumberFormat();
    let snapshot = null;
    let owners = new Map();
    let active = false;
    let live = false;
    let graphVisible = localStorage.getItem("cw.tasks.graphVisible") !== "false";
    const telemetryHistory = [];
    const MAX_GRAPH_POINTS = 60;
    let prevDiskIo = new Map();
    let timer;
    let refreshing = null;
    let changing = false;
    let notice = "";
    let pane = "process";
    let filter = "grouped";
    const expandedGroups = new Set();
    let inspectedPid = null;
    const PAGE_SIZE = 500;
    let visibleLimit = PAGE_SIZE;
    let totalMatchedRows = 0;
    let renderRaf = 0;
    let searchTimer = 0;
    let lastScrollAt = 0;
    const scrollBox = table.closest(".tasks-scroll");
    const sortState = {
        process: { key: "ram", dir: -1 },
        service: { key: "auto", dir: -1 },
        socket: { key: "port", dir: 1 }
    };

    const tabs = [...byId("tasks-panes").querySelectorAll("button")];
    const ruleSets = {
        process: [["grouped", "🌳 Grouped Families"], ["active", "⚡ Active Processes"], ["flat", "☰ Flat List"]],
        service: [["all", "All Services"], ["auto", "⚠ Stopped Auto"], ["running", "Running"], ["stopped", "Stopped"], ["disabled", "Disabled"]],
        socket: [["listen", "TCP Listening"], ["established", "Established TCP"], ["udp", "UDP Endpoints"], ["all", "All Sockets"]]
    };
    const isStoppedAuto = (service) => service.state === "Stopped" && service.start_mode === "Auto" && !service.delayed_auto_start;
    const isTcpListen = (socket) => socket.protocol === "TCP" && socket.state === "Listen";
    const boolButton = (button, on) => { button.classList.toggle("active", on); button.setAttribute("aria-pressed", String(on)); };

    function ownerName(pid) {
        if (pid === 0) return "System Idle Process";
        if (pid === 4) return "System";
        return owners.get(pid)?.name ?? "—";
    }

    function jumpToPid(pid) {
        if (!pid) return;
        const owner = owners.get(pid);
        if (owner?.name) expandedGroups.add(owner.name.toLowerCase());
        search.value = String(pid);
        select("process");
    }

    function searchMatch(...values) {
        const text = values.filter((value) => value != null).join(" ").toLowerCase();
        return search.value.toLowerCase().trim().split(/\s+/).every((word) => text.includes(word));
    }

    function serviceMatches(service) {
        switch (filter) {
            case "auto": return isStoppedAuto(service);
            case "running": return service.state === "Running";
            case "stopped": return service.state === "Stopped";
            case "disabled": return service.start_mode === "Disabled";
            default: return true;
        }
    }

    function socketMatches(socket) {
        switch (filter) {
            case "listen": return isTcpListen(socket);
            case "established": return socket.state === "Established";
            case "udp": return socket.protocol === "UDP";
            default: return true;
        }
    }

    function button(label, handler, danger = false) {
        const node = actionButton(label, handler);
        node.className = "console-clear-btn" + (danger ? " btn-danger" : "");
        return node;
    }

    function line(primary, secondary, clickHandler = null) {
        const cell = element("td", "tasks-main-cell");
        if (clickHandler) {
            const btn = actionButton(primary, clickHandler);
            btn.className = "diag-event-link clickable-value";
            cell.append(btn);
        } else {
            cell.append(element("strong", "", primary));
        }
        if (secondary) {
            const detail = element("small", "", secondary);
            detail.title = secondary;
            if (/\\users\\/i.test(secondary)) detail.dataset.sensitive = "true";
            cell.append(detail);
        }
        return cell;
    }

    async function act(request, label, destructive = false) {
        if (changing) return;
        if (destructive && !await confirmDashboardAction(label, "Apply this action to the selected local Windows item?")) return;
        changing = true;
        try {
            await invoke("tasks_action", { action: request });
            notice = label + " completed.";
            window.showToast?.(notice, "ok", 2200);
            if (request.kind !== "folder") {
                if (refreshing) await refreshing;
                await reload();
            } else {
                render();
            }
        } catch (error) {
            notice = String(error);
            window.showToast?.(notice, "crit", 3600);
            render();
        } finally { changing = false; schedule(); }
    }

    function ownerActions(process, endText = "End") {
        const actions = element("div", "panel-actions tasks-row-actions");
        if (process?.path) actions.append(button("Folder", () => act({ kind: "folder", pid: process.pid }, "Reveal process executable")));
        if (process?.token) actions.append(button(endText, () => act({ kind: "terminate", pid: process.pid, token: process.token }, `End ${process.name} (PID ${process.pid})`, true), true));
        return actions;
    }

    function formatRam(bytes) {
        return bytes >= 1024 ** 3 ? `${(bytes / 1024 ** 3).toFixed(2)} GiB` : `${(bytes / 1024 ** 2).toFixed(1)} MiB`;
    }

    const PRIORITY_OPTIONS = [
        ["high", "High"],
        ["above_normal", "Above Normal"],
        ["normal", "Normal"],
        ["below_normal", "Below Normal"],
        ["idle", "Idle"]
    ];

    function priorityRank(prio) {
        switch (prio) {
            case "Realtime": return 6;
            case "High": return 5;
            case "Above Normal": return 4;
            case "Normal": return 3;
            case "Below Normal": return 2;
            case "Idle": return 1;
            default: return 0;
        }
    }

    function priorityClassMod(prio) {
        switch (prio) {
            case "Realtime":
            case "High": return "is-high";
            case "Above Normal": return "is-above";
            case "Normal": return "is-normal";
            case "Below Normal": return "is-below";
            case "Idle": return "is-idle";
            default: return "";
        }
    }

    function priorityBadge(prio) {
        const label = prio || "—";
        const mod = priorityClassMod(label);
        return element("span", "tasks-prio-badge" + (mod ? ` ${mod}` : ""), label);
    }

    function formatSystemUptime(secs) {
        if (!secs) return "—";
        const d = Math.floor(secs / 86400);
        const h = Math.floor((secs % 86400) / 3600);
        const m = Math.floor((secs % 3600) / 60);
        if (d > 0) return `${d}d ${h}h ${m}m`;
        if (h > 0) return `${h}h ${m}m`;
        return `${m}m ${secs % 60}s`;
    }

    function updateTelemetryStripVisibility() {
        const showStrip = pane === "process" && graphVisible;
        if (telemetryStrip) telemetryStrip.hidden = !showStrip;
        if (graphToggle) {
            graphToggle.hidden = pane !== "process";
            boolButton(graphToggle, graphVisible);
            graphToggle.textContent = graphVisible ? "📊 Hide Graph" : "📊 Show Graph";
        }
    }

    function drawTelemetryGraph() {
        if (!graphCanvas || !telemetryStrip || telemetryStrip.hidden) return;
        const rect = graphCanvas.getBoundingClientRect();
        const w = Math.max(120, Math.floor(rect.width));
        const h = Math.max(60, Math.floor(rect.height || 76));
        const dpr = Math.min(2, window.devicePixelRatio || 1);
        if (graphCanvas.width !== Math.floor(w * dpr) || graphCanvas.height !== Math.floor(h * dpr)) {
            graphCanvas.width = Math.floor(w * dpr);
            graphCanvas.height = Math.floor(h * dpr);
        }
        const ctx = graphCanvas.getContext("2d");
        if (!ctx) return;
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, w, h);

        // Subtle horizontal 25% / 50% / 75% grid lines
        ctx.strokeStyle = "rgba(148, 163, 184, 0.16)";
        ctx.lineWidth = 1;
        for (const pct of [0.25, 0.5, 0.75]) {
            const y = Math.round(h - pct * (h - 6) - 3) + 0.5;
            ctx.beginPath();
            ctx.moveTo(0, y);
            ctx.lineTo(w, y);
            ctx.stroke();
        }

        if (!telemetryHistory.length) return;
        const count = MAX_GRAPH_POINTS;
        const stepX = w / Math.max(1, count - 1);
        const startIdx = count - telemetryHistory.length;

        const plotLine = (getter, color, fillColor = null) => {
            const pts = [];
            telemetryHistory.forEach((pt, idx) => {
                const v = getter(pt);
                if (v == null || Number.isNaN(v)) return;
                const x = (startIdx + idx) * stepX;
                const y = h - 3 - (Math.max(0, Math.min(100, v)) / 100) * (h - 6);
                pts.push([x, y]);
            });
            if (!pts.length) return;
            if (pts.length === 1) {
                pts.unshift([Math.max(0, pts[0][0] - stepX), pts[0][1]]);
            }
            if (fillColor) {
                ctx.beginPath();
                ctx.moveTo(pts[0][0], h - 2);
                for (const [x, y] of pts) ctx.lineTo(x, y);
                ctx.lineTo(pts[pts.length - 1][0], h - 2);
                ctx.closePath();
                ctx.fillStyle = fillColor;
                ctx.fill();
            }
            ctx.beginPath();
            pts.forEach(([x, y], i) => (i === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y)));
            ctx.strokeStyle = color;
            ctx.lineWidth = 1.6;
            ctx.lineJoin = "round";
            ctx.stroke();
        };

        plotLine((p) => p.ramPct, "#63b3ed");
        plotLine((p) => p.gpu, "#f6ad55");
        plotLine((p) => p.cpu, "#48bb78", "rgba(72, 187, 120, 0.18)");
    }

    function renderCoreBars(tel) {
        if (!tel || !coreBarsEl) return;
        const ramPct = tel.ram_total ? (tel.ram_used / tel.ram_total) * 100 : 0;
        const legCpu = byId("tasks-leg-cpu");
        const legRam = byId("tasks-leg-ram");
        const legGpu = byId("tasks-leg-gpu");
        const coresCount = byId("tasks-cores-count");
        if (legCpu) legCpu.textContent = `${tel.cpu_pct.toFixed(1)}%`;
        if (legRam) legRam.textContent = `${ramPct.toFixed(0)}%`;
        if (legGpu) legGpu.textContent = tel.gpu_pct != null ? `${tel.gpu_pct.toFixed(0)}%` : "N/A";
        const cores = tel.per_core_cpu || [];
        if (coresCount) coresCount.textContent = `${cores.length} logical`;

        const frag = document.createDocumentFragment();
        const makeBar = (pct, title, cls = "", label = "") => {
            const col = element("div", "tasks-bar-col");
            col.title = title;
            const track = element("div", "tasks-bar-track");
            const fill = element("div", "tasks-bar-fill" + (cls ? ` ${cls}` : ""));
            fill.style.height = `${Math.max(2, Math.min(100, pct)).toFixed(0)}%`;
            track.append(fill);
            col.append(track);
            if (label) col.append(element("span", "tasks-bar-lbl", label));
            return col;
        };

        cores.forEach((pct, i) => {
            const tone = pct >= 85 ? "is-crit" : pct >= 60 ? "is-warn" : "";
            frag.append(makeBar(pct, `Core ${i}: ${pct.toFixed(1)}%`, tone));
        });
        frag.append(element("div", "tasks-bar-sep"));
        frag.append(makeBar(tel.gpu_pct ?? 0, tel.gpu_pct != null ? `GPU: ${tel.gpu_pct.toFixed(1)}%` : "GPU: N/A", "is-gpu", "GPU"));
        frag.append(makeBar(ramPct, `RAM: ${ramPct.toFixed(1)}% (${formatRam(tel.ram_used)} / ${formatRam(tel.ram_total)})`, "is-ram", "RAM"));
        coreBarsEl.replaceChildren(frag);
    }

    function renderFooter(tel) {
        if (!footerBar) return;
        if (!tel) {
            footerBar.hidden = true;
            return;
        }
        footerBar.hidden = false;
        const ramPct = tel.ram_total ? ((tel.ram_used / tel.ram_total) * 100).toFixed(0) : "0";
        const items = [
            ["CPU", `${tel.cpu_pct.toFixed(1)}%`],
            ["GPU", tel.gpu_pct != null ? `${tel.gpu_pct.toFixed(0)}%` : "N/A"],
            ["RAM", `${formatRam(tel.ram_used)} / ${formatRam(tel.ram_total)} (${ramPct}%)`],
            ["Processes", locale.format(tel.total_processes)],
            ["Threads", locale.format(tel.total_threads)],
            ["Handles", locale.format(tel.total_handles)],
            ["Uptime", formatSystemUptime(tel.uptime_secs)]
        ];
        footerBar.replaceChildren(...items.map(([k, v]) => {
            const span = element("span", "tasks-footer-item", `${k} `);
            span.append(element("strong", "", v));
            return span;
        }));
    }

    function attachProcessIcon(procCell, path, prefixNodes = []) {
        const titleEl = procCell.firstElementChild;
        if (titleEl && (path || prefixNodes.length)) {
            const wrap = element("span", "cw-name-with-icon");
            titleEl.before(wrap);
            for (const n of prefixNodes) wrap.append(n);
            if (path) {
                const ico = document.createElement("img");
                ico.className = "cw-app-icon";
                ico.loading = "lazy";
                ico.alt = "";
                ico.src = `http://corewatch-icon.localhost/?path=${encodeURIComponent(path)}`;
                ico.addEventListener("error", () => { ico.hidden = true; });
                wrap.append(ico);
            }
            wrap.append(titleEl);
        }
    }

    async function terminateFamily(group) {
        const terminable = group.children.filter((p) => p.token);
        if (!terminable.length || changing) return;
        if (!await confirmDashboardAction(
            `End all ${terminable.length} ${group.name} processes?`,
            `Terminate all ${terminable.length} running instances of ${group.name}?`
        )) return;
        changing = true;
        try {
            let ended = 0;
            for (const p of terminable) {
                try {
                    await invoke("tasks_action", { action: { kind: "terminate", pid: p.pid, token: p.token } });
                    ended++;
                } catch { /* continue remaining PIDs */ }
            }
            notice = `Ended ${ended}/${terminable.length} ${group.name} process(es).`;
            window.showToast?.(notice, ended ? "ok" : "warn");
            if (refreshing) await refreshing;
            await reload();
        } finally {
            changing = false;
            schedule();
        }
    }

    function formatUptime(startSec) {
        if (!startSec) return "—";
        const secs = Math.max(0, Math.floor(Date.now() / 1000) - startSec);
        const h = Math.floor(secs / 3600);
        const m = Math.floor((secs % 3600) / 60);
        const s = secs % 60;
        return h > 0 ? `${h}h ${m}m` : m > 0 ? `${m}m ${s}s` : `${s}s`;
    }

    function renderProcessDetail(proc) {
        const panel = byId("tasks-detail-panel");
        if (!panel) return;
        if (!proc) {
            inspectedPid = null;
            panel.hidden = true;
            panel.replaceChildren();
            return;
        }
        inspectedPid = proc.pid;
        panel.hidden = false;
        panel.replaceChildren();

        const hostedServices = (snapshot?.services || []).filter((s) => s.process_id === proc.pid);
        const ownedSockets = (snapshot?.sockets || []).filter((s) => s.pid === proc.pid);

        const head = element("div", "tasks-detail-head");
        const titleWrap = element("div", "tasks-detail-title");
        if (proc.path) {
            const ico = document.createElement("img");
            ico.className = "cw-app-icon";
            ico.alt = "";
            ico.src = `http://corewatch-icon.localhost/?path=${encodeURIComponent(proc.path)}`;
            ico.addEventListener("error", () => { ico.hidden = true; });
            titleWrap.append(ico);
        }
        titleWrap.append(
            element("strong", "", proc.name),
            element("span", "diag-pill diag-neutral", `PID ${proc.pid}`),
            element("span", "diag-pill " + (/sleep|stop|zombie/i.test(proc.status || "") ? "diag-warn" : "diag-ok"), proc.status || "Running")
        );

        const headActs = element("div", "panel-actions");
        if (proc.path) {
            headActs.append(button("📂 Open Folder", () => act({ kind: "folder", pid: proc.pid }, "Reveal process executable")));
        }
        if (ownedSockets.length) {
            headActs.append(button(`🔌 Sockets (${ownedSockets.length})`, () => {
                search.value = String(proc.pid);
                select("socket");
            }));
        }
        if (hostedServices.length) {
            headActs.append(button(`🛠 Services (${hostedServices.length})`, () => {
                search.value = String(proc.pid);
                select("service");
            }));
        }
        if (proc.token) {
            headActs.append(button("🛑 End Process", () => act({ kind: "terminate", pid: proc.pid, token: proc.token }, `End ${proc.name} (PID ${proc.pid})`, true), true));
        }
        headActs.append(button("✕ Close", () => {
            renderProcessDetail(null);
            for (const tr of table.querySelectorAll("tr.tasks-row-selected")) tr.classList.remove("tasks-row-selected");
        }));
        head.append(titleWrap, headActs);

        const kpi = element("div", "tasks-detail-metrics");
        const addChip = (label, val, tone = "") => {
            const chip = element("span", "tasks-detail-chip" + (tone ? ` tone-${tone}` : ""));
            chip.append(element("span", "tasks-chip-label", label), element("strong", "", String(val)));
            return chip;
        };
        const parentProc = proc.parent_pid ? owners.get(proc.parent_pid) : null;
        const parentChip = element("span", "tasks-detail-chip");
        parentChip.append(element("span", "tasks-chip-label", "Parent"));
        if (proc.parent_pid && parentProc) {
            const pBtn = actionButton(`${parentProc.name} (${proc.parent_pid})`, () => renderProcessDetail(parentProc));
            pBtn.className = "diag-event-link clickable-value";
            parentChip.append(pBtn);
        } else {
            parentChip.append(element("strong", "", proc.parent_pid ? `PID ${proc.parent_pid}` : "—"));
        }
        kpi.append(
            parentChip,
            addChip("Priority", proc.priority || "—"),
            addChip("Affinity", proc.affinity || "—"),
            addChip("CPU", `${proc.cpu.toFixed(1)}%`, proc.cpu >= 25 ? "crit" : proc.cpu >= 10 ? "warn" : ""),
            addChip("RAM", formatRam(proc.ram), proc.ram >= 4 * 1024 ** 3 ? "crit" : proc.ram >= 1024 ** 3 ? "warn" : ""),
            addChip("Handles", proc.handles != null ? locale.format(proc.handles) : "—"),
            addChip("Threads", proc.threads != null ? locale.format(proc.threads) : "—"),
            addChip("Uptime", formatUptime(proc.start_time)),
            addChip("Disk R/W", `${formatRam(proc.disk_read || 0)} / ${formatRam(proc.disk_written || 0)}`)
        );

        const infoGrid = element("div", "tasks-detail-grid");
        const pathBox = element("div", "tasks-detail-box");
        const pathHead = element("div", "tasks-detail-box-head");
        pathHead.append(element("span", "tasks-detail-box-label", "Executable Path"));
        if (proc.path) {
            pathHead.append(button("📋 Copy", () => {
                navigator.clipboard?.writeText(proc.path).then(() => window.showToast?.("Copied executable path", "ok", 2000)).catch(() => {});
            }));
        }
        pathBox.append(pathHead, element("div", "tasks-detail-code", proc.path || "(Protected / System process path unavailable)"));

        const cmdBox = element("div", "tasks-detail-box");
        const cmdHead = element("div", "tasks-detail-box-head");
        cmdHead.append(element("span", "tasks-detail-box-label", "Command Line"));
        if (proc.cmd_line) {
            cmdHead.append(button("📋 Copy", () => {
                navigator.clipboard?.writeText(proc.cmd_line).then(() => window.showToast?.("Copied command line", "ok", 2000)).catch(() => {});
            }));
        }
        cmdBox.append(cmdHead, element("div", "tasks-detail-code", proc.cmd_line || "—"));
        infoGrid.append(pathBox, cmdBox);

        panel.append(head, kpi, infoGrid);

        if (hostedServices.length) {
            const svcCard = element("div", "tasks-detail-box");
            svcCard.append(element("span", "tasks-detail-box-label", `Hosted Services (${hostedServices.length})`));
            const list = element("div", "tasks-detail-pills");
            for (const s of hostedServices.slice(0, 20)) {
                list.append(element("span", "diag-pill diag-ok", `${s.display_name || s.name} (${s.name})`));
            }
            svcCard.append(list);
            panel.append(svcCard);
        }
        if (ownedSockets.length) {
            const sockCard = element("div", "tasks-detail-box");
            sockCard.append(element("span", "tasks-detail-box-label", `Open Ports & Sockets (${ownedSockets.length})`));
            const list = element("div", "tasks-detail-pills");
            for (const s of ownedSockets.slice(0, 16)) {
                list.append(element("span", "diag-pill diag-neutral", `${s.protocol} ${s.address}:${s.port}${s.remote ? ` → ${s.remote}` : ""} (${s.state})`));
            }
            sockCard.append(list);
            panel.append(sockCard);
        }
    }

    function processRow(process, treeBranch = "") {
        const ram = formatRam(process.ram);
        const actions = element("td", ""); actions.append(ownerActions(process));
        const row = element("tr", (treeBranch ? "tasks-child-row" : "") + (inspectedPid === process.pid ? " tasks-row-selected" : ""));
        row.style.cursor = "pointer";
        row.title = `Click to inspect ${process.name} (PID ${process.pid})`;
        row.addEventListener("click", (ev) => {
            if (ev.target.closest("button")) return;
            for (const tr of table.querySelectorAll("tr.tasks-row-selected")) tr.classList.remove("tasks-row-selected");
            row.classList.add("tasks-row-selected");
            renderProcessDetail(process);
        });
        const statusTd = element("td", "", process.status || "Run");
        const prioTd = element("td", "");
        prioTd.append(priorityBadge(process.priority));
        const affTd = element("td", "tasks-number", process.affinity || "—");
        const cpuTd = element("td", "tasks-number" + (process.cpu >= 25 ? " task-sev-crit" : process.cpu >= 10 ? " task-sev-warn" : ""), process.cpu.toFixed(1) + "%");
        const ramTd = element("td", "tasks-number" + (process.ram >= 4 * 1024 ** 3 ? " task-sev-crit" : process.ram >= 1024 ** 3 ? " task-sev-warn" : ""), ram);
        const hdlTd = element("td", "tasks-number" + ((process.handles ?? 0) >= 15000 ? " task-sev-crit" : (process.handles ?? 0) >= 5000 ? " task-sev-warn" : ""), process.handles != null ? locale.format(process.handles) : "—");
        const thrTd = element("td", "tasks-number", process.threads != null ? locale.format(process.threads) : "—");
        const procCell = line(process.name, treeBranch ? `PID ${locale.format(process.pid)}` : process.path);
        if (treeBranch) procCell.classList.add("tasks-child-cell");
        if (process.has_rule) {
            const titleEl = procCell.querySelector("strong");
            if (titleEl) {
                const pin = element("span", "tasks-group-count", "📌");
                pin.title = "Persistent rule active";
                titleEl.append(pin);
            }
        }
        const prefix = treeBranch ? [element("span", "tasks-tree-branch", treeBranch)] : [];
        attachProcessIcon(procCell, process.path, prefix);
        row.append(procCell, element("td", "tasks-number", locale.format(process.pid)), statusTd, prioTd, affTd, cpuTd, ramTd, hdlTd, thrTd, actions);
        if (typeof bindContextMenu === "function") {
            bindContextMenu(row, `${process.name} (PID ${process.pid})`, () => {
                const items = [
                    { id: "inspect", name: "🔍 Inspect Process Details", run: () => renderProcessDetail(process) }
                ];
                if (process.path) {
                    items.push(
                        { id: "folder", name: "📂 Open Executable Folder", run: () => act({ kind: "folder", pid: process.pid }, "Reveal process executable") },
                        { id: "copy-path", name: "📋 Copy Executable Path", run: () => navigator.clipboard?.writeText(process.path).then(() => window.showToast?.("Copied executable path", "ok", 2000)) }
                    );
                }
                if (process.cmd_line) {
                    items.push({ id: "copy-cmd", name: "📋 Copy Command Line", run: () => navigator.clipboard?.writeText(process.cmd_line).then(() => window.showToast?.("Copied command line", "ok", 2000)) });
                }
                const sockCount = (snapshot?.sockets || []).filter((s) => s.pid === process.pid).length;
                if (sockCount) {
                    items.push({ id: "sockets", name: `🔌 View Open Sockets (${sockCount})`, run: () => { search.value = String(process.pid); select("socket"); } });
                }
                const svcCount = (snapshot?.services || []).filter((s) => s.process_id === process.pid).length;
                if (svcCount) {
                    items.push({ id: "services", name: `🛠 View Hosted Services (${svcCount})`, run: () => { search.value = String(process.pid); select("service"); } });
                }
                if (process.token) {
                    items.push({ kind: "separator" });
                    for (const [level, label] of PRIORITY_OPTIONS) {
                        const isCur = process.priority === label;
                        items.push({
                            id: `prio-${level}`,
                            name: `${isCur ? "✓ " : "   "}Priority: ${label}`,
                            run: () => act({ kind: "set_priority", pid: process.pid, token: process.token, level }, `Set ${process.name} priority to ${label}`)
                        });
                    }
                    items.push({ kind: "separator" });
                    for (const [preset, label] of [
                        ["all", "All Cores"],
                        ["first_half", "First Half (CCD0 / P-Cores)"],
                        ["second_half", "Second Half (CCD1 / E-Cores)"],
                        ["even", "Even Cores (No SMT)"]
                    ]) {
                        items.push({
                            id: `aff-${preset}`,
                            name: `   Affinity: ${label}`,
                            run: () => act({ kind: "set_affinity", pid: process.pid, token: process.token, preset }, `Set ${process.name} affinity to ${label}`)
                        });
                    }
                    items.push({ kind: "separator" });
                    const curPrioKey = PRIORITY_OPTIONS.find(([, lbl]) => lbl === process.priority)?.[0] || "normal";
                    items.push({
                        id: "rule-save-prio",
                        name: `📌 Always Keep Priority (${process.priority || "Normal"})`,
                        run: () => act({ kind: "set_rule", name: process.name, priority: curPrioKey, affinity: null }, `Save persistent rule for ${process.name}`)
                    });
                    items.push({
                        id: "rule-below",
                        name: "📌 Always Below Normal (Background)",
                        run: () => act({ kind: "set_rule", name: process.name, priority: "below_normal", affinity: null }, `Pin ${process.name} to Below Normal`)
                    });
                    if (process.has_rule) {
                        items.push({
                            id: "rule-clear",
                            name: "✕ Clear Persistent Rule",
                            run: () => act({ kind: "set_rule", name: process.name, priority: null, affinity: null }, `Clear persistent rule for ${process.name}`)
                        });
                    }
                    items.push(
                        { kind: "separator" },
                        { id: "end", name: `🛑 End ${process.name} (PID ${process.pid})`, tone: "danger", run: () => act({ kind: "terminate", pid: process.pid, token: process.token }, `End ${process.name} (PID ${process.pid})`, true) }
                    );
                }
                return items;
            });
        }
        return row;
    }

    function processGroupRow(group) {
        const expanded = expandedGroups.has(group.key);
        const row = element("tr", "tasks-group-row");
        row.addEventListener("click", (ev) => {
            if (ev.target.closest("button")) return;
            if (expandedGroups.has(group.key)) expandedGroups.delete(group.key);
            else expandedGroups.add(group.key);
            render();
        });
        const procCell = line(group.name, group.path);
        const chev = element("span", "tasks-group-chevron", expanded ? "▾" : "▸");
        attachProcessIcon(procCell, group.path, [chev]);
        const titleEl = procCell.querySelector("strong");
        if (titleEl) {
            titleEl.append(element("span", "tasks-group-count", `${group.children.length}`));
        }
        const statusTd = element("td", "", "Run");
        const prioTd = element("td", "");
        prioTd.append(priorityBadge(group.priority));
        const affTd = element("td", "tasks-number", group.affinity || "—");
        const cpuTd = element("td", "tasks-number" + (group.cpu >= 25 ? " task-sev-crit" : group.cpu >= 10 ? " task-sev-warn" : ""), group.cpu.toFixed(1) + "%");
        const ramTd = element("td", "tasks-number" + (group.ram >= 4 * 1024 ** 3 ? " task-sev-crit" : group.ram >= 1024 ** 3 ? " task-sev-warn" : ""), formatRam(group.ram));
        const hdlTd = element("td", "tasks-number" + (group.handles >= 15000 ? " task-sev-crit" : group.handles >= 5000 ? " task-sev-warn" : ""), locale.format(group.handles));
        const thrTd = element("td", "tasks-number", locale.format(group.threads));
        const actsCell = element("td", "");
        const bar = element("div", "panel-actions tasks-row-actions");
        const lead = group.children[0];
        if (lead) bar.append(button("Info", () => renderProcessDetail(lead)));
        if (lead?.path) bar.append(button("Folder", () => act({ kind: "folder", pid: lead.pid }, "Reveal process executable")));
        if (group.children.some((p) => p.token)) {
            bar.append(button("End All", () => void terminateFamily(group), true));
        }
        actsCell.append(bar);
        row.append(procCell, element("td", "tasks-number", `${group.children.length} procs`), statusTd, prioTd, affTd, cpuTd, ramTd, hdlTd, thrTd, actsCell);
        return row;
    }

    function compareProcesses(a, b, key, dir) {
        if (key === "name") return dir * a.name.localeCompare(b.name) || a.pid - b.pid;
        if (key === "status") return dir * String(a.status || "").localeCompare(String(b.status || "")) || a.pid - b.pid;
        if (key === "priority") return dir * (priorityRank(a.priority) - priorityRank(b.priority)) || a.pid - b.pid;
        return dir * ((a[key] ?? -1) - (b[key] ?? -1)) || a.pid - b.pid;
    }

    function groupProcessRows(rows, key, dir) {
        const byName = new Map();
        for (const p of rows) {
            const k = (p.name || "").toLowerCase();
            if (!byName.has(k)) byName.set(k, []);
            byName.get(k).push(p);
        }
        const entries = [];
        for (const [k, children] of byName.entries()) {
            children.sort((a, b) => compareProcesses(a, b, key, dir));
            if (children.length === 1) {
                entries.push({ isGroup: false, item: children[0] });
            } else {
                const cpu = children.reduce((s, p) => s + (p.cpu ?? 0), 0);
                const ram = children.reduce((s, p) => s + (p.ram ?? 0), 0);
                const handles = children.reduce((s, p) => s + (p.handles ?? 0), 0);
                const threads = children.reduce((s, p) => s + (p.threads ?? 0), 0);
                const path = children.find((p) => p.path)?.path || "";
                const prios = new Set(children.map((p) => p.priority).filter((v) => v && v !== "—"));
                const priority = prios.size === 1 ? [...prios][0] : prios.size > 1 ? "Mixed" : "—";
                const affs = new Set(children.map((p) => p.affinity).filter((v) => v && v !== "—"));
                const affinity = affs.size === 1 ? [...affs][0] : affs.size > 1 ? "Mixed" : "—";
                entries.push({
                    isGroup: true,
                    key: k,
                    name: children[0].name,
                    path,
                    pid: children[0].pid,
                    status: "Run",
                    priority,
                    affinity,
                    cpu,
                    ram,
                    handles,
                    threads,
                    children
                });
            }
        }
        entries.sort((ea, eb) => {
            const a = ea.isGroup ? ea : ea.item;
            const b = eb.isGroup ? eb : eb.item;
            return compareProcesses(a, b, key, dir);
        });
        return entries;
    }

    function serviceRow(service) {
        const stoppedAuto = isStoppedAuto(service);
        const row = element("tr", stoppedAuto ? "tasks-stopped-auto" : "");
        const state = element("td", "");
        state.append(element("span", "diag-pill " + (service.state === "Running" ? "diag-ok" : service.state === "Stopped" ? "diag-crit" : "diag-warn"), service.state));
        const mode = element("select", "tab-sort-select");
        const startup = service.start_mode === "Auto" ? "automatic" : service.start_mode.toLowerCase();
        mode.replaceChildren(new Option(service.delayed_auto_start ? "Auto (Delayed)" : "Auto", "automatic"), new Option("Manual", "manual"), new Option("Disabled", "disabled"));
        if (!["automatic", "manual", "disabled"].includes(startup)) mode.add(new Option(service.start_mode, startup));
        mode.value = startup;
        mode.disabled = !snapshot.elevated;
        mode.setAttribute("aria-label", service.name + " startup type");
        const change = (action, label, destructive) => act({ kind: "service", name: service.name, action }, label, destructive);
        mode.addEventListener("change", () => {
            const next = mode.value;
            mode.value = startup;
            void change(next, `Set ${service.name} startup to ${next}`, next === "disabled");
        });
        const startupCell = element("td", ""); startupCell.append(mode);
        const pidCell = element("td", "tasks-number");
        if (service.process_id) {
            const pidBtn = actionButton(String(service.process_id), () => jumpToPid(service.process_id));
            pidBtn.className = "diag-event-link clickable-value";
            pidBtn.title = `Inspect PID ${service.process_id} in Processes`;
            pidCell.append(pidBtn);
        } else {
            pidCell.textContent = "—";
        }
        const actions = element("td", ""); const bar = element("div", "panel-actions tasks-row-actions"); actions.append(bar);
        if (service.state === "Running") {
            bar.append(button("Restart", () => change("restart", `Restart ${service.name}`, true)), button("Stop", () => change("stop", `Stop ${service.name}`, true), true));
        } else if (service.state === "Stopped" && service.start_mode !== "Disabled") {
            bar.append(button("Start", () => change("start", `Start ${service.name}`, false)));
        }
        for (const control of bar.children) { control.disabled = !snapshot.elevated; control.title = snapshot.elevated ? "" : "Requires administrator privileges"; }
        const sub = [service.name, service.start_name, service.binary_path].filter(Boolean).join(" · ");
        row.append(line(service.display_name, sub), state, startupCell, pidCell, actions);
        return row;
    }

    function socketRow(socket) {
        const process = owners.get(socket.pid);
        const local = socket.address.includes(":") ? `[${socket.address}]:${socket.port}` : `${socket.address}:${socket.port}`;
        const protoCell = element("td", "");
        protoCell.append(element("span", "diag-pill " + (socket.protocol === "TCP" ? "task-proto-tcp" : "task-proto-udp"), socket.protocol));
        const localCell = element("td", "");
        const localSpan = element("span", "", local);
        localSpan.dataset.sensitive = "true";
        localCell.append(localSpan);
        if (socket.service && socket.service !== "Custom") {
            localCell.append(document.createTextNode(" "), element("span", "cache-tag", socket.service));
        }
        const remoteCell = element("td", "", socket.remote ?? "—");
        if (socket.remote) remoteCell.dataset.sensitive = "true";
        const stateCell = element("td", "");
        const stCls = socket.state === "Listen" ? "diag-ok" : socket.state === "Established" ? "task-proto-tcp" : /wait|clos/i.test(socket.state) ? "diag-warn" : "diag-neutral";
        stateCell.append(element("span", "diag-pill " + stCls, socket.state));
        const actions = element("td", "");
        const bar = ownerActions(process, "End PID");
        bar.prepend(button("Copy", async () => {
            if (document.documentElement.dataset.streamerMode === "on") {
                window.showToast?.("Censored in Streamer Mode", "warn", 1500);
                return;
            }
            try { await navigator.clipboard.writeText(local); status.textContent = `Copied ${local}.`; window.showToast?.(`Copied ${local}`, "ok", 1600); }
            catch { status.textContent = "The clipboard is unavailable."; }
        }));
        actions.append(bar);
        const row = element("tr", "");
        const ownerTitle = `${ownerName(socket.pid)} (${socket.pid})`;
        row.append(protoCell, localCell, remoteCell, stateCell,
            line(ownerTitle, process?.path, socket.pid > 4 ? () => jumpToPid(socket.pid) : null), actions);
        return row;
    }

    function renderSummary() {
        const { processes, services, sockets } = snapshot;
        const totalHandles = processes.reduce((total, process) => total + (process.handles ?? 0), 0);
        const stats = [
            ["Processes", processes.length],
            ["Handles", totalHandles],
            ["Services Running", `${services.filter((s) => s.state === "Running").length} / ${services.length}`],
            ["Stopped Auto", services.filter(isStoppedAuto).length],
            ["TCP Listening", sockets.filter(isTcpListen).length],
            ["Established TCP", sockets.filter((socket) => socket.state === "Established").length],
            ["UDP Bound", sockets.filter((socket) => socket.protocol === "UDP").length]
        ];
        byId("tasks-summary").replaceChildren(...stats.map(([label, count]) => {
            const badge = element("span", "tasks-stat", label + " ");
            badge.append(element("strong", "", typeof count === "number" ? locale.format(count) : count));
            return badge;
        }));
    }

    function appendMoreRow(content, shown, totalCount, colCount) {
        if (shown >= totalCount) return;
        const remaining = totalCount - shown;
        const tr = element("tr", "");
        const td = document.createElement("td");
        td.colSpan = colCount;
        td.style.textAlign = "center";
        const bar = element("div", "panel-actions");
        bar.style.justifyContent = "center";
        const nextBtn = button(`Show +${Math.min(PAGE_SIZE, remaining)} more (${remaining} left)`, () => {
            visibleLimit += PAGE_SIZE;
            render();
        });
        const allBtn = button(`Show All (${locale.format(totalCount)})`, () => {
            visibleLimit = totalCount;
            render();
        });
        bar.append(nextBtn, allBtn);
        td.append(bar);
        tr.append(td);
        content.append(tr);
    }

    function requestRender(resetLimit = false) {
        if (resetLimit) visibleLimit = PAGE_SIZE;
        for (const tab of tabs) boolButton(tab, tab.dataset.taskPane === pane);
        for (const btn of filters.children) boolButton(btn, btn.dataset.taskFilter === filter);
        if (renderRaf) cancelAnimationFrame(renderRaf);
        renderRaf = requestAnimationFrame(() => {
            renderRaf = 0;
            render();
        });
    }

    function render() {
        for (const tab of tabs) boolButton(tab, tab.dataset.taskPane === pane);
        sort.hidden = pane !== "process";
        filters.hidden = false;
        for (const button of filters.children) boolButton(button, button.dataset.taskFilter === filter);
        updateTelemetryStripVisibility();
        if (pane === "process" && graphVisible) drawTelemetryGraph();
        if (!snapshot) return;
        if (inspectedPid != null) {
            const currentProc = owners.get(inspectedPid) || null;
            renderProcessDetail(currentProc);
        }
        const scroll = scrollBox;
        const rowHeight = scroll.scrollTop;
        let rows, columns, makeRow, total, name;
        const curSort = sortState[pane];
        if (pane === "process") {
            const matched = snapshot.processes.filter((p) => searchMatch(p.name, p.pid, p.path));
            const key = curSort.key;
            const dir = curSort.dir;
            columns = [["name", "Process / Path"], ["pid", "PID"], ["status", "Status"], ["priority", "Priority"], ["affinity", "Affinity"], ["cpu", "CPU"], ["ram", "RAM"], ["handles", "Handles"], ["threads", "Threads"], [null, "Actions"]];
            if (filter === "grouped") {
                const grouped = groupProcessRows(matched, key, dir);
                totalMatchedRows = grouped.length;
                const slice = grouped.slice(0, visibleLimit);
                const content = document.createDocumentFragment();
                for (const entry of slice) {
                    if (!entry.isGroup) {
                        content.append(processRow(entry.item));
                    } else {
                        content.append(processGroupRow(entry));
                        if (expandedGroups.has(entry.key)) {
                            entry.children.forEach((child, i) => {
                                content.append(processRow(child, i === entry.children.length - 1 ? "└─" : "├─"));
                            });
                        }
                    }
                }
                appendMoreRow(content, slice.length, grouped.length, columns.length);
                const header = element("tr", "");
                for (const [colKey, caption] of columns) {
                    const arrow = colKey && colKey === curSort.key ? (curSort.dir < 0 ? " ▼" : " ▲") : "";
                    const th = element("th", colKey ? "tasks-sortable-th" : "", caption + arrow);
                    if (colKey) th.dataset.sortKey = colKey;
                    header.append(th);
                }
                columnsEl.replaceChildren(header);
                table.replaceChildren(content);
                scroll.scrollTop = rowHeight;
                const customStatus = `Showing ${locale.format(slice.length)} of ${locale.format(grouped.length)} families (${locale.format(matched.length)} of ${locale.format(snapshot.processes.length)} processes).`;
                status.textContent = [notice, customStatus, ...snapshot.errors].filter(Boolean).join(" ");
                return;
            }
            let activeSource = matched;
            if (filter === "active") {
                activeSource = matched.filter((p) => p.cpu >= 0.3 || (p._diskDelta || 0) > 4096);
                if (!activeSource.length) activeSource = matched.filter((p) => p.cpu >= 0.1);
            }
            rows = activeSource.sort((a, b) => compareProcesses(a, b, key, dir));
            [makeRow, total, name] = [processRow, snapshot.processes.length, filter === "active" ? "active processes" : "processes"];
        } else if (pane === "service") {
            rows = snapshot.services.filter((s) => serviceMatches(s) && searchMatch(s.name, s.display_name, s.start_name, s.binary_path, s.process_id));
            const key = curSort.key;
            const dir = curSort.dir;
            rows.sort((a, b) => {
                if (key === "auto") return Number(isStoppedAuto(b)) - Number(isStoppedAuto(a)) || a.display_name.localeCompare(b.display_name);
                if (key === "state") return dir * a.state.localeCompare(b.state) || a.display_name.localeCompare(b.display_name);
                if (key === "start") return dir * a.start_mode.localeCompare(b.start_mode) || a.display_name.localeCompare(b.display_name);
                if (key === "pid") return dir * ((a.process_id ?? 0) - (b.process_id ?? 0));
                return dir * a.display_name.localeCompare(b.display_name);
            });
            columns = [["name", "Service / Account"], ["state", "State"], ["start", "Startup"], ["pid", "PID"], [null, "Control"]];
            [makeRow, total, name] = [serviceRow, snapshot.services.length, "Windows services"];
        } else {
            rows = snapshot.sockets.filter((s) => socketMatches(s) && searchMatch(s.protocol, s.address, s.port, s.service, s.remote, s.state, s.pid, ownerName(s.pid)));
            const key = curSort.key;
            const dir = curSort.dir;
            rows.sort((a, b) => {
                if (key === "proto") return dir * a.protocol.localeCompare(b.protocol) || a.port - b.port;
                if (key === "remote") return dir * (a.remote || "").localeCompare(b.remote || "");
                if (key === "state") return dir * a.state.localeCompare(b.state) || a.port - b.port;
                if (key === "owner") return dir * ownerName(a.pid).localeCompare(ownerName(b.pid)) || a.port - b.port;
                return dir * (a.port - b.port) || a.address.localeCompare(b.address);
            });
            columns = [["proto", "Proto"], ["port", "Local Port / Addr"], ["remote", "Remote Endpoint"], ["state", "State"], ["owner", "Owning Process (PID)"], [null, "Actions"]];
            [makeRow, total, name] = [socketRow, snapshot.sockets.length, "TCP/UDP sockets"];
        }
        totalMatchedRows = rows.length;
        const slice = rows.slice(0, visibleLimit);
        const header = element("tr", "");
        for (const [colKey, caption] of columns) {
            const arrow = colKey && colKey === curSort.key ? (curSort.dir < 0 ? " ▼" : " ▲") : "";
            const th = element("th", colKey ? "tasks-sortable-th" : "", caption + arrow);
            if (colKey) th.dataset.sortKey = colKey;
            header.append(th);
        }
        columnsEl.replaceChildren(header);
        const content = document.createDocumentFragment();
        for (const row of slice) content.append(makeRow(row));
        appendMoreRow(content, slice.length, rows.length, columns.length);
        table.replaceChildren(content);
        scroll.scrollTop = rowHeight;
        status.textContent = [notice, `Showing ${locale.format(slice.length)} of ${locale.format(rows.length)} matched (${locale.format(total)} ${name}).`, ...snapshot.errors].filter(Boolean).join(" ");
    }

    columnsEl.addEventListener("click", (ev) => {
        const th = ev.target.closest("th[data-sort-key]");
        if (!th) return;
        const key = th.dataset.sortKey;
        const cur = sortState[pane];
        if (cur.key === key) cur.dir = -cur.dir;
        else {
            cur.key = key;
            cur.dir = ["name", "proto", "port", "owner", "remote", "state", "start", "pid"].includes(key) ? 1 : -1;
        }
        if (pane === "process" && [...sort.options].some((o) => o.value === key)) sort.value = key;
        requestRender(true);
    });

    function select(next) {
        pane = next;
        filter = ruleSets[pane]?.[0][0] ?? "all";
        filters.replaceChildren(...(ruleSets[pane] ?? []).map(([id, label]) => {
            const node = actionButton(label, () => {
                filter = id;
                visibleLimit = PAGE_SIZE;
                render();
            });
            node.className = "filter-pill";
            node.dataset.taskFilter = id;
            return node;
        }));
        visibleLimit = PAGE_SIZE;
        if (scrollBox) scrollBox.scrollTop = 0;
        render();
    }

    function isInteracting() {
        return Boolean(
            Date.now() - lastScrollAt < 1500
            || document.querySelector("dialog[open]")
            || (table.contains(document.activeElement) && document.activeElement?.tagName === "SELECT")
        );
    }

    function schedule() {
        clearTimeout(timer);
        if (active && live && !changing && !document.hidden) {
            timer = setTimeout(() => {
                if (isInteracting()) {
                    schedule();
                    return;
                }
                void reload();
            }, 2500);
        }
    }

    function reload() {
        if (refreshing) return refreshing;
        clearTimeout(timer);
        refreshButton.disabled = true;
        refreshing = invoke("tasks_snapshot").then((data) => {
            const nextDisk = new Map();
            for (const p of data.processes) {
                const io = (p.disk_read || 0) + (p.disk_written || 0);
                const prev = prevDiskIo.get(p.pid);
                p._diskDelta = prev != null ? Math.max(0, io - prev) : 0;
                nextDisk.set(p.pid, io);
            }
            prevDiskIo = nextDisk;
            if (data.telemetry) {
                const tel = data.telemetry;
                const ramPct = tel.ram_total ? (tel.ram_used / tel.ram_total) * 100 : 0;
                telemetryHistory.push({ cpu: tel.cpu_pct, ramPct, gpu: tel.gpu_pct });
                if (telemetryHistory.length > MAX_GRAPH_POINTS) telemetryHistory.shift();
                renderCoreBars(tel);
                renderFooter(tel);
            }
            snapshot = data;
            owners = new Map(data.processes.map((process) => [process.pid, process]));
            show("tasks-stamp", "Snapshot: " + new Date().toLocaleTimeString());
            renderSummary();
            render();
            notice = "";
        }).catch((error) => { status.textContent = String(error); }).finally(() => {
            refreshing = null;
            refreshButton.disabled = false;
            schedule();
        });
        return refreshing;
    }

    tabs.forEach((tab) => tab.addEventListener("click", () => select(tab.dataset.taskPane)));
    graphToggle?.addEventListener("click", () => {
        graphVisible = !graphVisible;
        localStorage.setItem("cw.tasks.graphVisible", String(graphVisible));
        updateTelemetryStripVisibility();
        if (graphVisible && pane === "process") drawTelemetryGraph();
    });
    window.addEventListener("resize", () => {
        if (active && pane === "process" && graphVisible) drawTelemetryGraph();
    });
    search.addEventListener("input", () => {
        clearTimeout(searchTimer);
        searchTimer = setTimeout(() => requestRender(true), 120);
    });
    scrollBox?.addEventListener("scroll", () => {
        lastScrollAt = Date.now();
        if (visibleLimit < totalMatchedRows && scrollBox.scrollHeight - scrollBox.scrollTop - scrollBox.clientHeight < 180) {
            visibleLimit = Math.min(totalMatchedRows, visibleLimit + PAGE_SIZE);
            requestRender(false);
        }
    });
    sort.addEventListener("change", () => {
        sortState.process.key = sort.value;
        sortState.process.dir = ["name", "pid"].includes(sort.value) ? 1 : -1;
        requestRender(true);
    });
    refreshButton.addEventListener("click", reload);
    liveButton.addEventListener("click", () => {
        live = !live;
        boolButton(liveButton, live);
        liveButton.textContent = "Live: " + (live ? "ON" : "OFF");
        if (live) void reload(); else schedule();
    });
    document.addEventListener("visibilitychange", schedule);

    // ---- File Locksmith Drawer (Roadmap Section 6) ----
    const lockBox = byId("tasks-locksmith-box");
    const lockPathInput = byId("tasks-locksmith-path");
    const lockResults = byId("tasks-locksmith-results");
    async function runLocksmithScan(targetPath) {
        if (!lockResults) return;
        const clean = String(targetPath || "").trim();
        if (!clean) return;
        lockResults.textContent = "Querying Windows Restart Manager…";
        try {
            const list = await invoke("power_tools_action", { action: { kind: "find_file_lockers", path: clean } });
            if (!Array.isArray(list) || !list.length) {
                lockResults.replaceChildren(element("div", "mod-card-sub", "No running processes are currently locking this file or folder."));
                return;
            }
            const tbl = element("table", "tasks-table");
            tbl.innerHTML = "<thead><tr><th>PID</th><th>Process</th><th>Service</th><th>Type</th><th>Path</th><th>Action</th></tr></thead>";
            const tb = document.createElement("tbody");
            for (const p of list) {
                const tr = document.createElement("tr");
                const actTd = document.createElement("td");
                if (p.protected) {
                    const pill = element("span", "diag-pill diag-warn", `Protected`);
                    pill.title = p.protectedReason || "Protected process";
                    actTd.append(pill);
                } else {
                    const endBtn = document.createElement("button");
                    endBtn.type = "button";
                    endBtn.className = "console-clear-btn btn-danger";
                    endBtn.textContent = "⏹ End Process";
                    endBtn.addEventListener("click", async () => {
                        if (!p.token) return;
                        if (!(await confirmDashboardAction(`End ${p.name} (PID ${p.pid})?`, `Terminate '${p.name}' to release its file lock?`, "End Process"))) return;
                        try {
                            await invoke("power_tools_action", { action: { kind: "end_locker_process", pid: p.pid, token: p.token } });
                            window.showToast?.(`Ended ${p.name} (PID ${p.pid})`, "ok");
                            void runLocksmithScan(clean);
                        } catch (err) {
                            window.showToast?.(String(err), "crit");
                        }
                    });
                    actTd.append(endBtn);
                }
                tr.append(
                    element("td", "mod-mono", String(p.pid)),
                    element("td", "", p.name || "—"),
                    element("td", "mod-mono mod-card-sub", p.serviceName || "—"),
                    element("td", "mod-card-sub", p.appType || "—"),
                    element("td", "mod-mono mod-card-sub", p.exePath || "—"),
                    actTd
                );
                tb.append(tr);
            }
            tbl.append(tb);
            lockResults.replaceChildren(tbl);
        } catch (err) {
            lockResults.textContent = String(err);
        }
    }
    byId("tasks-locksmith-toggle")?.addEventListener("click", () => {
        if (!lockBox) return;
        lockBox.hidden = !lockBox.hidden;
        if (!lockBox.hidden) lockPathInput?.focus();
    });
    byId("tasks-locksmith-close")?.addEventListener("click", () => { if (lockBox) lockBox.hidden = true; });
    byId("tasks-locksmith-form")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        void runLocksmithScan(lockPathInput?.value || "");
    });
    window.cwOpenFileLocksmith = (filePath) => {
        if (lockBox) lockBox.hidden = false;
        if (lockPathInput) lockPathInput.value = filePath || "";
        if (filePath) void runLocksmithScan(filePath);
    };

    // ---- Environment Variables (PATH) Editor Drawer (Roadmap Section 6) ----
    const pathBox = byId("tasks-path-box");
    let pathScope = "user";
    let pathData = { user: [], machine: [], isAdmin: false };
    let pathDraft = [];
    async function loadPathEditor() {
        try {
            pathData = await invoke("power_tools_action", { action: { kind: "read_path_entries" } });
            pathDraft = (pathData[pathScope] || []).map((e) => ({ ...e }));
            renderPathEditor();
        } catch (err) {
            window.showToast?.(String(err), "crit");
        }
    }
    function renderPathEditor() {
        const kpi = byId("tasks-path-kpi");
        const listEl = byId("tasks-path-list");
        if (!listEl) return;
        const missingCnt = pathDraft.filter((e) => !e.exists).length;
        const dupCnt = pathDraft.filter((e) => e.isDuplicate).length;
        if (kpi) {
            const mk = (lbl, val, tone) => {
                const c = element("span", `mod-kpi-chip${tone ? ` is-${tone}` : ""}`);
                c.append(document.createTextNode(`${lbl}: `), element("strong", "", String(val)));
                return c;
            };
            kpi.replaceChildren(
                mk("Scope", pathScope === "machine" ? "System" : "User"),
                mk("Entries", pathDraft.length),
                mk("Missing", missingCnt, missingCnt ? "warn" : "ok"),
                mk("Duplicates", dupCnt, dupCnt ? "warn" : "ok"),
                mk("Admin", pathData.isAdmin ? "Yes" : "Read-Only (Machine)", pathData.isAdmin ? "ok" : "")
            );
        }
        const tbl = element("table", "tasks-table");
        tbl.innerHTML = "<thead><tr><th>Directory</th><th>Status</th><th style=\"width:110px;\">Order</th></tr></thead>";
        const tb = document.createElement("tbody");
        pathDraft.forEach((entry, idx) => {
            const tr = document.createElement("tr");
            const stTd = document.createElement("td");
            if (!entry.exists) stTd.append(element("span", "diag-pill diag-warn", "Missing"));
            else if (entry.isDuplicate) stTd.append(element("span", "diag-pill diag-crit", "Duplicate"));
            else stTd.append(element("span", "diag-pill diag-ok", "OK"));
            const ordTd = document.createElement("td");
            const acts = element("div", "panel-actions");
            const mkB = (lbl, fn, cls = "console-clear-btn") => {
                const b = document.createElement("button");
                b.type = "button"; b.className = cls; b.textContent = lbl; b.addEventListener("click", fn); return b;
            };
            acts.append(
                mkB("↑", () => { if (idx > 0) { [pathDraft[idx - 1], pathDraft[idx]] = [pathDraft[idx], pathDraft[idx - 1]]; renderPathEditor(); } }),
                mkB("↓", () => { if (idx < pathDraft.length - 1) { [pathDraft[idx + 1], pathDraft[idx]] = [pathDraft[idx], pathDraft[idx + 1]]; renderPathEditor(); } }),
                mkB("✕", () => { pathDraft.splice(idx, 1); renderPathEditor(); }, "console-clear-btn btn-danger")
            );
            ordTd.append(acts);
            tr.append(element("td", "mod-mono", entry.raw), stTd, ordTd);
            tb.append(tr);
        });
        tbl.append(tb);
        listEl.replaceChildren(tbl);
    }
    byId("tasks-path-toggle")?.addEventListener("click", () => {
        if (!pathBox) return;
        pathBox.hidden = !pathBox.hidden;
        if (!pathBox.hidden) void loadPathEditor();
    });
    byId("tasks-path-close")?.addEventListener("click", () => { if (pathBox) pathBox.hidden = true; });
    for (const btn of document.querySelectorAll("[data-path-scope]")) {
        btn.addEventListener("click", () => {
            pathScope = btn.dataset.pathScope;
            for (const b of document.querySelectorAll("[data-path-scope]")) b.classList.toggle("active", b === btn);
            pathDraft = (pathData[pathScope] || []).map((e) => ({ ...e }));
            renderPathEditor();
        });
    }
    byId("tasks-path-add-btn")?.addEventListener("click", () => {
        const inp = byId("tasks-path-add-input");
        const val = inp?.value?.trim();
        if (!val) return;
        pathDraft.push({ raw: val, expanded: val, exists: true, isDuplicate: false });
        if (inp) inp.value = "";
        renderPathEditor();
    });
    byId("tasks-path-dedup-btn")?.addEventListener("click", () => {
        const seen = new Set();
        pathDraft = pathDraft.filter((e) => {
            const k = String(e.expanded || e.raw).trim().replace(/[\\/]+$/, "").toLowerCase();
            if (seen.has(k)) return false;
            seen.add(k);
            return true;
        }).map((e) => ({ ...e, isDuplicate: false }));
        renderPathEditor();
    });
    byId("tasks-path-prune-btn")?.addEventListener("click", () => {
        pathDraft = pathDraft.filter((e) => e.exists);
        renderPathEditor();
    });
    byId("tasks-path-save-btn")?.addEventListener("click", async () => {
        if (!(await confirmDashboardAction(`Save ${pathScope === "machine" ? "System" : "User"} PATH?`, `Write ${pathDraft.length} directory entries to ${pathScope.toUpperCase()} PATH and broadcast WM_SETTINGCHANGE?`, "Save PATH"))) return;
        try {
            const res = await invoke("power_tools_action", {
                action: { kind: "save_path_entries", scope: pathScope, entries: pathDraft.map((e) => e.raw) }
            });
            window.showToast?.(res?.message || "Saved PATH", "ok");
            await loadPathEditor();
        } catch (err) {
            window.showToast?.(String(err), "crit");
        }
    });

    return {
        show(visible) {
            active = visible;
            if (!visible && !live) {
                snapshot = null;
                owners.clear();
                table.replaceChildren();
            }
            return visible ? reload() : schedule();
        },
        inspect(pid) { search.value = String(pid); select("process"); }
    };
}
