"use strict";

function createHomeAssistantManager(invoke, helpers = {}) {
    const showStatus = helpers.showStatus || ((msg) => show("homelab-status", msg));
    const notify = (msg, tone = "info") => window.showToast?.(msg, tone);
    const onServerAdded = helpers.onServerAdded || null;

    const PIN_KEY = "cw.ha.pinned.v1";
    let servers = [];
    let selectedServerId = "";
    let overview = null;
    let rules = [];
    let currentView = "controls";
    let domainFilter = "all";
    let sensorClassFilter = "all";
    let autoTimer = null;

    const loadPins = () => {
        try { const a = JSON.parse(localStorage.getItem(PIN_KEY) || "[]"); return new Set(Array.isArray(a) ? a : []); }
        catch { return new Set(); }
    };
    const pinnedIds = loadPins();
    const savePins = () => {
        try { localStorage.setItem(PIN_KEY, JSON.stringify([...pinnedIds])); } catch { /* ignore */ }
    };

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
    const domainIcon = (d) => ({
        light: "💡", switch: "🔌", input_boolean: "🔘", scene: "✨", script: "📜",
        automation: "⚡", climate: "🌡️", fan: "🌀", cover: "🪟", media_player: "🎵",
        lock: "🔒", button: "⏺️", sensor: "📊", binary_sensor: "📡"
    }[d] || "🏠");

    async function callHa(action, btn = null) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("home_assistant_action", { action });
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
        const ms = Number(byId("ha-auto-refresh")?.value || "0");
        const pane = byId("homelab-pane-ha");
        const panel = byId("viewHomelabPanel");
        if (ms > 0 && selectedServerId && pane && !pane.hidden && panel && !panel.hidden) {
            autoTimer = setInterval(() => {
                const p = byId("homelab-pane-ha");
                const hp = byId("viewHomelabPanel");
                if (!p || p.hidden || !hp || hp.hidden) {
                    stopAutoRefresh();
                    return;
                }
                void loadOverview(true);
            }, ms);
        }
    }

    function setSubView(view) {
        currentView = view;
        for (const name of ["controls", "scenes", "sensors", "rules"]) {
            const el = byId(`ha-view-${name}`);
            if (el) el.hidden = name !== view;
        }
        for (const b of document.querySelectorAll("#ha-subtabs [data-ha-view]")) {
            b.classList.toggle("active", b.dataset.haView === view);
        }
        if (view === "rules") void loadRules();
    }

    function syncServerSelector() {
        const sel = byId("ha-server-select");
        const empty = byId("ha-empty-state");
        const body = byId("ha-workspace-body");
        const editBtn = byId("ha-edit-server-btn");
        const remBtn = byId("ha-remove-server-btn");
        if (!sel) return;
        const prev = selectedServerId;
        sel.replaceChildren();
        if (!servers.length) {
            sel.append(new Option("(No Home Assistant instances)", ""));
            selectedServerId = "";
            if (empty) empty.hidden = false;
            if (body) body.hidden = true;
            if (editBtn) editBtn.hidden = true;
            if (remBtn) remBtn.hidden = true;
            const vb = byId("ha-version-badge");
            if (vb) vb.hidden = true;
            return;
        }
        for (const s of servers) {
            sel.append(new Option(`${s.name} (${s.host}:${s.port || 8123})`, s.id));
        }
        selectedServerId = servers.some((s) => s.id === prev) ? prev : servers[0].id;
        sel.value = selectedServerId;
        if (empty) empty.hidden = true;
        if (body) body.hidden = false;
        if (editBtn) editBtn.hidden = false;
        if (remBtn) remBtn.hidden = false;
    }

    async function loadOverview(silent = false) {
        if (!selectedServerId) return;
        if (!silent) showStatus("Fetching Home Assistant entities & live states…");
        const resp = await callHa({ kind: "overview", id: selectedServerId }, silent ? null : byId("ha-refresh-btn"));
        if (!resp?.data) return;
        overview = resp.data;
        renderOverview();
    }

    async function loadRules() {
        const r = await callHa({ kind: "list_rules" });
        if (r?.data?.rules) {
            rules = r.data.rules;
            renderRules();
        }
    }

    function renderEntityCard(e) {
        const isOn = e.state === "on" || e.state === "playing" || e.state === "heat" || e.state === "cool" || e.state === "heat_cool" || e.state === "open";
        const isPinned = pinnedIds.has(e.entityId);
        const card = element("div", `mod-card pve-card ha-entity-card${isOn ? " is-on" : ""}`);
        const head = element("div", "mod-card-head");
        const titleWrap = element("div", "pve-name-cell");
        titleWrap.append(element("strong", "", `${domainIcon(e.domain)} ${e.name}`));
        const rightWrap = element("div", "panel-actions");
        const stateLabel = e.unit ? `${e.state} ${e.unit}` : e.state;
        rightWrap.append(
            pill(stateLabel, isOn ? "ok" : (e.state === "unavailable" || e.state === "off") ? "crit" : "neutral"),
            mkBtn(isPinned ? "★" : "☆", "console-clear-btn ha-pin-btn", () => {
                if (pinnedIds.has(e.entityId)) pinnedIds.delete(e.entityId);
                else pinnedIds.add(e.entityId);
                savePins();
                renderOverview();
            }, isPinned ? "Unpin from Quick Controls" : "Pin to Quick Controls")
        );
        head.append(titleWrap, rightWrap);
        card.append(head, element("div", "mod-card-sub mod-mono", e.entityId));

        if (e.domain === "light") {
            const row = element("div", "panel-actions ha-ctrl-row");
            row.append(mkBtn(isOn ? "Turn OFF" : "Turn ON", isOn ? "console-clear-btn" : "console-clear-btn btn-accent-action", async (b) => {
                const r = await callHa({ kind: "toggle_entity", id: selectedServerId, entity_id: e.entityId }, b);
                if (r?.ok) setTimeout(() => void loadOverview(true), 450);
            }));
            const slider = document.createElement("input");
            slider.type = "range";
            slider.min = "5";
            slider.max = "100";
            slider.value = String(e.brightnessPct ?? (isOn ? 100 : 50));
            slider.className = "ha-slider";
            slider.title = "Brightness %";
            const pctLbl = element("span", "mod-mono mod-card-sub", `${slider.value}%`);
            slider.addEventListener("input", () => { pctLbl.textContent = `${slider.value}%`; });
            slider.addEventListener("change", async () => {
                const r = await callHa({ kind: "set_light", id: selectedServerId, entity_id: e.entityId, brightness_pct: Number(slider.value), rgb_color: null, color_temp_kelvin: null });
                if (r?.ok) setTimeout(() => void loadOverview(true), 450);
            });
            row.append(slider, pctLbl);
            card.append(row);
        } else if (e.domain === "fan") {
            const row = element("div", "panel-actions ha-ctrl-row");
            row.append(mkBtn(isOn ? "Turn OFF" : "Turn ON", isOn ? "console-clear-btn" : "console-clear-btn btn-accent-action", async (b) => {
                const r = await callHa({ kind: "toggle_entity", id: selectedServerId, entity_id: e.entityId }, b);
                if (r?.ok) setTimeout(() => void loadOverview(true), 450);
            }));
            const slider = document.createElement("input");
            slider.type = "range";
            slider.min = "0";
            slider.max = "100";
            slider.step = "10";
            slider.value = String(e.percentage ?? (isOn ? 50 : 0));
            slider.className = "ha-slider";
            const pctLbl = element("span", "mod-mono mod-card-sub", `${slider.value}%`);
            slider.addEventListener("input", () => { pctLbl.textContent = `${slider.value}%`; });
            slider.addEventListener("change", async () => {
                const r = await callHa({ kind: "set_fan_speed", id: selectedServerId, entity_id: e.entityId, percentage: Number(slider.value) });
                if (r?.ok) setTimeout(() => void loadOverview(true), 450);
            });
            row.append(slider, pctLbl);
            card.append(row);
        } else if (e.domain === "climate") {
            const unit = overview?.config?.tempUnit || "°C";
            const meta = element("div", "mod-card-sub",
                `Current: ${e.currentTemp ?? "—"} ${unit} · Target: ${e.targetTemp ?? "—"} ${unit}${e.hvacAction ? " · " + e.hvacAction : ""}`
            );
            const row = element("div", "panel-actions ha-ctrl-row");
            const curTarget = Number(e.targetTemp ?? e.currentTemp ?? 70);
            row.append(
                mkBtn("−1°", "console-clear-btn", async (b) => {
                    const r = await callHa({ kind: "set_climate", id: selectedServerId, entity_id: e.entityId, temperature: curTarget - 1, hvac_mode: null }, b);
                    if (r?.ok) setTimeout(() => void loadOverview(true), 500);
                }),
                mkBtn("+1°", "console-clear-btn", async (b) => {
                    const r = await callHa({ kind: "set_climate", id: selectedServerId, entity_id: e.entityId, temperature: curTarget + 1, hvac_mode: null }, b);
                    if (r?.ok) setTimeout(() => void loadOverview(true), 500);
                })
            );
            if (Array.isArray(e.hvacModes) && e.hvacModes.length) {
                const sel = document.createElement("select");
                sel.className = "tab-sort-select";
                for (const m of e.hvacModes) sel.append(new Option(m, m));
                sel.value = e.state;
                sel.addEventListener("change", async () => {
                    const r = await callHa({ kind: "set_climate", id: selectedServerId, entity_id: e.entityId, temperature: null, hvac_mode: sel.value });
                    if (r?.ok) setTimeout(() => void loadOverview(true), 500);
                });
                row.append(sel);
            }
            card.append(meta, row);
        } else if (["scene", "script", "automation", "button"].includes(e.domain)) {
            const row = element("div", "panel-actions");
            row.append(mkBtn("▶ Activate / Trigger", "console-clear-btn btn-accent-action", async (b) => {
                const r = await callHa({ kind: "trigger_entity", id: selectedServerId, entity_id: e.entityId }, b);
                if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void loadOverview(true), 500); }
            }));
            if (e.domain === "automation") {
                row.append(mkBtn(isOn ? "Disable" : "Enable", "console-clear-btn", async (b) => {
                    const r = await callHa({ kind: "toggle_entity", id: selectedServerId, entity_id: e.entityId }, b);
                    if (r?.ok) setTimeout(() => void loadOverview(true), 500);
                }));
            }
            card.append(row);
        } else if (["switch", "input_boolean", "media_player", "cover", "lock"].includes(e.domain)) {
            const row = element("div", "panel-actions");
            row.append(mkBtn(isOn ? "Turn OFF" : "Turn ON", isOn ? "console-clear-btn" : "console-clear-btn btn-accent-action", async (b) => {
                const r = await callHa({ kind: "toggle_entity", id: selectedServerId, entity_id: e.entityId }, b);
                if (r?.ok) setTimeout(() => void loadOverview(true), 450);
            }));
            card.append(row);
        }
        return card;
    }

    function renderOverview() {
        if (!overview) return;
        const cfg = overview.config || {};
        const sum = overview.summary || {};
        const entities = overview.entities || [];

        const vb = byId("ha-version-badge");
        if (vb) {
            vb.textContent = `${cfg.locationName || "Home Assistant"}${cfg.version ? " · v" + cfg.version : ""}`;
            vb.className = "diag-pill diag-info";
            vb.hidden = false;
        }

        const kpi = byId("ha-kpi");
        if (kpi) {
            const chips = [
                kpiChip("Entities", sum.totalEntities ?? entities.length),
                kpiChip("Lights ON", sum.activeLights ?? 0, (sum.activeLights ?? 0) > 0 ? "ok" : ""),
                kpiChip("Switches ON", sum.activeSwitches ?? 0, (sum.activeSwitches ?? 0) > 0 ? "ok" : ""),
                kpiChip("Pinned", pinnedIds.size)
            ];
            if ((sum.powerSensors ?? 0) > 0) {
                chips.push(kpiChip("Measured Power", `${sum.totalPowerW ?? 0} W`, "info"));
            }
            kpi.replaceChildren(...chips);
        }

        // Pinned Quick Controls
        const pinnedSec = byId("ha-pinned-section");
        const pinnedGrid = byId("ha-pinned-grid");
        if (pinnedSec && pinnedGrid) {
            const pinnedEnts = entities.filter((e) => pinnedIds.has(e.entityId));
            pinnedSec.hidden = pinnedEnts.length === 0;
            pinnedGrid.replaceChildren(...pinnedEnts.map(renderEntityCard));
        }

        // Controllable Entities Grid
        const ctrlDomains = new Set(["light", "switch", "input_boolean", "climate", "fan", "media_player", "cover", "lock"]);
        const q = (byId("ha-entity-search")?.value || "").trim().toLowerCase();
        const ctrlList = entities.filter((e) => {
            if (!ctrlDomains.has(e.domain)) return false;
            if (domainFilter !== "all" && e.domain !== domainFilter) return false;
            return !q || e.name.toLowerCase().includes(q) || e.entityId.toLowerCase().includes(q);
        });
        const ctrlGrid = byId("ha-controls-grid");
        if (ctrlGrid) {
            ctrlGrid.replaceChildren();
            if (!ctrlList.length) {
                ctrlGrid.append(element("div", "mod-card pve-card", "No matching smart home controls found."));
            } else {
                for (const e of ctrlList.slice(0, 80)) ctrlGrid.append(renderEntityCard(e));
            }
        }

        // Scenes, Scripts & Automations
        const sceneGrid = byId("ha-scenes-grid");
        if (sceneGrid) {
            const sceneList = entities.filter((e) => ["scene", "script", "automation", "button"].includes(e.domain));
            sceneGrid.replaceChildren();
            if (!sceneList.length) {
                sceneGrid.append(element("div", "mod-card pve-card", "No scenes, scripts, or automations found in Home Assistant."));
            } else {
                for (const e of sceneList.slice(0, 80)) sceneGrid.append(renderEntityCard(e));
            }
        }

        // Sensors Table
        const sensBody = byId("ha-sensors-rows");
        if (sensBody) {
            const sq = (byId("ha-sensor-search")?.value || "").trim().toLowerCase();
            const sensList = entities.filter((e) => {
                if (e.domain !== "sensor" && e.domain !== "binary_sensor") return false;
                if (sensorClassFilter === "power" && !["power", "energy", "current", "voltage"].includes(e.deviceClass) && e.unit !== "W" && e.unit !== "kWh") return false;
                if (sensorClassFilter === "temperature" && !["temperature", "humidity"].includes(e.deviceClass)) return false;
                if (sensorClassFilter === "battery" && e.deviceClass !== "battery") return false;
                return !sq || e.name.toLowerCase().includes(sq) || e.entityId.toLowerCase().includes(sq) || String(e.deviceClass).toLowerCase().includes(sq);
            });
            sensBody.replaceChildren();
            if (!sensList.length) {
                const tr = document.createElement("tr");
                const td = element("td", "mod-card-sub", "No sensors match this filter.");
                td.colSpan = 5;
                tr.append(td);
                sensBody.append(tr);
            } else {
                for (const s of sensList.slice(0, 120)) {
                    const tr = document.createElement("tr");
                    const valTd = document.createElement("td");
                    valTd.append(pill(s.unit ? `${s.state} ${s.unit}` : s.state, s.deviceClass === "power" ? "info" : "neutral"));
                    const pinTd = document.createElement("td");
                    const isPinned = pinnedIds.has(s.entityId);
                    pinTd.append(mkBtn(isPinned ? "★ Pinned" : "☆ Pin", "console-clear-btn", () => {
                        if (pinnedIds.has(s.entityId)) pinnedIds.delete(s.entityId);
                        else pinnedIds.add(s.entityId);
                        savePins();
                        renderOverview();
                    }));
                    tr.append(
                        element("td", "", s.name),
                        element("td", "mod-mono mod-card-sub", s.entityId),
                        valTd,
                        element("td", "mod-card-sub", s.deviceClass || s.domain),
                        pinTd
                    );
                    sensBody.append(tr);
                }
            }
        }

        // Populate Profile Rule entity selector
        const ruleSel = byId("ha-rule-entity");
        if (ruleSel) {
            const prev = ruleSel.value;
            ruleSel.replaceChildren();
            const actionable = entities.filter((e) => ["scene", "script", "light", "switch", "input_boolean", "fan", "automation", "button"].includes(e.domain));
            for (const e of actionable) {
                ruleSel.append(new Option(`${domainIcon(e.domain)} ${e.name} (${e.entityId})`, e.entityId));
            }
            if (prev && actionable.some((e) => e.entityId === prev)) ruleSel.value = prev;
        }
    }

    function renderRules() {
        const tbody = byId("ha-rules-rows");
        if (!tbody) return;
        tbody.replaceChildren();
        if (!rules.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No CoreWatch Profile → Home Assistant automation rules configured yet.");
            td.colSpan = 5;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const r of rules) {
            const tr = document.createElement("tr");
            const profTd = document.createElement("td");
            profTd.append(pill(r.profileId, "info"));
            const ctrlTd = document.createElement("td");
            const ctrl = element("div", "pve-actions");
            ctrl.append(mkBtn("▶ Test", "console-clear-btn btn-accent-action", async (b) => {
                const res = await callHa({ kind: "test_rule", rule_id: r.id }, b);
                if (res?.ok) notify(res.message, "ok");
            }));
            ctrl.append(mkBtn("🗑 Delete", "console-clear-btn btn-danger", async (b) => {
                const res = await callHa({ kind: "delete_rule", rule_id: r.id }, b);
                if (res?.data?.rules) { rules = res.data.rules; renderRules(); notify("Deleted automation rule", "ok"); }
            }));
            ctrlTd.append(ctrl);
            tr.append(
                profTd,
                element("td", "mod-mono", r.entityId),
                element("td", "mod-card-sub", r.action),
                element("td", "", r.label || "—"),
                ctrlTd
            );
            tbody.append(tr);
        }
    }

    // Event bindings
    byId("ha-server-select")?.addEventListener("change", (ev) => {
        selectedServerId = ev.currentTarget.value;
        void loadOverview(false);
        syncAutoRefresh();
    });
    byId("ha-refresh-btn")?.addEventListener("click", () => void loadOverview(false));
    byId("ha-auto-refresh")?.addEventListener("change", syncAutoRefresh);
    byId("ha-open-web-btn")?.addEventListener("click", () => {
        if (selectedServerId) void invoke("homelab_action", { action: { kind: "open_web", id: selectedServerId } });
    });
    byId("ha-add-server-toggle")?.addEventListener("click", () => {
        const box = byId("ha-quick-add-box");
        const f = byId("ha-quick-add-form");
        if (f) {
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "8123";
        }
        if (box) box.hidden = !box.hidden;
    });
    byId("ha-edit-server-btn")?.addEventListener("click", () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        const box = byId("ha-quick-add-box");
        const f = byId("ha-quick-add-form");
        if (!cur || !box || !f) return;
        if (f.id) f.id.value = cur.id;
        f.name.value = cur.name || "";
        f.host.value = cur.host || "";
        f.port.value = String(cur.port || 8123);
        f.token.value = "";
        box.hidden = false;
        f.token.focus();
    });
    byId("ha-remove-server-btn")?.addEventListener("click", async () => {
        const cur = servers.find((s) => s.id === selectedServerId);
        if (!cur) return;
        const ok = typeof confirmDashboardAction === "function"
            ? await confirmDashboardAction(`Remove ${cur.name}?`, "Remove this saved Home Assistant instance and its stored access token?", "Remove")
            : confirm(`Remove ${cur.name}?`);
        if (!ok) return;
        try {
            const [list, msg] = await invoke("homelab_action", { action: { kind: "delete_node", id: cur.id } });
            overview = null;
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
    byId("ha-quick-add-close")?.addEventListener("click", () => {
        const box = byId("ha-quick-add-box");
        if (box) box.hidden = true;
    });
    byId("ha-quick-add-form")?.addEventListener("submit", async (ev) => {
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
                        port: Number(f.port.value) || 8123,
                        protocol: "homeassistant",
                        role: "Home Assistant",
                        token: f.token.value.trim(),
                        online: null, latencyMs: null, lastCheckedMs: null, detail: null, agentTelemetry: null
                    }
                }
            });
            showStatus(msg);
            notify(msg, "ok");
            f.reset();
            if (f.id) f.id.value = "";
            f.port.value = "8123";
            const box = byId("ha-quick-add-box");
            if (box) box.hidden = true;
            if (onServerAdded) onServerAdded(list);
            const targetId = editId || list.filter((n) => (n.protocol || "").toLowerCase() === "homeassistant").slice(-1)[0]?.id || "";
            setServers(list, targetId);
            await loadOverview(false);
        } catch (err) {
            showStatus(String(err));
            notify(String(err), "err");
        } finally {
            if (btn) btn.disabled = false;
        }
    });

    byId("ha-subtabs")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-ha-view]");
        if (b) setSubView(b.dataset.haView);
    });
    byId("ha-entity-search")?.addEventListener("input", renderOverview);
    byId("ha-sensor-search")?.addEventListener("input", renderOverview);
    byId("ha-domain-filter")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-ha-dom]");
        if (!b) return;
        domainFilter = b.dataset.haDom;
        for (const el of document.querySelectorAll("#ha-domain-filter [data-ha-dom]")) el.classList.toggle("active", el === b);
        renderOverview();
    });
    byId("ha-sensor-class")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-ha-scls]");
        if (!b) return;
        sensorClassFilter = b.dataset.haScls;
        for (const el of document.querySelectorAll("#ha-sensor-class [data-ha-scls]")) el.classList.toggle("active", el === b);
        renderOverview();
    });
    byId("ha-rule-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!selectedServerId) return;
        const f = ev.currentTarget;
        const eid = f.entityId.value;
        if (!eid) { notify("Select a Home Assistant entity first.", "warn"); return; }
        const r = await callHa({
            kind: "save_rule",
            rule: {
                id: "",
                enabled: true,
                profileId: f.profileId.value,
                serverId: selectedServerId,
                entityId: eid,
                action: f.action.value,
                label: f.label.value.trim()
            }
        }, f.querySelector('button[type="submit"]'));
        if (r?.data?.rules) {
            rules = r.data.rules;
            renderRules();
            f.label.value = "";
            notify("Saved Home Assistant profile automation rule", "ok");
        }
    });

    function setServers(allNodes, focusId = "") {
        servers = (allNodes || []).filter((n) => (n.protocol || "").toLowerCase() === "homeassistant");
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
            if (selectedServerId) {
                await loadOverview(false);
                syncAutoRefresh();
            }
            void loadRules();
        },
        deactivate() {
            stopAutoRefresh();
        }
    };
}
