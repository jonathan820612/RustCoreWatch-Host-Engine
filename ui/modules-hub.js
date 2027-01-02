"use strict";

function createModulesHub(invoke, helpers) {
    const fmtTime = (ms) => ms ? new Date(ms).toLocaleString() : "—";
    const fmtKb = (kb) => !kb ? "—" : kb >= 1024 * 1024 ? (kb / (1024 * 1024)).toFixed(2) + " GB"
        : kb >= 1024 ? (kb / 1024).toFixed(1) + " MB" : kb + " KB";
    const fmtBytes = (b) => !b ? "0 B" : b >= 1024 ** 3 ? (b / 1024 ** 3).toFixed(2) + " GB"
        : b >= 1024 ** 2 ? (b / 1024 ** 2).toFixed(1) + " MB"
        : b >= 1024 ? (b / 1024).toFixed(0) + " KB" : b + " B";
    const pill = (text, tone = "neutral") => element("span", `diag-pill diag-${tone}`, text);
    const kpiChip = (label, val, tone = "") => {
        const chip = element("span", "mod-kpi-chip" + (tone ? ` tone-${tone}` : ""));
        chip.append(document.createTextNode(label + ": "), element("strong", "", String(val)));
        return chip;
    };
    const numOr = (value, fallback) => {
        if (value === "" || value == null) return fallback;
        const parsed = Number(value);
        return Number.isFinite(parsed) ? parsed : fallback;
    };
    const toast = (msg, tone = "info") => window.showToast?.(msg, tone);

    const busyKeys = new Set();
    async function withBusy(key, btn, fn) {
        if (busyKeys.has(key)) return false;
        busyKeys.add(key);
        if (btn) btn.disabled = true;
        try {
            return await fn();
        } finally {
            busyKeys.delete(key);
            if (btn && btn.isConnected) btn.disabled = false;
        }
    }

    function wireSortHeaders(tableId, state, onSort) {
        const table = byId(tableId);
        if (!table) return;
        const headers = [...table.querySelectorAll("th[data-sort]")];
        const updateClasses = () => {
            for (const th of headers) {
                th.classList.toggle("sort-asc", state.key === th.dataset.sort && state.dir === 1);
                th.classList.toggle("sort-desc", state.key === th.dataset.sort && state.dir === -1);
            }
        };
        for (const th of headers) {
            th.addEventListener("click", () => {
                const k = th.dataset.sort;
                if (state.key === k) state.dir *= -1;
                else { state.key = k; state.dir = 1; }
                updateClasses();
                onSort();
            });
        }
        updateClasses();
    }

    // =========================================================================
    // 1. SYSTEM PROFILES & MODES (+ Header Mode Pill Sync)
    // =========================================================================
    let profilesData = null;
    let profilesSeq = 0;

    function renderModePill() {
        if (!profilesData) return;
        const active = profilesData.profiles.find((p) => p.id === profilesData.activeId) || profilesData.profiles[0];
        const pillBtn = byId("btnHeaderModePill");
        if (pillBtn) {
            pillBtn.classList.toggle("is-awake", Boolean(profilesData.keepAwakeActive));
            pillBtn.title = active
                ? `Active Mode: ${active.name}${profilesData.keepAwakeActive ? " · ☕ Keep Awake ON" : ""}`
                : "System Profile & Mode";
        }
        if (active) {
            const shortName = active.name.length > 14 ? active.name.split(" ")[0] : active.name;
            show("lblHeaderModeText", `${active.icon} ${shortName}${profilesData.keepAwakeActive ? " ☕" : ""}`);
        }
        const menu = byId("navModePillMenu");
        if (!menu) return;
        menu.replaceChildren();
        for (const p of profilesData.profiles) {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "nav-menu-item" + (p.id === profilesData.activeId ? " active" : "");
            btn.setAttribute("role", "menuitem");
            btn.append(
                element("span", "nav-mi-icon", p.icon),
                (() => {
                    const b = element("span", "nav-mi-body");
                    b.append(element("strong", "", p.name), element("small", "", p.description));
                    return b;
                })()
            );
            btn.addEventListener("click", () => {
                helpers.closeDropdowns();
                void runProfileAction({ kind: "activate", id: p.id }, btn);
            });
            menu.append(btn);
        }
        if (profilesData.hasBaseline) {
            const rev = document.createElement("button");
            rev.type = "button";
            rev.className = "nav-menu-item";
            rev.setAttribute("role", "menuitem");
            rev.append(element("span", "nav-mi-icon", "↩️"), element("span", "nav-mi-body", "Revert to Baseline"));
            rev.addEventListener("click", () => {
                helpers.closeDropdowns();
                void runProfileAction({ kind: "revert_baseline" }, rev);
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
            helpers.closeDropdowns();
            void window.cwApp?.selectView("profiles");
        });
        menu.append(mgr);
    }

    async function runProfileAction(action, btn = null) {
        return withBusy("profiles", btn, async () => {
            try {
                const [next, msg] = await invoke("profiles_action", { action });
                profilesSeq++;
                profilesData = next;
                renderModePill();
                renderProfilesPanel();
                show("profiles-status", msg);
                toast(msg, "ok");
                log("Profiles: " + msg);
                return true;
            } catch (err) {
                show("profiles-status", String(err));
                toast(String(err), "crit");
                log("Profiles: " + String(err));
                return false;
            }
        });
    }

    function renderProfilesPanel() {
        const grid = byId("profiles-grid");
        if (!grid || !profilesData) return;
        const revertBtn = byId("profiles-revert-btn");
        if (revertBtn) revertBtn.hidden = !profilesData.hasBaseline;
        const awakeBtn = byId("profiles-awake-btn");
        if (awakeBtn) {
            awakeBtn.textContent = profilesData.keepAwakeActive ? "☕ Keep Awake: ON" : "☕ Keep Awake: OFF";
            awakeBtn.classList.toggle("active", profilesData.keepAwakeActive);
            awakeBtn.setAttribute("aria-pressed", String(Boolean(profilesData.keepAwakeActive)));
        }
        grid.replaceChildren();
        for (const p of profilesData.profiles) {
            const isActive = p.id === profilesData.activeId;
            const card = element("div", "mod-card" + (isActive ? " is-active" : ""));
            const head = element("div", "mod-card-head");
            head.append(element("strong", "", `${p.icon} ${p.name}`), pill(isActive ? "ACTIVE" : p.builtin ? "PRESET" : "CUSTOM", isActive ? "ok" : "neutral"));
            const meta = [
                `Power: ${p.powerPlan}`,
                p.dnd != null ? `DnD: ${p.dnd ? "On" : "Off"}` : null,
                p.keepAwake ? "Keep Awake" : null,
                p.nightLight != null ? `Night Light: ${p.nightLight ? "On" : "Off"}` : null
            ].filter(Boolean).join(" · ");
            const actions = element("div", "panel-actions");
            const actBtn = actionButton(isActive ? "Re-apply" : "Activate", () => void runProfileAction({ kind: "activate", id: p.id }, actBtn));
            actBtn.className = "console-clear-btn btn-accent-action";
            actions.append(actBtn);
            if (!p.builtin) {
                const del = actionButton("Delete", async () => {
                    if (!(await confirmDashboardAction(`Delete profile '${p.name}'?`, "Remove this custom system profile?", "Delete"))) return;
                    await runProfileAction({ kind: "delete_custom", id: p.id }, del);
                });
                del.className = "console-clear-btn btn-danger";
                actions.append(del);
            }
            card.append(head, element("div", "mod-card-sub", p.description), element("div", "mod-card-sub", meta), actions);
            grid.append(card);
        }
    }

    let scenesData = null;
    function renderScenesPanel() {
        const grid = byId("scenes-grid");
        if (!grid || !scenesData) return;
        const autoToggle = byId("scenes-auto-toggle");
        if (autoToggle) autoToggle.checked = Boolean(scenesData.autoTriggerEnabled);
        grid.replaceChildren();
        for (const sc of scenesData.scenes || []) {
            const isActive = sc.id === scenesData.activeSceneId;
            const isDefault = sc.id === scenesData.defaultSceneId;
            const card = element("div", "mod-card" + (isActive ? " is-active" : ""));
            const head = element("div", "mod-card-head");
            const badgeText = isActive
                ? (scenesData.autoTriggeredBy ? `AUTO (${scenesData.autoTriggeredBy})` : "ACTIVE SCENE")
                : isDefault ? "DEFAULT" : sc.builtin ? "SCENE" : "CUSTOM";
            head.append(element("strong", "", `${sc.icon} ${sc.name}`), pill(badgeText, isActive ? "ok" : isDefault ? "info" : "neutral"));
            const chain = [
                sc.systemProfile ? `Profile: ${sc.systemProfile}` : null,
                sc.thermalPreset ? `Cooling: ${sc.thermalPreset}` : null,
                sc.rgbPreset ? `RGB: ${sc.rgbPreset}` : null,
                sc.hudVisible != null ? `HUD: ${sc.hudVisible ? "ON" : "OFF"}` : null,
                sc.muteAlerts != null ? `Alerts: ${sc.muteAlerts ? "Muted" : "On"}` : null,
                sc.triggerProcesses?.length ? `Auto: ${sc.triggerProcesses.slice(0, 3).join(", ")}` : null
            ].filter(Boolean).join(" · ");
            const acts = element("div", "panel-actions");
            const actBtn = actionButton(isActive ? "Re-Apply Scene" : "▶ Activate Scene", async () => {
                try {
                    const [next, msg] = await invoke("scenes_action", { action: { kind: "activate", id: sc.id } });
                    scenesData = next;
                    renderScenesPanel();
                    void loadProfiles();
                    window.__TAURI__?.event?.emit?.("profiles-changed").catch(() => {});
                    show("profiles-status", msg);
                    toast(msg, "ok");
                } catch (e) { show("profiles-status", String(e)); }
            });
            actBtn.className = "console-clear-btn btn-accent-action";
            acts.append(actBtn);
            if (!isDefault) {
                acts.append(actionButton("Set Default", async () => {
                    try {
                        const [next, msg] = await invoke("scenes_action", { action: { kind: "set_default", id: sc.id } });
                        scenesData = next;
                        renderScenesPanel();
                        show("profiles-status", msg);
                    } catch (e) { show("profiles-status", String(e)); }
                }));
            }
            if (!sc.builtin) {
                const delBtn = actionButton("Delete", async () => {
                    try {
                        const [next, msg] = await invoke("scenes_action", { action: { kind: "delete_custom", id: sc.id } });
                        scenesData = next;
                        renderScenesPanel();
                        show("profiles-status", msg);
                    } catch (e) { show("profiles-status", String(e)); }
                });
                delBtn.className = "console-clear-btn btn-danger";
                acts.append(delBtn);
            }
            card.append(head, element("div", "mod-card-sub", sc.description || ""), element("div", "mod-card-sub", chain), acts);
            grid.append(card);
        }
    }

    async function loadScenes() {
        try {
            scenesData = await invoke("scenes_state");
            renderScenesPanel();
        } catch { /* ignore */ }
    }

    byId("scenes-auto-toggle")?.addEventListener("change", async (ev) => {
        try {
            const [next, msg] = await invoke("scenes_action", { action: { kind: "set_auto_trigger", enabled: ev.currentTarget.checked } });
            scenesData = next;
            renderScenesPanel();
            show("profiles-status", msg);
        } catch (e) { show("profiles-status", String(e)); }
    });
    byId("scenes-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const triggers = (f.triggers.value || "").split(",").map((s) => s.trim()).filter(Boolean);
        try {
            const [next, msg] = await invoke("scenes_action", {
                action: {
                    kind: "save_custom",
                    scene: {
                        id: "",
                        name: f.name.value,
                        icon: f.icon.value || "🎬",
                        description: "Custom unified automation scene",
                        builtin: false,
                        systemProfile: f.systemProfile.value || null,
                        thermalPreset: f.thermalPreset.value || null,
                        rgbPreset: f.rgbPreset.value || null,
                        hudVisible: f.hudVisible.value === "" ? null : f.hudVisible.value === "true",
                        muteAlerts: null,
                        triggerProcesses: triggers
                    }
                }
            });
            scenesData = next;
            renderScenesPanel();
            show("profiles-status", msg);
            toast(msg, "ok");
            f.reset();
        } catch (e) { show("profiles-status", String(e)); }
    });

    async function loadProfiles() {
        const seq = ++profilesSeq;
        void loadScenes();
        try {
            const next = await invoke("profiles_state");
            if (seq !== profilesSeq) return;
            profilesData = next;
            renderModePill();
            renderProfilesPanel();
        } catch (err) {
            if (seq === profilesSeq) show("profiles-status", String(err));
        }
    }

    byId("profiles-revert-btn")?.addEventListener("click", (ev) => void runProfileAction({ kind: "revert_baseline" }, ev.currentTarget));
    byId("profiles-awake-btn")?.addEventListener("click", (ev) => void runProfileAction({ kind: "toggle_keep_awake", enabled: !profilesData?.keepAwakeActive }, ev.currentTarget));
    byId("profiles-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const form = ev.currentTarget;
        const submitBtn = form.querySelector('button[type="submit"]');
        const ok = await runProfileAction({
            kind: "save_custom",
            profile: {
                id: "",
                name: form.name.value,
                icon: form.icon.value || "⚡",
                description: form.description.value || "Custom mode",
                builtin: false,
                powerPlan: form.powerPlan.value,
                dnd: form.dnd.value === "" ? null : form.dnd.value === "true",
                keepAwake: form.keepAwake.checked,
                nightLight: form.nightLight.value === "" ? null : form.nightLight.value === "true",
                nightWarmth: form.nightLight.value === "true" ? 55 : null
            }
        }, submitBtn);
        if (ok) form.reset();
    });

    // =========================================================================
    // 2. STARTUP APPS MANAGER
    // =========================================================================
    let startupEntries = [];
    let startupFilter = "all";
    const startupSort = { key: "name", dir: 1 };

    function renderStartup() {
        const tbody = byId("startup-rows");
        if (!tbody) return;
        const enabledCnt = startupEntries.filter((e) => e.enabled).length;
        const brokenCnt = startupEntries.filter((e) => e.fileExists === false).length;
        const kpi = byId("startup-kpi");
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Total", startupEntries.length),
                kpiChip("Enabled", enabledCnt, "ok"),
                kpiChip("Disabled", startupEntries.length - enabledCnt),
                kpiChip("Missing Target", brokenCnt, brokenCnt ? "crit" : "ok")
            );
        }
        const q = (byId("startup-search")?.value || "").trim().toLowerCase();
        const filtered = startupEntries.filter((e) => {
            if (startupFilter === "enabled" && !e.enabled) return false;
            if (startupFilter === "disabled" && e.enabled) return false;
            if (startupFilter === "broken" && e.fileExists !== false) return false;
            return !q || e.name.toLowerCase().includes(q) || e.command.toLowerCase().includes(q) || e.scope.toLowerCase().includes(q);
        });
        filtered.sort((a, b) => {
            const d = startupSort.dir;
            if (startupSort.key === "enabled") return (Number(b.enabled) - Number(a.enabled)) * d;
            if (startupSort.key === "scope") return a.scope.localeCompare(b.scope) * d;
            if (startupSort.key === "command") return a.command.localeCompare(b.command) * d;
            return a.name.localeCompare(b.name) * d;
        });
        tbody.replaceChildren();
        show("startup-status", `${filtered.length} of ${startupEntries.length} startup entries shown.`);
        for (const e of filtered) {
            const tr = document.createElement("tr");
            const acts = element("div", "panel-actions");
            const tog = actionButton(e.enabled ? "Disable" : "Enable", () => void withBusy("startup", tog, async () => {
                try {
                    const res = await invoke("startup_action", { action: { kind: "toggle", id: e.id, enabled: !e.enabled } });
                    startupEntries = res.entries;
                    renderStartup();
                    toast(`${e.name} ${e.enabled ? "disabled" : "enabled"}`, "ok");
                } catch (err) { show("startup-status", String(err)); }
            }));
            const open = actionButton("📂", () => {
                invoke("startup_action", { action: { kind: "open_location", id: e.id } }).catch((err) => show("startup-status", String(err)));
            });
            open.title = "Reveal executable in Explorer";
            open.setAttribute("aria-label", `Reveal ${e.name}`);
            const rem = actionButton("Remove", async () => {
                if (!(await confirmDashboardAction(`Remove ${e.name}?`, `Remove '${e.name}' from Windows startup?`, "Remove"))) return;
                await withBusy("startup", rem, async () => {
                    try {
                        const res = await invoke("startup_action", { action: { kind: "remove", id: e.id } });
                        startupEntries = res.entries;
                        renderStartup();
                    } catch (err) { show("startup-status", String(err)); }
                });
            });
            rem.className = "console-clear-btn btn-danger";
            acts.append(tog, open, rem);

            const nameTd = document.createElement("td");
            const nameWrap = element("span", "cw-name-with-icon");
            if (e.iconPath) {
                const ico = document.createElement("img");
                ico.className = "cw-app-icon";
                ico.loading = "lazy";
                ico.alt = "";
                ico.src = `http://corewatch-icon.localhost/?path=${encodeURIComponent(e.iconPath)}`;
                ico.addEventListener("error", () => { ico.hidden = true; });
                nameWrap.append(ico);
            }
            nameWrap.append(document.createTextNode(e.name + " "));
            nameTd.append(nameWrap);
            if (e.requiresAdmin) nameTd.append(pill("ADMIN", "warn"));
            if (e.fileExists === false) nameTd.append(document.createTextNode(" "), pill("⚠ MISSING", "crit"));

            tr.append(
                nameTd,
                (() => { const td = document.createElement("td"); td.append(pill(e.enabled ? "ENABLED" : "DISABLED", e.enabled ? "ok" : "crit")); return td; })(),
                element("td", "", `${e.scope} · ${e.source}`),
                element("td", "mod-card-sub mod-mono", e.command),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
    }

    async function loadStartup() {
        await withBusy("startup", byId("startup-refresh-btn"), async () => {
            show("startup-status", "Scanning Windows startup registry & folders…");
            try {
                const res = await invoke("startup_list");
                startupEntries = res.entries;
                renderStartup();
            } catch (err) { show("startup-status", String(err)); }
        });
    }

    wireSortHeaders("startup-table", startupSort, renderStartup);
    for (const btn of document.querySelectorAll("[data-startup-filter]")) {
        btn.addEventListener("click", () => {
            startupFilter = btn.dataset.startupFilter;
            for (const b of document.querySelectorAll("[data-startup-filter]")) b.classList.toggle("active", b === btn);
            renderStartup();
        });
    }
    byId("startup-refresh-btn")?.addEventListener("click", () => void loadStartup());
    byId("startup-search")?.addEventListener("input", renderStartup);
    byId("startup-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        await withBusy("startup", submitBtn, async () => {
            try {
                const res = await invoke("startup_action", { action: { kind: "add", name: f.name.value, command: f.command.value } });
                startupEntries = res.entries;
                renderStartup();
                f.reset();
            } catch (err) { show("startup-status", String(err)); }
        });
    });

    // =========================================================================
    // 3. SMART ALERTS & WATCHDOG RULES
    // =========================================================================
    let alertsData = null;
    const metricMeta = {
        cpu_temp: { label: "CPU Temp (°C ≥)", defaultThreshold: 85 },
        gpu_temp: { label: "GPU Temp (°C ≥)", defaultThreshold: 85 },
        cpu_load: { label: "CPU Load (% ≥)", defaultThreshold: 90 },
        ram_pct: { label: "RAM Usage (% ≥)", defaultThreshold: 90 },
        gpu_power_w: { label: "GPU Power Draw (W ≥)", defaultThreshold: 300 },
        gpu_vram_pct: { label: "GPU VRAM Usage (% ≥)", defaultThreshold: 92 },
        fan_rpm_low: { label: "Fan / Pump RPM Low (≤)", defaultThreshold: 500 },
        drive_free_pct: { label: "Drive Free (% ≤)", defaultThreshold: 10, targetLabel: "Drive Letter (optional)", targetPlaceholder: "e.g. C: or D: (blank = any)" },
        disk_write_mbps: { label: "SSD Write Monitor Disk Write (MB/s ≥)", defaultThreshold: 100, targetLabel: "Process Name (optional)", targetPlaceholder: "e.g. obs64.exe (blank = system)" },
        writewatch_burn_gb_day: { label: "SSD Write Monitor Burn Rate (GB/day ≥)", defaultThreshold: 250 },
        nvme_temp: { label: "NVMe / Storage Temp (°C ≥)", defaultThreshold: 70 },
        internet_down: { label: "Network Route Lost", defaultThreshold: 1, isBool: true },
        net_rx_mbps: { label: "Download Traffic (Mbps ≥)", defaultThreshold: 100 },
        net_tx_mbps: { label: "Upload Traffic (Mbps ≥)", defaultThreshold: 20 },
        app_traffic_mbps: { label: "App Network Traffic (Mbps ≥)", defaultThreshold: 25, targetLabel: "App / Process (optional)", targetPlaceholder: "e.g. steam.exe (blank = top app)" },
        ping_ms: { label: "Ping Latency (ms ≥)", defaultThreshold: 150, targetLabel: "Host / IP (optional)", targetPlaceholder: "1.1.1.1 or host:port" },
        homelab_node_down: { label: "Homelab Node Offline", defaultThreshold: 1, isBool: true, targetLabel: "Node Name (optional)", targetPlaceholder: "e.g. pve1 (blank = any node)" },
        process_stopped: { label: "App / Process Stopped", defaultThreshold: 1, isBool: true, targetLabel: "Process Name (required)", targetPlaceholder: "e.g. obs64.exe", targetRequired: true },
        process_running: { label: "App / Process Running", defaultThreshold: 1, isBool: true, targetLabel: "Process Name (required)", targetPlaceholder: "e.g. setup.exe", targetRequired: true },
        uptime_hours: { label: "System Uptime (hours ≥)", defaultThreshold: 168 },
        battery_pct: { label: "Laptop Battery Low (% ≤)", defaultThreshold: 20 },
        on_battery: { label: "Switched to Battery Power", defaultThreshold: 1, isBool: true },
        pending_reboot: { label: "Windows Pending Reboot", defaultThreshold: 1, isBool: true },
        diagx_errors: { label: "UltimaDiagX Errors (≥)", defaultThreshold: 5 },
        anticheat_active: { label: "Anti-Cheat Safe Mode Active", defaultThreshold: 1, isBool: true },
        gamepad_battery_pct: { label: "Controller Battery Low (% ≤)", defaultThreshold: 15 }
    };
    const alertPresets = {
        ssd_burn: { name: "High SSD Write Rate (≥ 100 MB/s)", metric: "disk_write_mbps", threshold: 100, duration: 15, cooldown: 300, target: "" },
        upload_sat: { name: "High Upload Traffic (≥ 20 Mbps)", metric: "net_tx_mbps", threshold: 20, duration: 15, cooldown: 300, target: "" },
        obs_stopped: { name: "OBS Studio Stopped", metric: "process_stopped", threshold: 1, duration: 5, cooldown: 120, target: "obs64.exe" },
        uptime_7d: { name: "Reboot Reminder (Uptime ≥ 7 Days)", metric: "uptime_hours", threshold: 168, duration: 10, cooldown: 43200, target: "" },
        bat_low: { name: "Laptop Battery Below 20%", metric: "battery_pct", threshold: 20, duration: 10, cooldown: 600, target: "" },
        pad_low: { name: "Controller Battery Below 15%", metric: "gamepad_battery_pct", threshold: 15, duration: 10, cooldown: 900, target: "" },
        ac_active: { name: "Anti-Cheat Safe Mode Activated", metric: "anticheat_active", threshold: 1, duration: 0, cooldown: 1800, target: "" },
        high_ping: { name: "High Internet Latency (≥ 150 ms)", metric: "ping_ms", threshold: 150, duration: 15, cooldown: 300, target: "1.1.1.1" }
    };

    function updateAlertBell(count) {
        const badgeEl = byId("lblHeaderAlertsCount");
        const bellBtn = byId("btnHeaderAlertsBell");
        if (bellBtn) {
            bellBtn.classList.toggle("has-alerts", count > 0);
            bellBtn.style.opacity = alertsData?.muted ? "0.55" : "";
        }
        if (!badgeEl) return;
        badgeEl.textContent = String(count);
        badgeEl.hidden = !count;
        badgeEl.style.display = count ? "inline-flex" : "none";
    }

    function renderAlerts() {
        if (!alertsData) return;
        updateAlertBell(alertsData.unreadCount);
        const muteBtn = byId("alerts-mute-btn");
        if (muteBtn) {
            muteBtn.textContent = alertsData.muted ? "🔊 Unmute Alerts" : "🔇 Mute All";
            muteBtn.classList.toggle("btn-danger", Boolean(alertsData.muted));
            muteBtn.setAttribute("aria-pressed", String(Boolean(alertsData.muted)));
        }
        const kpi = byId("alerts-kpi");
        if (kpi) {
            const armed = alertsData.rules.filter((r) => r.enabled).length;
            kpi.replaceChildren(
                kpiChip("Armed Rules", `${armed}/${alertsData.rules.length}`, armed ? "ok" : ""),
                kpiChip("Watchdog", alertsData.muted ? "MUTED" : "LIVE", alertsData.muted ? "warn" : "ok"),
                kpiChip("Logged Events", alertsData.history.length)
            );
        }
        const rulesBody = byId("alerts-rules-rows");
        const histBody = byId("alerts-history-rows");
        rulesBody.replaceChildren();
        for (const r of alertsData.rules) {
            const tr = document.createElement("tr");
            const acts = element("div", "panel-actions");
            const toggleBtn = actionButton(r.enabled ? "Pause" : "Enable", () => void runAlertAction({ kind: "toggle_rule", id: r.id, enabled: !r.enabled }, toggleBtn));
            const delBtn = actionButton("Delete", async () => {
                if (!(await confirmDashboardAction(`Delete rule '${r.name}'?`, "Remove this watchdog alert rule?", "Delete"))) return;
                await runAlertAction({ kind: "delete_rule", id: r.id }, delBtn);
            });
            delBtn.className = "console-clear-btn btn-danger";
            acts.append(toggleBtn, delBtn);
            const meta = metricMeta[r.metric] || { label: r.metric };
            const metricCell = document.createElement("td");
            metricCell.append(document.createTextNode(meta.label));
            if (r.target) {
                metricCell.append(document.createTextNode(" "), pill(r.target, "neutral"));
            }
            const timingText = meta.isBool
                ? `Triggered (${r.durationSecs}s / cool ${r.cooldownSecs}s)`
                : `${r.threshold} (${r.durationSecs}s / cool ${r.cooldownSecs}s)`;
            tr.append(
                element("td", "", r.name),
                metricCell,
                element("td", "", timingText),
                (() => { const td = document.createElement("td"); td.append(pill(alertsData.muted ? "MUTED" : r.enabled ? "ARMED" : "PAUSED", alertsData.muted ? "warn" : r.enabled ? "ok" : "crit")); return td; })(),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            rulesBody.append(tr);
        }
        histBody.replaceChildren();
        if (!alertsData.history.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No alerts triggered yet.");
            td.colSpan = 4;
            tr.append(td);
            histBody.append(tr);
            return;
        }
        for (const ev of alertsData.history) {
            const tr = document.createElement("tr");
            tr.append(
                element("td", "", fmtTime(ev.timestampMs)),
                (() => { const td = document.createElement("td"); td.append(pill(ev.severity.toUpperCase(), ev.severity === "critical" ? "crit" : ev.severity === "warning" ? "warn" : "neutral")); return td; })(),
                element("td", "", ev.ruleName),
                element("td", "", ev.message)
            );
            histBody.append(tr);
        }
    }

    async function runAlertAction(action, btn = null) {
        return withBusy("alerts", btn, async () => {
            try {
                const [next, msg] = await invoke("alerts_action", { action });
                alertsData = next;
                renderAlerts();
                show("alerts-status", msg);
                return true;
            } catch (err) {
                show("alerts-status", String(err));
                return false;
            }
        });
    }

    async function loadAlerts() {
        await withBusy("alerts", null, async () => {
            try {
                alertsData = await invoke("alerts_state");
                if (alertsData.unreadCount > 0) {
                    const [next] = await invoke("alerts_action", { action: { kind: "mark_read" } });
                    alertsData = next;
                }
                renderAlerts();
            } catch (err) { show("alerts-status", String(err)); }
        });
    }

    byId("alerts-mute-btn")?.addEventListener("click", (ev) => void runAlertAction({ kind: "set_muted", muted: !alertsData?.muted }, ev.currentTarget));
    byId("alerts-test-btn")?.addEventListener("click", (ev) => void runAlertAction({ kind: "test_toast" }, ev.currentTarget));
    byId("alerts-reset-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Reset Alert Rules?", "Restore all Smart Alerts rules back to factory defaults?", "Reset"))) return;
        await runAlertAction({ kind: "reset_defaults" }, btn);
    });
    byId("alerts-clear-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Clear Alert History?", "Remove all logged alert events?", "Clear"))) return;
        await runAlertAction({ kind: "clear_history" }, btn);
    });
    function syncAlertFormForMetric(applyDefaultThreshold = true) {
        const f = byId("alerts-add-form");
        if (!f) return;
        const meta = metricMeta[f.metric.value] || { defaultThreshold: 85 };
        const threshWrap = byId("alerts-threshold-wrap");
        const targetWrap = byId("alerts-target-wrap");
        const targetLbl = byId("alerts-target-label");
        if (threshWrap) threshWrap.hidden = Boolean(meta.isBool);
        if (applyDefaultThreshold && f.threshold) f.threshold.value = String(meta.defaultThreshold ?? 1);
        if (targetWrap) {
            targetWrap.hidden = !meta.targetLabel;
            if (targetLbl) targetLbl.textContent = meta.targetLabel || "Target";
            if (f.target) {
                f.target.placeholder = meta.targetPlaceholder || "";
                f.target.required = Boolean(meta.targetRequired);
                if (!meta.targetLabel) f.target.value = "";
            }
        }
    }

    byId("alerts-add-form")?.metric?.addEventListener("change", () => syncAlertFormForMetric(true));
    byId("alerts-presets")?.addEventListener("click", (ev) => {
        const btn = ev.target.closest("button[data-preset]");
        const f = byId("alerts-add-form");
        if (!btn || !f) return;
        const p = alertPresets[btn.dataset.preset];
        if (!p) return;
        f.name.value = p.name;
        f.metric.value = p.metric;
        syncAlertFormForMetric(false);
        if (f.threshold) f.threshold.value = String(p.threshold);
        if (f.duration) f.duration.value = String(p.duration);
        if (f.cooldown) f.cooldown.value = String(p.cooldown);
        if (f.target) f.target.value = p.target || "";
    });
    syncAlertFormForMetric(false);

    byId("alerts-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const meta = metricMeta[f.metric.value] || { defaultThreshold: 85 };
        const targetVal = (f.target?.value || "").trim() || null;
        const submitBtn = f.querySelector('button[type="submit"]');
        const ok = await runAlertAction({
            kind: "save_rule",
            rule: {
                id: "",
                name: f.name.value,
                metric: f.metric.value,
                threshold: meta.isBool ? 1 : numOr(f.threshold.value, meta.defaultThreshold ?? 85),
                durationSecs: numOr(f.duration.value, 15),
                cooldownSecs: numOr(f.cooldown.value, 300),
                enabled: true,
                notifyToast: f.toast.checked,
                target: targetVal
            }
        }, submitBtn);
        if (ok) {
            f.reset();
            syncAlertFormForMetric(true);
        }
    });

    // =========================================================================
    // 4. BATTERY & POWER
    // =========================================================================
    async function loadBattery() {
        await withBusy("battery", byId("battery-refresh-btn"), async () => {
            show("battery-status", "Querying Windows battery & power telemetry…");
            try {
                const snap = await invoke("battery_snapshot");
                const kpiEl = byId("battery-kpi");
                const batGrid = byId("battery-cards");
                if (kpiEl) {
                    const primary = snap.batteries?.[0];
                    const runtime = primary?.estimatedMinutes != null
                        ? `${Math.floor(primary.estimatedMinutes / 60)}h ${primary.estimatedMinutes % 60}m`
                        : (primary?.status || "AC Mains");
                    kpiEl.replaceChildren(
                        kpiChip("Power Source", snap.hasBattery ? `${snap.batteries.length} Battery (${primary?.status || "Active"})` : "Desktop AC", snap.hasBattery ? "ok" : ""),
                        kpiChip("Active Plan", snap.powerPlan || "—"),
                        kpiChip("Battery Health", primary?.healthPercent != null ? `${primary.healthPercent}%${primary.wearPercent != null ? ` (Wear ${primary.wearPercent}%)` : ""}` : "N/A", primary?.healthPercent != null && primary.healthPercent < 70 ? "warn" : ""),
                        kpiChip("Charge / Runtime", primary?.chargePercent != null ? `${primary.chargePercent}% · ${runtime}` : "100% AC", (primary?.chargePercent ?? 100) <= 20 ? "crit" : "ok")
                    );
                }
                batGrid.replaceChildren();
                if (!snap.hasBattery) {
                    const card = element("div", "mod-card");
                    const head = element("div", "mod-card-head");
                    head.append(element("strong", "", "🔌 Desktop / AC-Only Power"), pill("AC POWER", "ok"));
                    card.append(head, element("div", "mod-card-sub", `No internal laptop or UPS battery detected. Active Windows Power Plan: ${snap.powerPlan || "—"}.`));
                    batGrid.append(card);
                } else {
                    for (const b of snap.batteries) {
                        const card = element("div", "mod-card");
                        const head = element("div", "mod-card-head");
                        head.append(element("strong", "", `🔋 ${b.name}`), pill(`${b.chargePercent ?? "—"}% · ${b.status}`, (b.chargePercent ?? 100) <= 20 ? "crit" : "ok"));
                        const lines = [
                            b.healthPercent != null ? `Health: ${b.healthPercent}% (Wear: ${b.wearPercent}%)` : null,
                            b.designCapacityMwh && b.fullChargeCapacityMwh ? `Capacity: ${b.fullChargeCapacityMwh} / ${b.designCapacityMwh} mWh` : null,
                            b.cycleCount != null ? `Cycle Count: ${b.cycleCount}` : null,
                            b.estimatedMinutes != null ? `Est. Runtime: ${Math.floor(b.estimatedMinutes / 60)}h ${b.estimatedMinutes % 60}m` : null,
                            b.voltageMv != null ? `Voltage: ${(b.voltageMv / 1000).toFixed(2)} V` : null,
                            b.dischargeRateMw != null ? `Discharge: ${(b.dischargeRateMw / 1000).toFixed(1)} W` : b.chargeRateMw != null ? `Charge Rate: ${(b.chargeRateMw / 1000).toFixed(1)} W` : null
                        ].filter(Boolean);
                        card.append(head, element("div", "mod-card-sub", lines.join(" · ") || "Basic battery status reported."));
                        batGrid.append(card);
                    }
                }
                show("battery-status", snap.hasBattery
                    ? `${snap.batteries.length} internal battery(ies) · Plan: ${snap.powerPlan || "—"}`
                    : `Desktop AC Power · Active Plan: ${snap.powerPlan || "—"}`);
            } catch (err) { show("battery-status", String(err)); }
        });
    }

    let batterySleepLoaded = false;
    async function loadSleepAnalysis() {
        await withBusy("battery-sleep", byId("battery-sleep-refresh-btn"), async () => {
            show("battery-status", "Analyzing native Windows sleep/standby Event Logs, wake sources & power requests…");
            try {
                const sa = await invoke("battery_sleep_analysis");
                batterySleepLoaded = true;
                const kpiEl = byId("battery-sleep-kpi");
                if (kpiEl) {
                    kpiEl.replaceChildren(
                        kpiChip("7-Day Sleep Cycles", String(sa.sleepCount7d ?? 0)),
                        kpiChip("Last Wake Source", sa.lastWakeSummary || "—"),
                        kpiChip("Wake-Armed Devices", String(sa.wakeArmedDevices?.length ?? 0)),
                        kpiChip("Sleep Blockers", String(sa.activePowerRequests?.length ?? 0), (sa.activePowerRequests?.length ?? 0) > 0 ? "warn" : "ok"),
                        kpiChip("Avg Standby Drain", sa.avgDrainPctPerHr != null ? `${sa.avgDrainPctPerHr}% / hr` : "N/A")
                    );
                }
                const warnEl = byId("battery-sleep-warnings");
                if (warnEl) {
                    if (sa.warnings?.length) {
                        warnEl.hidden = false;
                        warnEl.textContent = "⚠ " + sa.warnings.join(" · ");
                    } else {
                        warnEl.hidden = true;
                    }
                }
                const tbody = byId("battery-sleep-rows");
                if (tbody) {
                    tbody.replaceChildren();
                    if (!sa.sessions?.length) {
                        const tr = document.createElement("tr");
                        const td = element("td", "driver-text-node", "No sleep or Modern Standby transitions recorded in the last 7 days.");
                        td.colSpan = 5;
                        tr.append(td);
                        tbody.append(tr);
                    } else {
                        for (const s of sa.sessions) {
                            const tr = document.createElement("tr");
                            const dur = s.durationMin >= 60 ? `${Math.floor(s.durationMin / 60)}h ${s.durationMin % 60}m` : `${s.durationMin}m`;
                            const drain = s.drainPercent != null ? `${s.drainPercent}% (${s.drainPctPerHr ?? "—"}%/hr)` : "—";
                            tr.append(
                                element("td", "", s.mode || "Sleep"),
                                element("td", "", fmtTime(s.enteredMs)),
                                element("td", "", dur),
                                element("td", "", s.wakeSource || "—"),
                                element("td", "", drain)
                            );
                            tbody.append(tr);
                        }
                    }
                }
                const reqHost = byId("battery-sleep-requests");
                if (reqHost) {
                    if (!sa.isAdmin) {
                        reqHost.replaceChildren(pill("ADMIN REQUIRED", "crit"), document.createTextNode(" Restart CoreWatch as Administrator to inspect powercfg /requests."));
                    } else if (!sa.activePowerRequests?.length) {
                        reqHost.replaceChildren(pill("CLEAR", "ok"), document.createTextNode(" No active processes or drivers are blocking sleep."));
                    } else {
                        const list = element("div", "");
                        list.style.display = "flex";
                        list.style.flexDirection = "column";
                        list.style.gap = "5px";
                        for (const r of sa.activePowerRequests) {
                            const row = element("div", "mod-card-sub");
                            row.append(pill(r.category, "warn"), document.createTextNode(` ${r.caller}${r.reason ? " — " + r.reason : ""}`));
                            list.append(row);
                        }
                        reqHost.replaceChildren(list);
                    }
                }
                const wakeHost = byId("battery-wake-devices");
                if (wakeHost) {
                    if (!sa.wakeArmedDevices?.length) {
                        wakeHost.textContent = "No hardware devices are currently armed to wake this PC.";
                    } else {
                        const wrap = element("div", "");
                        wrap.style.display = "flex";
                        wrap.style.flexWrap = "wrap";
                        wrap.style.gap = "5px";
                        for (const d of sa.wakeArmedDevices) {
                            wrap.append(pill(d, "info"));
                        }
                        wakeHost.replaceChildren(wrap);
                    }
                }
                show("battery-status", `Analyzed ${sa.sleepCount7d} sleep session(s) over the last 7 days · Last wake: ${sa.lastWakeSummary}.`);
            } catch (err) {
                show("battery-status", String(err));
                toast(String(err), "crit");
            }
        });
    }

    for (const tabBtn of document.querySelectorAll("#battery-subtabs [data-bat-tab]")) {
        tabBtn.addEventListener("click", () => {
            const tab = tabBtn.dataset.batTab;
            for (const b of document.querySelectorAll("#battery-subtabs [data-bat-tab]")) {
                b.classList.toggle("active", b === tabBtn);
            }
            const ov = byId("battery-pane-overview");
            const sl = byId("battery-pane-sleep");
            const repBtn = byId("battery-report-btn");
            const sleepBtn = byId("battery-sleep-refresh-btn");
            if (ov) ov.hidden = tab !== "overview";
            if (sl) sl.hidden = tab !== "sleep";
            if (repBtn) repBtn.hidden = tab !== "overview";
            if (sleepBtn) sleepBtn.hidden = tab !== "sleep";
            if (tab === "sleep" && !batterySleepLoaded) void loadSleepAnalysis();
        });
    }

    byId("battery-refresh-btn")?.addEventListener("click", () => void loadBattery());
    byId("battery-sleep-refresh-btn")?.addEventListener("click", () => void loadSleepAnalysis());
    byId("battery-report-btn")?.addEventListener("click", (ev) => void withBusy("battery-action", ev.currentTarget, async () => {
        try {
            const summary = await invoke("battery_action", { action: { kind: "native_battery_report" } });
            const pre = byId("battery-report-pre");
            if (pre) {
                pre.hidden = false;
                pre.textContent = summary;
            }
            show("battery-status", "Loaded native battery report in-app.");
        } catch (err) { show("battery-status", String(err)); }
    }));
    byId("battery-apply-timeouts")?.addEventListener("click", (ev) => void withBusy("battery-action", ev.currentTarget, async () => {
        try {
            const msg = await invoke("battery_action", {
                action: {
                    kind: "set_timeouts",
                    ac_display_min: Number(byId("bat-ac-disp")?.value || 0),
                    dc_display_min: Number(byId("bat-dc-disp")?.value || 0),
                    ac_sleep_min: Number(byId("bat-ac-sleep")?.value || 0),
                    dc_sleep_min: Number(byId("bat-dc-sleep")?.value || 0)
                }
            });
            show("battery-status", msg);
            toast(msg, "ok");
        } catch (err) { show("battery-status", String(err)); }
    }));

    // =========================================================================
    // 5. SYSTEM SNAPSHOTS & DIFF (6 Domains + Visual Diff Cards)
    // =========================================================================
    function renderAutoSnapConfig(cfg) {
        if (!cfg) return;
        const en = byId("snap-auto-enabled");
        const iv = byId("snap-auto-interval");
        const kp = byId("snap-auto-keep");
        const st = byId("snap-auto-status");
        if (en) en.checked = Boolean(cfg.enabled);
        if (iv && [...iv.options].some((o) => Number(o.value) === Number(cfg.intervalHours))) {
            iv.value = String(cfg.intervalHours);
        }
        if (kp && [...kp.options].some((o) => Number(o.value) === Number(cfg.maxKeep))) {
            kp.value = String(cfg.maxKeep);
        }
        if (st) {
            if (cfg.enabled) {
                st.className = "diag-pill diag-ok";
                st.textContent = cfg.lastAutoMs
                    ? `Active · Last: ${fmtTime(cfg.lastAutoMs)}`
                    : "Active · Scheduled";
            } else {
                st.className = "diag-pill diag-neutral";
                st.textContent = "Off";
            }
        }
    }

    async function saveAutoSnapConfig() {
        const enabled = Boolean(byId("snap-auto-enabled")?.checked);
        const intervalHours = Number(byId("snap-auto-interval")?.value || 24);
        const maxKeep = Number(byId("snap-auto-keep")?.value || 10);
        try {
            const cfg = await invoke("snapshots_set_auto_config", { enabled, intervalHours, maxKeep });
            renderAutoSnapConfig(cfg);
            toast(
                cfg.enabled
                    ? `Auto-Snapshot enabled (every ${cfg.intervalHours}h, keep ${cfg.maxKeep})`
                    : "Auto-Snapshot disabled",
                "ok"
            );
        } catch (err) {
            toast(String(err), "crit");
        }
    }

    byId("snap-auto-enabled")?.addEventListener("change", () => void saveAutoSnapConfig());
    byId("snap-auto-interval")?.addEventListener("change", () => void saveAutoSnapConfig());
    byId("snap-auto-keep")?.addEventListener("change", () => void saveAutoSnapConfig());

    async function loadSnapshots() {
        try {
            const [list, autoCfg] = await Promise.all([
                invoke("snapshots_list"),
                invoke("snapshots_get_auto_config").catch(() => null)
            ]);
            if (autoCfg) renderAutoSnapConfig(autoCfg);
            const tbody = byId("snapshots-rows");
            const selA = byId("snap-before");
            const selB = byId("snap-after");
            const prevA = selA.value;
            const prevB = selB.value;
            tbody.replaceChildren();
            selA.replaceChildren();
            selB.replaceChildren(new Option("Current Live System", "__LIVE__"));
            for (const s of list) {
                selA.append(new Option(`${s.label} (${fmtTime(s.createdMs)})`, s.id));
                selB.append(new Option(`${s.label} (${fmtTime(s.createdMs)})`, s.id));
                const tr = document.createElement("tr");
                const del = actionButton("Delete", async () => {
                    if (!(await confirmDashboardAction(`Delete snapshot '${s.label}'?`, "Permanently delete this saved system snapshot?", "Delete"))) return;
                    await withBusy("snapshots", del, async () => {
                        try {
                            await invoke("snapshots_delete", { id: s.id });
                            await loadSnapshots();
                        } catch (err) { show("snapshots-status", String(err)); }
                    });
                });
                del.className = "console-clear-btn btn-danger";
                tr.append(
                    element("td", "", s.label),
                    element("td", "", fmtTime(s.createdMs)),
                    element("td", "", `${s.appCount} apps · ${s.startupCount} startup · ${s.serviceCount} svcs · ${s.driverCount || 0} drivers`),
                    (() => { const td = document.createElement("td"); td.append(del); return td; })()
                );
                tbody.append(tr);
            }
            if ([...selA.options].some((o) => o.value === prevA)) selA.value = prevA;
            if ([...selB.options].some((o) => o.value === prevB)) selB.value = prevB;
            show("snapshots-status", `${list.length} saved snapshot(s).`);
            if (!timelineData) void loadSnapshotTimeline();
        } catch (err) { show("snapshots-status", String(err)); }
    }

    let timelineData = null;
    let timelineCat = "all";
    function renderSnapshotTimeline() {
        const listEl = byId("snap-timeline-list");
        const sumEl = byId("snap-timeline-summary");
        if (!listEl || !timelineData) return;
        if (sumEl) sumEl.textContent = timelineData.correlationSummary || "";
        const items = (timelineData.events || []).filter((e) => timelineCat === "all" || e.category === timelineCat);
        listEl.replaceChildren();
        if (!items.length) {
            listEl.append(element("div", "mod-card", "No events match this filter in the selected window."));
            return;
        }
        const catMeta = {
            update: ["🔄 UPDATE", "neutral"],
            driver: ["🧩 DRIVER", "neutral"],
            app: ["📦 APP", "ok"],
            snapshot: ["📸 DIFF", "ok"],
            crash: ["💥 CRASH", "crit"],
            capture: ["📊 CAPTURE", "warn"]
        };
        for (const ev of items) {
            const card = element("div", "mod-card");
            const head = element("div", "mod-card-head");
            const [lbl, tone] = catMeta[ev.category] || [ev.category.toUpperCase(), "neutral"];
            head.append(element("strong", "", ev.title), pill(lbl, ev.severity === "crit" ? "crit" : ev.severity === "warn" ? "warn" : tone));
            card.append(
                head,
                element("div", "mod-card-sub", `${ev.dateLabel} · ${ev.detail}`)
            );
            if (ev.correlatedWith) {
                const corr = pill(`🔗 ${ev.correlatedWith}`, "warn");
                corr.classList.add("snap-corr-pill");
                card.append(corr);
            }
            listEl.append(card);
        }
    }
    async function loadSnapshotTimeline() {
        const btn = byId("snap-timeline-refresh");
        const days = Number(byId("snap-timeline-days")?.value || 30);
        await withBusy("snap-timeline", btn, async () => {
            show("snap-timeline-summary", "Scanning updates, drivers, apps, snapshot diffs, crashes & captures…");
            try {
                timelineData = await invoke("snapshots_timeline", { days });
                renderSnapshotTimeline();
            } catch (err) {
                show("snap-timeline-summary", `Timeline scan failed: ${err}`);
            }
        });
    }
    byId("snap-timeline-refresh")?.addEventListener("click", () => void loadSnapshotTimeline());
    byId("snap-timeline-days")?.addEventListener("change", () => void loadSnapshotTimeline());
    byId("snap-timeline-copy")?.addEventListener("click", () => void withBusy("snap-tl-copy", byId("snap-timeline-copy"), async () => {
        try {
            const days = Number(byId("snap-timeline-days")?.value || 30);
            const md = await invoke("snapshots_timeline_markdown", { days });
            await navigator.clipboard.writeText(md);
            toast("Copied redacted Change Timeline (Markdown)", "ok");
        } catch (err) { toast(String(err), "crit"); }
    }));
    for (const pillBtn of document.querySelectorAll("[data-tl-cat]")) {
        pillBtn.addEventListener("click", () => {
            timelineCat = pillBtn.dataset.tlCat || "all";
            for (const b of document.querySelectorAll("[data-tl-cat]")) {
                b.classList.toggle("active", b === pillBtn);
            }
            renderSnapshotTimeline();
        });
    }

    byId("snap-capture-btn")?.addEventListener("click", (ev) => void withBusy("snapshots", ev.currentTarget, async () => {
        const label = byId("snap-label-input").value.trim() || `Snapshot ${new Date().toLocaleDateString()}`;
        const rp = byId("snap-restore-point").checked;
        show("snapshots-status", "Capturing 6-domain system snapshot in parallel…");
        try {
            const [, msg] = await invoke("snapshots_capture", { label, createRestorePoint: rp });
            byId("snap-label-input").value = "";
            await loadSnapshots();
            show("snapshots-status", msg);
            toast(msg, "ok");
        } catch (err) { show("snapshots-status", String(err)); }
    }));

    byId("snap-diff-btn")?.addEventListener("click", (ev) => void withBusy("snapshots", ev.currentTarget, async () => {
        const beforeId = byId("snap-before").value;
        const afterId = byId("snap-after").value;
        if (!beforeId) { show("snapshots-status", "Capture at least one snapshot first."); return; }
        show("snapshots-status", "Comparing snapshots across 6 system domains…");
        try {
            const d = await invoke("snapshots_diff", { beforeId, afterId: afterId === "__LIVE__" ? null : afterId });
            const categories = [
                ["Apps", "📦", d.apps],
                ["Startup", "🚀", d.startup],
                ["Services", "⚙️", d.services],
                ["Drivers", "🧩", d.drivers || { added: [], removed: [], changed: [] }],
                ["Hosts", "🌐", d.hosts],
                ["Network", "📡", d.network]
            ];
            const lines = [`=== DIFF: ${d.beforeLabel} → ${d.afterLabel} (${d.totalChanges} total changes) ===`];
            const visual = byId("snap-diff-visual");
            if (visual) visual.replaceChildren();
            for (const [title, icon, cat] of categories) {
                const count = cat.added.length + cat.removed.length + cat.changed.length;
                if (!count) continue;
                lines.push(`\n[${title}] (+${cat.added.length} / -${cat.removed.length} / ~${cat.changed.length})`);
                for (const x of cat.added) lines.push(`  + ${x.key}: ${x.after}`);
                for (const x of cat.removed) lines.push(`  - ${x.key}: ${x.before}`);
                for (const x of cat.changed) lines.push(`  ~ ${x.key}: ${x.before}  ==>  ${x.after}`);

                if (visual) {
                    const card = element("div", "snap-diff-card");
                    const head = element("div", "mod-card-head");
                    head.append(element("strong", "", `${icon} ${title}`), pill(`+${cat.added.length} / -${cat.removed.length} / ~${cat.changed.length}`, "warn"));
                    card.append(head);
                    for (const x of cat.added) card.append(element("div", "snap-diff-line diff-add", `+ ${x.key}: ${x.after ?? ""}`));
                    for (const x of cat.removed) card.append(element("div", "snap-diff-line diff-rem", `- ${x.key}: ${x.before ?? ""}`));
                    for (const x of cat.changed) card.append(element("div", "snap-diff-line diff-chg", `~ ${x.key}: ${x.before ?? ""} → ${x.after ?? ""}`));
                    visual.append(card);
                }
            }
            if (d.totalChanges === 0) {
                lines.push("\nNo differences detected across apps, startup, services, drivers, hosts, or network.");
                if (visual) visual.append(element("div", "mod-card", `✅ No differences detected between '${d.beforeLabel}' and '${d.afterLabel}'.`));
            }
            byId("snap-diff-output").textContent = lines.join("\n");
            show("snapshots-status", `Diff complete: ${d.totalChanges} change(s).`);
        } catch (err) { show("snapshots-status", String(err)); }
    }));

    byId("snap-export-btn")?.addEventListener("click", (ev) => void withBusy("snapshots-export", ev.currentTarget, async () => {
        const text = (byId("snap-diff-output")?.textContent || "").trim();
        if (!text || text.startsWith("Select two snapshots")) {
            show("snapshots-status", "Run a snapshot diff first before exporting.");
            return;
        }
        try {
            const saved = await invoke("snapshots_export", { markdown: "```text\n" + text + "\n```\n" });
            if (saved) { show("snapshots-status", `Exported diff to ${saved}`); toast("Diff exported", "ok"); }
        } catch (err) { show("snapshots-status", String(err)); }
    }));

    // =========================================================================
    // 6. SSH HOSTS & CERTIFICATES (Native Crypt32 + Tabs + Expiry Filter)
    // =========================================================================
    let sshData = null;
    let sshActiveTab = "all";
    let sshCertFilter = "all";

    function applySshTabVisibility() {
        const setVis = (id, vis) => { const el = byId(id); if (el) el.hidden = !vis; };
        setVis("ssh-sec-hosts", sshActiveTab === "all" || sshActiveTab === "hosts");
        setVis("ssh-sec-keys", sshActiveTab === "all" || sshActiveTab === "keys");
        setVis("ssh-sec-certs", sshActiveTab === "all" || sshActiveTab === "certs");
    }

    function renderSshCertsTable() {
        if (!sshData) return;
        const certsBody = byId("ssh-certs-rows");
        if (!certsBody) return;
        certsBody.replaceChildren();
        const filtered = sshData.certs.filter((c) => {
            if (sshCertFilter === "expired") return c.status === "expired";
            if (sshCertFilter === "expiring") return c.status === "expired" || c.daysRemaining <= 90;
            return true;
        });
        if (!filtered.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No certificates matching current expiry filter.");
            td.colSpan = 6;
            tr.append(td);
            certsBody.append(tr);
            return;
        }
        for (const c of filtered) {
            const tr = document.createElement("tr");
            const thumb = c.thumbprint || "";
            const thumbTd = element("td", "mod-mono mod-click-copy", thumb ? thumb.slice(0, 14) + "…" : "—");
            if (thumb) {
                thumbTd.title = `Click to copy full thumbprint: ${thumb}`;
                thumbTd.addEventListener("click", () => {
                    navigator.clipboard?.writeText(thumb).then(() => toast("Copied certificate thumbprint", "ok")).catch(() => {});
                });
            }
            tr.append(
                (() => { const td = document.createElement("td"); td.append(pill(c.status === "expired" ? "EXPIRED" : `${c.daysRemaining}d`, c.status === "expired" || c.status === "critical" ? "crit" : c.status === "warning" ? "warn" : "ok")); return td; })(),
                element("td", "", c.store),
                element("td", "", c.subject),
                element("td", "mod-card-sub", c.issuer || "—"),
                element("td", "", c.notAfter),
                thumbTd
            );
            certsBody.append(tr);
        }
    }

    async function loadSshCerts() {
        await withBusy("ssh-load", byId("ssh-refresh-btn"), async () => {
            show("ssh-status", "Reading ~/.ssh/config, keys, and Windows Crypt32 certificate stores…");
            try {
                const data = await invoke("ssh_certs_state");
                sshData = data;
                const hostsEl = byId("ssh-hosts-grid");
                hostsEl.replaceChildren();
                if (!data.hosts.length) {
                    hostsEl.append(element("div", "mod-card", `No hosts defined in ${data.configPath}. Expand "Add SSH Host" above to create one.`));
                } else {
                    for (const h of data.hosts) {
                        const card = element("div", "mod-card");
                        const head = element("div", "mod-card-head");
                        head.append(element("strong", "", `🖥️ ${h.alias}`), pill(`:${h.port}`, "neutral"));
                        const acts = element("div", "panel-actions");
                        const launch = actionButton("SSH Launch", () => {
                            invoke("ssh_certs_action", { action: { kind: "launch_ssh", alias: h.alias } })
                                .then((m) => show("ssh-status", m))
                                .catch((e) => show("ssh-status", String(e)));
                        });
                        launch.className = "console-clear-btn btn-accent-action";
                        const test = actionButton("Test TCP", () => void withBusy(`ssh-test-${h.alias}`, test, async () => {
                            try {
                                const msg = await invoke("ssh_certs_action", { action: { kind: "test_host", host_name: h.hostName, port: h.port } });
                                show("ssh-status", msg);
                                toast(msg, msg.includes("Reachable") ? "ok" : "warn");
                            } catch (e) { show("ssh-status", String(e)); }
                        }));
                        const del = actionButton("Delete", async () => {
                            if (!(await confirmDashboardAction(`Delete SSH Host '${h.alias}'?`, `Remove Host '${h.alias}' from ~/.ssh/config?`, "Delete"))) return;
                            await withBusy("ssh-mut", del, async () => {
                                try {
                                    const msg = await invoke("ssh_certs_action", { action: { kind: "delete_host", alias: h.alias } });
                                    await loadSshCerts();
                                    show("ssh-status", msg);
                                } catch (e) { show("ssh-status", String(e)); }
                            });
                        });
                        del.className = "console-clear-btn btn-danger";
                        acts.append(launch, test, del);
                        const meta = `${h.user ? h.user + "@" : ""}${h.hostName}${h.identityFile ? " · " + h.identityFile : ""}${h.proxyJump ? " · via " + h.proxyJump : ""}`;
                        card.append(head, element("div", "mod-card-sub", meta), acts);
                        hostsEl.append(card);
                    }
                }
                const keysEl = byId("ssh-keys-list");
                keysEl.replaceChildren();
                for (const k of data.keys) {
                    const row = element("div", "mod-card");
                    const head = element("div", "mod-card-head");
                    const copy = actionButton("Copy Public Key", async () => {
                        try {
                            await navigator.clipboard.writeText(k.publicKey);
                            show("ssh-status", `Copied ${k.name}`);
                            toast(`Copied ${k.name}`, "ok");
                        } catch {
                            show("ssh-status", "Clipboard access is unavailable.");
                        }
                    });
                    head.append(element("strong", "", `🔑 ${k.name} (${k.keyType})`), copy);
                    row.append(head, element("div", "mod-card-sub mod-mono", k.publicKey.slice(0, 96) + (k.publicKey.length > 96 ? "…" : "")));
                    keysEl.append(row);
                }
                renderSshCertsTable();
                applySshTabVisibility();
                show("ssh-status", `${data.hosts.length} SSH host(s) · ${data.keys.length} key(s) · ${data.certs.length} certificate(s).`);
            } catch (err) { show("ssh-status", String(err)); }
        });
    }

    for (const btn of document.querySelectorAll("[data-ssh-tab]")) {
        btn.addEventListener("click", () => {
            sshActiveTab = btn.dataset.sshTab;
            for (const b of document.querySelectorAll("[data-ssh-tab]")) b.classList.toggle("active", b === btn);
            applySshTabVisibility();
        });
    }
    for (const btn of document.querySelectorAll("[data-cert-filter]")) {
        btn.addEventListener("click", () => {
            sshCertFilter = btn.dataset.certFilter;
            for (const b of document.querySelectorAll("[data-cert-filter]")) b.classList.toggle("active", b === btn);
            renderSshCertsTable();
        });
    }
    byId("ssh-refresh-btn")?.addEventListener("click", () => void loadSshCerts());
    byId("ssh-host-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        await withBusy("ssh-mut", submitBtn, async () => {
            try {
                const msg = await invoke("ssh_certs_action", {
                    action: {
                        kind: "save_host",
                        host: {
                            alias: f.alias.value,
                            hostName: f.hostName.value,
                            user: f.user.value,
                            port: numOr(f.port.value, 22),
                            identityFile: f.identityFile.value,
                            proxyJump: f.proxyJump?.value || ""
                        }
                    }
                });
                f.reset();
                await loadSshCerts();
                show("ssh-status", msg);
            } catch (err) { show("ssh-status", String(err)); }
        });
    });
    byId("ssh-keygen-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        const name = await askDashboard("Generate ED25519 SSH Key", "Enter key filename inside ~/.ssh/", { label: "Filename", value: "id_ed25519_corewatch" });
        if (!name) return;
        await withBusy("ssh-mut", btn, async () => {
            try {
                const msg = await invoke("ssh_certs_action", { action: { kind: "generate_key", name, comment: "corewatch" } });
                await loadSshCerts();
                show("ssh-status", msg);
            } catch (err) { show("ssh-status", String(err)); }
        });
    });

    // =========================================================================
    // 7. BACKUP & FOLDER SYNC (ROBOCOPY)
    // =========================================================================
    function renderBackup(data) {
        const grid = byId("backup-jobs-grid");
        grid.replaceChildren();
        if (!data.jobs.length) {
            grid.append(element("div", "mod-card", "No backup sync jobs yet. Expand \"Create Backup Job\" above to configure Robocopy sync."));
        } else {
            for (const j of data.jobs) {
                const card = element("div", "mod-card");
                const head = element("div", "mod-card-head");
                const badges = element("div", "panel-actions");
                badges.append(pill(j.mode.toUpperCase(), j.mode === "mirror" ? "warn" : "ok"));
                if (j.mode === "mirror" && j.versioning) {
                    badges.append(pill("🛡️ VERSIONED", "ok"));
                }
                head.append(element("strong", "", `💾 ${j.name}`), badges);
                const acts = element("div", "panel-actions");
                const dry = actionButton("Dry-Run", () => void runBackupAction({ kind: "run_job", id: j.id, dry_run: true }, dry));
                const run = actionButton("Run Sync", async () => {
                    if (j.mode === "mirror") {
                        const vaultNote = j.versioning
                            ? "\n\n🛡️ Versioning is ON: deleted or overwritten destination files will be saved to _CoreWatch_Previous first."
                            : "";
                        const ok = await confirmDashboardAction(
                            `Run Mirror Sync '${j.name}'?`,
                            `Direction: ${j.source}  →  ${j.destination}\n\nRobocopy /MIR will DELETE files in '${j.destination}' that do not exist in '${j.source}'.${vaultNote}`,
                            "Run Mirror"
                        );
                        if (!ok) return;
                    }
                    await runBackupAction({ kind: "run_job", id: j.id, dry_run: false }, run);
                });
                run.className = "console-clear-btn btn-accent-action";
                const openSrc = actionButton("📂 Src", () => void runBackupAction({ kind: "open_folder", path: j.source }, openSrc));
                const openDst = actionButton("📂 Dest", () => void runBackupAction({ kind: "open_folder", path: j.destination }, openDst));
                const del = actionButton("Delete", async () => {
                    if (!(await confirmDashboardAction(`Delete Backup Job '${j.name}'?`, "Remove this sync job configuration? Files on disk will not be touched.", "Delete"))) return;
                    await runBackupAction({ kind: "delete_job", id: j.id }, del);
                });
                del.className = "console-clear-btn btn-danger";
                acts.append(dry, run, openSrc, openDst, del);
                card.append(
                    head,
                    element("div", "mod-card-sub", `${j.source}  →  ${j.destination}`),
                    element("div", "mod-card-sub", j.excludes.length ? `Exclude: ${j.excludes.join(", ")}` : "No excluded folders"),
                    element("div", "mod-card-sub", j.lastStatus ? `Last: ${j.lastStatus}` : "Never run"),
                    acts
                );
                grid.append(card);
            }
        }
        const pre = byId("backup-history-log");
        pre.textContent = data.history.length
            ? data.history.map((h) => `[${fmtTime(h.timestampMs)}] ${h.jobName}: ${h.summary}\n${h.outputTail}`).join("\n\n---\n\n")
            : "";
    }

    async function runBackupAction(action, btn = null) {
        return withBusy("backup", btn, async () => {
            show("backup-status", "Running backup operation…");
            try {
                const [next, msg] = await invoke("backup_action", { action });
                renderBackup(next);
                show("backup-status", msg);
                return true;
            } catch (err) {
                show("backup-status", String(err));
                toast(String(err), "crit");
                return false;
            }
        });
    }

    async function loadBackup() {
        try { renderBackup(await invoke("backup_state")); }
        catch (err) { show("backup-status", String(err)); }
    }

    for (const btn of document.querySelectorAll("[data-backup-excl]")) {
        btn.addEventListener("click", () => {
            const input = byId("backup-excludes-input");
            if (!input) return;
            const kind = btn.dataset.backupExcl;
            if (kind === "dev") input.value = "node_modules, target, .git, bin, obj, dist, __pycache__, .venv";
            else if (kind === "media") input.value = "*.tmp, *.cache, Thumbs.db, desktop.ini";
            else input.value = "";
        });
    }
    byId("backup-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        const ok = await runBackupAction({
            kind: "save_job",
            job: {
                id: "",
                name: f.name.value,
                source: f.source.value,
                destination: f.destination.value,
                mode: f.mode.value,
                versioning: Boolean(f.versioning?.checked),
                excludes: f.excludes.value.split(",").map((s) => s.trim()).filter(Boolean),
                lastRunMs: null,
                lastStatus: null
            }
        }, submitBtn);
        if (ok) f.reset();
    });
    byId("backup-clear-history")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Clear Backup History?", "Clear all recorded Robocopy execution logs?", "Clear"))) return;
        await runBackupAction({ kind: "clear_history" }, btn);
    });
    for (const [btnId, inputId] of [["backup-browse-src", "backup-src-input"], ["backup-browse-dst", "backup-dst-input"]]) {
        byId(btnId)?.addEventListener("click", (ev) => void withBusy("backup-browse", ev.currentTarget, async () => {
            const cur = byId(inputId)?.value || "";
            const picked = await invoke("pick_folder", { initial: cur }).catch(() => null);
            if (picked) byId(inputId).value = picked;
        }));
    }

    // =========================================================================
    // 8. SECURITY & REPAIR TOOLKIT (Score, TPM/RDP, PATH Audit, Temp Bloat)
    // =========================================================================
    async function loadSecurity() {
        await withBusy("security-audit", byId("security-refresh-btn"), async () => {
            show("security-status", "Auditing Windows security posture, PATH integrity & %TEMP% bloat…");
            try {
                const data = await invoke("security_audit");
                const kpi = byId("security-kpi");
                const missingPath = (data.pathAudit || []).filter((p) => !p.exists).length;
                const dupPath = (data.pathAudit || []).filter((p) => p.duplicate).length;
                if (kpi) {
                    const scoreTone = data.score >= 85 ? "ok" : data.score >= 65 ? "warn" : "crit";
                    kpi.replaceChildren(
                        kpiChip("Posture Score", `${data.score}/100`, scoreTone),
                        kpiChip("Session", data.isAdmin ? "Administrator" : "Standard User", data.isAdmin ? "ok" : "warn"),
                        kpiChip("%TEMP% Bloat", `${fmtBytes(data.tempBloatBytes)} (${data.tempFileCount} files)`, data.tempBloatBytes > 1024 ** 3 ? "warn" : "ok"),
                        kpiChip("PATH Audit", missingPath || dupPath ? `${missingPath} missing · ${dupPath} dup` : `${data.pathEntries.length} clean`, missingPath || dupPath ? "warn" : "ok")
                    );
                }
                const acCard = byId("security-anticheat-card");
                if (acCard) {
                    acCard.replaceChildren();
                    const acHead = element("div", "mod-card-head");
                    acHead.append(
                        element("strong", "", "🎮 Anti-Cheat Readiness Check (Vanguard · FACEIT · EA · BattlEye · EAC)"),
                        pill(data.antiCheatReady ? "READY" : "BLOCKED", data.antiCheatReady ? "ok" : "crit")
                    );
                    const pillsRow = element("div", "panel-actions");
                    pillsRow.style.flexWrap = "wrap";
                    pillsRow.style.marginTop = "6px";
                    for (const c of (data.antiCheatChecks || [])) {
                        const tag = pill(`${c.label}: ${c.value}`, c.status);
                        tag.title = c.detail || "";
                        pillsRow.append(tag);
                    }
                    acCard.append(
                        acHead,
                        element("div", "mod-card-sub", data.antiCheatSummary || ""),
                        pillsRow
                    );
                }
                const grid = byId("security-checks-grid");
                grid.replaceChildren();
                for (const c of data.checks) {
                    const card = element("div", "mod-card");
                    const head = element("div", "mod-card-head");
                    head.append(element("strong", "", c.label), pill(c.value, c.status));
                    card.append(head, element("div", "mod-card-sub", c.detail));
                    grid.append(card);
                }
                const pathLines = (data.pathAudit || []).map((p) => {
                    const flags = [!p.exists ? "[MISSING]" : null, p.duplicate ? "[DUPLICATE]" : null].filter(Boolean).join(" ");
                    return `  ${flags ? flags + " " : ""}${p.path}`;
                });
                const defExcl = Array.isArray(data.defenderExclusions) ? data.defenderExclusions : [];
                const defThreats = Array.isArray(data.defenderThreats) ? data.defenderThreats : [];
                byId("security-audit-pre").textContent = [
                    `Proxy: ${data.proxyEnabled ? data.proxyServer : "Disabled"}`,
                    `\nDefender Exclusions (${defExcl.length}):`,
                    ...(defExcl.length ? defExcl.slice(0, 25).map((e) => "  " + e) : ["  (none configured)"]),
                    `\nRecent Defender Threat Detections (${defThreats.length}):`,
                    ...(defThreats.length
                        ? defThreats.map((t) => `  [${t.actionSuccess ? "Resolved" : "Active"}] ${t.time || "—"} · ${t.name}${t.process ? " (" + t.process + ")" : ""}`)
                        : ["  (no recent threat detections)"]),
                    `\nActive hosts entries (${data.hostsEntries.length}):`,
                    ...(data.hostsEntries.length ? data.hostsEntries.map((l) => "  " + l) : ["  (default clean hosts)"]),
                    `\nPATH directories (${data.pathEntries.length} total · ${missingPath} missing · ${dupPath} duplicate):`,
                    ...(pathLines.length ? pathLines.slice(0, 30) : data.pathEntries.slice(0, 20).map((p) => "  " + p))
                ].join("\n");
                show("security-status", `Audit complete · Score ${data.score}/100 (${data.isAdmin ? "Administrator" : "Standard User"}).`);
            } catch (err) { show("security-status", String(err)); }
        });
    }

    byId("security-refresh-btn")?.addEventListener("click", () => void loadSecurity());
    const repairButtons = [...document.querySelectorAll("[data-repair-kind]")];
    const confirmRepairs = {
        reset_winsock: ["Reset Windows Winsock Catalog?", "Resetting Winsock requires a system reboot to take full effect and may briefly interrupt networking."],
        reset_ip_stack: ["Reset TCP/IP Stack (netsh int ip reset)?", "Resets the Windows IPv4/IPv6 network stack and requires a reboot to complete."],
        dism_restore_health: ["Run DISM /RestoreHealth?", "DISM image repair downloads component files via Windows Update and can take several minutes."],
        sfc_scannow: ["Run System File Checker (sfc /scannow)?", "Windows will scan and repair protected system files. This can take several minutes."],
        safe_temp_cleanup: ["Clean Stale %TEMP% Files?", "Safely removes unlocked temporary files older than 24 hours from your user %TEMP% directory."]
    };
    for (const btn of repairButtons) {
        btn.addEventListener("click", async () => {
            const kind = btn.dataset.repairKind;
            if (kind === "open_hosts_notepad") {
                void window.cwApp?.selectView?.("network", "hosts");
                return;
            }
            if (busyKeys.has("security-repair")) return;
            if (confirmRepairs[kind]) {
                const [title, msg] = confirmRepairs[kind];
                if (!(await confirmDashboardAction(title, msg, "Run Repair"))) return;
            }
            await withBusy("security-repair", null, async () => {
                for (const b of repairButtons) b.disabled = true;
                show("security-status", `Running ${btn.textContent}…`);
                try {
                    const out = await invoke("security_repair_action", { action: { kind } });
                    byId("security-repair-output").textContent = out || "Completed.";
                    show("security-status", `${btn.textContent} finished.`);
                    toast(`${btn.textContent} finished`, "ok");
                    if (kind === "safe_temp_cleanup") void loadSecurity();
                } catch (err) {
                    byId("security-repair-output").textContent = String(err);
                    show("security-status", String(err));
                    toast(String(err), "crit");
                } finally {
                    for (const b of repairButtons) b.disabled = false;
                }
            });
        });
    }

    // =========================================================================
    // 9. DOCKER / CONTAINERS, IMAGES & NATIVE SCM DEV SERVICES
    // =========================================================================
    async function loadDocker() {
        await withBusy("docker-load", byId("docker-refresh-btn"), async () => {
            show("docker-status", "Checking Docker/Podman & local developer services…");
            try {
                const data = await invoke("docker_state");
                const cBody = byId("docker-containers-rows");
                cBody.replaceChildren();
                if (!data.runtimeAvailable) {
                    const tr = document.createElement("tr");
                    const td = element("td", "mod-card-sub", data.runtimeError || "Docker / Podman daemon is not running or not installed.");
                    td.colSpan = 5;
                    tr.append(td);
                    cBody.append(tr);
                } else if (!data.containers.length) {
                    const tr = document.createElement("tr");
                    const td = element("td", "mod-card-sub", `Connected to ${data.runtime}: no containers found.`);
                    td.colSpan = 5;
                    tr.append(td);
                    cBody.append(tr);
                } else {
                    for (const c of data.containers) {
                        const tr = document.createElement("tr");
                        const running = c.state.toLowerCase() === "running";
                        const acts = element("div", "panel-actions");
                        const toggleBtn = actionButton(running ? "Stop" : "Start", () => void withBusy("docker-mut", toggleBtn, async () => {
                            let errMsg = null;
                            try { await invoke("docker_action", { action: { kind: running ? "stop" : "start", id: c.id } }); }
                            catch (e) { errMsg = String(e); }
                            await loadDocker();
                            if (errMsg) show("docker-status", errMsg);
                        }));
                        const restartBtn = actionButton("Restart", () => void withBusy("docker-mut", restartBtn, async () => {
                            let errMsg = null;
                            try { await invoke("docker_action", { action: { kind: "restart", id: c.id } }); }
                            catch (e) { errMsg = String(e); }
                            await loadDocker();
                            if (errMsg) show("docker-status", errMsg);
                        }));
                        const logsBtn = actionButton("Logs", () => void withBusy("docker-logs", logsBtn, async () => {
                            try {
                                const out = await invoke("docker_action", { action: { kind: "logs", id: c.id } });
                                byId("docker-logs-pre").textContent = out || "(no logs)";
                            } catch (e) {
                                byId("docker-logs-pre").textContent = String(e);
                                show("docker-status", String(e));
                            }
                        }));
                        const rmBtn = actionButton("Remove", async () => {
                            if (!(await confirmDashboardAction(`Remove container '${c.name}'?`, "Force-remove this container?", "Remove"))) return;
                            await withBusy("docker-mut", rmBtn, async () => {
                                try {
                                    await invoke("docker_action", { action: { kind: "remove_container", id: c.id } });
                                    await loadDocker();
                                } catch (e) { show("docker-status", String(e)); }
                            });
                        });
                        rmBtn.className = "console-clear-btn btn-danger";
                        acts.append(toggleBtn, restartBtn, logsBtn, rmBtn);

                        const portsTd = document.createElement("td");
                        if (c.ports) {
                            for (const seg of c.ports.split(",").map((s) => s.trim()).filter(Boolean)) {
                                const btn = element("button", "mod-port-link", seg);
                                btn.type = "button";
                                btn.title = "Inspect sockets in Tasks & Ports";
                                btn.addEventListener("click", () => void window.cwApp?.openTaskSockets?.());
                                portsTd.append(btn);
                            }
                        } else {
                            portsTd.textContent = "—";
                        }

                        tr.append(
                            element("td", "", c.name),
                            element("td", "", c.image),
                            (() => { const td = document.createElement("td"); td.append(pill(c.state.toUpperCase(), running ? "ok" : "neutral")); return td; })(),
                            portsTd,
                            (() => { const td = document.createElement("td"); td.append(acts); return td; })()
                        );
                        cBody.append(tr);
                    }
                }

                const iBody = byId("docker-images-rows");
                if (iBody) {
                    iBody.replaceChildren();
                    if (!data.images.length) {
                        const tr = document.createElement("tr");
                        const td = element("td", "mod-card-sub", data.runtimeAvailable ? "No local container images found." : "Runtime offline.");
                        td.colSpan = 5;
                        tr.append(td);
                        iBody.append(tr);
                    } else {
                        for (const img of data.images) {
                            const tr = document.createElement("tr");
                            const rmImg = actionButton("Remove", async () => {
                                if (!(await confirmDashboardAction(`Remove image ${img.repository}:${img.tag}?`, "Delete this container image from local storage?", "Remove"))) return;
                                await withBusy("docker-mut", rmImg, async () => {
                                    try {
                                        await invoke("docker_action", { action: { kind: "remove_image", id: img.id } });
                                        await loadDocker();
                                    } catch (e) { show("docker-status", String(e)); }
                                });
                            });
                            rmImg.className = "console-clear-btn btn-danger";
                            tr.append(
                                element("td", "", img.repository),
                                element("td", "", img.tag),
                                element("td", "mod-mono mod-card-sub", img.id),
                                element("td", "", img.size),
                                (() => { const td = document.createElement("td"); td.append(rmImg); return td; })()
                            );
                            iBody.append(tr);
                        }
                    }
                }

                const svcGrid = byId("docker-dev-services");
                svcGrid.replaceChildren();
                if (!data.devServices.length) {
                    svcGrid.append(element("div", "mod-card", "No local developer services (Docker, Postgres, MySQL, Redis, Mongo, Nginx, OpenSSH) installed."));
                } else {
                    for (const s of data.devServices) {
                        const card = element("div", "mod-card");
                        const head = element("div", "mod-card-head");
                        const running = s.status === "Running";
                        head.append(element("strong", "", s.displayName), pill(s.status, running ? "ok" : "crit"));
                        const acts = element("div", "panel-actions");
                        const runSvc = (op, btn) => void withBusy("docker-svc", btn, async () => {
                            try {
                                const msg = await invoke("docker_action", { action: { kind: "service_control", name: s.name, op } });
                                show("docker-status", msg);
                                toast(msg, "ok");
                                await loadDocker();
                            } catch (e) {
                                show("docker-status", String(e));
                                toast(String(e), "crit");
                            }
                        });
                        const toggleSvc = actionButton(running ? "Stop" : "Start", () => runSvc(running ? "stop" : "start", toggleSvc));
                        toggleSvc.className = "console-clear-btn " + (running ? "btn-danger" : "btn-accent-action");
                        const restartSvc = actionButton("Restart", () => runSvc("restart", restartSvc));
                        acts.append(toggleSvc, restartSvc);
                        card.append(
                            head,
                            element("div", "mod-card-sub", `${s.name} · Startup: ${s.startType}${s.pid ? " · PID " + s.pid : ""}`),
                            acts
                        );
                        svcGrid.append(card);
                    }
                }
                show("docker-status", `${data.runtime ? data.runtime + ": " : ""}${data.containers.length} container(s), ${data.images.length} image(s) · ${data.devServices.length} local dev service(s).`);
            } catch (err) { show("docker-status", String(err)); }
        });
    }

    byId("docker-refresh-btn")?.addEventListener("click", () => void loadDocker());
    byId("docker-prune-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Prune Unused Docker Data?", "Remove stopped containers, dangling images, and unused networks?", "Prune"))) return;
        await withBusy("docker-mut", btn, async () => {
            try {
                const out = await invoke("docker_action", { action: { kind: "prune_system" } });
                byId("docker-logs-pre").textContent = out;
                await loadDocker();
            } catch (err) { show("docker-status", String(err)); }
        });
    });

    // =========================================================================
    // 10. APP CENTER: INSTALLED APPS + UPDATE FLAGS + LAUNCHERS
    // =========================================================================
    let installedApps = [];
    let lastRenderedApps = [];
    let appsFilter = "all";
    let appsShowAll = false;
    const appsSort = { key: "name", dir: 1 };
    const selectedAppIds = new Set();
    let bulkUninstalling = false;
    const isWindowsUninstallEntry = (a) => /^(Machine \(64-bit\)|Machine \(32-bit\)|Current User)\|/.test(String(a?.id || ""));
    const isAppSelectableForBulk = (a) => Boolean(a && !a.isSystem && (a.uninstallString || (a.uninstallerMissing && isWindowsUninstallEntry(a))));

    function normalizeAppKey(raw) {
        return String(raw || "")
            .toLowerCase()
            .replace(/…$/g, "")
            .replace(/\([^)]*\)/g, " ")
            .replace(/[^a-z0-9]+/g, " ")
            .trim();
    }

    function matchUpgradeForApp(app, upgrades) {
        if (!Array.isArray(upgrades) || !upgrades.length) return null;
        const appNorm = normalizeAppKey(app.name);
        if (!appNorm) return null;
        const appCompact = appNorm.replace(/\s+/g, "");
        let best = null;
        for (const u of upgrades) {
            const upNorm = normalizeAppKey(u.name);
            const idTail = (u.id.split(".").pop() || "").toLowerCase().replace(/[^a-z0-9]/g, "");
            const exact = upNorm && appNorm === upNorm;
            const prefix = upNorm.length >= 4 && (appNorm.startsWith(upNorm) || upNorm.startsWith(appNorm));
            const tailMatch = idTail.length >= 4 && appCompact.includes(idTail)
                && (!u.version || !app.version || app.version.startsWith(u.version) || u.version.startsWith(app.version));
            if (exact || prefix || tailMatch) {
                if (!best || (best.ignored && !u.ignored) || exact) {
                    best = u;
                    if (exact && !u.ignored) break;
                }
            }
        }
        return best;
    }

    function isActionableUpgrade(u) {
        return Boolean(u && !u.ignored && !u.skipped && !u.likelyFalsePositive);
    }

    function updateAppCenterBadges(upgrades) {
        const list = Array.isArray(upgrades) ? upgrades : [];
        const actionable = list.filter(isActionableUpgrade).length;
        const tabBadge = byId("appcenter-updates-badge");
        if (tabBadge) {
            tabBadge.textContent = String(actionable);
            tabBadge.hidden = actionable === 0;
        }
        const filterBtn = byId("apps-filter-updates");
        if (filterBtn) {
            filterBtn.textContent = actionable > 0 ? `⬆ Needs Update (${actionable})` : "⬆ Needs Update";
        }
    }

    function renderInstalledApps() {
        const tbody = byId("apps-rows");
        if (!tbody) return;
        const upgrades = lastUpdateScan?.upgrades || [];
        updateAppCenterBadges(upgrades);

        const upgradeByAppId = new Map();
        let needsUpdateCount = 0;
        for (const a of installedApps) {
            const match = matchUpgradeForApp(a, upgrades);
            if (match) {
                upgradeByAppId.set(a.id, match);
                if (isActionableUpgrade(match)) needsUpdateCount++;
            }
        }

        const sysCnt = installedApps.filter((a) => a.isSystem).length;
        const pkgCnt = installedApps.filter((a) => a.source && a.source !== "Windows").length;
        const orphanCnt = installedApps.filter((a) => a.uninstallerMissing).length;
        const orphanBtn = byId("apps-filter-orphaned");
        if (orphanBtn) {
            orphanBtn.textContent = orphanCnt > 0 ? `👻 Orphaned (${orphanCnt})` : "👻 Orphaned";
        }
        const totalKb = installedApps.reduce((acc, a) => acc + (a.estimatedSizeKb || 0), 0);
        const kpi = byId("apps-kpi");
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Total", installedApps.length),
                kpiChip("Needs Update", needsUpdateCount, needsUpdateCount ? "warn" : "ok"),
                kpiChip("Orphaned", orphanCnt, orphanCnt ? "crit" : "ok"),
                kpiChip("User Apps", installedApps.length - sysCnt, "ok"),
                kpiChip("Pkg Manager", pkgCnt, pkgCnt ? "ok" : "neutral"),
                kpiChip("System / Runtimes", sysCnt),
                kpiChip("Est. Footprint", fmtKb(totalKb))
            );
        }
        const q = (byId("apps-search")?.value || "").trim().toLowerCase();
        const list = installedApps.filter((a) => {
            const up = upgradeByAppId.get(a.id);
            if (appsFilter === "updates" && !isActionableUpgrade(up)) return false;
            if (appsFilter === "orphaned" && !a.uninstallerMissing) return false;
            if (appsFilter === "user" && a.isSystem) return false;
            if (appsFilter === "system" && !a.isSystem) return false;
            if (appsFilter === "pkg" && (!a.source || a.source === "Windows")) return false;
            return !q || a.name.toLowerCase().includes(q) || a.publisher.toLowerCase().includes(q)
                || a.version.toLowerCase().includes(q) || (a.source || "").toLowerCase().includes(q)
                || (up && up.id.toLowerCase().includes(q));
        });
        list.sort((a, b) => {
            // Float apps needing an actionable update to the top (demote mismatches/skipped/pinned)
            const aFlag = isActionableUpgrade(upgradeByAppId.get(a.id));
            const bFlag = isActionableUpgrade(upgradeByAppId.get(b.id));
            if (aFlag !== bFlag) return aFlag ? -1 : 1;

            const d = appsSort.dir;
            if (appsSort.key === "size") return ((b.estimatedSizeKb || 0) - (a.estimatedSizeKb || 0)) * d;
            if (appsSort.key === "version") return a.version.localeCompare(b.version) * d;
            if (appsSort.key === "publisher") return a.publisher.localeCompare(b.publisher) * d;
            return a.name.localeCompare(b.name) * d;
        });
        const limit = appsShowAll ? list.length : 300;
        const shownList = list.slice(0, limit);
        lastRenderedApps = shownList;
        const updateBulkBtn = () => {
            const btn = byId("apps-bulk-uninstall-btn");
            if (btn) {
                btn.textContent = bulkUninstalling ? "⏳ Uninstalling…" : `🗑️ Bulk Uninstall (${selectedAppIds.size})`;
                btn.disabled = bulkUninstalling || selectedAppIds.size === 0;
            }
            const selAll = byId("apps-select-all");
            if (selAll) {
                const selectable = shownList.filter(isAppSelectableForBulk);
                const checked = selectable.filter((a) => selectedAppIds.has(a.id)).length;
                selAll.disabled = bulkUninstalling || !selectable.length;
                selAll.checked = selectable.length > 0 && checked === selectable.length;
                selAll.indeterminate = checked > 0 && checked < selectable.length;
            }
        };
        tbody.replaceChildren();
        show("apps-status", `Showing ${Math.min(limit, list.length)} of ${list.length} matching (${installedApps.length} total) installed applications${needsUpdateCount ? ` · ${needsUpdateCount} update(s) ready` : ""}.`);
        for (const a of shownList) {
            const tr = document.createElement("tr");
            const cbTd = document.createElement("td");
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.disabled = bulkUninstalling || !isAppSelectableForBulk(a);
            cb.checked = selectedAppIds.has(a.id);
            cb.setAttribute("aria-label", `Select ${a.name} for bulk uninstall`);
            cb.addEventListener("change", () => {
                if (cb.checked) selectedAppIds.add(a.id);
                else selectedAppIds.delete(a.id);
                updateBulkBtn();
            });
            cbTd.append(cb);
            tr.append(cbTd);
            const up = upgradeByAppId.get(a.id);
            const hasUpdate = isActionableUpgrade(up);
            const isMismatch = Boolean(up && !up.ignored && !up.skipped && up.likelyFalsePositive);
            const acts = element("div", "panel-actions");
            if (hasUpdate) {
                const upBusy = batchUpgrading || upgradingIds.has(up.id);
                const upBtn = actionButton(
                    upgradingIds.has(up.id) ? "⏳ Upgrading…" : "⬆ Upgrade",
                    () => void runPackageUpgrade(up, "apps-status", a.name)
                );
                upBtn.className = "console-clear-btn btn-accent-action";
                upBtn.disabled = upBusy;
                upBtn.title = `Upgrade ${up.id} from ${a.version || up.version} to ${up.available}`;
                acts.append(upBtn);

                const termBtn = actionButton(">_", (ev) => void runInteractiveUpgrade(up, "apps-status", ev.currentTarget));
                termBtn.className = "console-clear-btn btn-tool-ok";
                termBtn.title = `Run interactive WinGet upgrade in terminal for ${up.id}`;
                acts.append(termBtn);
            }
            if (hasUpdate || isMismatch) {
                const skipBtn = actionButton("Skip", (ev) => void runPackageMetaAction(up, { kind: "skip_version", id: up.id, version: up.available }, "apps-status", ev.currentTarget));
                skipBtn.title = `Skip WinGet v${up.available} until a newer version is released`;
                acts.append(skipBtn);

                const pinBtn = actionButton(up.ignored ? "Unpin" : "Pin", (ev) => void runPackageMetaAction(up, { kind: "toggle_ignore", id: up.id, ignored: !up.ignored }, "apps-status", ev.currentTarget));
                pinBtn.title = up.ignored ? `Unpin ${up.id} from updates` : `Pin ${up.id} at current version`;
                acts.append(pinBtn);
            }
            const launchExe = up?.launchTarget || a.launchTarget;
            if (launchExe) {
                const launchBtn = actionButton("▶ Launch", () => {
                    invoke("installed_apps_action", { action: { kind: "launch", target: launchExe } })
                        .then((msg) => {
                            show("apps-status", String(msg));
                            toast(String(msg), "ok");
                        })
                        .catch((e) => {
                            show("apps-status", String(e));
                            toast(String(e), "crit");
                        });
                });
                if (!hasUpdate) launchBtn.className = "console-clear-btn btn-accent-action";
                launchBtn.title = hasUpdate
                    ? `Launch ${a.name} to run its built-in updater (${launchExe})`
                    : `Launch ${a.name} (${launchExe})`;
                acts.append(launchBtn);
            }
            if (a.installLocation) {
                const open = actionButton("📂", () => {
                    invoke("installed_apps_action", { action: { kind: "open_folder", path: a.installLocation } }).catch((e) => show("apps-status", String(e)));
                });
                open.title = a.installLocation;
                open.setAttribute("aria-label", `Open install folder for ${a.name}`);
                acts.append(open);
            }
            if (a.uninstallString) {
                const un = actionButton("Uninstall", async () => {
                    if (!(await confirmDashboardAction(`Uninstall ${a.name}?`, `Uninstall ${a.name} (${a.source})?`, "Uninstall"))) return;
                    await withBusy("apps-uninst", un, async () => {
                        appCenterLog.start(`Uninstalling ${a.name} (${a.source})…`);
                        try {
                            const out = await invoke("installed_apps_action", { action: { kind: "uninstall", id: a.id } });
                            appCenterLog.finish(`Uninstalled ${a.name}`, String(out), true);
                            show("apps-status", String(out));
                            selectedAppIds.delete(a.id);
                            await loadInstalledApps();
                            handlePostUninstallLeftovers([a]);
                        } catch (e) {
                            const msg = String(e);
                            appCenterLog.finish(`Uninstall failed: ${a.name}`, msg, false);
                            show("apps-status", msg);
                            const looksMissing = /cannot find|os error 2|os error 3|not found/i.test(msg);
                            if (looksMissing && isWindowsUninstallEntry(a)) {
                                if (await confirmDashboardAction(
                                    `Remove Stale Entry for ${a.name}?`,
                                    `The uninstaller for ${a.name} could not be found on disk.\n\nRemove the orphaned Windows Uninstall registry entry (${a.id})?`,
                                    "Remove Entry"
                                )) {
                                    try {
                                        const rmOut = await invoke("installed_apps_action", { action: { kind: "remove_stale_entry", id: a.id } });
                                        appCenterLog.finish(`Removed stale entry: ${a.name}`, String(rmOut), true);
                                        show("apps-status", String(rmOut));
                                        selectedAppIds.delete(a.id);
                                        await loadInstalledApps();
                                        handlePostUninstallLeftovers([a]);
                                    } catch (rmErr) {
                                        appCenterLog.finish(`Remove stale entry failed: ${a.name}`, String(rmErr), false);
                                        show("apps-status", String(rmErr));
                                    }
                                }
                            }
                        }
                    });
                });
                un.className = "console-clear-btn btn-danger";
                acts.append(un);
                const termUn = actionButton(">_", async () => {
                    appCenterLog.start(`Opening interactive ${a.source} uninstall terminal for ${a.name}…`);
                    try {
                        const out = await invoke("installed_apps_action", { action: { kind: "uninstall_terminal", id: a.id } });
                        appCenterLog.finish(`Opened fallback uninstaller for ${a.name}`, String(out), true);
                        show("apps-status", String(out));
                    } catch (e) {
                        const msg = String(e);
                        appCenterLog.finish(`Fallback terminal failed: ${a.name}`, msg, false);
                        show("apps-status", msg);
                    }
                });
                termUn.className = "console-clear-btn btn-danger";
                termUn.title = `Open interactive ${a.source} fallback uninstall terminal`;
                acts.append(termUn);
            }
            if (a.uninstallerMissing && isWindowsUninstallEntry(a)) {
                const cleanBtn = actionButton("🧹 Remove Orphaned Entry", async () => {
                    if (!(await confirmDashboardAction(
                        `Remove Orphaned Entry for ${a.name}?`,
                        `The uninstaller and install folder for ${a.name} are missing on disk.\n\nDelete orphaned registry key '${a.id}'?`,
                        "Remove Orphaned Entry"
                    ))) return;
                    appCenterLog.start(`Removing orphaned registry entry for ${a.name}…`);
                    try {
                        const out = await invoke("installed_apps_action", { action: { kind: "remove_stale_entry", id: a.id } });
                        appCenterLog.finish(`Removed orphaned entry: ${a.name}`, String(out), true);
                        show("apps-status", String(out));
                        selectedAppIds.delete(a.id);
                        await loadInstalledApps();
                        handlePostUninstallLeftovers([a]);
                    } catch (e) {
                        appCenterLog.finish(`Remove orphaned entry failed: ${a.name}`, String(e), false);
                        show("apps-status", String(e));
                    }
                });
                cleanBtn.className = "console-clear-btn btn-danger";
                cleanBtn.title = "Uninstaller and install folder are missing on disk — remove orphaned Windows Uninstall registry entry";
                acts.append(cleanBtn);
            }
            const nameTd = document.createElement("td");
            nameTd.append(document.createTextNode(a.name + " "));
            if (a.uninstallerMissing) nameTd.append(pill("👻 Orphaned", "crit"));
            if (hasUpdate) nameTd.append(pill(`⬆ v${up.available}`, "warn"));
            else if (isMismatch) {
                const misPill = pill("⚠ Track Mismatch", "neutral");
                if (up.falsePositiveReason) misPill.title = up.falsePositiveReason;
                nameTd.append(misPill);
            } else if (up?.skipped) {
                const skPill = pill(`⏭ Skipped v${up.available}`, "neutral");
                if (up.falsePositiveReason) skPill.title = up.falsePositiveReason;
                nameTd.append(skPill);
            } else if (up?.ignored) {
                nameTd.append(pill("📌 PINNED", "neutral"));
            }
            if (a.source && a.source !== "Windows") nameTd.append(pill(a.source.toUpperCase(), "ok"));
            if (a.isSystem) nameTd.append(pill("SYSTEM", "neutral"));
            const versionText = hasUpdate ? `${a.version || up.version} → ${up.available}` : (a.version || "—");
            tr.append(
                nameTd,
                element("td", "", versionText),
                element("td", "mod-card-sub", a.publisher || "—"),
                element("td", "", fmtKb(a.estimatedSizeKb)),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
        updateBulkBtn();
        const moreWrap = byId("apps-show-all-wrap");
        if (moreWrap) {
            moreWrap.replaceChildren();
            moreWrap.hidden = list.length <= 300 || appsShowAll;
            if (!moreWrap.hidden) {
                const btn = actionButton(`Show all ${list.length} applications`, () => {
                    appsShowAll = true;
                    renderInstalledApps();
                });
                moreWrap.append(btn);
            }
        }
    }

    async function loadInstalledApps() {
        await withBusy("apps-load", byId("apps-refresh-btn"), async () => {
            show("apps-status", "Reading Windows installed software registry…");
            try {
                installedApps = await invoke("installed_apps_list");
                appsShowAll = false;
                renderInstalledApps();
            } catch (err) { show("apps-status", String(err)); }
        });
    }

    wireSortHeaders("apps-table", appsSort, renderInstalledApps);
    for (const btn of document.querySelectorAll("[data-apps-filter]")) {
        btn.addEventListener("click", () => {
            appsFilter = btn.dataset.appsFilter;
            for (const b of document.querySelectorAll("[data-apps-filter]")) b.classList.toggle("active", b === btn);
            renderInstalledApps();
        });
    }
    byId("apps-refresh-btn")?.addEventListener("click", () => {
        void loadInstalledApps();
        void loadUpdates(true);
        window.dispatchEvent(new CustomEvent("cw-appmgr-refresh"));
    });
    byId("apps-search")?.addEventListener("input", renderInstalledApps);
    byId("apps-select-all")?.addEventListener("change", (ev) => {
        const checked = Boolean(ev.target.checked);
        const visibleRows = lastRenderedApps.filter(isAppSelectableForBulk);
        for (const a of visibleRows) {
            if (checked) selectedAppIds.add(a.id);
            else selectedAppIds.delete(a.id);
        }
        renderInstalledApps();
    });

    function showPendingUninstallBar(stillInstalledApps) {
        const panel = byId("apps-leftovers-panel");
        if (!panel || !stillInstalledApps.length) return;
        panel.hidden = false;
        const names = stillInstalledApps.map((a) => a.name).join(", ");
        const head = element("div", "mod-card-head");
        head.append(
            element("strong", "", `⏳ Uninstaller Running: ${names}`),
            actionButton("✕ Dismiss", () => { panel.hidden = true; panel.replaceChildren(); })
        );
        const sub = element("p", "mod-card-sub", "Finish the app's uninstall wizard first, then click Scan for Leftovers to safely check for remaining folders.");
        const acts = element("div", "panel-actions");
        const scanBtn = actionButton("🔍 Scan for Leftovers", async () => {
            scanBtn.disabled = true;
            await loadInstalledApps();
            const stillPresent = new Set(installedApps.map((x) => x.id));
            const nowRemoved = stillInstalledApps.filter((x) => !stillPresent.has(x.id));
            if (!nowRemoved.length) {
                toast(`${names} still appears installed — finish its uninstall wizard first.`, "info", 3800);
                scanBtn.disabled = false;
                return;
            }
            panel.hidden = true;
            panel.replaceChildren();
            await scanAndShowLeftovers(nowRemoved);
        });
        scanBtn.className = "console-clear-btn btn-accent-action";
        acts.append(scanBtn);
        panel.replaceChildren(head, sub, acts);
    }

    function handlePostUninstallLeftovers(attemptedApps) {
        if (!attemptedApps?.length) return;
        const stillIds = new Set(installedApps.map((x) => x.id));
        const stillInstalled = attemptedApps.filter((a) => stillIds.has(a.id));
        const removed = attemptedApps.filter((a) => !stillIds.has(a.id));
        if (removed.length) {
            // Allow NSIS/Inno background temp cleanup helpers to finish deleting install folders first.
            setTimeout(() => void scanAndShowLeftovers(removed), 1500);
        } else if (stillInstalled.length) {
            showPendingUninstallBar(stillInstalled);
        }
    }

    async function scanAndShowLeftovers(uninstalledApps) {
        const panel = byId("apps-leftovers-panel");
        if (!panel || !uninstalledApps?.length) return;
        const found = [];
        const seenPaths = new Set();
        for (const app of uninstalledApps) {
            try {
                const raw = await invoke("installed_apps_action", {
                    action: {
                        kind: "scan_leftovers",
                        app_name: app.name || "",
                        publisher: app.publisher || "",
                        install_location: app.installLocation || ""
                    }
                });
                const items = JSON.parse(raw || "[]");
                for (const item of items) {
                    const key = String(item.path || "").toLowerCase();
                    if (key && !seenPaths.has(key)) {
                        seenPaths.add(key);
                        found.push({ ...item, appName: app.name });
                    }
                }
            } catch { /* ignore individual scan errors */ }
        }
        if (!found.length) {
            panel.hidden = true;
            panel.replaceChildren();
            return;
        }
        const fmtBytes = (b) => b >= 1024 ** 2 ? `${(b / 1024 ** 2).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`;
        const selectedPaths = new Set(found.map((f) => f.path));
        panel.hidden = false;
        panel.replaceChildren();
        const head = element("div", "mod-card-head");
        const headActs = element("div", "panel-actions");
        headActs.append(
            actionButton("↻ Re-check", () => void scanAndShowLeftovers(uninstalledApps)),
            actionButton("✕ Dismiss", () => { panel.hidden = true; panel.replaceChildren(); })
        );
        head.append(
            element("strong", "", `🧹 Post-Uninstall Leftover Folders (${found.length})`),
            headActs
        );
        const sub = element("p", "mod-card-sub", "Detected folders in AppData / ProgramData / Program Files matching uninstalled app(s). Selected folders are moved safely to the Windows Recycle Bin.");
        const list = document.createElement("div");
        list.style.display = "flex";
        list.style.flexDirection = "column";
        list.style.gap = "4px";
        list.style.margin = "6px 0";
        for (const f of found) {
            const lbl = document.createElement("label");
            lbl.className = "settings-check";
            lbl.style.justifyContent = "space-between";
            const left = document.createElement("span");
            left.style.display = "inline-flex";
            left.style.alignItems = "center";
            left.style.gap = "6px";
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.checked = true;
            cb.addEventListener("change", () => {
                if (cb.checked) selectedPaths.add(f.path);
                else selectedPaths.delete(f.path);
                recycleBtn.disabled = selectedPaths.size === 0;
                recycleBtn.textContent = `🗑️ Move Selected to Recycle Bin (${selectedPaths.size})`;
            });
            left.append(cb, pill(f.rootLabel, "neutral"), element("code", "", f.path));
            lbl.append(left, element("span", "mod-card-sub", fmtBytes(f.sizeBytes || 0)));
            list.append(lbl);
        }
        const acts = element("div", "panel-actions");
        const recycleBtn = actionButton(`🗑️ Move Selected to Recycle Bin (${selectedPaths.size})`, async () => {
            if (!selectedPaths.size) return;
            if (!(await confirmDashboardAction(
                `Recycle ${selectedPaths.size} Leftover Folder(s)?`,
                "Move the selected leftover folders into the Windows Recycle Bin?",
                "Move to Recycle Bin"
            ))) return;
            recycleBtn.disabled = true;
            try {
                const out = await invoke("installed_apps_action", {
                    action: { kind: "recycle_leftovers", paths: [...selectedPaths] }
                });
                appCenterLog.finish("Leftover cleanup", String(out), true);
                show("apps-status", String(out));
                toast(String(out), "ok");
                panel.hidden = true;
                panel.replaceChildren();
            } catch (e) {
                appCenterLog.finish("Leftover cleanup failed", String(e), false);
                toast(String(e), "crit");
                recycleBtn.disabled = false;
            }
        });
        recycleBtn.className = "console-clear-btn btn-danger";
        acts.append(recycleBtn);
        panel.append(head, sub, list, acts);
    }

    byId("apps-bulk-uninstall-btn")?.addEventListener("click", async () => {
        if (bulkUninstalling || !selectedAppIds.size) return;
        const targets = installedApps.filter((a) => selectedAppIds.has(a.id));
        if (!targets.length) return;
        if (!(await confirmDashboardAction(
            `Bulk Uninstall ${targets.length} Application(s)?`,
            `Sequentially uninstall / clean ${targets.length} selected application(s):\n${targets.slice(0, 8).map((t) => `• ${t.name}`).join("\n")}${targets.length > 8 ? `\n• …and ${targets.length - 8} more` : ""}`,
            `Uninstall ${targets.length} App(s)`
        ))) return;
        bulkUninstalling = true;
        renderInstalledApps();
        const completed = [];
        let ok = 0;
        let failed = 0;
        appCenterLog.start(`Starting sequential Bulk Uninstall (${targets.length} apps)…`);
        for (const a of targets) {
            try {
                if (a.uninstallerMissing && isWindowsUninstallEntry(a)) {
                    await invoke("installed_apps_action", { action: { kind: "remove_stale_entry", id: a.id } });
                } else {
                    await invoke("installed_apps_action", { action: { kind: "uninstall", id: a.id } });
                }
                ok++;
                completed.push(a);
                selectedAppIds.delete(a.id);
                appCenterLog.log(`✓ Removed ${a.name}`, "ok");
            } catch (e) {
                failed++;
                appCenterLog.log(`✗ ${a.name}: ${String(e)}`, "err");
            }
        }
        bulkUninstalling = false;
        const summary = `Bulk uninstall finished: ${ok}/${targets.length} succeeded${failed ? `, ${failed} failed` : ""}.`;
        appCenterLog.finish(summary, "", failed === 0);
        show("apps-status", summary);
        await loadInstalledApps();
        if (completed.length) handlePostUninstallLeftovers(completed);
    });

    byId("apps-export-bundle-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        await withBusy("apps-bundle-exp", btn, async () => {
            appCenterLog.start("Exporting WinGet / Scoop / Chocolatey package bundle…");
            try {
                const bundle = await invoke("app_installer_action", { action: { kind: "export_bundle" } });
                const json = JSON.stringify(bundle, null, 2);
                const blob = new Blob([json], { type: "application/json" });
                const url = URL.createObjectURL(blob);
                const a = document.createElement("a");
                const stamp = new Date().toISOString().slice(0, 10);
                a.href = url;
                a.download = `corewatch-apps-bundle-${stamp}.json`;
                document.body.append(a);
                a.click();
                a.remove();
                URL.revokeObjectURL(url);
                const msg = `Exported ${bundle.packages?.length || 0} package(s) to ${a.download}.`;
                appCenterLog.finish("Package bundle exported", msg, true);
                show("apps-status", msg);
                toast(msg, "ok");
            } catch (e) {
                const msg = String(e);
                appCenterLog.finish("Package bundle export failed", msg, false);
                toast(msg, "crit");
            }
        });
    });

    byId("apps-import-bundle-btn")?.addEventListener("click", () => {
        byId("apps-bundle-file")?.click();
    });

    byId("apps-bundle-file")?.addEventListener("change", async (ev) => {
        const file = ev.target.files?.[0];
        ev.target.value = "";
        if (!file) return;
        const panel = byId("apps-bundle-import-panel");
        if (!panel) return;
        try {
            const parsed = JSON.parse(await file.text());
            const pkgs = Array.isArray(parsed?.packages) ? parsed.packages : [];
            if (!pkgs.length) {
                toast("Selected JSON file contains no packages.", "warn");
                return;
            }
            const selectedIdx = new Set(pkgs.map((_, i) => i));
            panel.hidden = false;
            panel.replaceChildren();
            const head = element("div", "mod-card-head");
            head.append(
                element("strong", "", `📥 Package Bundle Import (${pkgs.length} packages${parsed.device ? ` from ${parsed.device}` : ""})`),
                actionButton("✕ Close", () => { panel.hidden = true; panel.replaceChildren(); })
            );
            const grid = document.createElement("div");
            grid.style.display = "grid";
            grid.style.gridTemplateColumns = "repeat(auto-fill, minmax(230px, 1fr))";
            grid.style.gap = "4px 10px";
            grid.style.maxHeight = "180px";
            grid.style.overflowY = "auto";
            grid.style.margin = "6px 0";
            pkgs.forEach((p, idx) => {
                const lbl = document.createElement("label");
                lbl.className = "settings-check";
                const cb = document.createElement("input");
                cb.type = "checkbox";
                cb.checked = true;
                cb.addEventListener("change", () => {
                    if (cb.checked) selectedIdx.add(idx);
                    else selectedIdx.delete(idx);
                    installBtn.disabled = selectedIdx.size === 0;
                    installBtn.textContent = `⬇️ Install Selected (${selectedIdx.size})`;
                });
                lbl.append(cb, pill(String(p.manager || "winget").toUpperCase(), "ok"), document.createTextNode(`${p.name || p.id} `), element("span", "mod-card-sub", p.id));
                grid.append(lbl);
            });
            const acts = element("div", "panel-actions");
            const installBtn = actionButton(`⬇️ Install Selected (${selectedIdx.size})`, async () => {
                const chosen = [...selectedIdx].map((i) => pkgs[i]);
                if (!chosen.length) return;
                const byMgr = new Map();
                for (const p of chosen) {
                    const mgr = String(p.manager || "winget").toLowerCase();
                    if (!byMgr.has(mgr)) byMgr.set(mgr, []);
                    byMgr.get(mgr).push(p.id);
                }
                installBtn.disabled = true;
                appCenterLog.start(`Installing ${chosen.length} package(s) from bundle…`);
                try {
                    for (const [mgr, ids] of byMgr.entries()) {
                        const out = await invoke("app_installer_action", {
                            action: { kind: "install_batch", ids, manager: mgr }
                        });
                        appCenterLog.log(`${mgr}: ${String(out?.summary || out || "done")}`, "ok");
                    }
                    appCenterLog.finish("Bundle install finished", `Processed ${chosen.length} package(s).`, true);
                    toast(`Bundle install finished (${chosen.length} packages).`, "ok");
                    panel.hidden = true;
                    panel.replaceChildren();
                    await loadInstalledApps();
                } catch (e) {
                    appCenterLog.finish("Bundle install failed", String(e), false);
                    toast(String(e), "crit");
                    installBtn.disabled = false;
                }
            });
            installBtn.className = "console-clear-btn btn-accent-action";
            acts.append(installBtn);
            panel.append(head, grid, acts);
        } catch (e) {
            toast(`Invalid bundle JSON: ${String(e)}`, "crit");
        }
    });
    window.addEventListener("cw-apps-changed", () => {
        void loadInstalledApps();
        void loadUpdates(true);
    });

    const appCenterLog = (() => {
        let runningCount = 0;
        const setDrawer = (open) => {
            const drawer = byId("appcenter-log-drawer");
            if (drawer) drawer.hidden = !open;
            const toggle = byId("appcenter-log-toggle");
            if (toggle) toggle.classList.toggle("active", open);
            if (open) {
                window.cwMountMainConsole?.(byId("appcenter-console-host"));
            } else {
                window.cwRestoreMainConsole?.();
            }
        };
        const setBadge = (text, tone) => {
            const badge = byId("appcenter-log-badge");
            if (!badge) return;
            const map = { ok: "diag-ok", warn: "diag-warn", crit: "diag-crit", neutral: "diag-neutral" };
            badge.className = "diag-pill " + (map[tone] || "diag-neutral");
            badge.textContent = text;
        };
        const setMeta = (text) => {
            const meta = byId("appcenter-log-meta");
            if (meta) meta.textContent = text || "";
        };
        const logLines = (text, tone = "info") => {
            if (!text) return;
            const clean = String(text).replace(/\r\n/g, "\n").trimEnd();
            if (!clean) return;
            for (const line of clean.split("\n")) {
                if (line.trim()) window.cwLog?.(line, tone);
            }
        };
        byId("appcenter-log-toggle")?.addEventListener("click", () => {
            const drawer = byId("appcenter-log-drawer");
            setDrawer(Boolean(drawer?.hidden));
        });
        byId("appcenter-log-hide")?.addEventListener("click", () => setDrawer(false));
        return {
            open: () => setDrawer(true),
            isOpen: () => Boolean(byId("appcenter-log-drawer") && !byId("appcenter-log-drawer").hidden),
            setBadge,
            setMeta,
            start(title) {
                runningCount++;
                setDrawer(true);
                setBadge("⏳ Running…", "warn");
                window.cwLog?.(String(title), "info");
            },
            info(text) {
                logLines(text, "info");
            },
            step(text) {
                logLines(text, "info");
            },
            stream(text) {
                logLines(text, "info");
            },
            append: (text) => logLines(text, "info"),
            finish(title, detail = "", ok = true, badgeText = null) {
                runningCount = Math.max(0, runningCount - 1);
                window.cwLog?.(String(title), ok ? "ok" : "crit");
                if (detail && String(detail).trim() && String(detail).trim() !== String(title).trim()) {
                    logLines(detail, ok ? "ok" : "crit");
                }
                if (runningCount > 0) setBadge("⏳ Running…", "warn");
                else {
                    setBadge(badgeText || (ok ? "✅ Done" : "❌ Failed"), ok ? "ok" : "crit");
                    setMeta("");
                }
            }
        };
    })();
    window.cwAppCenterLog = appCenterLog;

    function selectAppMgrPane(pane) {
        const mapped = (pane === "packages" || pane === "catalog") ? "install" : pane;
        const target = ["installed", "updates", "install"].includes(mapped) ? mapped : "installed";
        for (const btn of document.querySelectorAll("[data-appmgr-pane]")) {
            const active = btn.dataset.appmgrPane === target;
            btn.classList.toggle("active", active);
            btn.setAttribute("aria-selected", String(active));
        }
        for (const id of ["installed", "updates", "install"]) {
            const el = byId("appmgr-pane-" + id);
            if (el) el.hidden = id !== target;
        }
        window.dispatchEvent(new CustomEvent("cw-appmgr-pane", { detail: target }));
    }
    for (const btn of document.querySelectorAll("[data-appmgr-pane]")) {
        btn.addEventListener("click", () => selectAppMgrPane(btn.dataset.appmgrPane));
    }
    window.selectAppMgrPane = selectAppMgrPane;

    // =========================================================================
    // 11. UNIFIED UPDATE CENTER (Batch Upgrade + Instant Search + Hide Pinned)
    // =========================================================================
    let lastUpdateScan = null;
    const selectedUpgradeIds = new Set();
    const upgradingIds = new Set();
    const queuedUpgradeIds = new Set();
    const lastUpgradeOutcomes = new Map();
    let batchUpgrading = false;
    let batchCancelRequested = false;
    const batchState = {
        total: 0,
        done: 0,
        activeIndex: 0,
        currentId: "",
        currentName: "",
        verified: 0,
        reboot: 0,
        unchanged: 0,
        failed: 0,
    };
    let updatesScanPromise = null;
    let updatesScanQueued = false;

    const fmtElapsed = (ms) => {
        const s = Math.max(0, Math.round(ms / 1000));
        return s >= 60 ? `${Math.floor(s / 60)}m ${s % 60}s` : `${s}s`;
    };
    const parseUpgradeOutcomeTag = (msg) => {
        const m = String(msg || "").match(/^\[(Verified|Restart required|Version unchanged|Version unavailable)\]/);
        return m ? m[1] : "Verified";
    };

    if (!window.__cwUpdateProgressListening && window.__TAURI__?.event?.listen) {
        window.__cwUpdateProgressListening = true;
        void window.__TAURI__.event.listen("update-center-progress", ({ payload }) => {
            if (!payload || payload.kind !== "log") return;
            appCenterLog.stream(payload.message);
            const prefix = (payload.index && payload.total) ? `[${payload.index}/${payload.total}] ` : "";
            const label = payload.name || payload.id || "";
            const statusLine = label ? `${prefix}${label}: ${payload.message}` : `${prefix}${payload.message}`;
            if (batchUpgrading || upgradingIds.size > 0) {
                appCenterLog.setMeta(statusLine);
                show("updates-status", statusLine);
            }
        }).catch(() => {});
    }

    function updateBatchUpgradeBtn() {
        const btn = byId("updates-upgrade-selected");
        if (btn) {
            btn.disabled = batchUpgrading || selectedUpgradeIds.size === 0;
            btn.textContent = batchUpgrading
                ? `⏳ Upgrading ${batchState.activeIndex}/${batchState.total}…`
                : `⬆️ Upgrade Selected (${selectedUpgradeIds.size})`;
        }
        const cancelBtn = byId("updates-cancel-batch");
        if (cancelBtn) {
            cancelBtn.hidden = !batchUpgrading;
            cancelBtn.disabled = batchCancelRequested;
            cancelBtn.textContent = batchCancelRequested ? "⏳ Stopping after current…" : "⏹ Stop Batch";
        }
        const scanBtn = byId("updates-scan-btn");
        if (scanBtn && scanBtn.isConnected) {
            scanBtn.disabled = Boolean(updatesScanPromise) || batchUpgrading;
        }
        const bar = byId("updates-batch-bar");
        if (bar) {
            bar.hidden = !batchUpgrading;
            if (batchUpgrading) {
                show("updates-batch-label", `Upgrading ${batchState.activeIndex}/${batchState.total}: ${batchState.currentName || batchState.currentId}`);
                const rebootNote = batchState.reboot ? ` · 🔄 ${batchState.reboot} reboot` : "";
                show("updates-batch-counts", `${batchState.done}/${batchState.total} done · ✅ ${batchState.verified}${rebootNote} · ⚠ ${batchState.unchanged} · ❌ ${batchState.failed}`);
                const fill = byId("updates-batch-fill");
                if (fill) {
                    const pct = batchState.total > 0 ? Math.max(4, Math.round((batchState.done / batchState.total) * 100)) : 0;
                    fill.style.width = `${pct}%`;
                }
            }
        }
    }

    function syncUpgradeUiState() {
        if (installedApps.length) renderInstalledApps();
        if (lastUpdateScan) renderUpdatesTable();
        updateAppCenterBadges(lastUpdateScan?.upgrades || []);
        updateBatchUpgradeBtn();
    }

    async function runPackageUpgrade(up, statusTarget, displayName) {
        if (!up?.id) return;
        if (batchUpgrading) {
            toast("Batch upgrade is currently running — please wait for it to finish.", "info");
            return;
        }
        if (upgradingIds.has(up.id)) {
            toast(`${displayName || up.name} is already upgrading…`, "info");
            return;
        }
        upgradingIds.add(up.id);
        syncUpgradeUiState();
        const label = displayName || up.name;
        const startedAt = Date.now();
        show(statusTarget, `Upgrading ${label} (${up.id}) via WinGet…`);
        appCenterLog.start(`Upgrading ${label} (${up.id}) ${up.version || "?"} → ${up.available || "latest"}…`);
        appCenterLog.setMeta(label);
        let ok = false;
        try {
            const msg = await invoke("update_center_action", {
                action: {
                    kind: "upgrade_package",
                    id: up.id,
                    source: up.source || "winget",
                    name: up.name,
                    installed_version: up.version,
                    target_version: up.available,
                    batch_index: null,
                    batch_total: null,
                },
            });
            selectedUpgradeIds.delete(up.id);
            const outcome = parseUpgradeOutcomeTag(msg);
            const tone = outcome === "Verified" ? "ok" : "warn";
            if (outcome === "Verified") lastUpgradeOutcomes.delete(up.id);
            else lastUpgradeOutcomes.set(up.id, { outcome, tone, msg: String(msg) });
            show(statusTarget, msg);
            if (statusTarget !== "updates-status") show("updates-status", msg);
            appCenterLog.finish(
                `Upgrade ${label} — ${outcome} (${fmtElapsed(Date.now() - startedAt)})`,
                String(msg),
                outcome === "Verified" || outcome === "Restart required"
            );
            toast(msg, tone, tone === "ok" ? 2800 : 5200);
            ok = true;
        } catch (e) {
            const err = String(e);
            lastUpgradeOutcomes.set(up.id, { outcome: "Failed", tone: "crit", msg: err });
            show(statusTarget, err);
            if (statusTarget !== "updates-status") show("updates-status", err);
            appCenterLog.finish(`Upgrade failed: ${label} (${fmtElapsed(Date.now() - startedAt)})`, err, false);
            toast(err, "warn", 5000);
        } finally {
            upgradingIds.delete(up.id);
            syncUpgradeUiState();
        }
        if (ok) {
            await Promise.all([loadUpdates(true), loadInstalledApps()]);
        }
    }

    async function runInteractiveUpgrade(up, statusTarget, btn) {
        if (!up?.id) return;
        await withBusy(`interactive:${up.id}`, btn, async () => {
            appCenterLog.start(`Interactive terminal upgrade: ${up.id}`);
            try {
                const msg = await invoke("update_center_action", { action: { kind: "upgrade_interactive", id: up.id, source: up.source || "winget" } });
                show(statusTarget, msg);
                appCenterLog.finish(`Launched interactive upgrade for ${up.id}`, String(msg), true);
                toast(msg, "info");
            } catch (e) {
                const err = String(e);
                show(statusTarget, err);
                appCenterLog.finish(`Interactive upgrade failed: ${up.id}`, err, false);
                toast(err, "crit");
            }
        });
    }

    async function runPackageMetaAction(up, action, statusTarget, btn) {
        if (!up?.id) return;
        await withBusy(`meta:${up.id}`, btn, async () => {
            try {
                const msg = await invoke("update_center_action", { action });
                if (action.kind === "skip_version") {
                    up.skipped = true;
                    selectedUpgradeIds.delete(up.id);
                } else if (action.kind === "unskip_version") {
                    up.skipped = false;
                } else if (action.kind === "toggle_ignore") {
                    up.ignored = Boolean(action.ignored);
                    if (up.ignored) selectedUpgradeIds.delete(up.id);
                }
                if (msg) {
                    show(statusTarget, msg);
                    toast(msg, "ok");
                }
                syncUpgradeUiState();
            } catch (e) {
                const err = String(e);
                show(statusTarget, err);
                toast(err, "crit");
            }
        });
    }

    function renderUpdatesTable() {
        if (!lastUpdateScan) return;
        const data = lastUpdateScan;
        const q = (byId("updates-search")?.value || "").trim().toLowerCase();
        const hidePinned = Boolean(byId("updates-hide-pinned")?.checked);
        const showSkipped = Boolean(byId("updates-show-skipped")?.checked);
        const actionableCount = data.upgrades.filter(isActionableUpgrade).length;
        const mismatchCount = data.upgrades.filter((u) => !u.ignored && !u.skipped && u.likelyFalsePositive).length;
        const skippedCount = data.upgrades.filter((u) => u.skipped && !u.ignored).length;
        const pinnedCount = data.upgrades.filter((u) => u.ignored).length;
        const kpi = byId("updates-kpi");
        if (kpi) {
            const chips = [kpiChip("Upgrades", actionableCount, actionableCount ? "warn" : "ok")];
            if (mismatchCount) chips.push(kpiChip("Track Mismatch", mismatchCount, "neutral"));
            chips.push(
                kpiChip("Skipped", skippedCount),
                kpiChip("Pinned", pinnedCount),
                kpiChip("Selected", selectedUpgradeIds.size, selectedUpgradeIds.size ? "ok" : "")
            );
            kpi.replaceChildren(...chips);
        }
        const filtered = data.upgrades
            .filter((u) =>
                (!hidePinned || !u.ignored)
                && (showSkipped || !u.skipped)
                && (!q || u.name.toLowerCase().includes(q) || u.id.toLowerCase().includes(q))
            )
            .sort((a, b) => {
                const rank = (u) => (u.ignored || u.skipped) ? 2 : u.likelyFalsePositive ? 1 : 0;
                return rank(a) - rank(b);
            });
        const selectAll = byId("updates-select-all");
        if (selectAll) {
            const selectable = filtered.filter((u) => isActionableUpgrade(u) && !upgradingIds.has(u.id));
            const checkedCount = selectable.filter((u) => selectedUpgradeIds.has(u.id)).length;
            selectAll.disabled = !selectable.length || batchUpgrading;
            selectAll.checked = selectable.length > 0 && checkedCount === selectable.length;
            selectAll.indeterminate = checkedCount > 0 && checkedCount < selectable.length;
        }
        const tbody = byId("updates-rows");
        tbody.replaceChildren();
        if (!filtered.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", data.wingetError || (data.upgrades.length ? "No upgrades match the current filter." : "All tracked WinGet, Chocolatey & Scoop packages appear up to date."));
            td.colSpan = 6;
            tr.append(td);
            tbody.append(tr);
            updateBatchUpgradeBtn();
            return;
        }
        for (const u of filtered) {
            const tr = document.createElement("tr");
            const actionable = isActionableUpgrade(u);
            const isMismatch = !u.ignored && !u.skipped && Boolean(u.likelyFalsePositive);
            const isUpgrading = upgradingIds.has(u.id);
            const isQueued = queuedUpgradeIds.has(u.id);
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.disabled = !actionable || isUpgrading || isQueued || batchUpgrading;
            cb.checked = actionable && selectedUpgradeIds.has(u.id);
            cb.setAttribute("aria-label", `Select ${u.name} for upgrade`);
            cb.addEventListener("change", () => {
                if (cb.checked) selectedUpgradeIds.add(u.id);
                else selectedUpgradeIds.delete(u.id);
                renderUpdatesTable();
            });
            const acts = element("div", "panel-actions");
            if (!u.ignored && !u.skipped) {
                const upLabel = isUpgrading
                    ? ((batchUpgrading && batchState.currentId === u.id) ? `⏳ ${batchState.activeIndex}/${batchState.total}…` : "⏳ Upgrading…")
                    : isQueued
                        ? "🕒 Queued"
                        : (isMismatch ? "Force Upgrade" : "Upgrade");
                const up = actionButton(
                    upLabel,
                    () => void runPackageUpgrade(u, "updates-status", u.name)
                );
                up.disabled = isUpgrading || isQueued || batchUpgrading;
                if (actionable && !isQueued) up.className = "console-clear-btn btn-accent-action";
                acts.append(up);

                const termBtn = actionButton(">_", (ev) => void runInteractiveUpgrade(u, "updates-status", ev.currentTarget));
                termBtn.className = "console-clear-btn btn-tool-ok";
                termBtn.title = `Run interactive WinGet upgrade in terminal for ${u.id}`;
                acts.append(termBtn);

                const skipBtn = actionButton(`Skip v${u.available}`, (ev) => void runPackageMetaAction(u, { kind: "skip_version", id: u.id, version: u.available }, "updates-status", ev.currentTarget));
                skipBtn.title = `Skip v${u.available} until WinGet publishes a newer version`;
                acts.append(skipBtn);
            } else if (u.skipped && !u.ignored) {
                const unskipBtn = actionButton("Unskip", (ev) => void runPackageMetaAction(u, { kind: "unskip_version", id: u.id }, "updates-status", ev.currentTarget));
                acts.append(unskipBtn);
            }
            if (u.launchTarget) {
                const launchBtn = actionButton("▶ Launch", () => {
                    invoke("update_center_action", { action: { kind: "launch", target: u.launchTarget } })
                        .then((msg) => {
                            show("updates-status", String(msg));
                            toast(String(msg), "ok");
                        })
                        .catch((e) => {
                            show("updates-status", String(e));
                            toast(String(e), "crit");
                        });
                });
                launchBtn.title = `Launch ${u.name} to update inside the app (${u.launchTarget})`;
                acts.append(launchBtn);
            }
            const pinBtn = actionButton(u.ignored ? "Unpin" : "Pin", (ev) => void runPackageMetaAction(u, { kind: "toggle_ignore", id: u.id, ignored: !u.ignored }, "updates-status", ev.currentTarget));
            acts.append(pinBtn);

            const nameTd = document.createElement("td");
            const nameHead = element("div", "panel-actions");
            nameHead.append(element("span", "", u.name));
            if (u.source && u.source !== "winget") nameHead.append(pill(u.source.toUpperCase(), "ok"));
            else nameHead.append(pill("WINGET", "neutral"));
            if (isQueued) nameHead.append(pill("Queued", "neutral"));
            nameTd.append(nameHead);
            if (u.falsePositiveReason) {
                nameTd.append(element("div", "mod-card-sub", `⚠ ${u.falsePositiveReason}`));
            }
            const outInfo = lastUpgradeOutcomes.get(u.id);
            if (outInfo) {
                const sub = element("div", "mod-card-sub");
                const op = pill(`${outInfo.outcome} (${u.source || "winget"})`, outInfo.tone);
                op.title = outInfo.msg;
                sub.append(op, document.createTextNode(` — ${outInfo.msg}`));
                nameTd.append(sub);
            }
            const availTd = document.createElement("td");
            if (u.ignored) {
                availTd.append(pill("PINNED", "neutral"));
            } else if (u.skipped) {
                availTd.append(pill(`SKIPPED v${u.available}`, "neutral"));
            } else if (isMismatch) {
                const mp = pill(`⚠ ${u.available} (Mismatch)`, "neutral");
                if (u.falsePositiveReason) mp.title = u.falsePositiveReason;
                availTd.append(mp);
            } else {
                availTd.append(pill(u.available, "ok"));
            }
            tr.append(
                (() => { const td = document.createElement("td"); td.append(cb); return td; })(),
                nameTd,
                element("td", "mod-card-sub mod-mono", u.id),
                element("td", "", u.version),
                availTd,
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
        updateBatchUpgradeBtn();
    }

    function buildWindowsUpdateCard(wu) {
        const wuCard = element("div", "mod-card");
        const wuHead = element("div", "mod-card-head");
        const wuBadges = element("div", "panel-actions");
        if (!wu || !wu.available) {
            wuBadges.append(pill("Unavailable", "crit"));
        } else if (wu.rebootRequired) {
            wuBadges.append(pill("Reboot Required", "crit"));
        } else if (wu.pending?.length) {
            wuBadges.append(pill(`${wu.pending.length} Pending`, "warn"));
        } else {
            wuBadges.append(pill("Up to Date", "ok"));
        }
        const liveBtn = actionButton("↻ Check Live", () => void withBusy("wu-live-check", liveBtn, async () => {
            show("updates-status", "Checking Windows Update online (read-only)…");
            appCenterLog.start("Checking Windows Update online (read-only)…");
            try {
                const raw = await invoke("update_center_action", { action: { kind: "check_windows_updates", online: true } });
                const fresh = JSON.parse(raw || "{}");
                if (lastUpdateScan) lastUpdateScan.windowsUpdate = fresh;
                const oldCard = wuCard;
                if (oldCard.parentElement) oldCard.replaceWith(buildWindowsUpdateCard(fresh));
                const pendingCnt = fresh?.pending?.length || 0;
                const msg = fresh?.available
                    ? (fresh.rebootRequired
                        ? `Windows Update: reboot required (${pendingCnt} pending).`
                        : pendingCnt > 0
                            ? `Windows Update: ${pendingCnt} pending update(s) found.`
                            : "Windows Update: up to date.")
                    : `Windows Update check unavailable: ${fresh?.error || "unknown error"}`;
                show("updates-status", msg);
                appCenterLog.finish("Windows Update check complete", msg, Boolean(fresh?.available));
                toast(msg, fresh?.available ? (fresh.rebootRequired ? "crit" : pendingCnt > 0 ? "warn" : "ok") : "crit", 4500);
            } catch (e) {
                const err = String(e);
                show("updates-status", err);
                appCenterLog.finish("Windows Update check failed", err, false);
                toast(err, "crit", 4500);
            }
        }));
        liveBtn.title = "Run an online read-only Windows Update Agent search (no automatic install)";
        wuBadges.append(liveBtn);
        wuHead.append(element("strong", "", "🪟 Windows Update"), wuBadges);
        wuCard.append(wuHead);

        if (!wu || !wu.available) {
            wuCard.append(element("div", "mod-card-sub", wu?.error || "Windows Update status unavailable."));
            return wuCard;
        }
        const parts = [
            `${wu.pending?.length || 0} pending (${wu.checkedOnline ? "live check" : "local cache"})`,
        ];
        if (wu.defenderLatest) parts.push(`Defender: ${wu.defenderLatest}`);
        if (wu.rebootReasons?.length) parts.push(`Reboot: ${wu.rebootReasons.join(", ")}`);
        wuCard.append(element("div", "mod-card-sub", parts.join(" · ")));

        const hasDetails = (wu.pending?.length || 0) > 0 || (wu.recentHistory?.length || 0) > 0;
        if (hasDetails) {
            const det = document.createElement("details");
            det.className = "mod-collapsible";
            det.style.marginTop = "6px";
            const pendingLabel = wu.pending?.length ? `${wu.pending.length} pending` : "0 pending";
            const histLabel = wu.recentHistory?.length ? `${wu.recentHistory.length} recent OS/driver` : "no recent history";
            det.append(element("summary", "", `Details (${pendingLabel} · ${histLabel})`));

            const body = document.createElement("div");
            body.style.display = "flex";
            body.style.flexDirection = "column";
            body.style.gap = "4px";
            body.style.marginTop = "6px";
            for (const p of wu.pending || []) {
                const row = element("div", "mod-card-sub");
                const tag = p.rebootRequired ? pill("Reboot", "crit") : (p.isDownloaded ? pill("Downloaded", "ok") : pill(p.category || "Pending", "warn"));
                const kbTxt = p.kb ? ` ${p.kb}` : "";
                const szTxt = p.sizeMb > 0 ? ` · ${p.sizeMb} MB` : "";
                row.append(tag, document.createTextNode(` ${p.title}${kbTxt}${szTxt}`));
                body.append(row);
            }
            for (const h of wu.recentHistory || []) {
                const row = element("div", "mod-card-sub");
                const stTone = h.resultCode === 2 ? "ok" : (h.resultCode === 4 ? "crit" : "warn");
                row.append(pill(h.status, stTone), document.createTextNode(` ${h.date} — ${h.title}`));
                body.append(row);
            }
            det.append(body);
            wuCard.append(det);
        }
        return wuCard;
    }

    async function loadUpdates(forceQueue = false) {
        if (batchUpgrading) {
            if (forceQueue) updatesScanQueued = true;
            return updatesScanPromise;
        }
        if (updatesScanPromise) {
            if (forceQueue) updatesScanQueued = true;
            return updatesScanPromise;
        }
        const scanBtn = byId("updates-scan-btn");
        if (scanBtn) scanBtn.disabled = true;
        updatesScanPromise = (async () => {
            show("updates-status", "Scanning WinGet upgrades, metadata, PowerShell 7, and CoreWatch releases…");
            try {
                const data = await invoke("update_center_scan");
                lastUpdateScan = data;
                const validIds = new Set(data.upgrades.filter(isActionableUpgrade).map((u) => u.id));
                for (const id of [...selectedUpgradeIds]) if (!validIds.has(id)) selectedUpgradeIds.delete(id);

                const cards = byId("updates-summary-cards");
                if (cards) {
                    cards.replaceChildren();
                    const psCard = element("div", "mod-card");
                    const psHead = element("div", "mod-card-head");
                    const psBtns = element("div", "panel-actions");
                    if (data.powershell?.available && data.powershell?.version) {
                        const psUpBtn = actionButton(`⬆️ Upgrade to ${data.powershell.version}`, () => void withBusy("ps7-update", psUpBtn, async () => {
                            show("updates-status", `Updating PowerShell 7 to ${data.powershell.version}…`);
                            appCenterLog.start(`Updating PowerShell 7 to ${data.powershell.version}…`);
                            try {
                                const msg = await invoke("apply_dashboard_change", { change: { kind: "update_powershell", version: data.powershell.version } });
                                const text = String(msg || `Updated PowerShell 7 to ${data.powershell.version}.`);
                                show("updates-status", text);
                                appCenterLog.finish("PowerShell 7 updated", text, true);
                                toast(text, "ok", 5000);
                                void loadUpdates(true);
                            } catch (e) {
                                const err = String(e);
                                show("updates-status", err);
                                appCenterLog.finish("PowerShell 7 update failed", err, false);
                                toast(err, "crit", 5000);
                            }
                        }));
                        psUpBtn.className = "console-clear-btn btn-accent-action";
                        psBtns.append(psUpBtn);
                    }
                    psHead.append(element("strong", "", "❯_ PowerShell 7"), psBtns);
                    psCard.append(
                        psHead,
                        element("div", "mod-card-sub", data.powershell
                            ? (data.powershell.available ? `Update available: ${data.powershell.version} (${data.powershell.installer})` : `Up to date (${data.powershell.install?.version || "—"})`)
                            : "Could not check PowerShell releases.")
                    );
                    const cwCard = element("div", "mod-card");
                    const cw = data.corewatch;
                    const rustTag = cw?.rustRelease ?? cw?.rust_release;
                    const cwText = cw
                        ? rustTag
                            ? cw.updateAvailable
                                ? `Update available: ${rustTag} (installed v${cw.current})`
                                : `Up to date · v${cw.current} (latest Rust: ${rustTag})`
                            : `Installed v${cw.current} · latest GitHub tag: ${cw.latest || "—"}`
                        : "Release status unavailable.";
                    const cwHead = element("div", "mod-card-head");
                    const cwBtns = element("div", "panel-actions");
                    if (cw?.updateAvailable && cw?.installerUrl) {
                        const instBtn = actionButton("⬇️ Verify SHA-256 & Install", () => void withBusy("cw-update", instBtn, async () => {
                            show("updates-status", "Downloading RustCoreWatch update & verifying SHA-256…");
                            appCenterLog.start("Downloading RustCoreWatch update & verifying SHA-256…");
                            try {
                                const res = await invoke("settings_action", { action: { kind: "install_update" } });
                                const msg = res?.message || "Verified update installer launched.";
                                show("updates-status", msg);
                                appCenterLog.finish("RustCoreWatch update ready", msg, true);
                                toast(msg, "ok", 5000);
                            } catch (e) {
                                show("updates-status", String(e));
                                appCenterLog.finish("RustCoreWatch update failed", String(e), false);
                                toast(String(e), "crit", 5000);
                            }
                        }));
                        instBtn.className = "console-clear-btn btn-accent-action";
                        cwBtns.append(instBtn);
                    }
                    const relBtn = actionButton("Open Releases", () => {
                        invoke("settings_action", { action: { kind: "open_releases" } }).catch((e) => show("updates-status", String(e)));
                    });
                    cwBtns.append(relBtn);
                    cwHead.append(element("strong", "", "🛡️ RustCoreWatch Auto-Updater"), cwBtns);
                    cwCard.append(cwHead, element("div", "mod-card-sub", cwText));
                    cards.append(psCard, cwCard, buildWindowsUpdateCard(data.windowsUpdate));
                }

                syncUpgradeUiState();
                const actionableNow = data.upgrades.filter(isActionableUpgrade).length;
                const unk = Number(data.unknownVersionCount || 0);
                const unkNote = unk > 0 ? ` · ${unk} unknown-version app${unk === 1 ? "" : "s"} skipped by WinGet` : "";
                const scanMsg = `${data.upgrades.length} package upgrade(s) found (${actionableNow} actionable)${unkNote}.`;
                show("updates-status", scanMsg);
                if (appCenterLog.isOpen()) appCenterLog.info(`Rescan complete: ${scanMsg}`);
            } catch (err) {
                show("updates-status", String(err));
            } finally {
                updatesScanPromise = null;
                updateBatchUpgradeBtn();
                if (updatesScanQueued && !batchUpgrading) {
                    updatesScanQueued = false;
                    void loadUpdates(false);
                }
            }
        })();
        return updatesScanPromise;
    }

    byId("updates-scan-btn")?.addEventListener("click", () => void loadUpdates(true));
    byId("updates-search")?.addEventListener("input", renderUpdatesTable);
    byId("updates-show-skipped")?.addEventListener("change", renderUpdatesTable);
    byId("updates-hide-pinned")?.addEventListener("change", renderUpdatesTable);
    byId("updates-select-all")?.addEventListener("change", (ev) => {
        if (!lastUpdateScan) return;
        const checked = ev.currentTarget.checked;
        const q = (byId("updates-search")?.value || "").trim().toLowerCase();
        const hidePinned = byId("updates-hide-pinned")?.checked ?? false;
        const showSkipped = byId("updates-show-skipped")?.checked ?? false;
        for (const u of lastUpdateScan.upgrades) {
            if (!isActionableUpgrade(u)) continue;
            if (hidePinned && u.ignored) continue;
            if (!showSkipped && u.skipped) continue;
            if (q && !u.name.toLowerCase().includes(q) && !u.id.toLowerCase().includes(q)) continue;
            if (checked) selectedUpgradeIds.add(u.id);
            else selectedUpgradeIds.delete(u.id);
        }
        renderUpdatesTable();
    });
    byId("updates-cancel-batch")?.addEventListener("click", () => {
        if (!batchUpgrading || batchCancelRequested) return;
        batchCancelRequested = true;
        appCenterLog.info("Stop requested — batch will finish the active installer and cancel remaining queued packages.");
        updateBatchUpgradeBtn();
        toast("Stopping batch after current package completes…", "warn");
    });
    byId("updates-upgrade-selected")?.addEventListener("click", async () => {
        if (batchUpgrading) {
            toast("Batch upgrade is already in progress — please wait.", "info");
            return;
        }
        const scanRows = lastUpdateScan?.upgrades || [];
        const byIdMap = new Map(scanRows.map((u) => [u.id, u]));
        const items = scanRows.filter((u) => selectedUpgradeIds.has(u.id));
        for (const id of selectedUpgradeIds) {
            if (!items.some((u) => u.id === id)) {
                items.push(byIdMap.get(id) || { id, name: id, version: "", available: "" });
            }
        }
        const queue = items.slice(0, 25);
        if (!queue.length) return;
        if (items.length > 25) {
            toast("Batch upgrades are capped at 25 packages per run; remaining items stay selected.", "info", 4000);
        }

        batchUpgrading = true;
        batchCancelRequested = false;
        queuedUpgradeIds.clear();
        for (const it of queue) {
            queuedUpgradeIds.add(it.id);
            lastUpgradeOutcomes.delete(it.id);
        }
        Object.assign(batchState, {
            total: queue.length,
            done: 0,
            activeIndex: 1,
            currentId: queue[0].id,
            currentName: queue[0].name,
            verified: 0,
            reboot: 0,
            unchanged: 0,
            failed: 0,
        });

        const batchStartedAt = Date.now();
        appCenterLog.start(`Batch upgrade queued (${queue.length} package${queue.length === 1 ? "" : "s"} via WinGet)`);
        appCenterLog.append(queue.map((it, idx) => `  ${idx + 1}. ${it.name} (${it.id}) ${it.version || "?"} → ${it.available || "latest"}`).join("\n"));
        syncUpgradeUiState();

        const failedList = [];
        const unchangedList = [];
        let cancelledAt = -1;

        try {
            for (let i = 0; i < queue.length; i++) {
                if (batchCancelRequested) {
                    cancelledAt = i;
                    break;
                }
                const item = queue[i];
                queuedUpgradeIds.delete(item.id);
                upgradingIds.add(item.id);
                batchState.activeIndex = i + 1;
                batchState.currentId = item.id;
                batchState.currentName = item.name;
                appCenterLog.setBadge(`⏳ ${i + 1}/${queue.length} · ${item.name}`, "warn");
                appCenterLog.setMeta(`Starting ${item.id}…`);
                appCenterLog.step(`[${i + 1}/${queue.length}] Upgrading ${item.name} (${item.id}) ${item.version || "?"} → ${item.available || "latest"}…`);
                show("updates-status", `[${i + 1}/${queue.length}] Upgrading ${item.name} (${item.id})…`);
                syncUpgradeUiState();

                const itemStart = Date.now();
                try {
                    const msg = await invoke("update_center_action", {
                        action: {
                            kind: "upgrade_package",
                            id: item.id,
                            source: item.source || "winget",
                            name: item.name,
                            installed_version: item.version || null,
                            target_version: item.available || null,
                            batch_index: i + 1,
                            batch_total: queue.length,
                        },
                    });
                    selectedUpgradeIds.delete(item.id);
                    const outcome = parseUpgradeOutcomeTag(msg);
                    const elapsed = fmtElapsed(Date.now() - itemStart);
                    if (outcome === "Verified") {
                        batchState.verified++;
                        lastUpgradeOutcomes.set(item.id, { outcome, tone: "ok", msg: String(msg) });
                        appCenterLog.info(`[${i + 1}/${queue.length}] ✅ ${item.name} — Verified (${elapsed}) · ${msg}`);
                    } else if (outcome === "Restart required") {
                        batchState.reboot++;
                        lastUpgradeOutcomes.set(item.id, { outcome, tone: "warn", msg: String(msg) });
                        appCenterLog.info(`[${i + 1}/${queue.length}] 🔄 ${item.name} — Restart required (${elapsed}) · ${msg}`);
                    } else if (outcome === "Version unchanged") {
                        batchState.unchanged++;
                        unchangedList.push(item.id);
                        lastUpgradeOutcomes.set(item.id, { outcome, tone: "warn", msg: String(msg) });
                        appCenterLog.info(`[${i + 1}/${queue.length}] ⚠️ ${item.name} — Version unchanged (${elapsed}) · ${msg}`);
                    } else {
                        batchState.verified++;
                        lastUpgradeOutcomes.set(item.id, { outcome, tone: "warn", msg: String(msg) });
                        appCenterLog.info(`[${i + 1}/${queue.length}] ℹ️ ${item.name} — ${outcome} (${elapsed}) · ${msg}`);
                    }
                } catch (err) {
                    const errStr = String(err);
                    const elapsed = fmtElapsed(Date.now() - itemStart);
                    batchState.failed++;
                    failedList.push(item.id);
                    selectedUpgradeIds.delete(item.id);
                    lastUpgradeOutcomes.set(item.id, { outcome: "Failed", tone: "crit", msg: errStr });
                    appCenterLog.info(`[${i + 1}/${queue.length}] ❌ ${item.name} — Failed (${elapsed}) · ${errStr}`);
                } finally {
                    upgradingIds.delete(item.id);
                    batchState.done++;
                    syncUpgradeUiState();
                }
            }

            if (cancelledAt >= 0) {
                const skipped = queue.slice(cancelledAt).map((q) => q.id);
                for (const id of skipped) {
                    queuedUpgradeIds.delete(id);
                    selectedUpgradeIds.delete(id);
                }
                appCenterLog.info(`⏹ Batch stopped by user; skipped ${skipped.length} remaining package(s): ${skipped.join(", ")}`);
            }

            const totalElapsed = fmtElapsed(Date.now() - batchStartedAt);
            const parts = [`${batchState.verified} verified`];
            if (batchState.reboot) parts.push(`${batchState.reboot} restart required`);
            if (batchState.unchanged) parts.push(`${batchState.unchanged} unchanged`);
            if (batchState.failed) parts.push(`${batchState.failed} failed`);
            const headline = `${cancelledAt >= 0 ? "Batch stopped" : "Batch upgrade complete"} in ${totalElapsed}: ${parts.join(", ")}`;
            const notes = [];
            if (failedList.length) notes.push(`Failed (try >_ Terminal or ▶ Launch): ${failedList.join(", ")}`);
            if (unchangedList.length) notes.push(`Version unchanged: ${unchangedList.join(", ")}`);
            show("updates-status", headline);
            const batchOk = batchState.failed === 0 && cancelledAt < 0;
            const badgeText = batchState.failed > 0
                ? (batchState.verified > 0 ? "⚠ Partial" : "❌ Failed")
                : (cancelledAt >= 0 ? "⏹ Stopped" : "✅ Done");
            appCenterLog.finish(headline, notes.join("\n"), batchOk || batchState.verified > 0, badgeText);
            toast(headline, batchState.failed === 0 ? (batchState.unchanged === 0 ? "ok" : "warn") : (batchState.verified > 0 ? "warn" : "crit"), 5200);
        } finally {
            batchUpgrading = false;
            batchCancelRequested = false;
            queuedUpgradeIds.clear();
            upgradingIds.clear();
            for (const [id, info] of [...lastUpgradeOutcomes.entries()]) {
                if (info.outcome === "Verified") lastUpgradeOutcomes.delete(id);
            }
            syncUpgradeUiState();
        }
        updatesScanQueued = false;
        await Promise.all([loadUpdates(false), loadInstalledApps()]);
    });

    // =========================================================================
    // 12. MULTI-PC / HOMELAB MONITOR (Parallel Multi-Protocol + Launchers)
    // =========================================================================
    const proxmoxMgr = typeof createProxmoxManager === "function"
        ? createProxmoxManager(invoke, {
            showStatus: (msg) => show("homelab-status", msg),
            onServerAdded: (list) => renderHomelab(list)
        })
        : null;
    const trueNasMgr = typeof createTrueNasManager === "function"
        ? createTrueNasManager(invoke, {
            showStatus: (msg) => show("homelab-status", msg),
            onServerAdded: (list) => renderHomelab(list)
        })
        : null;
    const opnSenseMgr = typeof createOpnSenseManager === "function"
        ? createOpnSenseManager(invoke, {
            showStatus: (msg) => show("homelab-status", msg),
            onServerAdded: (list) => renderHomelab(list)
        })
        : null;
    const haMgr = typeof createHomeAssistantManager === "function"
        ? createHomeAssistantManager(invoke, {
            showStatus: (msg) => show("homelab-status", msg),
            onServerAdded: (list) => renderHomelab(list)
        })
        : null;

    function renderHomelab(nodes) {
        proxmoxMgr?.setServers(nodes);
        trueNasMgr?.setServers(nodes);
        haMgr?.setServers(nodes);
        opnSenseMgr?.setServers(nodes);
        const kpi = byId("homelab-kpi");
        if (kpi) {
            const online = nodes.filter((n) => n.online === true).length;
            const offline = nodes.filter((n) => n.online === false).length;
            kpi.replaceChildren(
                kpiChip("Nodes", nodes.length),
                kpiChip("Online", online, online ? "ok" : ""),
                kpiChip("Offline", offline, offline ? "crit" : "ok")
            );
        }
        const grid = byId("homelab-grid");
        grid.replaceChildren();
        if (!nodes.length) {
            grid.append(element("div", "mod-card", "No homelab / remote PC nodes configured. Expand \"Add Homelab Node\" above or import from ~/.ssh/config."));
            return;
        }
        for (const n of nodes) {
            const proto = (n.protocol || "").toLowerCase();
            const isProxmox = proto === "proxmox";
            const isTrueNas = proto === "truenas";
            const isHa = proto === "homeassistant";
            const card = element("div", isProxmox ? "mod-card proxmox-card" : "mod-card");
            const head = element("div", "mod-card-head");
            const statusText = n.online == null ? "UNCHECKED" : n.online ? `ONLINE · ${n.latencyMs}ms` : "OFFLINE";
            const tone = n.online == null ? "neutral" : n.online ? "ok" : "crit";
            const icon = proto === "agent" ? "🛰️" : isProxmox ? "🟠" : isTrueNas ? "💾" : isHa ? "🏠" : "🌐";
            head.append(element("strong", "", `${icon} ${n.name}`), pill(statusText, tone));
            const acts = element("div", "panel-actions");
            const probeBtn = actionButton("Probe", () => void runHomelabAction({ kind: "probe_one", id: n.id }, probeBtn));
            acts.append(probeBtn);
            if (proto === "ssh" || proto === "tcp") {
                const sshBtn = actionButton("SSH", () => void runHomelabAction({ kind: "launch_ssh", id: n.id }, sshBtn));
                sshBtn.className = "console-clear-btn btn-accent-action";
                acts.append(sshBtn);
            }
            if (proto === "rdp" || proto === "winrm") {
                const rdpBtn = actionButton("RDP", () => void runHomelabAction({ kind: "launch_rdp", id: n.id }, rdpBtn));
                rdpBtn.className = "console-clear-btn btn-accent-action";
                acts.append(rdpBtn);
            }
            if (isProxmox) {
                const mgrBtn = actionButton("🟠 Manage VMs", () => {
                    setHomelabSubtab("proxmox", n.id);
                });
                mgrBtn.className = "console-clear-btn btn-accent-action";
                acts.append(mgrBtn);
            }
            if (isTrueNas) {
                const tnBtn = actionButton("💾 Manage NAS", () => {
                    setHomelabSubtab("truenas", n.id);
                });
                tnBtn.className = "console-clear-btn btn-accent-action";
                acts.append(tnBtn);
            }
            if (isHa) {
                const haBtn = actionButton("🏠 Smart Home", () => {
                    setHomelabSubtab("ha", n.id);
                });
                haBtn.className = "console-clear-btn btn-accent-action";
                acts.append(haBtn);
            }
            if (proto === "http" || proto === "https" || isProxmox || isTrueNas || isHa) {
                const webBtn = actionButton("Open Web", () => void runHomelabAction({ kind: "open_web", id: n.id }, webBtn));
                webBtn.className = (isProxmox || isTrueNas || isHa) ? "console-clear-btn" : "console-clear-btn btn-accent-action";
                acts.append(webBtn);
            }
            if (isProxmox || n.macAddress) {
                const wakeBtn = actionButton("⚡ Wake", async () => {
                    wakeBtn.disabled = true;
                    try {
                        const [list, msg] = await invoke("homelab_action", { action: { kind: "wake_node", id: n.id } });
                        show("homelab-status", msg);
                        toast(msg, "ok");
                        renderHomelab(list);
                    } catch (err) {
                        const msg = String(err);
                        show("homelab-status", msg);
                        if (isProxmox && msg.includes("No MAC address saved")) {
                            setHomelabSubtab("proxmox", n.id);
                            setTimeout(() => {
                                const box = byId("pve-wake-box");
                                const input = byId("pve-wake-mac-input");
                                if (box) box.hidden = false;
                                input?.focus();
                            }, 50);
                            toast("Enter the Proxmox server's MAC address once to enable Wake-on-LAN.", "info");
                        } else {
                            toast(msg, "crit");
                        }
                    } finally {
                        wakeBtn.disabled = false;
                    }
                });
                wakeBtn.title = n.macAddress
                    ? `Send Wake-on-LAN to ${n.macAddress}`
                    : "Send Wake-on-LAN (auto-detect or enter MAC)";
                acts.append(wakeBtn);
            }
            const delBtn = actionButton("Delete", async () => {
                if (!(await confirmDashboardAction(`Delete node '${n.name}'?`, "Remove this homelab monitor entry?", "Delete"))) return;
                await runHomelabAction({ kind: "delete_node", id: n.id }, delBtn);
            });
            delBtn.className = "console-clear-btn btn-danger";
            acts.append(delBtn);
            card.append(
                head,
                element("div", "mod-card-sub", `${n.protocol.toUpperCase()} · ${n.host}${n.port ? ":" + n.port : ""}${n.role ? " · " + n.role : ""}`),
                element("div", "mod-card-sub", n.detail || "Click Probe to check connectivity")
            );
            if (n.agentTelemetry && typeof n.agentTelemetry === "object") {
                const t = n.agentTelemetry;
                if (t.kind === "proxmox") {
                    const chips = element("div", "panel-actions");
                    const pveNodes = Array.isArray(t.nodes) ? t.nodes : [];
                    const guests = Array.isArray(t.guests) ? t.guests : [];
                    const storages = Array.isArray(t.storages) ? t.storages : [];
                    chips.append(
                        pill(`Nodes: ${pveNodes.length}`, "info"),
                        pill(`Guests: ${t.runningGuests ?? 0}/${t.totalGuests ?? guests.length} running`, (t.runningGuests ?? 0) > 0 ? "ok" : "neutral"),
                        pill(`CPU ${Math.round(t.cpuPct ?? 0)}%`, (t.cpuPct ?? 0) >= 85 ? "crit" : "info"),
                        pill(`RAM ${Math.round(t.ramPct ?? 0)}%`, (t.ramPct ?? 0) >= 85 ? "warn" : "ok")
                    );
                    for (const st of storages.slice(0, 4)) {
                        chips.append(pill(`${st.storage}: ${Math.round(st.usedPct ?? 0)}%`, (st.usedPct ?? 0) >= 90 ? "warn" : "neutral"));
                    }
                    card.append(chips);
                    if (pveNodes.length) {
                        const nodeRow = element("div", "panel-actions");
                        for (const pn of pveNodes) {
                            const upH = Math.floor((pn.uptimeSec || 0) / 3600);
                            nodeRow.append(pill(`${pn.name}: ${pn.status} · CPU ${pn.cpuPct}% · RAM ${pn.memGiB}/${pn.maxMemGiB} GiB · Up ${upH}h`, pn.status === "online" ? "ok" : "crit"));
                        }
                        card.append(nodeRow);
                    }
                    if (guests.length) {
                        const wrap = element("div", "mod-table-wrap pve-table-wrap");
                        const tbl = document.createElement("table");
                        tbl.className = "mod-table pve-table";
                        const thead = document.createElement("thead");
                        const hr = document.createElement("tr");
                        for (const h of ["VMID", "Type", "Name", "Node", "Status", "CPU", "RAM", "Controls"]) {
                            hr.append(element("th", "", h));
                        }
                        thead.append(hr);
                        const tbody = document.createElement("tbody");
                        for (const g of guests) {
                            const tr = document.createElement("tr");
                            const isRunning = g.status === "running";
                            tr.append(
                                element("td", "", String(g.vmid)),
                                element("td", "", g.guestType === "lxc" ? "LXC" : "VM"),
                                element("td", "", g.name || `guest-${g.vmid}`),
                                element("td", "", g.node || "pve"),
                                (() => { const td = document.createElement("td"); td.append(pill(g.status || "stopped", isRunning ? "ok" : "neutral")); return td; })(),
                                element("td", "", isRunning ? `${g.cpuPct ?? 0}%` : "—"),
                                element("td", "", isRunning ? `${g.memMiB ?? 0}/${g.maxMemMiB ?? 0} MiB` : `${g.maxMemMiB ?? 0} MiB`)
                            );
                            const ctrlTd = document.createElement("td");
                            const ctrlBox = element("div", "pve-actions");
                            const sendCmd = async (cmd, btn, confirmHard = false) => {
                                if (confirmHard && !(await confirmDashboardAction(`Force Stop ${g.guestType.toUpperCase()} ${g.vmid}?`, `Immediately power off '${g.name}' on ${g.node}? (Use Shutdown for graceful ACPI stop.)`, "Force Stop"))) return;
                                await runHomelabAction({
                                    kind: "proxmox_guest_control",
                                    id: n.id,
                                    pveNode: g.node,
                                    guestType: g.guestType,
                                    vmid: g.vmid,
                                    command: cmd
                                }, btn);
                            };
                            if (!isRunning) {
                                const startBtn = actionButton("▶ Start", () => void sendCmd("start", startBtn));
                                startBtn.className = "console-clear-btn btn-accent-action";
                                ctrlBox.append(startBtn);
                            } else {
                                const rebBtn = actionButton("↻ Reboot", () => void sendCmd("reboot", rebBtn));
                                const shutBtn = actionButton("⏻ Shutdown", () => void sendCmd("shutdown", shutBtn));
                                const stopBtn = actionButton("⏹ Stop", () => void sendCmd("stop", stopBtn, true));
                                stopBtn.className = "console-clear-btn btn-danger";
                                ctrlBox.append(rebBtn, shutBtn, stopBtn);
                            }
                            ctrlTd.append(ctrlBox);
                            tr.append(ctrlTd);
                            tbody.append(tr);
                        }
                        tbl.append(thead, tbody);
                        wrap.append(tbl);
                        card.append(wrap);
                    }
                } else {
                    const chips = element("div", "panel-actions");
                    if (t.cpuPct != null) chips.append(pill(`CPU ${Math.round(t.cpuPct)}%`, t.cpuPct >= 85 ? "crit" : "info"));
                    if (t.ramPct != null) chips.append(pill(`RAM ${Math.round(t.ramPct)}%`, t.ramPct >= 85 ? "warn" : "ok"));
                    if (Array.isArray(t.disks) && t.disks[0]) {
                        chips.append(pill(`${t.disks[0].mount} ${Math.round(t.disks[0].pct)}%`, t.disks[0].pct >= 90 ? "warn" : "neutral"));
                    }
                    card.append(chips);
                }
            }
            card.append(acts);
            grid.append(card);
        }
    }

    async function runHomelabAction(action, btn = null) {
        return withBusy("homelab", btn, async () => {
            show("homelab-status", "Contacting homelab nodes…");
            try {
                const [list, msg] = await invoke("homelab_action", { action });
                renderHomelab(list);
                show("homelab-status", msg);
                return true;
            } catch (err) {
                show("homelab-status", String(err));
                return false;
            }
        });
    }

    let meshData = null;
    let meshPeerListSig = "";
    let meshChatSig = "";
    let meshChatPeerSig = "";
    let meshAuditSig = "";
    let meshDiscSig = "";
    let meshPendingSig = "";
    let meshLocalRdSig = "";
    let meshDeferredRender = false;
    const openTimedShutdownPeers = new Set();
    const timedShutdownDrafts = new Map();

    const formatRustdeskId = (raw) => {
        const d = String(raw || "").replace(/\D/g, "");
        if (d.length === 10) return `${d.slice(0, 1)} ${d.slice(1, 4)} ${d.slice(4, 7)} ${d.slice(7)}`;
        if (d.length === 9) return `${d.slice(0, 3)} ${d.slice(3, 6)} ${d.slice(6)}`;
        return d || String(raw || "");
    };

    const fmtPeerCountdown = (expMs) => {
        const s = Math.max(0, Math.ceil((expMs - Date.now()) / 1000));
        const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
        const pad = (v) => String(v).padStart(2, "0");
        return h > 0 ? `${pad(h)}:${pad(m)}:${pad(sec)}` : `${pad(m)}:${pad(sec)}`;
    };

    const ensurePeerSdTicker = () => {
        if (window._cwPeerSdTicker) return;
        window._cwPeerSdTicker = setInterval(() => {
            const badges = document.querySelectorAll("[data-peer-sd-exp]");
            if (!badges.length) {
                clearInterval(window._cwPeerSdTicker);
                window._cwPeerSdTicker = null;
                return;
            }
            for (const el of badges) {
                const exp = Number(el.dataset.peerSdExp || 0);
                const rem = Math.max(0, Math.ceil((exp - Date.now()) / 1000));
                if (rem <= 0) {
                    el.closest(".panel-actions")?.remove();
                } else {
                    el.textContent = `⏱️ Shutting down in ${fmtPeerCountdown(exp)}`;
                }
            }
        }, 1000);
    };

    const updatePeerLiveSlots = (card, p, state) => {
        const tel = state.peerTelemetry?.[p.nodeId] || null;
        const statusPill = card.querySelector("[data-peer-status-pill]");
        if (statusPill) {
            const nextTxt = tel ? `ONLINE · v${tel.version || "?"}` : "PAIRED";
            const nextCls = `diag-pill diag-${tel ? "ok" : "neutral"}`;
            if (statusPill.textContent !== nextTxt) statusPill.textContent = nextTxt;
            if (statusPill.className !== nextCls) statusPill.className = nextCls;
        }
        const telSlot = card.querySelector("[data-peer-tel-slot]");
        if (telSlot) {
            const nextTelSig = tel
                ? JSON.stringify([tel.version, Math.round(tel.cpuPct ?? -1), Math.round(tel.cpuTempC ?? -1), Math.round(tel.gpuTempC ?? -1), Math.round(tel.ramPct ?? -1), tel.minDriveFreePct, tel.uptimeHours?.toFixed(1), tel.activeProfile, tel.rustdeskId, tel.rustdeskDirectIp])
                : `ERR:${state.peerErrors?.[p.nodeId] || ""}`;
            if (telSlot.dataset.sig !== nextTelSig) {
                telSlot.dataset.sig = nextTelSig;
                telSlot.replaceChildren();
                if (tel) {
                    const chips = element("div", "panel-actions");
                    if (tel.cpuPct != null) chips.append(pill(`CPU ${Math.round(tel.cpuPct)}%`, tel.cpuPct >= 85 ? "crit" : "info"));
                    if (tel.cpuTempC != null) chips.append(pill(`CPU ${Math.round(tel.cpuTempC)}°C`, tel.cpuTempC >= 85 ? "crit" : "neutral"));
                    if (tel.gpuTempC != null) chips.append(pill(`GPU ${Math.round(tel.gpuTempC)}°C`, tel.gpuTempC >= 85 ? "crit" : "neutral"));
                    if (tel.ramPct != null) chips.append(pill(`RAM ${Math.round(tel.ramPct)}%`, tel.ramPct >= 88 ? "warn" : "ok"));
                    if (tel.minDriveFreePct) chips.append(pill(`${tel.minDriveFreePct[0]} ${Math.round(tel.minDriveFreePct[1])}% free`, tel.minDriveFreePct[1] <= 10 ? "warn" : "neutral"));
                    if (tel.uptimeHours != null) chips.append(pill(`Up ${tel.uptimeHours.toFixed(1)}h`, "neutral"));
                    if (tel.activeProfile) chips.append(pill(tel.activeProfile, "neutral"));
                    if (tel.rustdeskId) {
                        const rdBadge = actionButton(`🖥️ ID ${formatRustdeskId(tel.rustdeskId)}`, () => {
                            void navigator.clipboard?.writeText(tel.rustdeskId);
                            toast(`Copied ${p.name}'s RustDesk ID (${formatRustdeskId(tel.rustdeskId)})`, "ok");
                        });
                        rdBadge.className = "diag-pill task-proto-tcp appmgr-pill-btn";
                        rdBadge.title = `Click to copy ${p.name}'s RustDesk ID (${tel.rustdeskId})`;
                        chips.append(rdBadge);
                    }
                    if (tel.rustdeskDirectIp) {
                        chips.append(pill("Direct IP Ready", "ok"));
                    }
                    telSlot.append(chips);
                } else {
                    const peerErr = state.peerErrors?.[p.nodeId];
                    if (peerErr) {
                        telSlot.append(element("div", "mod-card-sub", `⚠️ Telemetry poll: ${peerErr}`));
                    }
                }
            }
        }
        const sdSlot = card.querySelector("[data-peer-sd-slot]");
        if (sdSlot) {
            const peerSdExp = (() => {
                const fromMap = Number(state.peerShutdowns?.[p.nodeId] || 0);
                if (fromMap > Date.now()) return fromMap;
                if (state.peerErrors?.[p.nodeId] || !tel) return 0;
                const fromTel = Number(tel.pendingShutdownRemainingSec || 0);
                return fromTel > 0 ? Date.now() + fromTel * 1000 : 0;
            })();
            const existingExp = Number(sdSlot.dataset.sdExp || "0");
            if (peerSdExp > Date.now()) {
                // Only rebuild countdown row if expiration shifted by >3s or row isn't mounted yet
                if (!sdSlot.querySelector("[data-peer-sd-exp]") || Math.abs(peerSdExp - existingExp) > 3000) {
                    sdSlot.dataset.sdExp = String(peerSdExp);
                    sdSlot.replaceChildren();
                    const sdRow = element("div", "panel-actions");
                    sdRow.style.marginTop = "4px";
                    const sdBadge = pill(`⏱️ Shutting down in ${fmtPeerCountdown(peerSdExp)}`, "crit");
                    sdBadge.dataset.peerSdExp = String(peerSdExp);
                    sdBadge.style.fontVariantNumeric = "tabular-nums";
                    const stopSdBtn = actionButton("🛑 Cancel Shutdown", async () => {
                        await runMeshAction({ kind: "cancel_peer_shutdown", node_id: p.nodeId }, stopSdBtn, {
                            startMsg: `Cancelling scheduled shutdown on ${p.name}…`
                        });
                    });
                    stopSdBtn.className = "console-clear-btn btn-danger";
                    sdRow.append(sdBadge, stopSdBtn);
                    sdSlot.append(sdRow);
                }
                ensurePeerSdTicker();
            } else if (existingExp !== 0 || sdSlot.children.length) {
                sdSlot.dataset.sdExp = "0";
                sdSlot.replaceChildren();
            }
        }
    };

    const flushDeferredMeshRender = () => {
        if (!meshDeferredRender || !meshData) return;
        const peersGrid = byId("mesh-peers-grid");
        if (openTimedShutdownPeers.size === 0 && (!peersGrid || !peersGrid.contains(document.activeElement))) {
            meshDeferredRender = false;
            renderLanMesh(meshData);
        }
    };

    byId("mesh-peers-grid")?.addEventListener("focusout", () => {
        if (!meshDeferredRender) return;
        setTimeout(flushDeferredMeshRender, 0);
    });

    function renderLanMesh(state, { fromPoll = false } = {}) {
        meshData = state;
        const focusedTimedPeer = document.activeElement?.dataset?.timedShutdownPeer || null;
        const idEl = byId("mesh-identity");
        const togBtn = byId("mesh-toggle-btn");
        const pendingBox = byId("mesh-pending-box");
        const discGrid = byId("mesh-discovered-grid");
        const peersGrid = byId("mesh-peers-grid");
        const auditRows = byId("mesh-audit-rows");
        if (!idEl || !togBtn || !discGrid || !peersGrid) return;

        if (state.enabled) {
            idEl.textContent = `ONLINE · ${state.deviceName} · Port ${state.tcpPort} · MAC ${state.macAddress || "—"}`;
            togBtn.textContent = "Disable LAN Mesh";
            togBtn.className = "console-clear-btn btn-danger";
        } else {
            idEl.textContent = "LAN Mesh is OFF (zero listening ports, strict opt-in).";
            togBtn.textContent = "Enable LAN Mesh";
            togBtn.className = "console-clear-btn btn-accent-action";
        }
        const directWrap = byId("mesh-rustdesk-direct-wrap");
        const directCb = byId("mesh-rustdesk-direct-ip");
        if (directWrap && directCb) {
            directWrap.hidden = !state.installedTools?.rustdesk;
            directCb.checked = Boolean(state.installedTools?.rustdeskDirectIp);
        }
        const refreshRdBtn = byId("mesh-refresh-rustdesk-btn");
        if (refreshRdBtn) {
            refreshRdBtn.hidden = !state.installedTools?.rustdesk;
        }
        const localRdBar = byId("mesh-local-rustdesk-bar");
        if (localRdBar) {
            const nextRdSig = `${state.installedTools?.rustdesk ? 1 : 0}|${state.installedTools?.rustdeskId || ""}|${state.installedTools?.rustdeskPassword || ""}`;
            if (!fromPoll || nextRdSig !== meshLocalRdSig) {
                meshLocalRdSig = nextRdSig;
                localRdBar.replaceChildren();
                if (state.installedTools?.rustdesk) {
                    localRdBar.hidden = false;
                    const rdId = state.installedTools?.rustdeskId || "";
                    const rdPw = state.installedTools?.rustdeskPassword || "";
                    localRdBar.append(element("span", "", `Local RustDesk ID: ${rdId ? formatRustdeskId(rdId) : "Unavailable"}`));
                    if (rdId) {
                        const copyIdBtn = actionButton("📋 Copy ID", () => {
                            void navigator.clipboard?.writeText(rdId);
                            toast(`Copied local RustDesk ID (${formatRustdeskId(rdId)})`, "ok");
                        });
                        copyIdBtn.className = "console-clear-btn";
                        copyIdBtn.style.marginLeft = "6px";
                        localRdBar.append(copyIdBtn);
                    }
                    localRdBar.append(element("span", "", " · Local Password: "));
                    if (rdPw) {
                        const pwSpan = element("span", "cw-sensitive", rdPw);
                        pwSpan.dataset.sensitive = "true";
                        const copyPwBtn = actionButton("📋 Copy PW", () => {
                            void navigator.clipboard?.writeText(rdPw);
                            toast("Copied local RustDesk password", "ok");
                        });
                        copyPwBtn.className = "console-clear-btn";
                        copyPwBtn.style.marginLeft = "6px";
                        localRdBar.append(pwSpan, copyPwBtn);
                    } else {
                        localRdBar.append(element("span", "", "Hidden by RustDesk (click 🔄 Refresh RustDesk to set a session password)"));
                    }
                } else {
                    localRdBar.hidden = true;
                }
            }
        }

        if (pendingBox) {
            const nextPendingSig = (state.pendingRequests || []).map((r) => `${r.id}|${r.fromName}|${r.fromHost}|${r.pin}`).join(";");
            if (!fromPoll || nextPendingSig !== meshPendingSig) {
                meshPendingSig = nextPendingSig;
                pendingBox.replaceChildren();
                pendingBox.hidden = !state.pendingRequests?.length;
                for (const req of state.pendingRequests || []) {
                    const card = element("div", "mesh-pending-card");
                    const info = element("div", "");
                    info.append(
                        element("strong", "", `🔐 Pairing Request from ${req.fromName} (${req.fromHost})`),
                        element("div", "mod-card-sub", "Read this 6-digit PIN on the requesting PC to approve pairing:")
                    );
                    const right = element("div", "panel-actions");
                    const denyBtn = actionButton("Deny", () => void runMeshAction({ kind: "deny_pending", id: req.id }, denyBtn));
                    denyBtn.className = "console-clear-btn btn-danger";
                    right.append(element("span", "mesh-pin-code", req.pin), denyBtn);
                    card.append(info, right);
                    pendingBox.append(card);
                }
            }
        }

        const unpaired = (state.discovered || []).filter((d) => !d.alreadyPaired);
        const nextDiscSig = unpaired.map((d) => `${d.host}|${d.port}|${d.name}|${d.version}|${d.macAddress || ""}`).join(";");
        if (!fromPoll || nextDiscSig !== meshDiscSig) {
            meshDiscSig = nextDiscSig;
            discGrid.replaceChildren();
            for (const d of unpaired) {
                const card = element("div", "mod-card");
                const head = element("div", "mod-card-head");
                head.append(element("strong", "", `🖥️ ${d.name}`), pill(`v${d.version}`, "info"));
                const pairBtn = actionButton("🔗 Pair (6-Digit PIN)", () => void startPairFlow(d.host, d.port, d.name, pairBtn));
                pairBtn.className = "console-clear-btn btn-accent-action";
                const pairRow = element("div", "panel-actions");
                pairRow.append(pairBtn);
                card.append(
                    head,
                    element("div", "mod-card-sub mod-mono", `${d.host}:${d.port}${d.macAddress ? " · " + d.macAddress : ""}`),
                    pairRow
                );
                discGrid.append(card);
            }
        }

        const nextPeerSig = `${state.enabled ? 1 : 0}|${JSON.stringify(state.installedTools || {})}|` +
            (state.peers || []).map((p) => `${p.nodeId}|${p.name}|${p.host}|${p.port}|${p.macAddress || ""}|${p.allowTelemetry ? 1 : 0}|${p.allowWorkspace ? 1 : 0}|${p.allowAlertForwarding ? 1 : 0}`).join(";");
        const peersActive = openTimedShutdownPeers.size > 0 || Boolean(peersGrid.contains(document.activeElement));
        const hasRenderedCards = Boolean(peersGrid.querySelector("[data-peer-node-id]"));

        if (fromPoll && (peersActive || (nextPeerSig === meshPeerListSig && hasRenderedCards))) {
            if (nextPeerSig !== meshPeerListSig) {
                meshDeferredRender = true;
            }
            const peerById = new Map((state.peers || []).map((p) => [p.nodeId, p]));
            for (const card of peersGrid.querySelectorAll("[data-peer-node-id]")) {
                const p = peerById.get(card.dataset.peerNodeId);
                if (p) updatePeerLiveSlots(card, p, state);
            }
        } else {
            meshPeerListSig = nextPeerSig;
            meshDeferredRender = false;
            peersGrid.replaceChildren();
            if (!state.peers?.length) {
                peersGrid.append(element("div", "mod-card", state.enabled
                    ? "No paired LAN peers yet. Enable LAN Mesh on another PC on your Wi-Fi/LAN to auto-discover it here, or click 🔗 Pair by IP."
                    : "Enable LAN Mesh above to discover other PCs running RustCoreWatch on your local network."));
            } else {
                for (const p of state.peers) {
                    const card = element("div", "mod-card");
                    card.dataset.peerNodeId = p.nodeId;
                    const head = element("div", "mod-card-head");
                    const tel = state.peerTelemetry?.[p.nodeId] || null;
                    const statusPill = pill(tel ? `ONLINE · v${tel.version || "?"}` : "PAIRED", tel ? "ok" : "neutral");
                    statusPill.dataset.peerStatusPill = p.nodeId;
                    head.append(element("strong", "", `🖥️ ${p.name}`), statusPill);
                    card.append(
                        head,
                        element("div", "mod-card-sub mod-mono", `${p.host}:${p.port}${p.macAddress ? " · MAC " + p.macAddress : ""}`)
                    );
                    const telSlot = element("div", "mesh-peer-tel-slot");
                    telSlot.dataset.peerTelSlot = p.nodeId;
                    card.append(telSlot);

                    const perms = element("div", "mesh-perm-row");
                    perms.append(element("span", "mod-card-sub", "Allow peer to access my:"));
                    const mkPerm = (lbl, checked, field) => {
                        const label = document.createElement("label");
                        label.className = "settings-check";
                        const cb = document.createElement("input");
                        cb.type = "checkbox";
                        cb.checked = checked;
                        cb.addEventListener("change", () => {
                            void runMeshAction({
                                kind: "update_permissions",
                                node_id: p.nodeId,
                                allow_telemetry: field === "tel" ? cb.checked : p.allowTelemetry,
                                allow_workspace: field === "ws" ? cb.checked : p.allowWorkspace,
                                allow_alert_forwarding: field === "al" ? cb.checked : p.allowAlertForwarding
                            });
                        });
                        label.append(cb, document.createTextNode(" " + lbl));
                        return label;
                    };
                    perms.append(
                        mkPerm("Telemetry", p.allowTelemetry, "tel"),
                        mkPerm("Workspace (RGB/Drop/DiagX)", p.allowWorkspace, "ws"),
                        mkPerm("Alerts", p.allowAlertForwarding, "al")
                    );
                    card.append(perms);

                    const acts = element("div", "panel-actions");
                    const addAct = (label, fn, cls = "console-clear-btn") => {
                        const b = actionButton(label, () => void fn(b));
                        b.className = cls;
                        acts.append(b);
                        return b;
                    };
                    const tools = state.installedTools || {};
                    const addToolAct = (label, key, fn) => {
                        const installed = Boolean(tools[key]);
                        const b = addAct(label, fn, `console-clear-btn ${installed ? "btn-tool-ok" : "btn-tool-missing"}`);
                        b.title = installed
                            ? `${label} is installed — click to launch`
                            : `${label} is not installed — click to install automatically via App Center (WinGet / Choco / Scoop)`;
                        return b;
                    };
                    const runCompanionTool = (label, key, btn) => {
                        const installed = Boolean(tools[key]);
                        return runMeshAction(
                            { kind: "launch_tool", node_id: p.nodeId, tool: key },
                            btn,
                            installed ? {} : { startMsg: `Installing ${label} via App Center (WinGet / Choco / Scoop)…` }
                        );
                    };
                    if (p.macAddress) addAct("⚡ Wake", (b) => runMeshAction({ kind: "wake_peer", node_id: p.nodeId }, b));
                    addToolAct("🖥️ RDP", "rdp", (b) => runMeshAction({ kind: "launch_tool", node_id: p.nodeId, tool: "rdp" }, b));
                    addToolAct("⌨️ SSH", "ssh", (b) => runMeshAction({ kind: "launch_tool", node_id: p.nodeId, tool: "ssh" }, b));
                    addToolAct("🖱️ Deskflow", "deskflow", (b) => runCompanionTool("Deskflow", "deskflow", b));
                    addToolAct("🖥️ RustDesk", "rustdesk", async (b) => {
                        if (!tools.rustdesk) {
                            await runCompanionTool("RustDesk", "rustdesk", b);
                            return;
                        }
                        const liveTel = meshData?.peerTelemetry?.[p.nodeId] || tel;
                        const autoId = liveTel?.rustdeskId || "";
                        const defaultTarget = autoId || "";
                        const hint = autoId
                            ? `Auto-detected ${p.name}'s RustDesk ID (${formatRustdeskId(autoId)}). Fallback LAN IP (${p.host}) can be entered manually if Direct IP is enabled:`
                            : `Enter ${p.name}'s RustDesk ID (or LAN IP ${p.host} as fallback if Direct IP is enabled on the remote PC):`;
                        const target = await askDashboard(
                            `Connect to ${p.name} via RustDesk`,
                            hint,
                            { label: "RustDesk ID (primary) or LAN IP (fallback)", value: defaultTarget }
                        );
                        if (!target) return;
                        const password = await askDashboard(
                            `RustDesk Password for ${p.name}`,
                            "Enter remote RustDesk password (leave blank to use RustDesk's built-in password prompt):",
                            { label: "Password (optional)" }
                        );
                        if (password === null) return;
                        await runMeshAction(
                            { kind: "launch_tool", node_id: p.nodeId, tool: "rustdesk", target: target.trim(), password: password || null },
                            b,
                            { startMsg: `Connecting RustDesk to ${target.trim()} (${p.name})…` }
                        );
                    });
                    addToolAct("🎮 Moonlight", "moonlight", (b) => runCompanionTool("Moonlight", "moonlight", b));
                    addAct("📋 Clipboard", async (b) => {
                        const text = await askDashboard(`Send Clipboard to ${p.name}`, "Text to copy to peer clipboard:", { label: "Clipboard Text" });
                        if (text) await runMeshAction({ kind: "send_clipboard", node_id: p.nodeId, text }, b, { startMsg: `Sending ${text.length} char(s) to ${p.name}'s clipboard…` });
                    });
                    addAct("📁 Drop File", async (b) => {
                        const fp = await invoke("pick_file", { initial: null }).catch(() => null);
                        if (fp) await runMeshAction({ kind: "send_file", node_id: p.nodeId, file_path: fp }, b, { startMsg: `Encrypting & sending '${fp.split(/[\\/]/).pop()}' to ${p.name}…` });
                    });
                    addAct("⬆️ Push Update", async (b) => {
                        const fp = await invoke("pick_file", { initial: null }).catch(() => null);
                        if (!fp) return;
                        const fname = fp.split(/[\\/]/).pop() || fp;
                        if (!fname.toLowerCase().endsWith(".exe") || !fname.toLowerCase().includes("corewatch")) {
                            toast("Select a RustCoreWatch setup .exe installer (e.g. RustCoreWatch-2.4.0-Setup.exe).", "warn", 5000);
                            return;
                        }
                        if (!(await confirmDashboardAction(
                            `Push update to ${p.name}?`,
                            `Encrypt & send '${fname}' to ${p.name} (requires Workspace permission enabled on ${p.name}). The target PC will verify SHA-256, show a 5-second cancellable countdown, automatically close RustCoreWatch, install the update, and relaunch.`,
                            "Push Update"
                        ))) return;
                        await runMeshAction(
                            { kind: "push_update", node_id: p.nodeId, installer_path: fp },
                            b,
                            { startMsg: `Encrypting & pushing '${fname}' to ${p.name}…` }
                        );
                    });
                    addAct("💬 Message", () => {
                        const sel = byId("mesh-chat-peer");
                        const inp = byId("mesh-chat-input");
                        if (sel) sel.value = p.nodeId;
                        if (inp) {
                            inp.scrollIntoView({ behavior: "smooth", block: "nearest" });
                            inp.focus();
                        }
                    });
                    addAct("🔒 Lock", async (b) => {
                        if (!(await confirmDashboardAction(
                            `Lock ${p.name}?`,
                            `This will immediately lock ${p.name} and return it to the Windows sign-in screen (requires Workspace permission enabled on ${p.name}).`,
                            "Lock PC"
                        ))) return;
                        await runMeshAction({ kind: "lock_peer", node_id: p.nodeId }, b, { startMsg: `Sending lock request to ${p.name}…` });
                    }, "console-clear-btn btn-danger");
                    addAct("⏻ Shutdown", async (b) => {
                        if (!(await confirmDashboardAction(
                            `Shutdown ${p.name}?`,
                            `This will gracefully shut down ${p.name} in 10 seconds (requires Workspace permission enabled on ${p.name}). Continue?`,
                            "Shutdown PC"
                        ))) return;
                        await runMeshAction({ kind: "shutdown_peer", node_id: p.nodeId, delay_minutes: 0 }, b, { startMsg: `Sending shutdown request to ${p.name}…` });
                    }, "console-clear-btn btn-danger");

                    const sdSlot = element("div", "mesh-peer-sd-slot");
                    sdSlot.dataset.peerSdSlot = p.nodeId;
                    card.append(sdSlot);

                    let timedBar = null;
                    const defaultAtTime = () => {
                        const d = new Date(Date.now() + 30 * 60_000);
                        d.setMinutes(Math.ceil(d.getMinutes() / 5) * 5, 0, 0);
                        return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
                    };
                    const computeAtTimeDelay = (hhmm) => {
                        if (!/^\d{2}:\d{2}$/.test(String(hhmm || ""))) return null;
                        const [hh, mm] = hhmm.split(":").map(Number);
                        if (!Number.isFinite(hh) || !Number.isFinite(mm) || hh < 0 || hh > 23 || mm < 0 || mm > 59) return null;
                        const now = new Date();
                        const target = new Date(now);
                        target.setHours(hh, mm, 0, 0);
                        let isTomorrow = false;
                        if (target.getTime() <= now.getTime()) {
                            target.setDate(target.getDate() + 1);
                            isTomorrow = true;
                        }
                        const mins = Math.max(1, Math.min(1440, Math.ceil((target.getTime() - now.getTime()) / 60_000)));
                        const fmtDur = mins >= 60 ? `${Math.floor(mins / 60)}h ${mins % 60}m` : `${mins}m`;
                        const label = target.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
                        return { mins, isTomorrow, fmtDur, label };
                    };
                    const mountTimedBar = () => {
                        if (timedBar) return timedBar;
                        timedBar = element("div", "panel-actions mesh-timed-bar");

                        const existing = timedShutdownDrafts.get(p.nodeId);
                        const draft = (existing && typeof existing === "object")
                            ? { mode: existing.mode === "at" ? "at" : "mins", mins: String(existing.mins ?? "30"), at: existing.at || defaultAtTime() }
                            : { mode: "mins", mins: typeof existing === "string" ? existing : "30", at: defaultAtTime() };
                        timedShutdownDrafts.set(p.nodeId, draft);

                        const modeWrap = element("div", "mesh-timed-mode");
                        const modeInBtn = document.createElement("button");
                        modeInBtn.type = "button";
                        modeInBtn.className = "mesh-timed-mode-btn";
                        modeInBtn.textContent = "⏱ In";
                        modeInBtn.title = "Shut down after a set number of minutes";
                        const modeAtBtn = document.createElement("button");
                        modeAtBtn.type = "button";
                        modeAtBtn.className = "mesh-timed-mode-btn";
                        modeAtBtn.textContent = "🕐 At";
                        modeAtBtn.title = "Shut down at a specific clock time (rolls to tomorrow if earlier than now)";
                        modeWrap.append(modeInBtn, modeAtBtn);

                        const minsInput = document.createElement("input");
                        minsInput.type = "number";
                        minsInput.min = "1";
                        minsInput.max = "1440";
                        minsInput.value = draft.mins;
                        minsInput.dataset.timedShutdownPeer = p.nodeId;
                        minsInput.className = "mesh-timed-input mesh-timed-mins";
                        minsInput.title = "Minutes until shutdown (1–1440)";
                        const syncMinsDraft = () => {
                            draft.mins = minsInput.value;
                            timedShutdownDrafts.set(p.nodeId, draft);
                        };
                        minsInput.addEventListener("input", syncMinsDraft);
                        minsInput.addEventListener("change", syncMinsDraft);
                        const unitLbl = element("span", "mod-card-sub", "min");

                        const timeInput = document.createElement("input");
                        timeInput.type = "time";
                        timeInput.value = draft.at;
                        timeInput.dataset.timedShutdownPeer = p.nodeId;
                        timeInput.className = "mesh-timed-input mesh-timed-at";
                        timeInput.title = "Local clock time for shutdown";
                        const atPreview = element("span", "mod-card-sub", "");

                        const syncAtPreview = () => {
                            const info = computeAtTimeDelay(timeInput.value);
                            atPreview.textContent = info
                                ? (info.isTomorrow ? `tomorrow · ${info.fmtDur}` : `in ${info.fmtDur}`)
                                : "pick time";
                        };
                        const syncAtDraft = () => {
                            draft.at = timeInput.value;
                            timedShutdownDrafts.set(p.nodeId, draft);
                            syncAtPreview();
                        };
                        timeInput.addEventListener("input", syncAtDraft);
                        timeInput.addEventListener("change", syncAtDraft);

                        const syncModeUi = () => {
                            const isAt = draft.mode === "at";
                            modeInBtn.classList.toggle("active", !isAt);
                            modeAtBtn.classList.toggle("active", isAt);
                            minsInput.hidden = isAt;
                            unitLbl.hidden = isAt;
                            timeInput.hidden = !isAt;
                            atPreview.hidden = !isAt;
                            if (isAt) syncAtPreview();
                        };
                        modeInBtn.addEventListener("click", () => {
                            draft.mode = "mins";
                            timedShutdownDrafts.set(p.nodeId, draft);
                            syncModeUi();
                            minsInput.focus();
                        });
                        modeAtBtn.addEventListener("click", () => {
                            draft.mode = "at";
                            timedShutdownDrafts.set(p.nodeId, draft);
                            syncModeUi();
                            timeInput.focus();
                        });

                        const goBtn = actionButton("⏻ Schedule", async () => {
                            let mins = 0;
                            let confirmBody = "";
                            let startMsg = "";
                            if (draft.mode === "at") {
                                const info = computeAtTimeDelay(timeInput.value);
                                if (!info) {
                                    toast("Pick a valid shutdown clock time.", "warn");
                                    return;
                                }
                                mins = info.mins;
                                const dayNote = info.isTomorrow ? " tomorrow" : "";
                                confirmBody = `Schedule shutdown on ${p.name} at ${info.label}${dayNote} (in ${info.fmtDur} / ${mins} min)? ${p.name} will NOT be disturbed until then, then it will receive a 10-second shutdown.`;
                                startMsg = `Scheduling shutdown on ${p.name} at ${info.label}${dayNote}…`;
                            } else {
                                mins = Math.round(Number(minsInput.value));
                                if (!Number.isFinite(mins) || mins < 1 || mins > 1440) {
                                    toast("Enter a shutdown delay between 1 and 1440 minutes.", "warn");
                                    return;
                                }
                                const eta = new Date(Date.now() + mins * 60_000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
                                confirmBody = `Start a ${mins}-minute host-side timer (≈ ${eta})? ${p.name} will NOT be disturbed until the timer reaches 0, then it will receive a 10-second shutdown.`;
                                startMsg = `Scheduling ${mins}-minute shutdown on ${p.name}…`;
                            }
                            if (!(await confirmDashboardAction(
                                `Timed Shutdown ${p.name}?`,
                                confirmBody,
                                "Schedule Shutdown"
                            ))) return;
                            openTimedShutdownPeers.delete(p.nodeId);
                            timedShutdownDrafts.delete(p.nodeId);
                            timedBar.hidden = true;
                            await runMeshAction({ kind: "shutdown_peer", node_id: p.nodeId, delay_minutes: mins }, goBtn, {
                                startMsg
                            });
                        });
                        goBtn.className = "console-clear-btn btn-danger";
                        const cancelBtn = actionButton("✕", () => {
                            openTimedShutdownPeers.delete(p.nodeId);
                            timedBar.hidden = true;
                            flushDeferredMeshRender();
                        });
                        cancelBtn.className = "console-clear-btn";
                        cancelBtn.title = "Close timed shutdown form";
                        const onTimedKey = (ev) => {
                            if (ev.key === "Enter") {
                                ev.preventDefault();
                                goBtn.click();
                            } else if (ev.key === "Escape") {
                                ev.preventDefault();
                                cancelBtn.click();
                            }
                        };
                        minsInput.addEventListener("keydown", onTimedKey);
                        timeInput.addEventListener("keydown", onTimedKey);
                        timedBar.append(modeWrap, minsInput, unitLbl, timeInput, atPreview, goBtn, cancelBtn);
                        syncModeUi();
                        card.append(timedBar);
                        return timedBar;
                    };
                    addAct("⏱️ Timed Shutdown", () => {
                        if (openTimedShutdownPeers.has(p.nodeId)) {
                            openTimedShutdownPeers.delete(p.nodeId);
                            if (timedBar) timedBar.hidden = true;
                            flushDeferredMeshRender();
                            return;
                        }
                        openTimedShutdownPeers.add(p.nodeId);
                        const bar = mountTimedBar();
                        bar.hidden = false;
                        bar.querySelector("input:not([hidden])")?.focus();
                    });
                    addAct("🩺 DiagX", async (b) => {
                        const pre = byId("mesh-diagx-pre");
                        const res = await runMeshAction({ kind: "pull_diagx", node_id: p.nodeId }, b, { startMsg: `Pulling UltimaDiagX crash & health brief from ${p.name}…` });
                        if (pre && res?.msg) {
                            pre.hidden = false;
                            pre.textContent = res.msg;
                        }
                    });
                    addAct("Unpair", async (b) => {
                        if (!(await confirmDashboardAction(`Unpair '${p.name}'?`, "Revoke this peer's DPAPI key and permissions?", "Unpair"))) return;
                        await runMeshAction({ kind: "unpair", node_id: p.nodeId }, b);
                    }, "console-clear-btn btn-danger");
                    card.append(acts);
                    if (openTimedShutdownPeers.has(p.nodeId)) {
                        const bar = mountTimedBar();
                        bar.hidden = false;
                        if (focusedTimedPeer === p.nodeId) {
                            bar.querySelector("input:not([hidden])")?.focus({ preventScroll: true });
                        }
                    }
                    updatePeerLiveSlots(card, p, state);
                    peersGrid.append(card);
                }
            }
        }

        const chatPeerSel = byId("mesh-chat-peer");
        if (chatPeerSel) {
            const nextChatPeerSig = (state.peers || []).map((p) => `${p.nodeId}|${p.name}|${p.host}`).join(";");
            if ((!fromPoll || nextChatPeerSig !== meshChatPeerSig) && document.activeElement !== chatPeerSel) {
                meshChatPeerSig = nextChatPeerSig;
                const prevPeer = chatPeerSel.value;
                chatPeerSel.replaceChildren();
                if (!state.peers?.length) {
                    const opt = document.createElement("option");
                    opt.value = "";
                    opt.textContent = "No paired peers";
                    chatPeerSel.append(opt);
                    chatPeerSel.disabled = true;
                } else {
                    chatPeerSel.disabled = false;
                    for (const p of state.peers) {
                        const opt = document.createElement("option");
                        opt.value = p.nodeId;
                        opt.textContent = `${p.name} (${p.host})`;
                        chatPeerSel.append(opt);
                    }
                    if (prevPeer && state.peers.some((p) => p.nodeId === prevPeer)) {
                        chatPeerSel.value = prevPeer;
                    }
                }
            }
        }
        const chatLog = byId("mesh-chat-log");
        if (chatLog) {
            const msgs = state.chatMessages || [];
            const nextChatSig = `${msgs.length}|${msgs[msgs.length - 1]?.timestampMs || 0}`;
            if (!fromPoll || nextChatSig !== meshChatSig) {
                meshChatSig = nextChatSig;
                const prevCount = Number(chatLog.dataset.msgCount || "0");
                chatLog.replaceChildren();
                if (!msgs.length) {
                    chatLog.append(element("div", "mod-card-sub", "No messages yet. Select a paired PC and send a message below."));
                } else {
                    for (const m of msgs) {
                        const row = element("div", `mesh-chat-msg${m.outgoing ? " is-out" : ""}`);
                        const ts = new Date(m.timestampMs || Date.now()).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
                        const dir = m.outgoing ? `You → ${m.toName}` : `${m.fromName} → You`;
                        row.append(
                            element("span", "mesh-chat-meta", `[${ts}] ${dir}: `),
                            element("span", "mesh-chat-text", m.text)
                        );
                        chatLog.append(row);
                    }
                }
                chatLog.dataset.msgCount = String(msgs.length);
                if (msgs.length > prevCount) {
                    chatLog.scrollTop = chatLog.scrollHeight;
                }
            }
        }

        if (auditRows) {
            const audit = state.auditLog || [];
            const nextAuditSig = `${audit.length}|${audit[0]?.timestampMs || 0}`;
            if (!fromPoll || nextAuditSig !== meshAuditSig) {
                meshAuditSig = nextAuditSig;
                auditRows.replaceChildren();
                if (!audit.length) {
                    const tr = document.createElement("tr");
                    const td = element("td", "mod-card-sub", "No peer actions recorded yet.");
                    td.colSpan = 5;
                    tr.append(td);
                    auditRows.append(tr);
                } else {
                    for (const a of audit) {
                        const tr = document.createElement("tr");
                        tr.append(
                            element("td", "", fmtTime(a.timestampMs)),
                            element("td", "", a.peerName),
                            element("td", "", a.action),
                            element("td", "", a.detail),
                            (() => { const td = document.createElement("td"); td.append(pill(a.allowed ? "OK" : "DENIED", a.allowed ? "ok" : "crit")); return td; })()
                        );
                        auditRows.append(tr);
                    }
                }
            }
        }
    }

    const meshConsoleLines = [];
    function logMeshEvent(level, message) {
        const logEl = byId("mesh-console-log");
        const badge = byId("mesh-console-badge");
        const stamp = new Date().toLocaleTimeString();
        const lvl = String(level || "info").toLowerCase();
        const prefix = lvl === "ok" ? "[OK]" : lvl === "err" ? "[ERR]" : lvl === "warn" ? "[WARN]" : "[INFO]";
        const line = `${stamp} ${prefix} ${message}`;
        meshConsoleLines.unshift(line);
        if (meshConsoleLines.length > 150) meshConsoleLines.length = 150;
        if (badge) {
            badge.textContent = lvl === "ok" ? "OK" : lvl === "err" ? "ERROR" : lvl === "warn" ? "WARN" : "WORKING";
            badge.className = `diag-pill diag-${lvl === "ok" ? "ok" : lvl === "err" ? "crit" : lvl === "warn" ? "warn" : "neutral"}`;
        }
        if (logEl) {
            const row = element("div", `mesh-log-row mesh-log-${lvl}`, line);
            logEl.prepend(row);
            while (logEl.children.length > 150) logEl.lastElementChild.remove();
        }
    }

    async function runMeshAction(action, btn = null, opts = {}) {
        return withBusy("lan-mesh", btn, async () => {
            if (opts.startMsg) logMeshEvent("info", opts.startMsg);
            try {
                const [st, msg] = await invoke("lan_mesh_action", { action });
                renderLanMesh(st);
                show("homelab-status", msg);
                if (!opts.silent) {
                    logMeshEvent("ok", msg);
                    toast(msg, "ok", 4500);
                }
                return { ok: true, msg };
            } catch (err) {
                const errText = String(err);
                show("homelab-status", errText);
                logMeshEvent("err", errText);
                toast(errText, "crit", 7000);
                return null;
            }
        });
    }

    function setHomelabSubtab(tab, focusId = "") {
        const valid = new Set(["mesh", "proxmox", "truenas", "ha", "opnsense", "fleet"]);
        const active = valid.has(tab) ? tab : "mesh";
        const panes = [
            ["mesh", "homelab-pane-mesh", "homelab-tab-mesh"],
            ["proxmox", "homelab-pane-proxmox", "homelab-tab-proxmox"],
            ["truenas", "homelab-pane-truenas", "homelab-tab-truenas"],
            ["ha", "homelab-pane-ha", "homelab-tab-ha"],
            ["opnsense", "homelab-pane-opnsense", "homelab-tab-opnsense"],
            ["fleet", "homelab-pane-fleet", "homelab-tab-fleet"]
        ];
        for (const [t, paneId, tabId] of panes) {
            const pane = byId(paneId);
            if (pane) pane.hidden = active !== t;
            const btn = byId(tabId);
            if (!btn) continue;
            btn.classList.toggle("is-active", active === t);
            btn.classList.toggle("active", active === t);
            btn.setAttribute("aria-selected", String(active === t));
        }
        if (active === "proxmox") void proxmoxMgr?.activate(focusId);
        else proxmoxMgr?.deactivate();
        if (active === "truenas") void trueNasMgr?.activate(focusId);
        if (active === "ha") void haMgr?.activate(focusId);
        else haMgr?.deactivate();
        if (active === "opnsense") void opnSenseMgr?.activate(focusId);
        else opnSenseMgr?.deactivate();
        syncMeshPollTimer();
    }
    byId("homelab-subtabs")?.addEventListener("click", (ev) => {
        const btn = ev.target.closest("button[data-hl-tab]");
        if (btn) setHomelabSubtab(btn.dataset.hlTab);
    });
    byId("mesh-console-copy")?.addEventListener("click", () => {
        const text = meshConsoleLines.join("\n") || "No LAN Mesh activity logged yet.";
        navigator.clipboard?.writeText(text)
            .then(() => toast("Copied LAN Mesh Activity Log", "ok", 3000))
            .catch(() => {});
    });
    byId("mesh-console-clear")?.addEventListener("click", () => {
        meshConsoleLines.length = 0;
        byId("mesh-console-log")?.replaceChildren();
        const badge = byId("mesh-console-badge");
        if (badge) { badge.textContent = "READY"; badge.className = "diag-pill diag-ok"; }
    });
    byId("mesh-open-appcenter")?.addEventListener("click", () => {
        if (window.cwApp?.selectView) {
            void window.cwApp.selectView("appstore");
        } else {
            document.querySelector('[data-view="apps"]')?.click();
            setTimeout(() => byId("appmgr-tab-install")?.click(), 50);
        }
    });

    async function startPairFlow(host, port, label, btn = null) {
        const req = await runMeshAction({ kind: "request_pair", host, port }, btn);
        if (!req?.ok) return;
        const pin = await askDashboard(`Pair with ${label || host}`, "Enter the 6-digit PIN shown on the target PC:", { label: "6-Digit PIN" });
        if (!pin) return;
        const ok = await runMeshAction({ kind: "confirm_pair", host, port, pin }, btn);
        if (ok?.ok) toast(ok.msg, "ok");
    }

    byId("mesh-toggle-btn")?.addEventListener("click", async (ev) => {
        await runMeshAction({ kind: "set_enabled", enabled: !meshData?.enabled }, ev.currentTarget);
        syncMeshPollTimer();
    });
    byId("mesh-rustdesk-direct-ip")?.addEventListener("change", (ev) => {
        void runMeshAction({ kind: "set_rustdesk_direct_ip", enabled: Boolean(ev.currentTarget.checked) });
    });
    byId("mesh-refresh-rustdesk-btn")?.addEventListener("click", (ev) => {
        void runMeshAction(
            { kind: "refresh_rustdesk_password" },
            ev.currentTarget,
            { startMsg: "Rotating local RustDesk password via CLI…" }
        );
    });
    byId("mesh-refresh-btn")?.addEventListener("click", (ev) => void runMeshAction({ kind: "refresh_peers" }, ev.currentTarget));
    byId("mesh-pair-ip-btn")?.addEventListener("click", async (ev) => {
        const host = await askDashboard("Pair LAN PC by IP", "Enter private LAN IP address (e.g. 192.168.1.50):", { label: "Peer IP" });
        if (!host) return;
        await startPairFlow(host.trim(), 9179, host.trim(), ev.currentTarget);
    });
    byId("mesh-room-sync-btn")?.addEventListener("click", async (ev) => {
        const profile = await askDashboard("Room-Wide Sync", "Enter System Profile ID to apply across paired PCs (e.g. normal, gaming, night), or leave blank:", { label: "Profile ID", value: "night" });
        if (profile == null) return;
        await runMeshAction({ kind: "sync_room", node_id: null, rgb_preset: null, profile_id: profile.trim() || null }, ev.currentTarget);
    });
    byId("mesh-push-all-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!meshData?.enabled) {
            toast("Enable LAN Mesh before pushing updates to peers.", "warn", 4000);
            return;
        }
        const allPeers = Array.isArray(meshData?.peers) ? meshData.peers : [];
        if (!allPeers.length) {
            toast("Pair with at least one LAN PC before pushing updates.", "warn", 4000);
            return;
        }
        const fp = await invoke("pick_file", { initial: null }).catch(() => null);
        if (!fp) return;
        const fname = fp.split(/[\\/]/).pop() || fp;
        if (!fname.toLowerCase().endsWith(".exe") || !fname.toLowerCase().includes("corewatch")) {
            toast("Select a RustCoreWatch setup .exe installer (e.g. RustCoreWatch-2.4.0-Setup.exe).", "warn", 5000);
            return;
        }
        const errMap = meshData?.peerErrors || {};
        const onlinePeers = allPeers.filter((p) => !errMap[p.nodeId]);
        const eligible = onlinePeers.length ? onlinePeers : allPeers;
        const skippedOffline = onlinePeers.length ? allPeers.length - onlinePeers.length : 0;
        const nameList = eligible.map((p) => p.name).join(", ");
        const skipNote = skippedOffline > 0 ? ` (${skippedOffline} offline peer(s) skipped)` : "";
        if (!(await confirmDashboardAction(
            `Push '${fname}' to ${eligible.length} peer(s)?`,
            `Targets: ${nameList}${skipNote}. Each peer must have Workspace permission enabled. Peers will verify SHA-256, show a 5-second cancellable countdown, automatically close RustCoreWatch, install the update, and relaunch.`,
            "Push to All"
        ))) return;

        const box = byId("mesh-fleet-update-box");
        const list = element("div", "mesh-fleet-update-list");
        const summaryEl = element("strong", "", `⬆️ Fleet Update Rollout — ${fname} (0/${eligible.length})`);
        const pollBtn = actionButton("↻ Poll Versions", (e) => void runMeshAction({ kind: "refresh_peers" }, e.currentTarget));
        const closeBtn = actionButton("✕ Close", () => { if (box) box.hidden = true; });
        const head = element("div", "mod-card-head");
        const headActs = element("div", "panel-actions");
        headActs.append(pollBtn, closeBtn);
        head.append(summaryEl, headActs);

        const rows = new Map();
        for (const p of eligible) {
            const row = element("div", "mesh-fleet-update-row");
            const left = element("div", "");
            left.append(element("strong", "", p.name));
            const detail = element("div", "mesh-fleet-update-detail", `${p.host}:${p.port}`);
            left.append(detail);
            const badge = pill("Queued", "neutral");
            row.append(left, badge);
            list.append(row);
            rows.set(p.nodeId, { detail, badge });
        }
        if (box) {
            box.replaceChildren(head, list);
            box.hidden = false;
        }
        if (btn) btn.disabled = true;
        let okCount = 0;
        let failCount = 0;
        let latestState = null;
        try {
            for (let i = 0; i < eligible.length; i++) {
                const p = eligible[i];
                const entry = rows.get(p.nodeId);
                if (entry) {
                    entry.badge.className = "diag-pill task-proto-tcp";
                    entry.badge.textContent = "⏳ Pushing…";
                }
                summaryEl.textContent = `⬆️ Fleet Update Rollout — ${fname} (${i + 1}/${eligible.length}: ${p.name})`;
                try {
                    const [st, msg] = await invoke("lan_mesh_action", {
                        action: { kind: "push_update", node_id: p.nodeId, installer_path: fp }
                    });
                    latestState = st;
                    okCount++;
                    if (entry) {
                        entry.badge.className = "diag-pill diag-ok";
                        entry.badge.textContent = "✅ Pushed (5s auto-close)";
                        entry.detail.textContent = msg || "Verified & countdown started on target PC.";
                    }
                    logMeshEvent("ok", `[Fleet] ${p.name}: ${msg || "Update pushed."}`);
                    window.cwLog?.(`[LAN Mesh Fleet] ${p.name}: ${msg || "Update pushed."}`, "ok");
                } catch (err) {
                    failCount++;
                    const errText = String(err);
                    if (entry) {
                        entry.badge.className = "diag-pill diag-crit";
                        entry.badge.textContent = "❌ Failed";
                        entry.detail.textContent = errText;
                    }
                    logMeshEvent("err", `[Fleet] ${p.name}: ${errText}`);
                    window.cwLog?.(`[LAN Mesh Fleet] ${p.name}: ${errText}`, "crit");
                }
            }
            if (latestState) renderLanMesh(latestState);
            summaryEl.textContent = `⬆️ Fleet Update Rollout — ${okCount} pushed, ${failCount} failed${skipNote}`;
            const tone = failCount === 0 ? "ok" : okCount === 0 ? "crit" : "warn";
            toast(`Fleet update complete: ${okCount} pushed, ${failCount} failed${skipNote}.`, tone, 6000);
        } finally {
            if (btn) btn.disabled = false;
        }
    });
    byId("mesh-clear-audit-btn")?.addEventListener("click", (ev) => void runMeshAction({ kind: "clear_audit_log" }, ev.currentTarget));

    const sendChatMessage = async () => {
        const sel = byId("mesh-chat-peer");
        const inp = byId("mesh-chat-input");
        const sendBtn = byId("mesh-chat-send");
        const nodeId = sel?.value || "";
        const text = inp?.value?.trim() || "";
        if (!nodeId) {
            logMeshEvent("warn", "Pair with a PC first before sending a message.");
            toast("Pair with a PC first before sending a message.", "warn", 4000);
            return;
        }
        if (!text) return;
        const ok = await runMeshAction({ kind: "send_chat", node_id: nodeId, text }, sendBtn, { startMsg: `Sending message…` });
        if (ok && inp) inp.value = "";
    };
    byId("mesh-chat-send")?.addEventListener("click", () => void sendChatMessage());
    byId("mesh-chat-input")?.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter" && !ev.shiftKey) {
            ev.preventDefault();
            void sendChatMessage();
        }
    });
    byId("mesh-chat-clear")?.addEventListener("click", (ev) => void runMeshAction({ kind: "clear_chat" }, ev.currentTarget));
    void window.__TAURI__?.event?.listen?.("lan-mesh-chat", (ev) => {
        const p = ev?.payload;
        if (p?.from && p?.text && meshData?.enabled) {
            void invoke("lan_mesh_state").then((st) => st && renderLanMesh(st, { fromPoll: true })).catch(() => {});
        }
    });

    let meshPollTimer = null;
    let meshPollTick = 0;
    let meshPollInFlight = false;
    function syncMeshPollTimer() {
        const panel = byId("viewHomelabPanel");
        const meshPane = byId("homelab-pane-mesh");
        const active = Boolean(panel && !panel.hidden && (!meshPane || !meshPane.hidden) && meshData?.enabled);
        if (active && !meshPollTimer) {
            meshPollTimer = setInterval(async () => {
                const p = byId("viewHomelabPanel");
                const mp = byId("homelab-pane-mesh");
                if (!p || p.hidden || (mp && mp.hidden) || !meshData?.enabled) {
                    clearInterval(meshPollTimer);
                    meshPollTimer = null;
                    return;
                }
                if (meshPollInFlight) return;
                meshPollInFlight = true;
                try {
                    meshPollTick += 1;
                    if (meshData?.peers?.length && meshPollTick % 2 === 0) {
                        const res = await invoke("lan_mesh_action", { action: { kind: "refresh_peers" } }).catch(() => null);
                        if (Array.isArray(res) && res[0]) renderLanMesh(res[0], { fromPoll: true });
                    } else {
                        const st = await invoke("lan_mesh_state").catch(() => null);
                        if (st) renderLanMesh(st, { fromPoll: true });
                    }
                } finally {
                    meshPollInFlight = false;
                }
            }, 3000);
        } else if (!active && meshPollTimer) {
            clearInterval(meshPollTimer);
            meshPollTimer = null;
        }
    }

    async function loadHomelab() {
        try {
            const [nodes, mesh] = await Promise.all([
                invoke("homelab_list"),
                invoke("lan_mesh_state").catch(() => null),
            ]);
            renderHomelab(nodes);
            if (mesh) {
                renderLanMesh(mesh);
                syncMeshPollTimer();
                if (mesh.enabled && mesh.peers?.length) {
                    const res = await invoke("lan_mesh_action", { action: { kind: "refresh_peers" } }).catch(() => null);
                    if (Array.isArray(res) && res[0]) renderLanMesh(res[0]);
                }
            }
        } catch (err) { show("homelab-status", String(err)); }
    }

    byId("homelab-proto-select")?.addEventListener("change", (ev) => {
        const portInput = byId("homelab-port-input");
        const tokenInput = byId("homelab-token-input");
        const val = ev.currentTarget.value;
        if (portInput) {
            const defaults = { agent: 9177, proxmox: 8006, truenas: 443, homeassistant: 8123, ssh: 22, http: 80, https: 443, rdp: 3389, winrm: 5985, icmp: 0, tcp: 22 };
            portInput.value = String(defaults[val] ?? 9177);
        }
        if (tokenInput) {
            tokenInput.placeholder = val === "proxmox"
                ? "user@pam!tokenid=xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
                : val === "truenas"
                    ? "TrueNAS API Key (1-xxxxxxxx...)"
                    : val === "homeassistant"
                        ? "Home Assistant Long-Lived Access Token (eyJ...)"
                        : "Agent Bearer or API Token";
        }
    });
    byId("homelab-copy-agent")?.addEventListener("click", () => {
        const cmd = "corewatch-agent.exe --bind 0.0.0.0 --port 9177 --token YOUR_SECRET";
        navigator.clipboard?.writeText(cmd)
            .then(() => { show("homelab-status", `Copied agent command: ${cmd}`); toast("Copied corewatch-agent launch command", "ok"); })
            .catch(() => show("homelab-status", cmd));
    });
    byId("homelab-probe-all")?.addEventListener("click", (ev) => void runHomelabAction({ kind: "probe_all" }, ev.currentTarget));
    byId("homelab-import-ssh")?.addEventListener("click", (ev) => void runHomelabAction({ kind: "import_ssh_config" }, ev.currentTarget));
    byId("homelab-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        const ok = await runHomelabAction({
            kind: "save_node",
            node: {
                id: "",
                name: f.name.value,
                host: f.host.value,
                port: numOr(f.port.value, 0),
                protocol: f.protocol.value,
                role: f.role.value,
                macAddress: f.macAddress?.value?.trim() || null,
                token: f.token?.value?.trim() || null,
                online: null,
                latencyMs: null,
                lastCheckedMs: null,
                detail: null,
                agentTelemetry: null
            }
        }, submitBtn);
        if (ok) f.reset();
    });

    // =========================================================================
    // 13. PLUGINS & EXTENSION SDK (V2.0)
    // =========================================================================
    function renderPlugins(snap) {
        const grid = byId("plugins-grid");
        if (!grid || !snap) return;
        grid.replaceChildren();
        show("plugins-status", `${snap.plugins.length} plugin(s) discovered · Folder: ${snap.pluginsDir}`);
        if (!snap.plugins.length) {
            grid.append(element("div", "mod-card", "No plugins installed yet. Click \"✨ Create Starter Plugin\" above to generate a live example plugin and explore the v2.0 SDK!"));
            return;
        }
        for (const p of snap.plugins) {
            const m = p.manifest;
            const card = element("div", "mod-card" + (p.enabled ? "" : " is-dim"));
            const head = element("div", "mod-card-head");
            head.append(
                element("strong", "", `${m.icon || "🧩"} ${m.name} v${m.version}`),
                pill(p.enabled ? "ENABLED" : "DISABLED", p.enabled ? "ok" : "crit")
            );
            card.append(
                head,
                element("div", "mod-card-sub", `${m.description || "Community plugin"} · by ${m.author}`)
            );
            if (p.lastError) {
                card.append(element("div", "mod-card-sub", `⚠️ ${p.lastError}`));
            } else if (p.lastOutput) {
                if (p.lastOutput.summary) card.append(element("div", "mod-card-sub", p.lastOutput.summary));
                if (Array.isArray(p.lastOutput.metrics) && p.lastOutput.metrics.length) {
                    const row = element("div", "panel-actions");
                    for (const met of p.lastOutput.metrics) {
                        row.append(pill(`${met.label}: ${met.value}`, met.tone || "info"));
                    }
                    card.append(row);
                }
            }
            const acts = element("div", "panel-actions");
            if (p.enabled) {
                const runBtn = actionButton("▶ Run", () => void runPluginAction({ kind: "run", id: m.id, action_id: null }, runBtn));
                runBtn.className = "console-clear-btn btn-accent-action";
                acts.append(runBtn);
                for (const act of m.actions || []) {
                    const ab = actionButton(act.label, () => void runPluginAction({ kind: "run", id: m.id, action_id: act.id }, ab));
                    acts.append(ab);
                }
            }
            const togBtn = actionButton(p.enabled ? "Disable" : "Enable", () => void runPluginAction({ kind: "set_enabled", id: m.id, enabled: !p.enabled }, togBtn));
            const delBtn = actionButton("🗑 Remove", async () => {
                if (!(await confirmDashboardAction(`Remove plugin '${m.name}'?`, "Delete this plugin directory from your user plugins folder?", "Remove"))) return;
                await runPluginAction({ kind: "uninstall_plugin", id: m.id }, delBtn);
            });
            delBtn.className = "console-clear-btn btn-danger";
            acts.append(togBtn, delBtn);
            card.append(acts);
            grid.append(card);
        }
    }

    async function runPluginAction(action, btn = null) {
        return withBusy("plugins", btn, async () => {
            try {
                const [snap, msg] = await invoke("plugins_action", { action });
                renderPlugins(snap);
                show("plugins-status", msg);
                toast(msg, "ok");
            } catch (err) {
                show("plugins-status", String(err));
                toast(String(err), "crit");
            }
        });
    }

    async function loadPlugins() {
        try { renderPlugins(await invoke("plugins_state")); }
        catch (err) { show("plugins-status", String(err)); }
    }

    byId("plugins-create-starter")?.addEventListener("click", (ev) => void runPluginAction({ kind: "create_starter" }, ev.currentTarget));
    byId("plugins-create-rust-starter")?.addEventListener("click", (ev) => void runPluginAction({ kind: "create_rust_starter" }, ev.currentTarget));
    byId("plugins-open-folder")?.addEventListener("click", (ev) => void runPluginAction({ kind: "open_folder" }, ev.currentTarget));
    byId("plugins-refresh-btn")?.addEventListener("click", (ev) => void runPluginAction({ kind: "refresh" }, ev.currentTarget));

    const loaders = {
        profiles: loadProfiles,
        startup: loadStartup,
        alerts: loadAlerts,
        battery: loadBattery,
        snapshots: loadSnapshots,
        sshcerts: loadSshCerts,
        backupsync: loadBackup,
        security: loadSecurity,
        docker: loadDocker,
        apps: async () => {
            selectAppMgrPane("installed");
            window.dispatchEvent(new CustomEvent("cw-appmgr-pane", { detail: "managers" }));
            await loadInstalledApps();
            if (!lastUpdateScan) void loadUpdates();
            else syncUpgradeUiState();
        },
        updates: async () => {
            selectAppMgrPane("updates");
            window.dispatchEvent(new CustomEvent("cw-appmgr-pane", { detail: "managers" }));
            if (!installedApps.length) void loadInstalledApps();
            if (lastUpdateScan && !updatesScanPromise) {
                syncUpgradeUiState();
                return lastUpdateScan;
            }
            return loadUpdates();
        },
        homelab: loadHomelab,
        plugins: loadPlugins
    };

    return {
        init() {
            void loadProfiles();
            window.__TAURI__?.event?.listen("profiles-changed", () => void loadProfiles()).catch(() => {});
            // Global '/' shortcut to focus active panel's search filter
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
        },
        refreshHeaderMode: loadProfiles,
        updateAlertBell,
        async show(viewName) {
            const fn = loaders[viewName];
            if (fn) await fn();
        },
        leave(viewName) {
            // Release large cached datasets and hidden DOM rows when switching tabs.
            if (viewName === "apps" || viewName === "updates" || viewName === "appstore") {
                window.cwRestoreMainConsole?.();
                if (upgradingIds.size === 0 && !batchUpgrading) {
                    installedApps = [];
                    byId("apps-rows")?.replaceChildren();
                    byId("updates-rows")?.replaceChildren();
                }
            } else if (viewName === "sshcerts") {
                sshData = null;
                byId("ssh-certs-rows")?.replaceChildren();
                byId("ssh-keys-list")?.replaceChildren();
            } else if (viewName === "snapshots") {
                byId("snap-diff-visual")?.replaceChildren();
                const out = byId("snap-diff-output");
                if (out) out.textContent = "";
            } else if (viewName === "docker") {
                byId("docker-containers-rows")?.replaceChildren();
                byId("docker-images-rows")?.replaceChildren();
            } else if (viewName === "homelab") {
                proxmoxMgr?.deactivate();
                haMgr?.deactivate();
            }
        }
    };
}
