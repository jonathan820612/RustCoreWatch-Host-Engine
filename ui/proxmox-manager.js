"use strict";

function createProxmoxManager(invoke, helpers = {}) {
    const showStatus = helpers.showStatus || ((msg) => show("homelab-status", msg));
    const notify = (msg, tone = "info") => window.showToast?.(msg, tone);
    const onServerAdded = helpers.onServerAdded || null;

    let servers = [];
    let selectedServerId = "";
    let overview = null;
    let currentView = "guests";
    let statusFilter = "all";
    let typeFilter = "all";
    let nodeFilter = "all";
    let sortCol = "vmid";
    let sortDir = "asc";
    let autoTimer = null;
    let inspectedGuest = null; // { node, guestType, vmid, name, isTemplate }
    let inspectedData = null;
    let inspectedTab = "config";
    let activeStorage = null; // { node, storage, content }
    let activeTask = null; // { node, upid, label, running }
    let nodeDetailData = null;
    let nodeDetailTab = "overview";
    let nodeSyslogLines = [];
    let nodeSmartCache = null;
    const selectedKeys = new Set(); // "node|type|vmid"

    const pill = (text, tone = "neutral") => element("span", `diag-pill diag-${tone}`, text);
    const kpiChip = (label, val, tone = "") => {
        const chip = element("span", "mod-kpi-chip" + (tone ? ` tone-${tone}` : ""));
        chip.append(document.createTextNode(label + ": "), element("strong", "", String(val)));
        return chip;
    };
    const mkBtn = (label, cls, onClick, title = "") => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = cls || "console-clear-btn";
        b.textContent = label;
        if (title) b.title = title;
        b.addEventListener("click", (ev) => {
            ev.stopPropagation();
            void onClick(b);
        });
        return b;
    };

    const fmtUptime = (sec) => {
        const s = Number(sec) || 0;
        if (s <= 0) return "—";
        const d = Math.floor(s / 86400);
        const h = Math.floor((s % 86400) / 3600);
        const m = Math.floor((s % 3600) / 60);
        if (d > 0) return `${d}d ${h}h`;
        if (h > 0) return `${h}h ${m}m`;
        return `${m}m`;
    };
    const fmtBytes = (b) => {
        const n = Number(b) || 0;
        if (n < 1024) return `${n} B`;
        if (n < 1048576) return `${(n / 1024).toFixed(1)} KiB`;
        if (n < 1073741824) return `${(n / 1048576).toFixed(1)} MiB`;
        return `${(n / 1073741824).toFixed(2)} GiB`;
    };
    const fmtEpoch = (sec) => {
        if (!sec) return "—";
        try { return new Date(sec * 1000).toLocaleString(); } catch { return String(sec); }
    };
    const guestKey = (g) => `${g.node}|${g.guestType}|${g.vmid}`;

    async function callPve(action, btn = null) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("proxmox_action", { action });
            if (resp?.message) showStatus(resp.message);
            return resp;
        } catch (err) {
            const msg = String(err);
            showStatus(msg);
            notify(msg, "err");
            return null;
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    function stopAutoRefresh() {
        if (autoTimer) {
            clearInterval(autoTimer);
            autoTimer = null;
        }
    }

    function syncAutoRefresh() {
        stopAutoRefresh();
        const ms = Number(byId("pve-auto-refresh")?.value || "0");
        const pane = byId("homelab-pane-proxmox");
        const panel = byId("viewHomelabPanel");
        if (ms > 0 && selectedServerId && pane && !pane.hidden && panel && !panel.hidden) {
            autoTimer = setInterval(() => {
                const p = byId("homelab-pane-proxmox");
                const hp = byId("viewHomelabPanel");
                if (!p || p.hidden || !hp || hp.hidden) {
                    stopAutoRefresh();
                    return;
                }
                void loadOverview(true);
            }, ms);
        }
    }

    function makeSparklineSvg(values, color = "#38bdf8", maxFixed = null) {
        const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.setAttribute("viewBox", "0 0 200 36");
        svg.setAttribute("preserveAspectRatio", "none");
        const nums = (values || []).filter((v) => typeof v === "number" && Number.isFinite(v));
        if (nums.length < 2) return svg;
        const min = 0;
        const max = maxFixed != null ? maxFixed : Math.max(1e-6, ...nums);
        const pts = nums.map((v, i) => {
            const x = ((i / (nums.length - 1)) * 200).toFixed(1);
            const y = (34 - ((v - min) / Math.max(1e-6, max - min)) * 30).toFixed(1);
            return `${x},${y}`;
        });
        const poly = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
        poly.setAttribute("points", pts.join(" "));
        poly.setAttribute("fill", "none");
        poly.setAttribute("stroke", color);
        poly.setAttribute("stroke-width", "1.75");
        svg.append(poly);
        return svg;
    }

    function buildRrdSparkGrid(rrd) {
        const list = Array.isArray(rrd) ? rrd : [];
        if (list.length < 2) return null;
        const grid = element("div", "pve-sparkline-grid");
        const cpuVals = list.map((p) => (typeof p.cpu === "number" ? p.cpu * 100 : null));
        const ramVals = list.map((p) => (typeof p.memused === "number" && p.memtotal > 0 ? (p.memused / p.memtotal) * 100 : (typeof p.mem === "number" && p.maxmem > 0 ? (p.mem / p.maxmem) * 100 : null)));
        const netInVals = list.map((p) => (typeof p.netin === "number" ? p.netin / 1024 : null));
        const netOutVals = list.map((p) => (typeof p.netout === "number" ? p.netout / 1024 : null));
        const lastValid = (arr) => { for (let i = arr.length - 1; i >= 0; i--) if (arr[i] != null) return arr[i]; return null; };
        const addCard = (label, vals, fmt, color, maxFixed = null) => {
            const card = element("div", "pve-spark-card");
            const head = element("div", "mod-card-head");
            const lv = lastValid(vals);
            head.append(element("span", "mod-card-sub", label), element("strong", "mod-mono", lv != null ? fmt(lv) : "—"));
            card.append(head, makeSparklineSvg(vals, color, maxFixed));
            grid.append(card);
        };
        addCard("CPU (1h)", cpuVals, (v) => `${v.toFixed(1)}%`, "#38bdf8", 100);
        addCard("RAM (1h)", ramVals, (v) => `${v.toFixed(1)}%`, "#4ade80", 100);
        addCard("Net In (1h)", netInVals, (v) => `${v.toFixed(1)} KiB/s`, "#a78bfa");
        addCard("Net Out (1h)", netOutVals, (v) => `${v.toFixed(1)} KiB/s`, "#f59e0b");
        return grid;
    }

    function setSubView(view) {
        currentView = view;
        for (const name of ["guests", "nodes", "storage", "tasks"]) {
            const el = byId(`pve-view-${name}`);
            if (el) el.hidden = name !== view;
        }
        for (const b of document.querySelectorAll("#pve-subtabs [data-pve-view]")) {
            b.classList.toggle("active", b.dataset.pveView === view);
        }
        if (view === "nodes" && !nodeDetailData && overview?.nodes?.length) {
            const firstOnline = overview.nodes.find((n) => n.status === "online") || overview.nodes[0];
            if (firstOnline?.name) {
                void callPve({ kind: "node_status", id: selectedServerId, pve_node: firstOnline.name }).then((r) => {
                    if (r?.data) renderNodeDetail(r.data);
                });
            }
        }
    }

    function setInspTab(tab) {
        inspectedTab = tab;
        for (const name of ["config", "snapshots", "firewall", "backupclone"]) {
            const el = byId(`pve-insp-pane-${name}`);
            if (el) el.hidden = name !== tab;
        }
        for (const b of document.querySelectorAll("#pve-insp-tabs [data-pve-insp-tab]")) {
            b.classList.toggle("active", b.dataset.pveInspTab === tab);
        }
    }

    function currentServer() {
        return servers.find((s) => s.id === selectedServerId) || null;
    }

    function syncWakeButton() {
        const btn = byId("pve-wake-btn");
        const rebootBtn = byId("pve-reboot-btn");
        const shutdownBtn = byId("pve-shutdown-btn");
        const srv = currentServer();
        if (rebootBtn) rebootBtn.disabled = !srv;
        if (shutdownBtn) shutdownBtn.disabled = !srv;
        if (!btn) return;
        btn.disabled = !srv;
        if (!srv) {
            btn.title = "Wake Proxmox VE host via Wake-on-LAN";
            return;
        }
        btn.title = srv.macAddress
            ? `Wake ${srv.name} (${srv.macAddress}) · Right-click to edit MAC`
            : `Wake ${srv.name} (auto-detect or enter MAC for Wake-on-LAN)`;
    }

    async function runServerPower(command, btn = null) {
        if (!selectedServerId) return;
        if (!overview?.nodes?.length) {
            await loadOverview(true);
        }
        const nodes = overview?.nodes || [];
        if (!nodes.length) {
            notify(`Proxmox server is offline or unreachable — cannot send ${command}.`, "warn");
            return;
        }
        const target = (nodeFilter !== "all" && nodes.find((n) => n.name === nodeFilter))
            || nodes.find((n) => n.status === "online")
            || nodes[0];
        const isShutdown = command === "shutdown";
        const verb = isShutdown ? "Shutdown" : "Restart";
        const detail = isShutdown
            ? `This will power off the physical Proxmox host '${target.name}' and stop all running guests. You will need Wake-on-LAN or physical access to turn it back on. Continue?`
            : `This will reboot the physical Proxmox host '${target.name}' and interrupt all guests running on it. Continue?`;
        if (!(await confirmDashboardAction(`${verb} Proxmox Server '${target.name}'?`, detail, `${verb} Host`))) {
            return;
        }
        const r = await callPve({ kind: "node_power", id: selectedServerId, pve_node: target.name, command }, btn);
        if (r?.ok) notify(r.message, "warn");
    }

    function openWakeBox() {
        const box = byId("pve-wake-box");
        const input = byId("pve-wake-mac-input");
        if (!box) return;
        box.hidden = false;
        if (input) {
            input.value = currentServer()?.macAddress || "";
            input.focus();
            input.select();
        }
    }

    async function sendServerWake(macOverride = null, btn = null) {
        if (!selectedServerId) return;
        if (btn) btn.disabled = true;
        try {
            const payload = { kind: "wake_node", id: selectedServerId };
            if (macOverride) payload.mac_address = macOverride;
            const [list, msg] = await invoke("homelab_action", { action: payload });
            showStatus(msg);
            notify(msg, "ok");
            if (onServerAdded && Array.isArray(list)) onServerAdded(list);
            else if (Array.isArray(list)) setServers(list, selectedServerId);
            const box = byId("pve-wake-box");
            if (box) box.hidden = true;
        } catch (err) {
            const msg = String(err);
            showStatus(msg);
            if (msg.includes("No MAC address saved")) {
                openWakeBox();
                notify("Enter the Proxmox server's MAC address once to enable Wake-on-LAN.", "info");
            } else {
                notify(msg, "err");
            }
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    function syncServerSelector() {
        const sel = byId("pve-server-select");
        const empty = byId("pve-empty-state");
        const body = byId("pve-workspace-body");
        const editBtn = byId("pve-edit-server-btn");
        const remBtn = byId("pve-remove-server-btn");
        if (!sel) return;
        const prev = selectedServerId;
        sel.replaceChildren();
        if (!servers.length) {
            sel.append(new Option("(No Proxmox servers)", ""));
            selectedServerId = "";
            if (empty) empty.hidden = false;
            if (body) body.hidden = true;
            if (editBtn) editBtn.hidden = true;
            if (remBtn) remBtn.hidden = true;
            const vb = byId("pve-version-badge");
            if (vb) vb.hidden = true;
            syncWakeButton();
            return;
        }
        for (const s of servers) {
            sel.append(new Option(`${s.name} (${s.host}:${s.port || 8006})`, s.id));
        }
        if (servers.some((s) => s.id === prev)) {
            selectedServerId = prev;
        } else {
            selectedServerId = servers[0].id;
        }
        sel.value = selectedServerId;
        if (empty) empty.hidden = true;
        if (body) body.hidden = false;
        if (editBtn) editBtn.hidden = false;
        if (remBtn) remBtn.hidden = false;
        syncWakeButton();
    }

    async function loadOverview(silent = false) {
        if (!selectedServerId) return;
        if (!silent) showStatus("Querying Proxmox VE cluster resources & tasks…");
        const resp = await callPve({ kind: "overview", id: selectedServerId }, silent ? null : byId("pve-refresh-btn"));
        if (!resp?.data) return;
        overview = resp.data;
        if (Array.isArray(overview.homelabNodes)) {
            if (onServerAdded) onServerAdded(overview.homelabNodes);
            else setServers(overview.homelabNodes, selectedServerId);
        }
        renderOverview();
        if (inspectedGuest) {
            const refreshed = (overview.guests || []).find(
                (g) => g.node === inspectedGuest.node && g.guestType === inspectedGuest.guestType && g.vmid === inspectedGuest.vmid
            );
            if (refreshed && !silent) {
                inspectedGuest = refreshed;
            }
        }
    }

    function renderOverview() {
        if (!overview) return;
        const ver = overview.version || {};
        const vBadge = byId("pve-version-badge");
        if (vBadge) {
            if (ver.version) {
                vBadge.textContent = `PVE ${ver.version}${ver.release ? " (" + ver.release + ")" : ""}`;
                vBadge.className = "diag-pill diag-info";
                vBadge.hidden = false;
            } else {
                vBadge.hidden = true;
            }
        }

        const pveNodes = overview.nodes || [];
        const guests = overview.guests || [];
        const storages = overview.storages || [];
        const tasks = overview.tasks || [];
        const runningTasks = tasks.filter((t) => t.running).length;

        const kpi = byId("pve-kpi");
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Nodes", pveNodes.length, pveNodes.every((n) => n.status === "online") ? "ok" : "warn"),
                kpiChip("Running", `${overview.runningGuests ?? 0}/${overview.totalGuests ?? 0}`, (overview.runningGuests ?? 0) > 0 ? "ok" : ""),
                kpiChip("VMs", overview.vmCount ?? 0),
                kpiChip("LXCs", overview.lxcCount ?? 0),
                kpiChip("Templates", overview.templateCount ?? 0),
                kpiChip("Cluster CPU", `${overview.cpuPct ?? 0}%`, (overview.cpuPct ?? 0) >= 85 ? "crit" : ""),
                kpiChip("Cluster RAM", `${overview.ramPct ?? 0}%`, (overview.ramPct ?? 0) >= 85 ? "warn" : "ok"),
                kpiChip("Active Tasks", runningTasks, runningTasks ? "warn" : "ok")
            );
        }

        // Sync Node filter dropdown
        const nodeSel = byId("pve-node-filter");
        if (nodeSel) {
            const prevNode = nodeFilter;
            nodeSel.replaceChildren(new Option("All Nodes", "all"));
            for (const pn of pveNodes) nodeSel.append(new Option(pn.name, pn.name));
            nodeFilter = pveNodes.some((pn) => pn.name === prevNode) ? prevNode : "all";
            nodeSel.value = nodeFilter;
        }

        renderGuestsTable(guests);
        renderNodesGrid(pveNodes);
        renderStorageGrid(storages);
        renderTasksTable(tasks);
    }

    function syncBulkBar() {
        const bar = byId("pve-bulk-bar");
        const cnt = byId("pve-bulk-count");
        if (!bar) return;
        bar.hidden = selectedKeys.size === 0;
        if (cnt) cnt.textContent = `${selectedKeys.size} guest${selectedKeys.size === 1 ? "" : "s"} selected`;
    }

    function syncGuestSortHeaders() {
        for (const th of document.querySelectorAll("#pve-guests-table thead th[data-sort]")) {
            const match = th.dataset.sort === sortCol;
            th.classList.toggle("sort-asc", match && sortDir === "asc");
            th.classList.toggle("sort-desc", match && sortDir === "desc");
        }
    }

    function compareGuests(a, b) {
        const mult = sortDir === "asc" ? 1 : -1;
        if (["vmid", "cpuPct", "memMiB", "uptimeSec"].includes(sortCol)) {
            return ((Number(a[sortCol]) || 0) - (Number(b[sortCol]) || 0)) * mult;
        }
        return String(a[sortCol] || "").localeCompare(String(b[sortCol] || ""), undefined, { sensitivity: "base" }) * mult;
    }

    function filteredGuests(all) {
        const q = (byId("pve-guest-search")?.value || "").trim().toLowerCase();
        return all.filter((g) => {
            if (statusFilter === "templates") {
                if (!g.isTemplate) return false;
            } else {
                if (g.isTemplate && statusFilter !== "all") return false;
                if (statusFilter === "running" && g.status !== "running") return false;
                if (statusFilter === "stopped" && g.status === "running") return false;
            }
            if (typeFilter !== "all" && g.guestType !== typeFilter) return false;
            if (nodeFilter !== "all" && g.node !== nodeFilter) return false;
            if (!q) return true;
            return String(g.vmid).includes(q)
                || String(g.name || "").toLowerCase().includes(q)
                || String(g.tags || "").toLowerCase().includes(q)
                || String(g.node || "").toLowerCase().includes(q);
        }).sort(compareGuests);
    }

    async function runGuestPower(g, command, btn, opts = {}) {
        const { todisk = false, confirmMsg = null, confirmTitle = null, confirmVerb = "Confirm" } = opts;
        if (confirmMsg && !(await confirmDashboardAction(confirmTitle || "Confirm Proxmox Action", confirmMsg, confirmVerb))) {
            return;
        }
        const resp = await callPve({
            kind: "guest_power",
            id: selectedServerId,
            pve_node: g.node,
            guest_type: g.guestType,
            vmid: Number(g.vmid),
            command,
            todisk
        }, btn);
        if (resp?.ok) {
            notify(resp.message, "ok");
            setTimeout(() => {
                void loadOverview(true);
                if (inspectedGuest && inspectedGuest.vmid === g.vmid && inspectedGuest.node === g.node) {
                    void openGuestInspector(g, true);
                }
            }, 900);
        }
    }

    function renderGuestsTable(allGuests) {
        const tbody = byId("pve-guests-rows");
        if (!tbody) return;
        syncGuestSortHeaders();
        const rows = filteredGuests(allGuests);
        tbody.replaceChildren();
        if (!rows.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", allGuests.length ? "No guests match the current filter." : "No VMs or LXC containers found on this Proxmox cluster.");
            td.colSpan = 10;
            tr.append(td);
            tbody.append(tr);
            syncBulkBar();
            return;
        }

        for (const g of rows) {
            const tr = document.createElement("tr");
            const isRunning = g.status === "running";
            const isPaused = g.status === "paused" || g.status === "suspended";
            const key = guestKey(g);
            if (inspectedGuest && guestKey(inspectedGuest) === key) tr.className = "pve-row-selected";
            tr.style.cursor = "pointer";
            tr.addEventListener("click", () => void openGuestInspector(g));

            const cbTd = document.createElement("td");
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.disabled = Boolean(g.isTemplate);
            cb.checked = selectedKeys.has(key);
            cb.addEventListener("click", (ev) => ev.stopPropagation());
            cb.addEventListener("change", () => {
                if (cb.checked) selectedKeys.add(key);
                else selectedKeys.delete(key);
                syncBulkBar();
            });
            cbTd.append(cb);

            const typeBadge = g.isTemplate
                ? pill("TMPL", "info")
                : pill(g.guestType === "lxc" ? "LXC" : "VM", g.guestType === "lxc" ? "neutral" : "info");

            const nameTd = document.createElement("td");
            const nameWrap = element("div", "pve-name-cell");
            nameWrap.append(element("strong", "", g.name || `guest-${g.vmid}`));
            if (g.tags) {
                for (const tag of String(g.tags).split(";").map((s) => s.trim()).filter(Boolean).slice(0, 4)) {
                    nameWrap.append(element("span", "pve-tag-chip", tag));
                }
            }
            if (g.lock) nameWrap.append(pill(`🔒 ${g.lock}`, "warn"));
            nameTd.append(nameWrap);

            const stTone = g.isTemplate ? "neutral" : isRunning ? "ok" : isPaused ? "warn" : "neutral";
            const stTd = document.createElement("td");
            stTd.append(pill(g.isTemplate ? "template" : (g.status || "stopped"), stTone));

            const ctrlTd = document.createElement("td");
            const ctrl = element("div", "pve-actions");
            ctrl.append(mkBtn("Inspect", "console-clear-btn", () => openGuestInspector(g), "Inspect config, IPs, snapshots, backups & hardware"));
            if (g.isTemplate) {
                ctrl.append(mkBtn("🧬 Deploy", "console-clear-btn btn-accent-action", async () => {
                    await openGuestInspector(g);
                    setInspTab("backupclone");
                }, "Clone a new guest from this template"));
            } else if (!isRunning && !isPaused) {
                ctrl.append(mkBtn("▶ Start", "console-clear-btn btn-accent-action", (b) => runGuestPower(g, "start", b)));
            } else if (isPaused) {
                ctrl.append(mkBtn("▶ Resume", "console-clear-btn btn-accent-action", (b) => runGuestPower(g, "resume", b)));
                ctrl.append(mkBtn("⏹ Stop", "console-clear-btn btn-danger", (b) => runGuestPower(g, "stop", b, {
                    confirmTitle: `Force Stop ${g.guestType.toUpperCase()} ${g.vmid}?`,
                    confirmMsg: `Immediately power off '${g.name}' on ${g.node}?`,
                    confirmVerb: "Force Stop"
                })));
            } else {
                ctrl.append(mkBtn("🖥️", "console-clear-btn", (b) => callPve({
                    kind: "open_console", id: selectedServerId, pve_node: g.node, guest_type: g.guestType, vmid: Number(g.vmid), name: g.name, xtermjs: g.guestType === "lxc"
                }, b), "Open Proxmox Web Console"));
                ctrl.append(mkBtn("↻", "console-clear-btn", (b) => runGuestPower(g, "reboot", b), "Graceful Reboot"));
                ctrl.append(mkBtn("⏻", "console-clear-btn", (b) => runGuestPower(g, "shutdown", b), "Graceful Shutdown"));
                ctrl.append(mkBtn("⏹", "console-clear-btn btn-danger", (b) => runGuestPower(g, "stop", b, {
                    confirmTitle: `Force Stop ${g.guestType.toUpperCase()} ${g.vmid}?`,
                    confirmMsg: `Immediately cut power to '${g.name}' on ${g.node}? (Use ⏻ Shutdown for graceful ACPI stop.)`,
                    confirmVerb: "Force Stop"
                }), "Force Stop"));
            }
            ctrlTd.append(ctrl);

            const typeTd = document.createElement("td");
            typeTd.append(typeBadge);

            tr.append(
                cbTd,
                element("td", "mod-mono", String(g.vmid)),
                typeTd,
                nameTd,
                element("td", "mod-card-sub", g.node || "pve"),
                stTd,
                element("td", "mod-mono", isRunning ? `${g.cpuPct ?? 0}%` : "—"),
                element("td", "mod-mono", isRunning ? `${g.memMiB ?? 0}/${g.maxMemMiB ?? 0} MiB` : `${g.maxMemMiB ?? 0} MiB`),
                element("td", "mod-card-sub", isRunning ? fmtUptime(g.uptimeSec) : "—"),
                ctrlTd
            );

            if (typeof bindContextMenu === "function") {
                bindContextMenu(tr, `${g.name} (${g.vmid})`, () => {
                    const items = [
                        { id: "inspect", name: "🔍 Inspect Guest", run: () => void openGuestInspector(g) },
                        { id: "console", name: "🖥️ Open noVNC Console", run: () => void callPve({ kind: "open_console", id: selectedServerId, pve_node: g.node, guest_type: g.guestType, vmid: Number(g.vmid), name: g.name, xtermjs: false }) },
                        { separator: true }
                    ];
                    if (!g.isTemplate) {
                        if (!isRunning) {
                            items.push({ id: "start", name: "▶ Start", run: () => void runGuestPower(g, "start", null) });
                        } else {
                            items.push({ id: "reboot", name: "↻ Graceful Reboot", run: () => void runGuestPower(g, "reboot", null) });
                            items.push({ id: "shutdown", name: "⏻ Graceful Shutdown", run: () => void runGuestPower(g, "shutdown", null) });
                            if (g.guestType === "qemu") {
                                items.push({ id: "suspend", name: "⏸ Suspend (Pause)", run: () => void runGuestPower(g, "suspend", null) });
                                items.push({ id: "hibernate", name: "💤 Hibernate to Disk", run: () => void runGuestPower(g, "suspend", null, { todisk: true }) });
                            }
                            items.push({ separator: true });
                            items.push({
                                id: "stop", name: "⏹ Force Stop", tone: "danger",
                                run: () => void runGuestPower(g, "stop", null, { confirmTitle: `Force Stop ${g.vmid}?`, confirmMsg: `Immediately cut power to '${g.name}'?`, confirmVerb: "Force Stop" })
                            });
                        }
                    }
                    items.push({ separator: true });
                    items.push({ id: "snaps", name: "📸 Manage Snapshots", run: () => void openGuestInspector(g).then(() => setInspTab("snapshots")) });
                    items.push({ id: "clone", name: "🧬 Clone / Backup", run: () => void openGuestInspector(g).then(() => setInspTab("backupclone")) });
                    return items;
                });
            }
            tbody.append(tr);
        }
        syncBulkBar();
    }

    async function openGuestInspector(g, silent = false) {
        inspectedGuest = g;
        const box = byId("pve-inspector");
        if (box) box.hidden = false;
        if (!silent) {
            showStatus(`Loading details & snapshots for ${g.guestType}/${g.vmid} (${g.name})…`);
            if (overview?.guests) renderGuestsTable(overview.guests);
        }
        const resp = await callPve({
            kind: "guest_details",
            id: selectedServerId,
            pve_node: g.node,
            guest_type: g.guestType,
            vmid: Number(g.vmid)
        });
        if (!resp?.data) return;
        inspectedData = resp.data;
        renderInspector();
        if (!silent) box?.scrollIntoView?.({ behavior: "smooth", block: "nearest" });
    }

    function renderInspector() {
        if (!inspectedGuest || !inspectedData) return;
        const g = inspectedGuest;
        const d = inspectedData;
        const cur = d.current || {};
        const cfg = d.config || {};
        const status = cur.status || g.status || "stopped";
        const isRunning = status === "running";
        const isPaused = status === "paused" || status === "suspended";
        const isVm = g.guestType === "qemu";

        const titleEl = byId("pve-insp-title");
        if (titleEl) titleEl.textContent = `${g.vmid} · ${g.name || "guest"} (${g.node})`;
        const typeEl = byId("pve-insp-type");
        if (typeEl) {
            typeEl.textContent = g.isTemplate ? "TEMPLATE" : (isVm ? "QEMU VM" : "LXC");
            typeEl.className = "diag-pill diag-info";
        }
        const stEl = byId("pve-insp-status");
        if (stEl) {
            stEl.textContent = g.isTemplate ? "template" : status;
            stEl.className = `diag-pill diag-${isRunning ? "ok" : isPaused ? "warn" : "neutral"}`;
        }
        const lockEl = byId("pve-insp-lock");
        if (lockEl) {
            const lk = cur.lock || g.lock || "";
            lockEl.hidden = !lk;
            lockEl.textContent = lk ? `🔒 Lock: ${lk}` : "";
        }

        // Power bar
        const pwr = byId("pve-insp-power");
        if (pwr) {
            pwr.replaceChildren();
            const activeLock = cur.lock || g.lock || "";
            if (activeLock) {
                pwr.append(mkBtn(`🔓 Unlock (${activeLock})`, "console-clear-btn btn-accent-action", async (b) => {
                    if (!(await confirmDashboardAction(`Unlock ${g.guestType.toUpperCase()} ${g.vmid}?`, `Clear lock '${activeLock}' on '${g.name}'? Only do this if no backup, snapshot, or migration is actively running.`, "Unlock"))) return;
                    const r = await callPve({ kind: "unlock_guest", id: selectedServerId, pve_node: g.node, guest_type: g.guestType, vmid: Number(g.vmid) }, b);
                    if (r?.ok) { notify(r.message, "ok"); void openGuestInspector(g, true); void loadOverview(true); }
                }));
            }
            if (g.isTemplate) {
                pwr.append(mkBtn("🧬 Deploy New Guest from Template", "console-clear-btn btn-accent-action", () => setInspTab("backupclone")));
            } else {
                if (!isRunning && !isPaused) {
                    pwr.append(mkBtn("▶ Start", "console-clear-btn btn-accent-action", (b) => runGuestPower(g, "start", b)));
                }
                if (isPaused && isVm) {
                    pwr.append(mkBtn("▶ Resume", "console-clear-btn btn-accent-action", (b) => runGuestPower(g, "resume", b)));
                }
                if (isRunning) {
                    pwr.append(mkBtn("↻ Reboot", "console-clear-btn", (b) => runGuestPower(g, "reboot", b)));
                    pwr.append(mkBtn("⏻ Shutdown", "console-clear-btn", (b) => runGuestPower(g, "shutdown", b)));
                    if (isVm) {
                        pwr.append(mkBtn("⏸ Suspend", "console-clear-btn", (b) => runGuestPower(g, "suspend", b)));
                        pwr.append(mkBtn("💤 Hibernate", "console-clear-btn", (b) => runGuestPower(g, "suspend", b, { todisk: true })));
                        pwr.append(mkBtn("⚡ Hard Reset", "console-clear-btn btn-danger", (b) => runGuestPower(g, "reset", b, {
                            confirmTitle: `Hard Reset VM ${g.vmid}?`,
                            confirmMsg: `Immediately reset '${g.name}' without OS shutdown?`,
                            confirmVerb: "Hard Reset"
                        })));
                    }
                }
                if (isRunning || isPaused) {
                    pwr.append(mkBtn("⏹ Force Stop", "console-clear-btn btn-danger", (b) => runGuestPower(g, "stop", b, {
                        confirmTitle: `Force Stop ${g.guestType.toUpperCase()} ${g.vmid}?`,
                        confirmMsg: `Immediately power off '${g.name}' on ${g.node}?`,
                        confirmVerb: "Force Stop"
                    })));
                }
            }
        }

        // Network IPs & Live Telemetry strip
        const netEl = byId("pve-insp-net");
        if (netEl) {
            netEl.replaceChildren();
            const strip = element("div", "mod-kpi-strip");
            if (isRunning) {
                const cpuPct = cur.cpu != null ? `${(cur.cpu * 100).toFixed(1)}%` : `${g.cpuPct ?? 0}%`;
                const memMiB = cur.mem != null ? Math.round(cur.mem / 1048576) : (g.memMiB ?? 0);
                const maxMiB = cur.maxmem != null ? Math.round(cur.maxmem / 1048576) : (g.maxMemMiB ?? 0);
                strip.append(
                    kpiChip("CPU", `${cpuPct} (${cfg.cores || g.maxCpu || 1} vCPU)`),
                    kpiChip("RAM", `${memMiB}/${maxMiB} MiB`),
                    kpiChip("Uptime", fmtUptime(cur.uptime ?? g.uptimeSec)),
                    kpiChip("Disk I/O", `R ${fmtBytes(cur.diskread ?? g.diskRead)} · W ${fmtBytes(cur.diskwrite ?? g.diskWrite)}`),
                    kpiChip("Net I/O", `↓ ${fmtBytes(cur.netin ?? g.netIn)} · ↑ ${fmtBytes(cur.netout ?? g.netOut)}`)
                );
            } else {
                strip.append(
                    kpiChip("Allocated CPU", `${cfg.cores || 1} core(s)`),
                    kpiChip("Allocated RAM", `${cfg.memoryMiB || g.maxMemMiB || 0} MiB`),
                    kpiChip("OS Type", cfg.ostype || "—"),
                    kpiChip("BIOS", cfg.bios || "seabios")
                );
            }
            if (d.osInfo?.["pretty-name"]) {
                strip.append(kpiChip("Guest OS", d.osInfo["pretty-name"]));
            }
            netEl.append(strip);

            const ips = Array.isArray(d.ips) ? d.ips : [];
            if (ips.length) {
                const ipRow = element("div", "panel-actions pve-ip-row");
                ipRow.append(element("span", "mod-card-sub", "Detected Guest IPs:"));
                for (const item of ips.slice(0, 6)) {
                    const chip = element("span", "pve-ip-chip");
                    chip.append(element("span", "mod-mono", `${item.ip} (${item.iface})`));
                    chip.append(mkBtn("Copy", "console-clear-btn", () => {
                        navigator.clipboard?.writeText(item.ip).then(() => notify(`Copied ${item.ip}`, "ok"));
                    }));
                    if (item.type === "ipv4") {
                        chip.append(mkBtn("SSH", "console-clear-btn", (b) => callPve({ kind: "launch_guest_ssh", ip: item.ip }, b)));
                        chip.append(mkBtn("RDP", "console-clear-btn", (b) => callPve({ kind: "launch_guest_rdp", ip: item.ip }, b)));
                    }
                    ipRow.append(chip);
                }
                netEl.append(ipRow);
            } else if (isRunning && isVm) {
                netEl.append(element("div", "mod-card-sub", "Tip: Install/enable qemu-guest-agent inside this VM to display live IP addresses & 1-click SSH/RDP buttons here."));
            }

            // Configured NIC MACs, bridges & VLAN tags
            const nics = Array.isArray(cfg.nics) ? cfg.nics : [];
            if (nics.length) {
                const nicRow = element("div", "panel-actions pve-ip-row");
                nicRow.append(element("span", "mod-card-sub", "NICs / MAC:"));
                for (const nic of nics) {
                    const chip = element("span", "pve-nic-chip");
                    const label = `${nic.device}${nic.mac ? " " + nic.mac : ""}${nic.bridge ? " → " + nic.bridge : ""}${nic.tag ? " (VLAN " + nic.tag + ")" : ""}`;
                    chip.append(element("span", "mod-mono", label));
                    if (nic.mac) {
                        chip.append(mkBtn("Copy", "console-clear-btn", () => {
                            navigator.clipboard?.writeText(nic.mac).then(() => notify(`Copied MAC ${nic.mac}`, "ok"));
                        }));
                    }
                    nicRow.append(chip);
                }
                netEl.append(nicRow);
            }

            // In-Guest Filesystems (QEMU Guest Agent)
            const fsList = Array.isArray(d.fsInfo) ? d.fsInfo : [];
            if (fsList.length) {
                const fsBox = element("div", "pve-subbox");
                fsBox.append(element("strong", "", "💽 In-Guest Filesystems (Agent)"));
                for (const fs of fsList.slice(0, 6)) {
                    const row = element("div", "pve-fs-row");
                    const bar = element("div", "pve-bar-track");
                    const fill = element("div", `pve-bar-fill${fs.usedPct >= 90 ? " is-crit" : fs.usedPct >= 75 ? " is-warn" : ""}`);
                    fill.style.width = `${Math.min(100, Math.max(0, Number(fs.usedPct) || 0))}%`;
                    bar.append(fill);
                    row.append(
                        element("span", "mod-mono", `${fs.mountpoint || fs.name}`),
                        bar,
                        element("span", "mod-card-sub mod-mono", `${fmtBytes(fs.usedBytes)} / ${fmtBytes(fs.totalBytes)} (${fs.usedPct}%)`)
                    );
                    fsBox.append(row);
                }
                netEl.append(fsBox);
            }

            // 1-Hour RRD Sparklines
            const rrdGrid = buildRrdSparkGrid(d.rrd);
            if (rrdGrid) netEl.append(rrdGrid);
        }

        // Fill Config Form
        const cfgForm = byId("pve-cfg-form");
        if (cfgForm) {
            cfgForm.cores.value = String(cfg.cores || 1);
            cfgForm.memoryMiB.value = String(cfg.memoryMiB || g.maxMemMiB || 1024);
            cfgForm.tags.value = cfg.tags || "";
            cfgForm.onboot.checked = Boolean(cfg.onboot);
            cfgForm.protection.checked = Boolean(cfg.protection);
            cfgForm.description.value = cfg.description || "";
        }

        // CD/DVD ISO section (QEMU only)
        const cdBox = byId("pve-cdrom-box");
        const cdDevSel = byId("pve-cdrom-dev");
        if (cdBox && cdDevSel) {
            cdBox.hidden = !isVm;
            if (isVm) {
                const cdroms = Array.isArray(cfg.cdroms) && cfg.cdroms.length
                    ? cfg.cdroms
                    : [{ device: "ide2", iso: "" }];
                cdDevSel.replaceChildren();
                for (const c of cdroms) {
                    cdDevSel.append(new Option(`${c.device}${c.iso ? " (" + c.iso + ")" : " (empty)"}`, c.device));
                }
            }
        }

        // Disk resize dropdown
        const resizeBox = byId("pve-resize-box");
        const resizeSel = byId("pve-resize-disk");
        if (resizeBox && resizeSel) {
            const disks = Array.isArray(cfg.disks) ? cfg.disks : [];
            resizeBox.hidden = !disks.length || Boolean(g.isTemplate);
            resizeSel.replaceChildren();
            for (const dk of disks) {
                resizeSel.append(new Option(`${dk.device} (${dk.spec.split(",")[0]})`, dk.device));
            }
        }

        // Firewall tab
        const fw = d.firewall || {};
        const fwEnabled = Number(fw.options?.enable) === 1;
        const fwPill = byId("pve-fw-state-pill");
        if (fwPill) {
            fwPill.textContent = fwEnabled ? "ENABLED" : "DISABLED";
            fwPill.className = `diag-pill diag-${fwEnabled ? "ok" : "neutral"}`;
        }
        const fwBtn = byId("pve-fw-toggle-btn");
        if (fwBtn) {
            fwBtn.textContent = fwEnabled ? "Disable Firewall" : "Enable Firewall";
            fwBtn.dataset.nextEnable = fwEnabled ? "0" : "1";
        }
        const fwBody = byId("pve-fw-rows");
        if (fwBody) {
            const rules = Array.isArray(fw.rules) ? fw.rules : [];
            fwBody.replaceChildren();
            if (!rules.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No guest firewall rules configured.");
                td.colSpan = 8;
                tr.append(td);
                fwBody.append(tr);
            } else {
                for (const r of rules) {
                    const tr = document.createElement("tr");
                    tr.append(
                        element("td", "mod-mono", String(r.pos ?? "")),
                        element("td", "", r.action || "—"),
                        element("td", "mod-card-sub", r.type || "—"),
                        element("td", "mod-mono", r.proto || "any"),
                        element("td", "mod-mono", r.source || "any"),
                        element("td", "mod-mono", r.dest || "any"),
                        element("td", "mod-mono", r.dport || "any"),
                        element("td", "mod-card-sub", r.comment || "—")
                    );
                    fwBody.append(tr);
                }
            }
        }

        // Hardware summary (Disks & NICs)
        const hwEl = byId("pve-hw-summary");
        if (hwEl) {
            hwEl.replaceChildren();
            const mkList = (title, arr) => {
                const card = element("div", "pve-subbox");
                card.append(element("strong", "", title));
                if (!arr?.length) {
                    card.append(element("div", "mod-card-sub", "None reported"));
                } else {
                    for (const x of arr) {
                        const row = element("div", "mod-card-sub mod-mono");
                        row.textContent = `${x.device}: ${x.spec}`;
                        card.append(row);
                    }
                }
                return card;
            };
            hwEl.append(mkList("💽 Disks", cfg.disks), mkList("🌐 Network Interfaces", cfg.nics));
        }

        // Snapshots tab
        const vmstateWrap = byId("pve-snap-vmstate-wrap");
        if (vmstateWrap) vmstateWrap.hidden = !isVm;
        const snapBody = byId("pve-snap-rows");
        if (snapBody) {
            const snaps = Array.isArray(d.snapshots) ? d.snapshots : [];
            snapBody.replaceChildren();
            if (!snaps.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No snapshots exist for this guest yet.");
                td.colSpan = 5;
                tr.append(td);
                snapBody.append(tr);
            } else {
                for (const s of snaps) {
                    const tr = document.createElement("tr");
                    const ramTd = document.createElement("td");
                    ramTd.append(pill(s.vmstate ? "RAM + Disk" : "Disk Only", s.vmstate ? "info" : "neutral"));
                    const actTd = document.createElement("td");
                    const acts = element("div", "pve-actions");
                    acts.append(mkBtn("↩ Rollback", "console-clear-btn", async (b) => {
                        if (!(await confirmDashboardAction(`Rollback to '${s.name}'?`, `Revert ${g.guestType.toUpperCase()} ${g.vmid} (${g.name}) to snapshot '${s.name}'? Current unsaved state will be lost.`, "Rollback"))) return;
                        const r = await callPve({ kind: "rollback_snapshot", id: selectedServerId, pve_node: g.node, guest_type: g.guestType, vmid: Number(g.vmid), snapname: s.name }, b);
                        if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void openGuestInspector(g, true), 1200); }
                    }));
                    acts.append(mkBtn("🗑 Delete", "console-clear-btn btn-danger", async (b) => {
                        if (!(await confirmDashboardAction(`Delete snapshot '${s.name}'?`, `Permanently delete snapshot '${s.name}' from ${g.guestType.toUpperCase()} ${g.vmid}?`, "Delete"))) return;
                        const r = await callPve({ kind: "delete_snapshot", id: selectedServerId, pve_node: g.node, guest_type: g.guestType, vmid: Number(g.vmid), snapname: s.name }, b);
                        if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void openGuestInspector(g, true), 1200); }
                    }));
                    actTd.append(acts);
                    tr.append(
                        element("td", "mod-mono", s.name),
                        element("td", "mod-card-sub", s.description || "—"),
                        element("td", "mod-card-sub", fmtEpoch(s.snaptime)),
                        ramTd,
                        actTd
                    );
                    snapBody.append(tr);
                }
            }
        }

        // Populate Backup, Clone & Migrate dropdowns
        const storages = (overview?.storages || []).filter((st) => st.node === g.node);
        const backupStor = byId("pve-backup-storage");
        if (backupStor) {
            backupStor.replaceChildren();
            const backupCapable = storages.filter((st) => !st.content || st.content.includes("backup"));
            const list = backupCapable.length ? backupCapable : storages;
            for (const st of list) backupStor.append(new Option(`${st.storage} (${st.usedPct}% used)`, st.storage));
        }
        const cloneTarget = byId("pve-clone-target");
        const cloneStor = byId("pve-clone-storage");
        const migrateForm = byId("pve-migrate-form");
        const migrateTarget = byId("pve-migrate-target");
        const nodes = overview?.nodes || [];
        if (cloneTarget) {
            cloneTarget.replaceChildren();
            for (const pn of nodes) cloneTarget.append(new Option(pn.name, pn.name));
            cloneTarget.value = g.node;
        }
        if (cloneStor) {
            cloneStor.replaceChildren(new Option("(Same as source)", ""));
            for (const st of storages) cloneStor.append(new Option(`${st.storage} (${st.usedPct}% used)`, st.storage));
        }
        const cloneNameEl = byId("pve-clone-name");
        if (cloneNameEl && !cloneNameEl.value) cloneNameEl.value = `${g.name || "guest"}-clone`;
        if (migrateForm && migrateTarget) {
            const otherNodes = nodes.filter((pn) => pn.name !== g.node);
            migrateForm.hidden = otherNodes.length === 0 || Boolean(g.isTemplate);
            migrateTarget.replaceChildren();
            for (const pn of otherNodes) migrateTarget.append(new Option(pn.name, pn.name));
        }
        // Fetch next free VMID silently for Clone form
        void callPve({ kind: "next_vmid", id: selectedServerId }).then((r) => {
            const el = byId("pve-clone-newid");
            if (el && r?.data?.nextid) el.value = String(r.data.nextid);
        });
    }

    function renderNodesGrid(pveNodes) {
        const grid = byId("pve-nodes-grid");
        if (!grid) return;
        grid.replaceChildren();
        const savedMac = currentServer()?.macAddress || "";
        for (const pn of pveNodes) {
            const card = element("div", "mod-card pve-card");
            const head = element("div", "mod-card-head");
            head.append(element("strong", "", `🖧 ${pn.name}`), pill(pn.status || "unknown", pn.status === "online" ? "ok" : "crit"));
            const strip = element("div", "mod-kpi-strip");
            strip.append(
                kpiChip("CPU", `${pn.cpuPct}% (${pn.maxCpu || 0} cores)`, pn.cpuPct >= 85 ? "crit" : ""),
                kpiChip("RAM", `${pn.memGiB}/${pn.maxMemGiB} GiB (${pn.ramPct}%)`, pn.ramPct >= 85 ? "warn" : "ok"),
                kpiChip("Root Disk", `${pn.diskGiB ?? 0}/${pn.maxDiskGiB ?? 0} GiB (${pn.diskPct}%)`),
                kpiChip("Uptime", fmtUptime(pn.uptimeSec))
            );
            if (pn.ioWaitPct != null) strip.append(kpiChip("IO Wait", `${pn.ioWaitPct}%`, pn.ioWaitPct >= 15 ? "warn" : ""));
            if (Array.isArray(pn.loadavg) && pn.loadavg.length) strip.append(kpiChip("Load", pn.loadavg.join(" / ")));
            if (pn.bootMode) strip.append(kpiChip("Boot", `${String(pn.bootMode).toUpperCase()}${pn.secureBoot ? " (SB)" : ""}`));
            const mac = pn.wakeonlanMac || savedMac;
            if (mac) strip.append(kpiChip("Host MAC", mac));

            const hwLine = [];
            if (pn.cpuModel) hwLine.push(`${pn.cpuModel}${pn.cpus ? ` (${pn.sockets || 1}s/${pn.cpus}t)` : ""}`);
            if (pn.kversion) hwLine.push(pn.kversion);
            const hwSub = hwLine.length ? element("div", "mod-card-sub mod-mono", hwLine.join(" · ")) : null;

            const acts = element("div", "panel-actions");
            acts.append(mkBtn("🔍 Full Hardware & Services", "console-clear-btn btn-accent-action", async (b) => {
                const r = await callPve({ kind: "node_status", id: selectedServerId, pve_node: pn.name }, b);
                if (r?.data) renderNodeDetail(r.data);
            }));
            acts.append(mkBtn("⌨️ Host Shell", "console-clear-btn", (b) => callPve({ kind: "open_node_shell", id: selectedServerId, pve_node: pn.name }, b)));
            if (mac) {
                acts.append(mkBtn("Copy MAC", "console-clear-btn", () => {
                    navigator.clipboard?.writeText(mac).then(() => notify(`Copied MAC ${mac}`, "ok"));
                }));
            }
            acts.append(mkBtn("⚡ Wake Host", "console-clear-btn", async (b) => {
                if (pn.status !== "online" && pveNodes.length > 1) {
                    const r = await callPve({ kind: "node_wake", id: selectedServerId, pve_node: pn.name }, b);
                    if (r?.ok) notify(r.message, "ok");
                } else {
                    await sendServerWake(null, b);
                }
            }));
            acts.append(mkBtn("↻ Reboot Host", "console-clear-btn btn-danger", async (b) => {
                if (!(await confirmDashboardAction(`Reboot Proxmox Host '${pn.name}'?`, `This will reboot the physical Proxmox node '${pn.name}' and interrupt all guests running on it. Continue?`, "Reboot Host"))) return;
                const r = await callPve({ kind: "node_power", id: selectedServerId, pve_node: pn.name, command: "reboot" }, b);
                if (r?.ok) notify(r.message, "warn");
            }));
            acts.append(mkBtn("⏻ Shutdown Host", "console-clear-btn btn-danger", async (b) => {
                if (!(await confirmDashboardAction(`Shutdown Proxmox Host '${pn.name}'?`, `This will power off the physical Proxmox node '${pn.name}'. You will need Wake-on-LAN or physical access to turn it back on. Continue?`, "Shutdown Host"))) return;
                const r = await callPve({ kind: "node_power", id: selectedServerId, pve_node: pn.name, command: "shutdown" }, b);
                if (r?.ok) notify(r.message, "warn");
            }));
            card.append(head, strip);
            if (hwSub) card.append(hwSub);
            card.append(acts);
            grid.append(card);
        }
    }

    function renderNodeDetail(data) {
        nodeDetailData = data;
        const box = byId("pve-node-detail-card");
        if (!box) return;
        const st = data.status || {};
        const cpu = st.cpuinfo || {};
        const mem = st.memory || {};
        const swap = st.swap || {};
        const load = Array.isArray(st.loadavg) ? st.loadavg.join(" / ") : "—";
        const hostMac = data.config?.wakeonlan || currentServer()?.macAddress || "";

        box.hidden = false;
        box.replaceChildren();

        const head = element("div", "mod-card-head");
        const headActs = element("div", "panel-actions");
        headActs.append(
            mkBtn("↻ Refresh Host", "console-clear-btn", async (b) => {
                const r = await callPve({ kind: "node_status", id: selectedServerId, pve_node: data.node }, b);
                if (r?.data) renderNodeDetail(r.data);
            }),
            mkBtn("⌨️ Host Shell", "console-clear-btn btn-accent-action", (b) => callPve({ kind: "open_node_shell", id: selectedServerId, pve_node: data.node }, b)),
            mkBtn("✕ Close", "console-clear-btn", () => { box.hidden = true; })
        );
        head.append(element("strong", "", `🖧 Host Inspector: ${data.node}`), headActs);

        const tabs = element("div", "mod-filter-bar pve-host-tabs");
        const tabDefs = [
            ["overview", "Overview & Graphs"],
            ["disks", `Disks & SMART (${(data.disks || []).length})`],
            ["hardware", `PCIe / USB (${(data.pciDevices || []).length}/${(data.usbDevices || []).length})`],
            ["network", `Network & MAC (${(data.network || []).length})`],
            ["services", `Services (${(data.services || []).length})`],
            ["apt", `APT Updates (${data.pendingUpdates ?? 0})`],
            ["syslog", "Syslog"]
        ];
        for (const [key, label] of tabDefs) {
            const tb = mkBtn(label, `mod-filter-pill${nodeDetailTab === key ? " active" : ""}`, () => {
                nodeDetailTab = key;
                if (key === "syslog" && !nodeSyslogLines.length) {
                    void callPve({ kind: "node_syslog", id: selectedServerId, pve_node: data.node, limit: 150 }).then((r) => {
                        nodeSyslogLines = r?.data?.lines || [];
                        renderNodeDetail(nodeDetailData);
                    });
                    return;
                }
                renderNodeDetail(data);
            });
            tabs.append(tb);
        }

        const body = element("div", "pve-insp-pane");
        if (nodeDetailTab === "overview") {
            const strip = element("div", "mod-kpi-strip");
            strip.append(
                kpiChip("CPU Model", cpu.model || "—"),
                kpiChip("Sockets / Threads", `${cpu.sockets || 1}s / ${cpu.cpus || 0}t`),
                kpiChip("Kernel", st.kversion || "—"),
                kpiChip("PVE", st.pveversion || "—"),
                kpiChip("Boot", st["boot-info"]?.mode ? String(st["boot-info"].mode).toUpperCase() : "—"),
                kpiChip("Load Avg", load),
                kpiChip("IO Wait", st.wait != null ? `${(st.wait * 100).toFixed(1)}%` : "—"),
                kpiChip("RAM", `${fmtBytes(mem.used)} / ${fmtBytes(mem.total)}`),
                kpiChip("Swap", `${fmtBytes(swap.used)} / ${fmtBytes(swap.total)}`),
                kpiChip("KSM Saved", fmtBytes(st.ksm?.shared || 0)),
                kpiChip("Host MAC", hostMac || "Auto/Unset"),
                kpiChip("APT Updates", data.pendingUpdates != null ? data.pendingUpdates : "N/A", (data.pendingUpdates || 0) > 0 ? "warn" : "ok")
            );
            body.append(strip);

            const cs = Array.isArray(overview?.clusterStatus) ? overview.clusterStatus : [];
            const clEntry = cs.find((c) => c.type === "cluster");
            if (clEntry) {
                const quorumStrip = element("div", "mod-kpi-strip");
                quorumStrip.append(
                    kpiChip("Cluster", clEntry.name || "—"),
                    kpiChip("Quorum", clEntry.quorate === 1 ? "Quorate" : "No Quorum", clEntry.quorate === 1 ? "ok" : "crit"),
                    kpiChip("Cluster Nodes", clEntry.nodes ?? "—")
                );
                body.append(quorumStrip);
            }

            const rrdGrid = buildRrdSparkGrid(data.rrd);
            if (rrdGrid) body.append(rrdGrid);

            const certs = Array.isArray(data.certificates) ? data.certificates : [];
            if (certs.length) {
                const certRow = element("div", "panel-actions");
                certRow.style.flexWrap = "wrap";
                certRow.append(element("span", "mod-card-sub", "TLS Certificates:"));
                for (const c of certs) {
                    const days = c.notafter ? Math.round((c.notafter * 1000 - Date.now()) / 86400000) : null;
                    certRow.append(pill(`${c.filename || "cert"}: ${days != null ? `${days}d left` : "ok"}`, days != null && days < 30 ? "warn" : "ok"));
                }
                body.append(certRow);
            }
        } else if (nodeDetailTab === "disks") {
            const disks = Array.isArray(data.disks) ? data.disks : [];
            const wrap = element("div", "mod-table-wrap pve-subtable-wrap");
            const tbl = element("table", "mod-table");
            tbl.innerHTML = "<thead><tr><th>Device</th><th>Model</th><th>Serial</th><th>Type</th><th>Size</th><th>Health</th><th>Wearout</th><th>Used</th><th>SMART</th></tr></thead>";
            const tb = document.createElement("tbody");
            for (const dk of disks) {
                const tr = document.createElement("tr");
                const h = dk.health || "UNKNOWN";
                const hTd = document.createElement("td");
                hTd.append(pill(h, h === "PASSED" || h === "OK" ? "ok" : h === "UNKNOWN" ? "neutral" : "crit"));
                const sTd = document.createElement("td");
                sTd.append(mkBtn("🔬 SMART", "console-clear-btn", async (b) => {
                    const r = await callPve({ kind: "disk_smart", id: selectedServerId, pve_node: data.node, disk: dk.devpath }, b);
                    if (r?.data) { nodeSmartCache = r.data; renderNodeDetail(nodeDetailData); }
                }));
                tr.append(
                    element("td", "mod-mono", dk.devpath || "—"),
                    element("td", "", dk.model || "—"),
                    element("td", "mod-mono mod-card-sub", dk.serial || "—"),
                    element("td", "mod-card-sub", dk.type || "—"),
                    element("td", "mod-mono", fmtBytes(dk.size)),
                    hTd,
                    element("td", "mod-mono", dk.wearout != null && dk.wearout !== "N/A" ? `${dk.wearout}%` : "—"),
                    element("td", "mod-card-sub", dk.used || "—"),
                    sTd
                );
                tb.append(tr);
            }
            if (!disks.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No physical disk info returned (check Sys.Audit permission).");
                td.colSpan = 9;
                tr.append(td);
                tb.append(tr);
            }
            tbl.append(tb);
            wrap.append(tbl);
            body.append(wrap);

            if (nodeSmartCache) {
                const preBox = element("div", "pve-subbox");
                const sm = nodeSmartCache.smart || {};
                preBox.append(element("strong", "", `🔬 SMART Report: ${nodeSmartCache.disk} (${sm.health || "—"})`));
                const pre = element("pre", "mod-pre", sm.text || JSON.stringify(sm.attributes || sm, null, 2));
                pre.style.maxHeight = "180px";
                preBox.append(pre);
                body.append(preBox);
            }

            const zfs = Array.isArray(data.zfsPools) ? data.zfsPools : [];
            if (zfs.length) {
                const zWrap = element("div", "pve-subbox");
                zWrap.append(element("strong", "", "ZFS Pools"));
                for (const p of zfs) {
                    const row = element("div", "panel-actions");
                    row.append(element("strong", "mod-mono", p.name || "pool"), pill(p.health || "—", p.health === "ONLINE" ? "ok" : "warn"), element("span", "mod-card-sub", `${fmtBytes(p.alloc)} / ${fmtBytes(p.size)} · Frag ${p.frag ?? 0}%`));
                    zWrap.append(row);
                }
                body.append(zWrap);
            }
        } else if (nodeDetailTab === "hardware") {
            const pci = Array.isArray(data.pciDevices) ? data.pciDevices : [];
            const pciWrap = element("div", "mod-table-wrap pve-subtable-wrap");
            const tbl = element("table", "mod-table");
            tbl.innerHTML = "<thead><tr><th>Slot</th><th>Class / Device</th><th>Vendor</th><th>IOMMU</th></tr></thead>";
            const tb = document.createElement("tbody");
            for (const dev of pci) {
                const tr = document.createElement("tr");
                tr.append(
                    element("td", "mod-mono", dev.id || "—"),
                    element("td", "", dev.device_name || dev.class || "—"),
                    element("td", "mod-card-sub", dev.vendor_name || dev.vendor || "—"),
                    element("td", "mod-mono", dev.iommugroup != null && dev.iommugroup !== -1 ? `Group ${dev.iommugroup}` : "—")
                );
                tb.append(tr);
            }
            if (!pci.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No PCIe devices returned.");
                td.colSpan = 4;
                tr.append(td);
                tb.append(tr);
            }
            tbl.append(tb);
            pciWrap.append(tbl);
            body.append(pciWrap);

            const usb = Array.isArray(data.usbDevices) ? data.usbDevices : [];
            if (usb.length) {
                const uWrap = element("div", "pve-subbox");
                uWrap.append(element("strong", "", `USB Devices (${usb.length})`));
                for (const u of usb) {
                    uWrap.append(element("div", "mod-card-sub mod-mono", `${u.vendid || ""}:${u.prodid || ""} · ${u.product || u.manufacturer || "USB Device"} (Bus ${u.busnum ?? "?"} Port ${u.port ?? "?"})`));
                }
                body.append(uWrap);
            }
        } else if (nodeDetailTab === "network") {
            const macRow = element("div", "panel-actions");
            macRow.append(
                element("strong", "", "Host MAC / Wake-on-LAN:"),
                element("span", "mod-mono", hostMac || "Not set"),
                mkBtn("Edit / Save MAC", "console-clear-btn", () => openWakeBox())
            );
            body.append(macRow);
            const nets = Array.isArray(data.network) ? data.network : [];
            const wrap = element("div", "mod-table-wrap pve-subtable-wrap");
            const tbl = element("table", "mod-table");
            tbl.innerHTML = "<thead><tr><th>Interface</th><th>Type</th><th>Active</th><th>CIDR / IP</th><th>Gateway</th><th>Ports / Slaves</th><th>Comment</th></tr></thead>";
            const tb = document.createElement("tbody");
            for (const n of nets) {
                const tr = document.createElement("tr");
                const aTd = document.createElement("td");
                aTd.append(pill(n.active ? "UP" : "DOWN", n.active ? "ok" : "neutral"));
                tr.append(
                    element("td", "mod-mono", n.iface || "—"),
                    element("td", "mod-card-sub", n.type || "—"),
                    aTd,
                    element("td", "mod-mono", n.cidr || n.address || "—"),
                    element("td", "mod-mono", n.gateway || "—"),
                    element("td", "mod-card-sub mod-mono", n.bridge_ports || n.slaves || "—"),
                    element("td", "mod-card-sub", (n.comments || "").trim() || "—")
                );
                tb.append(tr);
            }
            tbl.append(tb);
            wrap.append(tbl);
            body.append(wrap);
        } else if (nodeDetailTab === "services") {
            const svcs = Array.isArray(data.services) ? data.services : [];
            const wrap = element("div", "mod-table-wrap pve-subtable-wrap");
            const tbl = element("table", "mod-table");
            tbl.innerHTML = "<thead><tr><th>Service</th><th>State</th><th>Description</th><th>Controls</th></tr></thead>";
            const tb = document.createElement("tbody");
            for (const s of svcs) {
                const tr = document.createElement("tr");
                const stTd = document.createElement("td");
                stTd.append(pill(s.state || "—", s.state === "running" ? "ok" : "neutral"));
                const actTd = document.createElement("td");
                const acts = element("div", "pve-actions");
                const runSvc = (cmd, btn) => callPve({ kind: "node_service_action", id: selectedServerId, pve_node: data.node, service: s.service || s.name, command: cmd }, btn).then((r) => {
                    if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void callPve({ kind: "node_status", id: selectedServerId, pve_node: data.node }).then((nr) => nr?.data && renderNodeDetail(nr.data)), 1200); }
                });
                if (s.state !== "running") acts.append(mkBtn("▶ Start", "console-clear-btn btn-accent-action", (b) => runSvc("start", b)));
                acts.append(mkBtn("↻ Restart", "console-clear-btn", (b) => runSvc("restart", b)));
                if (s.state === "running") acts.append(mkBtn("⏹ Stop", "console-clear-btn btn-danger", async (b) => {
                    if (!(await confirmDashboardAction(`Stop '${s.name}'?`, `Stop system service '${s.name}' on ${data.node}?`, "Stop Service"))) return;
                    await runSvc("stop", b);
                }));
                actTd.append(acts);
                tr.append(
                    element("td", "mod-mono", s.service || s.name || "—"),
                    stTd,
                    element("td", "mod-card-sub", s.desc || "—"),
                    actTd
                );
                tb.append(tr);
            }
            tbl.append(tb);
            wrap.append(tbl);
            body.append(wrap);
        } else if (nodeDetailTab === "apt") {
            const top = element("div", "panel-actions");
            top.append(mkBtn("↻ Refresh Package Lists", "console-clear-btn btn-accent-action", async (b) => {
                const r = await callPve({ kind: "node_apt_refresh", id: selectedServerId, pve_node: data.node }, b);
                if (r?.ok) notify(r.message, "ok");
            }));
            body.append(top);
            const pkgs = Array.isArray(data.aptUpdates) ? data.aptUpdates : [];
            const wrap = element("div", "mod-table-wrap pve-subtable-wrap");
            const tbl = element("table", "mod-table");
            tbl.innerHTML = "<thead><tr><th>Package</th><th>Installed</th><th>Available</th><th>Description</th></tr></thead>";
            const tb = document.createElement("tbody");
            for (const p of pkgs) {
                const tr = document.createElement("tr");
                tr.append(
                    element("td", "mod-mono", p.Package || "—"),
                    element("td", "mod-mono mod-card-sub", p.OldVersion || "—"),
                    element("td", "mod-mono", p.Version || "—"),
                    element("td", "mod-card-sub", p.Title || p.Description || "—")
                );
                tb.append(tr);
            }
            if (!pkgs.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "System packages are up to date (or API token lacks Sys.Audit).");
                td.colSpan = 4;
                tr.append(td);
                tb.append(tr);
            }
            tbl.append(tb);
            wrap.append(tbl);
            body.append(wrap);
        } else if (nodeDetailTab === "syslog") {
            const bar = element("div", "panel-actions");
            bar.append(
                mkBtn("↻ Refresh Syslog", "console-clear-btn btn-accent-action", async (b) => {
                    const r = await callPve({ kind: "node_syslog", id: selectedServerId, pve_node: data.node, limit: 150 }, b);
                    nodeSyslogLines = r?.data?.lines || [];
                    renderNodeDetail(nodeDetailData);
                }),
                mkBtn("Copy Log", "console-clear-btn", () => {
                    navigator.clipboard?.writeText(nodeSyslogLines.join("\n")).then(() => notify("Copied syslog", "ok"));
                })
            );
            const pre = element("pre", "mod-pre", nodeSyslogLines.join("\n") || "(Click Refresh Syslog to load host logs)");
            pre.style.maxHeight = "260px";
            body.append(bar, pre);
        }

        box.append(head, tabs, body);
    }

    function renderStorageGrid(storages) {
        const grid = byId("pve-storage-grid");
        if (!grid) return;
        grid.replaceChildren();
        for (const st of storages) {
            const card = element("div", "mod-card pve-card");
            const head = element("div", "mod-card-head");
            head.append(element("strong", "", `💽 ${st.storage} (${st.node})`), pill(st.status || "available", st.status === "available" ? "ok" : "warn"));
            const sub = element("div", "mod-card-sub", `${st.pluginType || "storage"} · ${st.usedGiB} / ${st.maxGiB} GiB (${st.usedPct}%)${st.content ? " · " + st.content : ""}`);
            const bar = element("div", "pve-bar-track");
            const fill = element("div", `pve-bar-fill${st.usedPct >= 90 ? " is-crit" : st.usedPct >= 75 ? " is-warn" : ""}`);
            fill.style.width = `${Math.min(100, Math.max(0, Number(st.usedPct) || 0))}%`;
            bar.append(fill);
            const acts = element("div", "panel-actions");
            acts.append(mkBtn("📂 Browse Content", "console-clear-btn btn-accent-action", (b) => loadStorageContent(st.node, st.storage, "", b)));
            card.append(head, sub, bar, acts);
            grid.append(card);
        }
    }

    async function loadStorageContent(pveNode, storage, contentFilter = "", btn = null) {
        const stInfo = (overview?.storages || []).find((s) => s.node === pveNode && s.storage === storage);
        activeStorage = { node: pveNode, storage, content: stInfo?.content || "" };
        const resp = await callPve({
            kind: "storage_content",
            id: selectedServerId,
            pve_node: pveNode,
            storage,
            content_filter: contentFilter || null
        }, btn);
        if (!resp?.data) return;
        const box = byId("pve-storage-browser");
        const title = byId("pve-storage-browser-title");
        const dlBar = byId("pve-dl-bar");
        const tbody = byId("pve-storage-rows");
        if (box) box.hidden = false;
        if (dlBar) {
            const c = activeStorage.content;
            dlBar.hidden = Boolean(c && !c.includes("iso") && !c.includes("vztmpl"));
        }
        if (title) title.textContent = `📂 Storage Content: ${storage} on ${pveNode} (${resp.data.items.length} items)`;
        if (!tbody) return;
        tbody.replaceChildren();
        const items = resp.data.items || [];
        if (!items.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No matching items in this storage pool.");
            td.colSpan = 7;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const it of items) {
            const tr = document.createElement("tr");
            const actTd = document.createElement("td");
            const acts = element("div", "pve-actions");
            if (it.content === "backup") {
                acts.append(mkBtn("♻️ Restore", "console-clear-btn btn-accent-action", () => {
                    const rb = byId("pve-restore-box");
                    const arc = byId("pve-restore-archive");
                    const rType = byId("pve-restore-type");
                    const rStor = byId("pve-restore-storage");
                    const rVmid = byId("pve-restore-vmid");
                    if (rb) rb.hidden = false;
                    if (arc) arc.value = it.volid;
                    if (rType) rType.value = String(it.volid).includes("-lxc-") ? "lxc" : "qemu";
                    if (rStor) {
                        rStor.replaceChildren(new Option("(Default)", ""));
                        for (const s of (overview?.storages || []).filter((x) => x.node === pveNode)) {
                            rStor.append(new Option(s.storage, s.storage));
                        }
                    }
                    void callPve({ kind: "next_vmid", id: selectedServerId }).then((nr) => {
                        if (rVmid && nr?.data?.nextid) rVmid.value = String(nr.data.nextid);
                    });
                }));
            }
            if (["iso", "backup", "vztmpl"].includes(it.content)) {
                acts.append(mkBtn("🗑 Delete", "console-clear-btn btn-danger", async (b) => {
                    if (!(await confirmDashboardAction("Delete Storage Item?", `Permanently delete '${it.volid}' from '${storage}'?`, "Delete"))) return;
                    const r = await callPve({ kind: "delete_storage_content", id: selectedServerId, pve_node: pveNode, storage, volid: it.volid }, b);
                    if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void loadStorageContent(pveNode, storage, contentFilter), 1000); }
                }));
            }
            actTd.append(acts);
            tr.append(
                element("td", "mod-mono", it.volid),
                element("td", "", it.content || "—"),
                element("td", "mod-card-sub", it.format || "—"),
                element("td", "mod-mono", fmtBytes(it.size)),
                element("td", "mod-mono", it.vmid != null ? String(it.vmid) : "—"),
                element("td", "mod-card-sub", fmtEpoch(it.ctime)),
                actTd
            );
            tbody.append(tr);
        }
    }

    function renderTasksTable(tasks) {
        const tbody = byId("pve-tasks-rows");
        if (!tbody) return;
        tbody.replaceChildren();
        if (!tasks.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No recent cluster tasks.");
            td.colSpan = 8;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const t of tasks) {
            const tr = document.createElement("tr");
            const tone = t.running ? "warn" : t.status === "OK" ? "ok" : "crit";
            const stTd = document.createElement("td");
            stTd.append(pill(t.running ? "RUNNING" : (t.status || "—"), tone));
            const dur = t.endtime && t.starttime ? `${Math.max(0, t.endtime - t.starttime)}s` : (t.running ? "in progress" : "—");
            const logTd = document.createElement("td");
            const acts = element("div", "pve-actions");
            acts.append(mkBtn("📜 Log", "console-clear-btn", (b) => openTaskLog(t.node, t.upid, `${t.type} ${t.id || ""}`, b)));
            if (t.running) {
                acts.append(mkBtn("⏹ Stop", "console-clear-btn btn-danger", async (b) => {
                    if (!(await confirmDashboardAction("Stop Running Task?", `Cancel task '${t.type} ${t.id || ""}' on ${t.node}?`, "Stop Task"))) return;
                    const r = await callPve({ kind: "stop_task", id: selectedServerId, pve_node: t.node, upid: t.upid }, b);
                    if (r?.ok) { notify(r.message, "warn"); setTimeout(() => void loadOverview(true), 1000); }
                }));
            }
            logTd.append(acts);
            tr.append(
                stTd,
                element("td", "mod-mono", t.type || "—"),
                element("td", "mod-mono", t.id || "—"),
                element("td", "mod-card-sub", t.node || "—"),
                element("td", "mod-card-sub", t.user || "—"),
                element("td", "mod-card-sub", fmtEpoch(t.starttime)),
                element("td", "mod-mono", dur),
                logTd
            );
            tbody.append(tr);
        }
    }

    async function openTaskLog(pveNode, upid, label = "", btn = null) {
        activeTask = { node: pveNode, upid, label, running: false };
        const resp = await callPve({ kind: "task_log", id: selectedServerId, pve_node: pveNode, upid }, btn);
        if (!resp?.data) return;
        const box = byId("pve-task-log-box");
        const title = byId("pve-task-log-title");
        const stPill = byId("pve-task-log-status");
        const stopBtn = byId("pve-task-log-stop");
        const pre = byId("pve-task-log-pre");
        if (box) box.hidden = false;
        if (title) title.textContent = `📜 Task Log: ${label || upid}`;
        const st = resp.data.status || {};
        const isRunning = st.status === "running";
        activeTask.running = isRunning;
        const statusStr = isRunning ? "RUNNING" : (st.exitstatus || st.status || "DONE");
        if (stopBtn) stopBtn.hidden = !isRunning;
        if (stPill) {
            stPill.textContent = statusStr;
            stPill.className = `diag-pill diag-${statusStr === "OK" ? "ok" : statusStr === "RUNNING" ? "warn" : "crit"}`;
        }
        if (pre) pre.textContent = (resp.data.lines || []).join("\n") || "(No log output yet)";
    }

    // ---- Event Bindings ----
    byId("pve-server-select")?.addEventListener("change", (ev) => {
        selectedServerId = ev.currentTarget.value;
        inspectedGuest = null;
        inspectedData = null;
        selectedKeys.clear();
        const box = byId("pve-inspector");
        if (box) box.hidden = true;
        const wakeBox = byId("pve-wake-box");
        if (wakeBox) wakeBox.hidden = true;
        syncWakeButton();
        void loadOverview(false);
        syncAutoRefresh();
    });
    byId("pve-refresh-btn")?.addEventListener("click", () => void loadOverview(false));
    byId("pve-wake-btn")?.addEventListener("click", (ev) => {
        void sendServerWake(null, ev.currentTarget);
    });
    byId("pve-reboot-btn")?.addEventListener("click", (ev) => {
        void runServerPower("reboot", ev.currentTarget);
    });
    byId("pve-shutdown-btn")?.addEventListener("click", (ev) => {
        void runServerPower("shutdown", ev.currentTarget);
    });
    byId("pve-wake-btn")?.addEventListener("contextmenu", (ev) => {
        ev.preventDefault();
        if (selectedServerId) openWakeBox();
    });
    byId("pve-wake-close")?.addEventListener("click", () => {
        const box = byId("pve-wake-box");
        if (box) box.hidden = true;
    });
    byId("pve-wake-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const mac = f.macAddress?.value?.trim();
        if (!mac) return;
        await sendServerWake(mac, f.querySelector('button[type="submit"]'));
    });
    byId("pve-auto-refresh")?.addEventListener("change", syncAutoRefresh);
    byId("pve-open-web-btn")?.addEventListener("click", () => {
        if (selectedServerId) void invoke("homelab_action", { action: { kind: "open_web", id: selectedServerId } });
    });
    byId("pve-add-server-toggle")?.addEventListener("click", () => {
        const box = byId("pve-quick-add-box");
        const f = byId("pve-quick-add-form");
        if (f) {
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "8006";
        }
        if (box) box.hidden = !box.hidden;
    });
    byId("pve-edit-server-btn")?.addEventListener("click", () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        const box = byId("pve-quick-add-box");
        const f = byId("pve-quick-add-form");
        if (!cur || !box || !f) return;
        if (f.id) f.id.value = cur.id;
        f.name.value = cur.name || "";
        f.host.value = cur.host || "";
        f.port.value = String(cur.port || 8006);
        if (f.macAddress) f.macAddress.value = cur.macAddress || "";
        f.token.value = "";
        box.hidden = false;
        f.token.focus();
    });
    byId("pve-remove-server-btn")?.addEventListener("click", async () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        if (!cur) return;
        const ok = typeof confirmDashboardAction === "function"
            ? await confirmDashboardAction(`Remove ${cur.name}?`, "Remove this saved Proxmox VE server and its stored API credentials?", "Remove")
            : confirm(`Remove ${cur.name}?`);
        if (!ok) return;
        try {
            const [list, msg] = await invoke("homelab_action", { action: { kind: "delete_node", id: cur.id } });
            overview = null;
            inspectedGuest = null;
            inspectedData = null;
            selectedKeys.clear();
            const insp = byId("pve-inspector");
            if (insp) insp.hidden = true;
            onServerAdded?.(list);
            setServers(list);
            if (selectedServerId) await loadOverview(false);
            showStatus(msg || `Removed ${cur.name}.`);
            notify(msg || `Removed ${cur.name}.`, "ok");
        } catch (err) {
            showStatus(String(err));
            notify(String(err), "err");
        }
    });
    byId("pve-quick-add-close")?.addEventListener("click", () => {
        const box = byId("pve-quick-add-box");
        if (box) box.hidden = true;
    });
    byId("pve-quick-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const editId = f.id?.value?.trim() || "";
        const submitBtn = f.querySelector('button[type="submit"]');
        if (submitBtn) submitBtn.disabled = true;
        try {
            const [list, msg] = await invoke("homelab_action", {
                action: {
                    kind: "save_node",
                    node: {
                        id: editId,
                        name: f.name.value,
                        host: f.host.value,
                        port: Number(f.port.value) || 8006,
                        protocol: "proxmox",
                        role: "Proxmox VE",
                        macAddress: f.macAddress?.value?.trim() || null,
                        token: f.token.value.trim(),
                        online: null,
                        latencyMs: null,
                        lastCheckedMs: null,
                        detail: null,
                        agentTelemetry: null
                    }
                }
            });
            showStatus(msg);
            notify(msg, "ok");
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "8006";
            const box = byId("pve-quick-add-box");
            if (box) box.hidden = true;
            if (onServerAdded) onServerAdded(list);
            const targetId = editId || list.filter((n) => (n.protocol || "").toLowerCase() === "proxmox").slice(-1)[0]?.id || "";
            setServers(list, targetId);
            await loadOverview(false);
        } catch (err) {
            showStatus(String(err));
            notify(String(err), "err");
        } finally {
            if (submitBtn) submitBtn.disabled = false;
        }
    });

    byId("pve-subtabs")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-pve-view]");
        if (b) setSubView(b.dataset.pveView);
    });
    byId("pve-insp-tabs")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-pve-insp-tab]");
        if (b) setInspTab(b.dataset.pveInspTab);
    });
    byId("pve-insp-close")?.addEventListener("click", () => {
        inspectedGuest = null;
        inspectedData = null;
        const box = byId("pve-inspector");
        if (box) box.hidden = true;
        if (overview?.guests) renderGuestsTable(overview.guests);
    });
    byId("pve-insp-refresh")?.addEventListener("click", () => {
        if (inspectedGuest) void openGuestInspector(inspectedGuest);
    });
    byId("pve-insp-novnc")?.addEventListener("click", (ev) => {
        if (!inspectedGuest) return;
        void callPve({ kind: "open_console", id: selectedServerId, pve_node: inspectedGuest.node, guest_type: inspectedGuest.guestType, vmid: Number(inspectedGuest.vmid), name: inspectedGuest.name, xtermjs: false }, ev.currentTarget);
    });
    byId("pve-insp-xterm")?.addEventListener("click", (ev) => {
        if (!inspectedGuest) return;
        void callPve({ kind: "open_console", id: selectedServerId, pve_node: inspectedGuest.node, guest_type: inspectedGuest.guestType, vmid: Number(inspectedGuest.vmid), name: inspectedGuest.name, xtermjs: true }, ev.currentTarget);
    });

    byId("pve-cfg-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!inspectedGuest) return;
        const f = ev.currentTarget;
        const resp = await callPve({
            kind: "update_guest_config",
            id: selectedServerId,
            pve_node: inspectedGuest.node,
            guest_type: inspectedGuest.guestType,
            vmid: Number(inspectedGuest.vmid),
            cores: Number(f.cores.value) || null,
            memory_mib: Number(f.memoryMiB.value) || null,
            onboot: Boolean(f.onboot.checked),
            protection: Boolean(f.protection.checked),
            tags: f.tags.value,
            description: f.description.value
        }, f.querySelector('button[type="submit"]'));
        if (resp?.ok) {
            notify(resp.message, "ok");
            await openGuestInspector(inspectedGuest, true);
            void loadOverview(true);
        }
    });

    byId("pve-iso-load-btn")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest || !overview) return;
        const storages = (overview.storages || []).filter((s) => s.node === inspectedGuest.node && (!s.content || s.content.includes("iso")));
        const sel = byId("pve-cdrom-iso");
        if (!sel) return;
        sel.replaceChildren(new Option("Loading ISOs…", ""));
        const isos = [];
        for (const st of storages) {
            const r = await callPve({ kind: "storage_content", id: selectedServerId, pve_node: inspectedGuest.node, storage: st.storage, content_filter: "iso" }, ev.currentTarget);
            if (r?.data?.items) isos.push(...r.data.items);
        }
        sel.replaceChildren();
        if (!isos.length) {
            sel.append(new Option("(No ISO images found on node storages)", ""));
        } else {
            for (const iso of isos) sel.append(new Option(`${iso.volid} (${fmtBytes(iso.size)})`, iso.volid));
        }
    });
    byId("pve-cdrom-mount")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest) return;
        const dev = byId("pve-cdrom-dev")?.value || "ide2";
        const iso = byId("pve-cdrom-iso")?.value || "";
        if (!iso) { notify("Load and select an ISO image first.", "warn"); return; }
        const r = await callPve({ kind: "set_cdrom_iso", id: selectedServerId, pve_node: inspectedGuest.node, vmid: Number(inspectedGuest.vmid), device: dev, iso_volid: iso }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "ok"); void openGuestInspector(inspectedGuest, true); }
    });
    byId("pve-cdrom-eject")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest) return;
        const dev = byId("pve-cdrom-dev")?.value || "ide2";
        const r = await callPve({ kind: "set_cdrom_iso", id: selectedServerId, pve_node: inspectedGuest.node, vmid: Number(inspectedGuest.vmid), device: dev, iso_volid: null }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "ok"); void openGuestInspector(inspectedGuest, true); }
    });

    byId("pve-snap-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!inspectedGuest) return;
        const f = ev.currentTarget;
        const r = await callPve({
            kind: "create_snapshot",
            id: selectedServerId,
            pve_node: inspectedGuest.node,
            guest_type: inspectedGuest.guestType,
            vmid: Number(inspectedGuest.vmid),
            snapname: f.snapname.value.trim(),
            description: f.description.value.trim() || null,
            vmstate: Boolean(f.vmstate?.checked)
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            f.reset();
            setTimeout(() => void openGuestInspector(inspectedGuest, true), 1500);
        }
    });

    byId("pve-backup-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!inspectedGuest) return;
        const f = ev.currentTarget;
        const r = await callPve({
            kind: "backup_guest",
            id: selectedServerId,
            pve_node: inspectedGuest.node,
            vmid: Number(inspectedGuest.vmid),
            storage: f.storage.value,
            mode: f.mode.value,
            compress: f.compress.value,
            notes: f.notes.value.trim() || null
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            void loadOverview(true);
        }
    });

    byId("pve-clone-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!inspectedGuest) return;
        const f = ev.currentTarget;
        const r = await callPve({
            kind: "clone_guest",
            id: selectedServerId,
            pve_node: inspectedGuest.node,
            guest_type: inspectedGuest.guestType,
            vmid: Number(inspectedGuest.vmid),
            newid: Number(f.newid.value),
            name: f.name.value.trim(),
            full: Boolean(f.full.checked),
            target: f.target.value || null,
            storage: f.storage.value || null,
            description: null
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            setTimeout(() => void loadOverview(true), 1500);
        }
    });

    byId("pve-migrate-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!inspectedGuest) return;
        const f = ev.currentTarget;
        const target = f.target.value;
        if (!(await confirmDashboardAction(`Migrate ${inspectedGuest.vmid} to ${target}?`, `Migrate '${inspectedGuest.name}' from ${inspectedGuest.node} → ${target}?`, "Migrate"))) return;
        const r = await callPve({
            kind: "migrate_guest",
            id: selectedServerId,
            pve_node: inspectedGuest.node,
            guest_type: inspectedGuest.guestType,
            vmid: Number(inspectedGuest.vmid),
            target,
            online: Boolean(f.online.checked)
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            void loadOverview(true);
        }
    });

    // Guest table filters & sorting
    byId("pve-guest-search")?.addEventListener("input", () => overview && renderGuestsTable(overview.guests || []));
    byId("pve-status-filter")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-pve-st]");
        if (!b) return;
        statusFilter = b.dataset.pveSt;
        for (const el of document.querySelectorAll("#pve-status-filter [data-pve-st]")) el.classList.toggle("active", el === b);
        if (overview) renderGuestsTable(overview.guests || []);
    });
    byId("pve-type-filter")?.addEventListener("change", (ev) => {
        typeFilter = ev.currentTarget.value;
        if (overview) renderGuestsTable(overview.guests || []);
    });
    byId("pve-node-filter")?.addEventListener("change", (ev) => {
        nodeFilter = ev.currentTarget.value;
        if (overview) renderGuestsTable(overview.guests || []);
    });
    for (const th of document.querySelectorAll("#pve-guests-table thead th[data-sort]")) {
        th.addEventListener("click", () => {
            const col = th.dataset.sort;
            if (sortCol === col) sortDir = sortDir === "asc" ? "desc" : "asc";
            else { sortCol = col; sortDir = col === "cpuPct" || col === "memMiB" || col === "uptimeSec" ? "desc" : "asc"; }
            if (overview) renderGuestsTable(overview.guests || []);
        });
    }
    byId("pve-select-all")?.addEventListener("change", (ev) => {
        const checked = ev.currentTarget.checked;
        if (!overview) return;
        for (const g of filteredGuests(overview.guests || [])) {
            if (g.isTemplate) continue;
            if (checked) selectedKeys.add(guestKey(g));
            else selectedKeys.delete(guestKey(g));
        }
        renderGuestsTable(overview.guests || []);
    });
    const runBulk = async (command, btn) => {
        if (!selectedKeys.size || !overview) return;
        const guests = (overview.guests || [])
            .filter((g) => selectedKeys.has(guestKey(g)))
            .map((g) => ({ pveNode: g.node, guestType: g.guestType, vmid: Number(g.vmid) }));
        if (command === "shutdown" && !(await confirmDashboardAction(`Shutdown ${guests.length} Guests?`, `Send graceful ACPI shutdown to ${guests.length} selected guest(s)?`, "Shutdown All"))) return;
        const r = await callPve({ kind: "bulk_guest_power", id: selectedServerId, command, guests }, btn);
        if (r) {
            notify(r.message, r.ok ? "ok" : "warn");
            selectedKeys.clear();
            setTimeout(() => void loadOverview(true), 1200);
        }
    };
    byId("pve-bulk-start")?.addEventListener("click", (ev) => void runBulk("start", ev.currentTarget));
    byId("pve-bulk-shutdown")?.addEventListener("click", (ev) => void runBulk("shutdown", ev.currentTarget));
    byId("pve-bulk-clear")?.addEventListener("click", () => {
        selectedKeys.clear();
        const sa = byId("pve-select-all");
        if (sa) sa.checked = false;
        if (overview) renderGuestsTable(overview.guests || []);
    });

    // Storage browser & Task log controls
    byId("pve-storage-content-filter")?.addEventListener("change", (ev) => {
        if (activeStorage) void loadStorageContent(activeStorage.node, activeStorage.storage, ev.currentTarget.value);
    });
    byId("pve-storage-browser-close")?.addEventListener("click", () => {
        activeStorage = null;
        const box = byId("pve-storage-browser");
        if (box) box.hidden = true;
    });
    byId("pve-resize-btn")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest) return;
        const disk = byId("pve-resize-disk")?.value || "";
        const size = byId("pve-resize-size")?.value?.trim() || "";
        if (!disk || !size) { notify("Select a disk and size increment (e.g. +10G).", "warn"); return; }
        if (!(await confirmDashboardAction(`Grow Disk ${disk}?`, `Expand '${disk}' on ${inspectedGuest.guestType.toUpperCase()} ${inspectedGuest.vmid} by '${size}'? (Shrinking is not supported.)`, "Grow Disk"))) return;
        const r = await callPve({ kind: "resize_guest_disk", id: selectedServerId, pve_node: inspectedGuest.node, guest_type: inspectedGuest.guestType, vmid: Number(inspectedGuest.vmid), disk, size }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "ok"); void openGuestInspector(inspectedGuest, true); }
    });
    byId("pve-fw-toggle-btn")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest) return;
        const enable = ev.currentTarget.dataset.nextEnable === "1";
        const r = await callPve({ kind: "set_guest_firewall", id: selectedServerId, pve_node: inspectedGuest.node, guest_type: inspectedGuest.guestType, vmid: Number(inspectedGuest.vmid), enable }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "ok"); void openGuestInspector(inspectedGuest, true); }
    });
    byId("pve-template-btn")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest) return;
        if (!(await confirmDashboardAction(`Convert ${inspectedGuest.vmid} to Template?`, `Convert '${inspectedGuest.name}' into a read-only template? This is irreversible.`, "Convert"))) return;
        const r = await callPve({ kind: "convert_to_template", id: selectedServerId, pve_node: inspectedGuest.node, guest_type: inspectedGuest.guestType, vmid: Number(inspectedGuest.vmid) }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "warn"); void loadOverview(true); }
    });
    byId("pve-delete-guest-btn")?.addEventListener("click", async (ev) => {
        if (!inspectedGuest) return;
        const typed = window.prompt(`Type VMID "${inspectedGuest.vmid}" to permanently destroy '${inspectedGuest.name}':`);
        if (typed !== String(inspectedGuest.vmid)) return;
        const purge = Boolean(byId("pve-delete-purge")?.checked);
        const r = await callPve({ kind: "delete_guest", id: selectedServerId, pve_node: inspectedGuest.node, guest_type: inspectedGuest.guestType, vmid: Number(inspectedGuest.vmid), purge, destroy_unreferenced_disks: true }, ev.currentTarget);
        if (r?.ok) {
            notify(r.message, "warn");
            inspectedGuest = null;
            inspectedData = null;
            const box = byId("pve-inspector");
            if (box) box.hidden = true;
            setTimeout(() => void loadOverview(true), 1200);
        }
    });
    byId("pve-dl-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!activeStorage) return;
        const f = ev.currentTarget;
        const r = await callPve({ kind: "download_url_to_storage", id: selectedServerId, pve_node: activeStorage.node, storage: activeStorage.storage, content: f.content.value, filename: f.filename.value.trim(), url: f.url.value.trim() }, f.querySelector('button[type="submit"]'));
        if (r?.ok) { notify(r.message, "ok"); f.reset(); void loadOverview(true); }
    });
    byId("pve-restore-close")?.addEventListener("click", () => {
        const rb = byId("pve-restore-box");
        if (rb) rb.hidden = true;
    });
    byId("pve-restore-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!activeStorage) return;
        const f = ev.currentTarget;
        const r = await callPve({ kind: "restore_backup", id: selectedServerId, pve_node: activeStorage.node, storage: f.storage.value || null, archive: f.archive.value.trim(), vmid: Number(f.vmid.value), guest_type: f.guestType.value, force: Boolean(f.force.checked) }, f.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            const rb = byId("pve-restore-box");
            if (rb) rb.hidden = true;
            void loadOverview(true);
        }
    });
    byId("pve-task-log-stop")?.addEventListener("click", async (ev) => {
        if (!activeTask || !activeTask.running) return;
        const r = await callPve({ kind: "stop_task", id: selectedServerId, pve_node: activeTask.node, upid: activeTask.upid }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "warn"); setTimeout(() => void openTaskLog(activeTask.node, activeTask.upid, activeTask.label), 1000); }
    });
    byId("pve-task-log-refresh")?.addEventListener("click", (ev) => {
        if (activeTask) void openTaskLog(activeTask.node, activeTask.upid, activeTask.label, ev.currentTarget);
    });
    byId("pve-task-log-close")?.addEventListener("click", () => {
        activeTask = null;
        const box = byId("pve-task-log-box");
        if (box) box.hidden = true;
    });

    function setServers(allNodes, focusId = "") {
        servers = (allNodes || []).filter((n) => (n.protocol || "").toLowerCase() === "proxmox");
        if (focusId && servers.some((s) => s.id === focusId)) {
            selectedServerId = focusId;
        }
        syncServerSelector();
    }

    return {
        setServers,
        async activate(focusServerId = "") {
            if (focusServerId) {
                selectedServerId = focusServerId;
                syncServerSelector();
            }
            if (selectedServerId) {
                await loadOverview(false);
                syncAutoRefresh();
            }
        },
        deactivate() {
            stopAutoRefresh();
        }
    };
}
