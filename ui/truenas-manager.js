"use strict";

function createTrueNasManager(invoke, helpers = {}) {
    const showStatus = helpers.showStatus || ((msg) => show("homelab-status", msg));
    const notify = (msg, tone = "info") => window.showToast?.(msg, tone);
    const onServerAdded = helpers.onServerAdded || null;

    let servers = [];
    let selectedServerId = "";
    let overview = null;
    let datasets = [];
    let snapshots = [];
    let currentView = "pools";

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
    const fmtBytes = (b) => {
        const n = Number(b) || 0;
        if (n < 1024) return `${n} B`;
        if (n < 1048576) return `${(n / 1024).toFixed(1)} KiB`;
        if (n < 1073741824) return `${(n / 1048576).toFixed(1)} MiB`;
        if (n < 1099511627776) return `${(n / 1073741824).toFixed(2)} GiB`;
        return `${(n / 1099511627776).toFixed(2)} TiB`;
    };
    const fmtUptime = (sec) => {
        const s = Number(sec) || 0;
        if (s <= 0) return "—";
        const d = Math.floor(s / 86400);
        const h = Math.floor((s % 86400) / 3600);
        return d > 0 ? `${d}d ${h}h` : `${h}h ${Math.floor((s % 3600) / 60)}m`;
    };
    const fmtEpoch = (sec) => {
        if (!sec) return "—";
        try { return new Date(sec * 1000).toLocaleString(); } catch { return String(sec); }
    };

    async function callTn(action, btn = null) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("truenas_action", { action });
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

    function setSubView(view) {
        currentView = view;
        for (const name of ["pools", "snapshots", "apps", "shares"]) {
            const el = byId(`tn-view-${name}`);
            if (el) el.hidden = name !== view;
        }
        for (const b of document.querySelectorAll("#tn-subtabs [data-tn-view]")) {
            b.classList.toggle("active", b.dataset.tnView === view);
        }
        if (view === "snapshots" && selectedServerId && !datasets.length) {
            void loadDatasetsAndSnapshots();
        } else if (view === "shares" && selectedServerId) {
            void loadJobs();
        }
    }

    function syncServerSelector() {
        const sel = byId("tn-server-select");
        const empty = byId("tn-empty-state");
        const body = byId("tn-workspace-body");
        const rebBtn = byId("tn-reboot-btn");
        const shutBtn = byId("tn-shutdown-btn");
        const editBtn = byId("tn-edit-server-btn");
        const remBtn = byId("tn-remove-server-btn");
        if (!sel) return;
        const prev = selectedServerId;
        sel.replaceChildren();
        if (!servers.length) {
            sel.append(new Option("(No TrueNAS servers)", ""));
            selectedServerId = "";
            if (empty) empty.hidden = false;
            if (body) body.hidden = true;
            if (rebBtn) rebBtn.hidden = true;
            if (shutBtn) shutBtn.hidden = true;
            if (editBtn) editBtn.hidden = true;
            if (remBtn) remBtn.hidden = true;
            const vb = byId("tn-version-badge");
            if (vb) vb.hidden = true;
            return;
        }
        for (const s of servers) {
            sel.append(new Option(`${s.name} (${s.host}:${s.port || 443})`, s.id));
        }
        selectedServerId = servers.some((s) => s.id === prev) ? prev : servers[0].id;
        sel.value = selectedServerId;
        if (empty) empty.hidden = true;
        if (body) body.hidden = false;
        if (rebBtn) rebBtn.hidden = false;
        if (shutBtn) shutBtn.hidden = false;
        if (editBtn) editBtn.hidden = false;
        if (remBtn) remBtn.hidden = false;
    }

    async function loadOverview() {
        if (!selectedServerId) return;
        showStatus("Querying TrueNAS pools, disks, alerts, apps & services…");
        const resp = await callTn({ kind: "overview", id: selectedServerId }, byId("tn-refresh-btn"));
        if (!resp?.data) return;
        overview = resp.data;
        renderOverview();
        if (currentView === "snapshots") void loadDatasetsAndSnapshots();
        if (currentView === "shares") void loadJobs();
    }

    function renderOverview() {
        if (!overview) return;
        const sys = overview.system || {};
        const pools = overview.pools || [];
        const alerts = (overview.alerts || []).filter((a) => !a.dismissed);
        const disks = overview.disks || [];
        const apps = overview.apps || [];
        const services = overview.services || [];
        const shares = overview.shares || [];

        const vb = byId("tn-version-badge");
        if (vb) {
            vb.textContent = sys.version || "TrueNAS";
            vb.className = "diag-pill diag-info";
            vb.hidden = !sys.version;
        }

        const kpi = byId("tn-kpi");
        if (kpi) {
            const healthyPools = pools.filter((p) => p.healthy).length;
            const runningApps = apps.filter((a) => a.state === "RUNNING").length;
            const load = Array.isArray(sys.loadavg) && sys.loadavg.length ? Number(sys.loadavg[0]).toFixed(2) : "—";
            kpi.replaceChildren(
                kpiChip("Pools", `${healthyPools}/${pools.length} healthy`, healthyPools === pools.length ? "ok" : "crit"),
                kpiChip("Disks", disks.length),
                kpiChip("Apps", `${runningApps}/${apps.length} running`, runningApps > 0 ? "ok" : ""),
                kpiChip("RAM", fmtBytes(sys.physmem)),
                kpiChip("Load (1m)", load),
                kpiChip("Uptime", fmtUptime(sys.uptimeSec)),
                kpiChip("Alerts", alerts.length, alerts.length ? "warn" : "ok")
            );
        }

        // Active Alerts banner
        const alertBox = byId("tn-alerts-box");
        if (alertBox) {
            alertBox.hidden = !alerts.length;
            alertBox.replaceChildren();
            if (alerts.length) {
                alertBox.append(element("strong", "", `⚠️ ${alerts.length} Active TrueNAS Alert${alerts.length === 1 ? "" : "s"}`));
                for (const a of alerts.slice(0, 6)) {
                    const row = element("div", "mod-card-head");
                    const left = element("div", "pve-name-cell");
                    left.append(pill(a.level || "WARN", a.level === "CRITICAL" ? "crit" : "warn"), element("span", "mod-card-sub", a.formatted || a.source));
                    row.append(left, mkBtn("Dismiss", "console-clear-btn", async (b) => {
                        const r = await callTn({ kind: "dismiss_alert", id: selectedServerId, uuid: a.uuid, dismiss: true }, b);
                        if (r?.ok) { notify(r.message, "ok"); void loadOverview(); }
                    }));
                    alertBox.append(row);
                }
            }
        }

        // Pools Grid
        const poolsGrid = byId("tn-pools-grid");
        if (poolsGrid) {
            poolsGrid.replaceChildren();
            if (!pools.length) {
                poolsGrid.append(element("div", "mod-card pve-card", "No ZFS pools found."));
            }
            for (const p of pools) {
                const card = element("div", "mod-card pve-card");
                const head = element("div", "mod-card-head");
                head.append(element("strong", "", `💽 ${p.name}`), pill(p.status || "UNKNOWN", p.healthy ? "ok" : "crit"));
                const sub = element("div", "mod-card-sub", `${fmtBytes(p.allocated)} used / ${fmtBytes(p.size)} total (${p.usedPct}% · ${fmtBytes(p.free)} free)`);
                const bar = element("div", "pve-bar-track");
                const fill = element("div", `pve-bar-fill${p.usedPct >= 85 ? " is-crit" : p.usedPct >= 75 ? " is-warn" : ""}`);
                fill.style.width = `${Math.min(100, Math.max(0, Number(p.usedPct) || 0))}%`;
                bar.append(fill);
                const scanInfo = element("div", "mod-card-sub",
                    p.scanState === "SCANNING"
                        ? `Scrub in progress: ${p.scanPct}% (${p.scanErrors} errors)`
                        : `Last scrub: ${p.scanState || "—"} (${p.scanErrors || 0} errors)`
                );
                const acts = element("div", "panel-actions");
                if (p.scanState === "SCANNING") {
                    acts.append(mkBtn("⏹ Stop Scrub", "console-clear-btn btn-danger", async (b) => {
                        const r = await callTn({ kind: "pool_scrub", id: selectedServerId, pool_id: p.id, action: "STOP" }, b);
                        if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void loadOverview(), 1000); }
                    }));
                } else {
                    acts.append(mkBtn("🧹 Start ZFS Scrub", "console-clear-btn btn-accent-action", async (b) => {
                        const r = await callTn({ kind: "pool_scrub", id: selectedServerId, pool_id: p.id, action: "START" }, b);
                        if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void loadOverview(), 1000); }
                    }));
                }
                card.append(head, sub, bar, scanInfo, acts);
                poolsGrid.append(card);
            }
        }

        // Physical Disks table
        const diskRows = byId("tn-disks-rows");
        if (diskRows) {
            diskRows.replaceChildren();
            if (!disks.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No physical disks reported.");
                td.colSpan = 7;
                tr.append(td);
                diskRows.append(tr);
            }
            for (const d of disks) {
                const tr = document.createElement("tr");
                const smartTd = document.createElement("td");
                smartTd.append(pill(d.togglesmart ? "SMART ON" : "OFF", d.togglesmart ? "ok" : "neutral"));
                tr.append(
                    element("td", "mod-mono", d.name),
                    element("td", "", d.model || "—"),
                    element("td", "mod-mono", d.serial || "—"),
                    element("td", "", d.type || "—"),
                    element("td", "mod-mono", fmtBytes(d.size)),
                    element("td", "mod-card-sub", d.pool || "—"),
                    smartTd
                );
                diskRows.append(tr);
            }
        }

        // Apps table
        const appRows = byId("tn-apps-rows");
        if (appRows) {
            appRows.replaceChildren();
            if (!apps.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", overview.appsBackend === "none"
                    ? "No TrueNAS SCALE Apps found (TrueNAS CORE or Apps service not initialized)."
                    : "No apps installed on this TrueNAS server.");
                td.colSpan = 4;
                tr.append(td);
                appRows.append(tr);
            }
            for (const a of apps) {
                const tr = document.createElement("tr");
                const running = a.state === "RUNNING";
                const stTd = document.createElement("td");
                stTd.append(pill(a.state, running ? "ok" : a.state === "DEPLOYING" ? "warn" : "neutral"));
                const verTd = document.createElement("td");
                const verWrap = element("div", "pve-name-cell");
                verWrap.append(element("span", "mod-mono", a.version || "—"));
                if (a.upgradeAvailable) verWrap.append(pill("UPDATE", "warn"));
                verTd.append(verWrap);
                const ctrlTd = document.createElement("td");
                const ctrl = element("div", "pve-actions");
                const runApp = async (cmd, btn) => {
                    const r = await callTn({ kind: "app_control", id: selectedServerId, app_name: a.name, command: cmd }, btn);
                    if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void loadOverview(), 1500); }
                };
                if (!running) {
                    ctrl.append(mkBtn("▶ Start", "console-clear-btn btn-accent-action", (b) => runApp("start", b)));
                } else {
                    ctrl.append(mkBtn("↻ Redeploy", "console-clear-btn", (b) => runApp("redeploy", b)));
                    ctrl.append(mkBtn("⏹ Stop", "console-clear-btn btn-danger", (b) => runApp("stop", b)));
                }
                if (a.upgradeAvailable) {
                    ctrl.append(mkBtn("⬆ Upgrade", "console-clear-btn btn-accent-action", (b) => runApp("upgrade", b)));
                }
                ctrlTd.append(ctrl);
                tr.append(element("td", "", a.name), stTd, verTd, ctrlTd);
                appRows.append(tr);
            }
        }

        // Services table
        const svcRows = byId("tn-services-rows");
        if (svcRows) {
            svcRows.replaceChildren();
            const priority = new Set(["cifs", "smb", "nfs", "ssh", "smartd", "iscsitarget", "ups", "ftp", "s3"]);
            const sorted = [...services].sort((a, b) => (priority.has(b.service) ? 1 : 0) - (priority.has(a.service) ? 1 : 0) || a.service.localeCompare(b.service));
            for (const s of sorted) {
                const tr = document.createElement("tr");
                const running = s.state === "RUNNING";
                const stTd = document.createElement("td");
                stTd.append(pill(s.state, running ? "ok" : "neutral"));
                const ctrlTd = document.createElement("td");
                const ctrl = element("div", "pve-actions");
                const runSvc = async (cmd, btn) => {
                    const r = await callTn({ kind: "service_control", id: selectedServerId, service: s.service, command: cmd }, btn);
                    if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void loadOverview(), 900); }
                };
                if (!running) {
                    ctrl.append(mkBtn("▶ Start", "console-clear-btn btn-accent-action", (b) => runSvc("start", b)));
                } else {
                    ctrl.append(mkBtn("↻ Restart", "console-clear-btn", (b) => runSvc("restart", b)));
                    ctrl.append(mkBtn("⏹ Stop", "console-clear-btn btn-danger", (b) => runSvc("stop", b)));
                }
                ctrlTd.append(ctrl);
                tr.append(element("td", "mod-mono", s.service), stTd, element("td", "mod-card-sub", s.enable ? "Yes" : "No"), ctrlTd);
                svcRows.append(tr);
            }
        }

        // Shares table
        const shareRows = byId("tn-shares-rows");
        if (shareRows) {
            shareRows.replaceChildren();
            if (!shares.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No SMB or NFS shares configured.");
                td.colSpan = 4;
                tr.append(td);
                shareRows.append(tr);
            }
            for (const sh of shares) {
                const tr = document.createElement("tr");
                const kTd = document.createElement("td");
                kTd.append(pill(sh.kind, sh.kind === "SMB" ? "info" : "neutral"));
                const stTd = document.createElement("td");
                stTd.append(pill(sh.enabled ? "ENABLED" : "DISABLED", sh.enabled ? "ok" : "neutral"));
                tr.append(kTd, element("td", "", sh.name), element("td", "mod-mono", sh.path), stTd);
                shareRows.append(tr);
            }
        }
    }

    async function loadDatasetsAndSnapshots() {
        if (!selectedServerId) return;
        const [dsResp, snResp] = await Promise.all([
            callTn({ kind: "list_datasets", id: selectedServerId }),
            callTn({ kind: "list_snapshots", id: selectedServerId, dataset_filter: byId("tn-snap-filter")?.value?.trim() || null })
        ]);
        if (dsResp?.data?.datasets) {
            datasets = dsResp.data.datasets;
            const sel = byId("tn-snap-dataset");
            if (sel) {
                sel.replaceChildren();
                for (const d of datasets) sel.append(new Option(d.name, d.name));
            }
            const tbody = byId("tn-datasets-rows");
            if (tbody) {
                tbody.replaceChildren();
                for (const d of datasets) {
                    const tr = document.createElement("tr");
                    tr.append(
                        element("td", "mod-mono", d.name),
                        element("td", "mod-mono", d.usedStr),
                        element("td", "mod-mono", d.availableStr),
                        element("td", "mod-card-sub", d.compression)
                    );
                    tbody.append(tr);
                }
            }
        }
        if (snResp?.data?.snapshots) {
            snapshots = snResp.data.snapshots;
            renderSnapshots();
        }
    }

    function renderSnapshots() {
        const tbody = byId("tn-snaps-rows");
        if (!tbody) return;
        const q = (byId("tn-snap-filter")?.value || "").trim().toLowerCase();
        const rows = snapshots.filter((s) => !q || s.id.toLowerCase().includes(q));
        tbody.replaceChildren();
        if (!rows.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No ZFS snapshots match.");
            td.colSpan = 4;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const s of rows.slice(0, 100)) {
            const tr = document.createElement("tr");
            const actTd = document.createElement("td");
            const acts = element("div", "pve-actions");
            acts.append(mkBtn("↩ Rollback", "console-clear-btn", async (b) => {
                if (!(await confirmDashboardAction(`Rollback ZFS Snapshot?`, `Rollback dataset '${s.dataset}' to snapshot '${s.name}'? Any newer changes on that dataset will be lost.`, "Rollback"))) return;
                const r = await callTn({ kind: "rollback_snapshot", id: selectedServerId, snapshot_id: s.id, force: false }, b);
                if (r?.ok) { notify(r.message, "ok"); void loadDatasetsAndSnapshots(); }
            }));
            acts.append(mkBtn("🗑", "console-clear-btn btn-danger", async (b) => {
                if (!(await confirmDashboardAction(`Delete Snapshot '${s.name}'?`, `Permanently delete ZFS snapshot '${s.id}'?`, "Delete"))) return;
                const r = await callTn({ kind: "delete_snapshot", id: selectedServerId, snapshot_id: s.id }, b);
                if (r?.ok) { notify(r.message, "ok"); void loadDatasetsAndSnapshots(); }
            }, "Delete snapshot"));
            actTd.append(acts);
            tr.append(
                element("td", "mod-mono", s.id),
                element("td", "mod-mono", s.used),
                element("td", "mod-card-sub", fmtEpoch(s.creation)),
                actTd
            );
            tbody.append(tr);
        }
    }

    async function loadJobs(btn = null) {
        if (!selectedServerId) return;
        const r = await callTn({ kind: "list_jobs", id: selectedServerId }, btn);
        if (!r?.data) return;
        const tbody = byId("tn-jobs-rows");
        if (!tbody) return;
        tbody.replaceChildren();
        const combined = [
            ...(r.data.replications || []).map((t) => ({ ...t, kind: "Replication" })),
            ...(r.data.cloudsyncs || []).map((t) => ({ ...t, kind: "Cloud Sync" }))
        ];
        if (!combined.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No replication or cloud-sync tasks configured.");
            td.colSpan = 4;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const t of combined) {
            const tr = document.createElement("tr");
            const stTd = document.createElement("td");
            stTd.append(pill(t.state || "IDLE", t.state === "FINISHED" || t.state === "SUCCESS" ? "ok" : t.state === "RUNNING" ? "warn" : "neutral"));
            const actTd = document.createElement("td");
            actTd.append(mkBtn("▶ Run Now", "console-clear-btn btn-accent-action", async (b) => {
                const kind = t.kind === "Replication" ? "run_replication" : "run_cloud_sync";
                const res = await callTn({ kind, id: selectedServerId, task_id: t.id }, b);
                if (res?.ok) notify(res.message, "ok");
            }));
            tr.append(element("td", "", t.kind), element("td", "", t.name), stTd, actTd);
            tbody.append(tr);
        }
    }

    // Event bindings
    byId("tn-server-select")?.addEventListener("change", (ev) => {
        selectedServerId = ev.currentTarget.value;
        datasets = [];
        snapshots = [];
        void loadOverview();
    });
    byId("tn-refresh-btn")?.addEventListener("click", () => void loadOverview());
    byId("tn-open-web-btn")?.addEventListener("click", () => {
        if (selectedServerId) void invoke("homelab_action", { action: { kind: "open_web", id: selectedServerId } });
    });
    byId("tn-add-server-toggle")?.addEventListener("click", () => {
        const box = byId("tn-quick-add-box");
        const f = byId("tn-quick-add-form");
        if (f) {
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "443";
        }
        if (box) box.hidden = !box.hidden;
    });
    byId("tn-edit-server-btn")?.addEventListener("click", () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        const box = byId("tn-quick-add-box");
        const f = byId("tn-quick-add-form");
        if (!cur || !box || !f) return;
        if (f.id) f.id.value = cur.id;
        f.name.value = cur.name || "";
        f.host.value = cur.host || "";
        f.port.value = String(cur.port || 443);
        f.token.value = "";
        box.hidden = false;
        f.token.focus();
    });
    byId("tn-remove-server-btn")?.addEventListener("click", async () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        if (!cur) return;
        const ok = typeof confirmDashboardAction === "function"
            ? await confirmDashboardAction(`Remove ${cur.name}?`, "Remove this saved TrueNAS server and its stored API key?", "Remove")
            : confirm(`Remove ${cur.name}?`);
        if (!ok) return;
        try {
            const [list, msg] = await invoke("homelab_action", { action: { kind: "delete_node", id: cur.id } });
            overview = null;
            datasets = [];
            snapshots = [];
            onServerAdded?.(list);
            setServers(list);
            if (selectedServerId) await loadOverview();
            showStatus(msg || `Removed ${cur.name}.`);
            notify(msg || `Removed ${cur.name}.`, "ok");
        } catch (err) {
            showStatus(String(err));
            notify(String(err), "err");
        }
    });
    byId("tn-quick-add-close")?.addEventListener("click", () => {
        const box = byId("tn-quick-add-box");
        if (box) box.hidden = true;
    });
    byId("tn-quick-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const editId = f.id?.value?.trim() || "";
        const btn = f.querySelector('button[type="submit"]');
        if (btn) btn.disabled = true;
        try {
            const [list, msg] = await invoke("homelab_action", {
                action: {
                    kind: "save_node",
                    node: {
                        id: editId,
                        name: f.name.value,
                        host: f.host.value,
                        port: Number(f.port.value) || 443,
                        protocol: "truenas",
                        role: "TrueNAS",
                        token: f.token.value.trim(),
                        online: null, latencyMs: null, lastCheckedMs: null, detail: null, agentTelemetry: null
                    }
                }
            });
            showStatus(msg);
            notify(msg, "ok");
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "443";
            const box = byId("tn-quick-add-box");
            if (box) box.hidden = true;
            if (onServerAdded) onServerAdded(list);
            const targetId = editId || list.filter((n) => (n.protocol || "").toLowerCase() === "truenas").slice(-1)[0]?.id || "";
            setServers(list, targetId);
            await loadOverview();
        } catch (err) {
            showStatus(String(err));
            notify(String(err), "err");
        } finally {
            if (btn) btn.disabled = false;
        }
    });
    byId("tn-subtabs")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-tn-view]");
        if (b) setSubView(b.dataset.tnView);
    });
    byId("tn-snap-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const r = await callTn({
            kind: "create_snapshot",
            id: selectedServerId,
            dataset: f.dataset.value,
            name: f.name.value.trim(),
            recursive: Boolean(f.recursive.checked)
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            f.name.value = "";
            void loadDatasetsAndSnapshots();
        }
    });
    byId("tn-snap-filter")?.addEventListener("input", renderSnapshots);
    byId("tn-jobs-refresh")?.addEventListener("click", (ev) => void loadJobs(ev.currentTarget));
    byId("tn-reboot-btn")?.addEventListener("click", async (ev) => {
        if (!selectedServerId) return;
        if (!(await confirmDashboardAction("Reboot TrueNAS Server?", "This will reboot the TrueNAS host and disconnect all SMB/NFS shares and apps. Continue?", "Reboot NAS"))) return;
        const r = await callTn({ kind: "system_power", id: selectedServerId, command: "reboot" }, ev.currentTarget);
        if (r?.ok) notify(r.message, "warn");
    });
    byId("tn-shutdown-btn")?.addEventListener("click", async (ev) => {
        if (!selectedServerId) return;
        if (!(await confirmDashboardAction("Shutdown TrueNAS Server?", "This will power off the TrueNAS host completely. Continue?", "Shutdown NAS"))) return;
        const r = await callTn({ kind: "system_power", id: selectedServerId, command: "shutdown" }, ev.currentTarget);
        if (r?.ok) notify(r.message, "warn");
    });

    function setServers(allNodes, focusId = "") {
        servers = (allNodes || []).filter((n) => (n.protocol || "").toLowerCase() === "truenas");
        if (focusId && servers.some((s) => s.id === focusId)) selectedServerId = focusId;
        syncServerSelector();
    }

    return {
        setServers,
        async activate(focusId = "") {
            if (focusId) {
                selectedServerId = focusId;
                syncServerSelector();
            }
            if (selectedServerId) await loadOverview();
        }
    };
}
