"use strict";

function createOpnSenseManager(invoke, helpers = {}) {
    const showStatus = helpers.showStatus || ((msg) => show("homelab-status", msg));
    const notify = (msg, tone = "info") => window.showToast?.(msg, tone);
    const onServerAdded = helpers.onServerAdded || null;

    let servers = [];
    let selectedServerId = "";
    let overview = null;
    let currentView = "wol";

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

    async function callOpn(action, btn = null) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("opnsense_action", { action });
            if (resp?.message) showStatus(resp.message);
            return resp;
        } catch (err) {
            const msg = String(err);
            showStatus(msg);
            notify(msg, "crit");
            return null;
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    function setSubView(v) {
        currentView = v;
        for (const [key, paneId] of [
            ["wol", "opn-view-wol"],
            ["wg", "opn-view-wg"],
            ["gateways", "opn-view-gateways"],
            ["leases", "opn-view-leases"],
            ["guide", "opn-view-guide"]
        ]) {
            const el = byId(paneId);
            if (el) el.hidden = key !== v;
        }
        document.querySelectorAll("#opn-subnav [data-opn-view]").forEach((b) => {
            const on = b.dataset.opnView === v;
            b.classList.toggle("active", on);
            b.classList.toggle("is-active", on);
        });
    }

    function syncServerSelect() {
        const sel = byId("opn-server-select");
        if (!sel) return;
        sel.replaceChildren();
        if (!servers.length) {
            const opt = document.createElement("option");
            opt.value = "";
            opt.textContent = "No OPNsense routers";
            sel.append(opt);
            sel.disabled = true;
            selectedServerId = "";
            return;
        }
        sel.disabled = false;
        for (const s of servers) {
            const opt = document.createElement("option");
            opt.value = s.id;
            opt.textContent = `${s.name} (${s.host}:${s.port})`;
            sel.append(opt);
        }
        if (!selectedServerId || !servers.some((s) => s.id === selectedServerId)) {
            selectedServerId = servers[0].id;
        }
        sel.value = selectedServerId;
    }

    function renderOverview(data) {
        overview = data;
        const verBadge = byId("opn-version-badge");
        if (verBadge) {
            verBadge.textContent = data?.version ? `OPNsense ${data.version}` : "OPNsense";
            verBadge.hidden = false;
        }
        const kpi = byId("opn-kpi");
        const gateways = Array.isArray(data?.gateways) ? data.gateways : [];
        const wg = Array.isArray(data?.wireguard) ? data.wireguard : [];
        const wol = Array.isArray(data?.wolHosts) ? data.wolHosts : [];
        const leases = Array.isArray(data?.leases) ? data.leases : [];
        if (kpi) {
            const upGw = gateways.filter((g) => String(g.status || g.status_translated || "").toLowerCase().includes("online") || g.status === "none").length;
            kpi.replaceChildren(
                kpiChip("Version", data?.version || "—"),
                kpiChip("Gateways", gateways.length ? `${upGw}/${gateways.length}` : "0", gateways.length && upGw === gateways.length ? "ok" : ""),
                kpiChip("WireGuard", `${wg.length} peer(s)`, wg.length ? "ok" : ""),
                kpiChip("WoL Hosts", wol.length),
                kpiChip("DHCP Leases", leases.length)
            );
        }

        const wolRows = byId("opn-wol-rows");
        if (wolRows) {
            wolRows.replaceChildren();
            if (!wol.length) {
                const tr = document.createElement("tr");
                const td = document.createElement("td");
                td.colSpan = 4;
                td.className = "mod-card-sub";
                td.textContent = "No saved WoL hosts found on OPNsense (install os-wol in System → Firmware → Plugins, or wake any MAC directly below).";
                tr.append(td);
                wolRows.append(tr);
            } else {
                for (const h of wol) {
                    const mac = h.mac || "";
                    const iface = h.interface || "lan";
                    const desc = h.descr || h.description || "Saved Host";
                    const tr = document.createElement("tr");
                    const tdMac = document.createElement("td");
                    tdMac.className = "mod-mono cw-sensitive";
                    tdMac.dataset.sensitive = "true";
                    tdMac.textContent = mac;
                    const tdActs = document.createElement("td");
                    tdActs.append(mkBtn("⚡ Wake PC", "console-clear-btn btn-accent-action", async (b) => {
                        const r = await callOpn({ kind: "wake_host", id: selectedServerId, mac, interface: iface }, b);
                        if (r?.ok) notify(r.message, "ok");
                    }));
                    tr.append(
                        element("td", "", desc),
                        tdMac,
                        element("td", "", iface),
                        tdActs
                    );
                    wolRows.append(tr);
                }
            }
        }

        const wgRows = byId("opn-wg-rows");
        if (wgRows) {
            wgRows.replaceChildren();
            if (!wg.length) {
                const tr = document.createElement("tr");
                const td = document.createElement("td");
                td.colSpan = 5;
                td.className = "mod-card-sub";
                td.textContent = "No active WireGuard instances or peers reported (see the 📖 Setup Guide tab to enable WireGuard on OPNsense).";
                tr.append(td);
                wgRows.append(tr);
            } else {
                for (const p of wg) {
                    const tr = document.createElement("tr");
                    const ep = document.createElement("td");
                    ep.className = "mod-mono cw-sensitive";
                    ep.dataset.sensitive = "true";
                    ep.textContent = p.endpoint || p["allowed-ips"] || "—";
                    tr.append(
                        element("td", "", p.name || p.if || "wg0"),
                        element("td", "", p.type || "peer"),
                        ep,
                        element("td", "", p["latest-handshake"] ? String(p["latest-handshake"]) : (p.status || "—")),
                        element("td", "", p["transfer-rx"] || p["transfer-tx"] ? `${p["transfer-rx"] || "0"} / ${p["transfer-tx"] || "0"}` : "—")
                    );
                    wgRows.append(tr);
                }
            }
        }

        const gwRows = byId("opn-gw-rows");
        if (gwRows) {
            gwRows.replaceChildren();
            for (const g of gateways) {
                const st = String(g.status_translated || g.status || "Unknown");
                const isOk = st.toLowerCase().includes("online") || st.toLowerCase() === "none";
                const tr = document.createElement("tr");
                const tdIp = document.createElement("td");
                tdIp.className = "mod-mono cw-sensitive";
                tdIp.dataset.sensitive = "true";
                tdIp.textContent = g.address || g.monitor || "—";
                const tdSt = document.createElement("td");
                tdSt.append(pill(st, isOk ? "ok" : "warn"));
                tr.append(
                    element("td", "", g.name || "Gateway"),
                    tdIp,
                    element("td", "", g.delay || "—"),
                    element("td", "", g.loss || "0.0 %"),
                    tdSt
                );
                gwRows.append(tr);
            }
        }

        const svcRows = byId("opn-svc-rows");
        const services = Array.isArray(data?.services) ? data.services : [];
        if (svcRows) {
            svcRows.replaceChildren();
            if (!services.length) {
                const tr = document.createElement("tr");
                const td = document.createElement("td");
                td.colSpan = 4;
                td.className = "mod-card-sub";
                td.textContent = data?.servicesError
                    ? `Could not load OPNsense services: ${data.servicesError}`
                    : "No services returned by OPNsense (check that your API user has 'Status: Services' / 'System: Services' privileges).";
                tr.append(td);
                svcRows.append(tr);
            } else {
                for (const s of services) {
                    const svcId = s.id || s.name || "";
                    const displayName = s.name || s.id || "—";
                    const running = s.running === 1 || s.running === true || String(s.status || "").toLowerCase() === "running";
                    const tr = document.createElement("tr");
                    const tdSt = document.createElement("td");
                    tdSt.append(pill(running ? "RUNNING" : "STOPPED", running ? "ok" : "crit"));
                    const tdActs = document.createElement("td");
                    tdActs.className = "panel-actions";
                    tdActs.append(
                        mkBtn("↻ Restart", "console-clear-btn", async (b) => {
                            const r = await callOpn({ kind: "service_control", id: selectedServerId, service: svcId, command: "restart" }, b);
                            if (r?.ok) { notify(r.message, "ok"); await loadOverview(); }
                        }),
                        mkBtn(running ? "⏹ Stop" : "▶ Start", running ? "console-clear-btn btn-danger" : "console-clear-btn btn-accent-action", async (b) => {
                            const r = await callOpn({ kind: "service_control", id: selectedServerId, service: svcId, command: running ? "stop" : "start" }, b);
                            if (r?.ok) { notify(r.message, "ok"); await loadOverview(); }
                        })
                    );
                    tr.append(element("td", "", displayName), element("td", "", s.description || "—"), tdSt, tdActs);
                    svcRows.append(tr);
                }
            }
        }

        const leaseRows = byId("opn-lease-rows");
        if (leaseRows) {
            leaseRows.replaceChildren();
            if (!leases.length) {
                const tr = document.createElement("tr");
                const td = document.createElement("td");
                td.colSpan = 5;
                td.className = "mod-card-sub";
                td.textContent = data?.leasesError
                    ? `Could not load DHCP leases: ${data.leasesError}`
                    : "No active DHCP leases reported (checked Dnsmasq, Kea, and ISC DHCPv4).";
                tr.append(td);
                leaseRows.append(tr);
            }
            const q = (byId("opn-lease-search")?.value || "").trim().toLowerCase();
            for (const l of leases) {
                const ip = l.address || l.ip || "";
                const mac = l.mac || l.hwaddr || "";
                const host = l.hostname || l.descr || "—";
                if (q && !`${ip} ${mac} ${host}`.toLowerCase().includes(q)) continue;
                const tr = document.createElement("tr");
                const tdIp = document.createElement("td");
                tdIp.className = "mod-mono cw-sensitive";
                tdIp.dataset.sensitive = "true";
                tdIp.textContent = ip;
                const tdMac = document.createElement("td");
                tdMac.className = "mod-mono cw-sensitive";
                tdMac.dataset.sensitive = "true";
                tdMac.textContent = mac;
                const tdWake = document.createElement("td");
                if (mac) {
                    tdWake.append(mkBtn("⚡ Wake", "console-clear-btn", async (b) => {
                        const r = await callOpn({ kind: "wake_host", id: selectedServerId, mac, interface: "lan" }, b);
                        if (r?.ok) notify(r.message, "ok");
                    }));
                }
                tr.append(element("td", "", host), tdIp, tdMac, element("td", "", l.state || l.status || "active"), tdWake);
                leaseRows.append(tr);
            }
        }
    }

    async function loadOverview(btn = null) {
        if (!selectedServerId) return;
        const resp = await callOpn({ kind: "overview", id: selectedServerId }, btn);
        if (resp?.ok) renderOverview(resp.data);
    }

    function syncVisibility() {
        const has = servers.length > 0;
        const empty = byId("opn-empty-state");
        const body = byId("opn-workspace-body");
        const editBtn = byId("opn-edit-server-btn");
        const remBtn = byId("opn-remove-server-btn");
        if (empty) empty.hidden = has;
        if (body) body.hidden = !has;
        if (editBtn) editBtn.hidden = !has;
        if (remBtn) remBtn.hidden = !has;
    }

    byId("opn-server-select")?.addEventListener("change", (ev) => {
        selectedServerId = ev.currentTarget.value;
        void loadOverview();
    });
    byId("opn-refresh-btn")?.addEventListener("click", (ev) => void loadOverview(ev.currentTarget));
    byId("opn-open-web-btn")?.addEventListener("click", async () => {
        if (!selectedServerId) return;
        try {
            await invoke("homelab_action", { action: { kind: "open_web", id: selectedServerId } });
        } catch (err) {
            notify(String(err), "crit");
        }
    });
    byId("opn-add-server-toggle")?.addEventListener("click", () => {
        const box = byId("opn-quick-add-box");
        const f = byId("opn-quick-add-form");
        if (f) {
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "443";
        }
        if (box) box.hidden = !box.hidden;
    });
    byId("opn-edit-server-btn")?.addEventListener("click", () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        const box = byId("opn-quick-add-box");
        const f = byId("opn-quick-add-form");
        if (!cur || !box || !f) return;
        if (f.id) f.id.value = cur.id;
        f.name.value = cur.name || "";
        f.host.value = cur.host || "";
        f.port.value = String(cur.port || 443);
        f.apiKey.value = "";
        f.apiSecret.value = "";
        box.hidden = false;
        f.apiKey.focus();
    });
    byId("opn-remove-server-btn")?.addEventListener("click", async () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        if (!cur) return;
        const ok = typeof confirmDashboardAction === "function"
            ? await confirmDashboardAction(`Remove ${cur.name}?`, "Remove this saved OPNsense router and its stored API credentials?", "Remove")
            : confirm(`Remove ${cur.name}?`);
        if (!ok) return;
        try {
            const [list, msg] = await invoke("homelab_action", { action: { kind: "delete_node", id: cur.id } });
            overview = null;
            onServerAdded?.(list);
            setServers(list);
            if (selectedServerId) await loadOverview();
            showStatus(msg || `Removed ${cur.name}.`);
            notify(msg || `Removed ${cur.name}.`, "ok");
        } catch (err) {
            showStatus(String(err));
            notify(String(err), "crit");
        }
    });
    byId("opn-quick-add-close")?.addEventListener("click", () => {
        const box = byId("opn-quick-add-box");
        if (box) box.hidden = true;
    });
    byId("opn-quick-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const editId = f.id?.value?.trim() || "";
        const apiKey = f.apiKey.value.trim();
        const apiSecret = f.apiSecret.value.trim();
        if (!apiKey || !apiSecret) {
            notify("Enter both OPNsense API Key and API Secret.", "warn");
            return;
        }
        const node = {
            id: editId,
            name: f.name.value.trim() || "OPNsense",
            host: f.host.value.trim(),
            port: Number(f.port.value) || 443,
            protocol: "opnsense",
            role: "Router / Firewall",
            token: `${apiKey}:${apiSecret}`,
            hasToken: true
        };
        try {
            const [list, msg] = await invoke("homelab_action", { action: { kind: "save_node", node } });
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "443";
            const box = byId("opn-quick-add-box");
            if (box) box.hidden = true;
            onServerAdded?.(list);
            setServers(list);
            if (servers.length) {
                selectedServerId = editId && servers.some((s) => s.id === editId)
                    ? editId
                    : servers[servers.length - 1].id;
                syncServerSelect();
                await loadOverview();
            }
            if (msg) notify(msg, "ok");
        } catch (err) {
            notify(String(err), "crit");
        }
    });
    byId("opn-subnav")?.addEventListener("click", (ev) => {
        const btn = ev.target.closest("[data-opn-view]");
        if (btn) setSubView(btn.dataset.opnView);
    });
    byId("opn-wol-custom-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!selectedServerId) return;
        const f = ev.currentTarget;
        const btn = f.querySelector('button[type="submit"]');
        const r = await callOpn({
            kind: "wake_host",
            id: selectedServerId,
            mac: f.mac.value.trim(),
            interface: f.iface.value.trim() || "lan"
        }, btn);
        if (r?.ok) notify(r.message, "ok");
    });
    byId("opn-lease-search")?.addEventListener("input", () => {
        if (overview) renderOverview(overview);
    });

    function setServers(nodes) {
        servers = (Array.isArray(nodes) ? nodes : []).filter((n) => n.protocol === "opnsense");
        syncServerSelect();
        syncVisibility();
    }

    async function activate(focusId = "") {
        syncVisibility();
        if (focusId && servers.some((s) => s.id === focusId)) {
            selectedServerId = focusId;
            syncServerSelect();
        }
        if (selectedServerId && !overview) {
            await loadOverview();
        }
    }

    setSubView("wol");
    return { setServers, activate, deactivate: () => {} };
}
