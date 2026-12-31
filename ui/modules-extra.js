"use strict";

function createExtraModules(invoke) {
    const pill = (text, tone = "neutral") => element("span", `diag-pill diag-${tone}`, text);
    const kpiChip = (label, val, tone = "") => {
        const chip = element("span", "mod-kpi-chip" + (tone ? ` tone-${tone}` : ""));
        chip.append(document.createTextNode(label + ": "), element("strong", "", String(val)));
        return chip;
    };
    const fmtBytes = (b) => b == null ? "—" : b >= 1024 ** 3 ? (b / 1024 ** 3).toFixed(2) + " GB"
        : b >= 1024 ** 2 ? (b / 1024 ** 2).toFixed(1) + " MB"
        : b >= 1024 ? (b / 1024).toFixed(0) + " KB" : b + " B";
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
    // 1. WSL MANAGER (vmmem RAM, VHDX Disk Sizes, Explore, WSL 1↔2, Full .wslconfig)
    // =========================================================================
    let wslConfigDirty = false;
    const wslForm = byId("wsl-config-form");
    wslForm?.addEventListener("input", () => { wslConfigDirty = true; });
    wslForm?.addEventListener("change", () => { wslConfigDirty = true; });

    async function loadWsl() {
        await withBusy("wsl-load", byId("wsl-refresh-btn"), async () => {
            show("wsl-status", "Querying Windows Subsystem for Linux, VHDX disks & vmmem…");
            try {
                const data = await invoke("wsl_state");
                const kpi = byId("wsl-kpi");
                if (kpi) {
                    const runningCnt = data.distros.filter((d) => d.state.toLowerCase() === "running").length;
                    kpi.replaceChildren(
                        kpiChip("Distros", data.distros.length),
                        kpiChip("Running", runningCnt, runningCnt ? "ok" : ""),
                        kpiChip("vmmem RAM", data.vmmemMb ? `${data.vmmemMb} MB` : "Idle (0 MB)", data.vmmemMb > 6144 ? "warn" : "ok"),
                        kpiChip("Total VHDX", fmtBytes(data.totalVhdxBytes || 0))
                    );
                }
                const tbody = byId("wsl-rows");
                tbody.replaceChildren();
                if (wslForm && data.config && !wslConfigDirty) {
                    wslForm.memory.value = data.config.memory || "";
                    wslForm.processors.value = data.config.processors || "";
                    wslForm.swap.value = data.config.swap || "";
                    wslForm.networkingMode.value = data.config.networkingMode || "";
                    wslForm.localhostForwarding.checked = data.config.localhostForwarding !== false;
                    if (wslForm.autoMemoryReclaim) wslForm.autoMemoryReclaim.value = data.config.autoMemoryReclaim || "";
                    if (wslForm.dnsTunneling) wslForm.dnsTunneling.checked = data.config.dnsTunneling !== false;
                    if (wslForm.firewall) wslForm.firewall.checked = data.config.firewall !== false;
                    if (wslForm.autoProxy) wslForm.autoProxy.checked = data.config.autoProxy !== false;
                    if (wslForm.guiApplications) wslForm.guiApplications.checked = data.config.guiApplications !== false;
                    if (wslForm.nestedVirtualization) wslForm.nestedVirtualization.checked = data.config.nestedVirtualization !== false;
                    if (wslForm.sparseVhd) wslForm.sparseVhd.checked = Boolean(data.config.sparseVhd);
                }
                if (!data.distros.length) {
                    const tr = document.createElement("tr");
                    const td = element("td", "mod-card-sub", data.error || "No WSL distributions installed.");
                    td.colSpan = 5;
                    tr.append(td);
                    tbody.append(tr);
                } else {
                    for (const d of data.distros) {
                        const tr = document.createElement("tr");
                        const running = d.state.toLowerCase() === "running";
                        const acts = element("div", "panel-actions");
                        const launch = actionButton("Terminal", () => {
                            invoke("wsl_action", { action: { kind: "launch", name: d.name } })
                                .then((m) => show("wsl-status", m))
                                .catch((e) => show("wsl-status", String(e)));
                        });
                        launch.className = "console-clear-btn btn-accent-action";
                        const explore = actionButton("📂 Explore", () => {
                            invoke("wsl_action", { action: { kind: "explore", name: d.name } })
                                .then((m) => show("wsl-status", m))
                                .catch((e) => show("wsl-status", String(e)));
                        });
                        const term = actionButton("Terminate", () => void withBusy("wsl-mut", term, async () => {
                            let msg = null;
                            let errMsg = null;
                            try { msg = await invoke("wsl_action", { action: { kind: "terminate", name: d.name } }); }
                            catch (e) { errMsg = String(e); }
                            await loadWsl();
                            if (errMsg || msg) show("wsl-status", errMsg || msg);
                        }));
                        const defBtn = actionButton("Set Default", () => void withBusy("wsl-mut", defBtn, async () => {
                            let msg = null;
                            let errMsg = null;
                            try { msg = await invoke("wsl_action", { action: { kind: "set_default", name: d.name } }); }
                            catch (e) { errMsg = String(e); }
                            await loadWsl();
                            if (errMsg || msg) show("wsl-status", errMsg || msg);
                        }));
                        defBtn.disabled = d.isDefault;
                        const targetVer = d.version === "2" ? 1 : 2;
                        const verBtn = actionButton(`→ WSL ${targetVer}`, async () => {
                            if (!(await confirmDashboardAction(`Convert ${d.name} to WSL ${targetVer}?`, `Converting a WSL distribution between version 1 and 2 can take a few minutes.`, `Convert to WSL ${targetVer}`))) return;
                            await withBusy("wsl-mut", verBtn, async () => {
                                show("wsl-status", `Converting ${d.name} to WSL ${targetVer}…`);
                                try {
                                    const msg = await invoke("wsl_action", { action: { kind: "set_version", name: d.name, version: targetVer } });
                                    await loadWsl();
                                    show("wsl-status", msg);
                                } catch (e) { show("wsl-status", String(e)); }
                            });
                        });
                        const unreg = actionButton("Unregister", async () => {
                            if (!(await confirmDashboardAction(`Unregister ${d.name}?`, `Permanently delete WSL distro '${d.name}' and its virtual disk?`, "Unregister"))) return;
                            await withBusy("wsl-mut", unreg, async () => {
                                let msg = null;
                                let errMsg = null;
                                try { msg = await invoke("wsl_action", { action: { kind: "unregister", name: d.name } }); }
                                catch (e) { errMsg = String(e); }
                                await loadWsl();
                                if (errMsg || msg) show("wsl-status", errMsg || msg);
                            });
                        });
                        unreg.className = "console-clear-btn btn-danger";
                        acts.append(launch, explore, term, defBtn, verBtn, unreg);
                        tr.append(
                            element("td", "", d.name + (d.isDefault ? " ★" : "")),
                            (() => { const td = document.createElement("td"); td.append(pill(d.state.toUpperCase(), running ? "ok" : "neutral")); return td; })(),
                            element("td", "", "WSL " + d.version),
                            element("td", "mod-card-sub", fmtBytes(d.vhdxBytes)),
                            (() => { const td = document.createElement("td"); td.append(acts); return td; })()
                        );
                        tbody.append(tr);
                    }
                }
                show("wsl-status", `${data.distros.length} WSL distro(s) · Config: ${data.configPath}`);
            } catch (err) { show("wsl-status", String(err)); }
        });
    }

    byId("wsl-refresh-btn")?.addEventListener("click", () => void loadWsl());
    let wslEditorModal = null;
    byId("wsl-open-config-btn")?.addEventListener("click", async () => {
        try {
            const raw = await invoke("wsl_action", { action: { kind: "read_raw_config" } });
            if (!wslEditorModal) {
                wslEditorModal = document.createElement("dialog");
                wslEditorModal.className = "mhub-detail-dialog";
                wslEditorModal.addEventListener("click", (ev) => {
                    if (ev.target === wslEditorModal) wslEditorModal.close();
                });
                document.body.append(wslEditorModal);
            }
            const shell = element("div", "mhub-detail-shell");
            const head = element("div", "mhub-detail-head");
            const closeBtn = actionButton("✕", () => wslEditorModal.close());
            head.append(element("strong", "", "📝 In-App .wslconfig Editor"), closeBtn);
            const ta = document.createElement("textarea");
            ta.className = "mod-pre";
            ta.rows = 14;
            ta.style.cssText = "width:100%; resize:vertical; font-family:Consolas,monospace;";
            ta.value = String(raw || "[wsl2]\n");
            const foot = element("div", "panel-actions");
            const saveBtn = actionButton("💾 Save .wslconfig", async () => {
                try {
                    const msg = await invoke("wsl_action", { action: { kind: "write_raw_config", content: ta.value } });
                    show("wsl-status", msg);
                    toast(msg, "ok");
                    wslEditorModal.close();
                    await loadWsl();
                } catch (e) {
                    toast(String(e), "crit");
                }
            });
            saveBtn.className = "console-clear-btn btn-accent-action";
            foot.append(saveBtn, actionButton("Cancel", () => wslEditorModal.close()));
            shell.append(head, ta, foot);
            wslEditorModal.replaceChildren(shell);
            if (!wslEditorModal.open) wslEditorModal.showModal();
        } catch (e) {
            show("wsl-status", String(e));
        }
    });
    byId("wsl-shutdown-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Shutdown All WSL Distros?", "Immediately terminate all running WSL 2 distributions and the lightweight VM?", "Shutdown All"))) return;
        await withBusy("wsl-mut", btn, async () => {
            let msg = null;
            let errMsg = null;
            try { msg = await invoke("wsl_action", { action: { kind: "shutdown_all" } }); }
            catch (e) { errMsg = String(e); }
            await loadWsl();
            if (errMsg || msg) show("wsl-status", errMsg || msg);
        });
    });
    byId("wsl-online-btn")?.addEventListener("click", (ev) => void withBusy("wsl-online", ev.currentTarget, async () => {
        show("wsl-status", "Fetching online WSL distro catalog…");
        try {
            byId("wsl-online-pre").textContent = await invoke("wsl_action", { action: { kind: "online_list" } });
            show("wsl-status", "Online WSL catalog loaded.");
        } catch (err) { show("wsl-status", String(err)); }
    }));
    byId("wsl-install-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        const name = await askDashboard("Install WSL Distribution", "Enter distro name (e.g. Ubuntu-24.04, Debian, Arch):", { label: "Distribution", value: "Ubuntu-24.04" });
        if (!name) return;
        await withBusy("wsl-mut", btn, async () => {
            try { show("wsl-status", await invoke("wsl_action", { action: { kind: "install", name } })); }
            catch (e) { show("wsl-status", String(e)); }
        });
    });
    wslForm?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        await withBusy("wsl-mut", submitBtn, async () => {
            try {
                const msg = await invoke("wsl_action", {
                    action: {
                        kind: "save_config",
                        config: {
                            memory: f.memory.value,
                            processors: f.processors.value,
                            swap: f.swap.value,
                            localhostForwarding: f.localhostForwarding.checked,
                            networkingMode: f.networkingMode.value,
                            dnsTunneling: f.dnsTunneling ? f.dnsTunneling.checked : true,
                            firewall: f.firewall ? f.firewall.checked : true,
                            autoProxy: f.autoProxy ? f.autoProxy.checked : true,
                            guiApplications: f.guiApplications ? f.guiApplications.checked : true,
                            nestedVirtualization: f.nestedVirtualization ? f.nestedVirtualization.checked : true,
                            autoMemoryReclaim: f.autoMemoryReclaim ? f.autoMemoryReclaim.value : "",
                            sparseVhd: f.sparseVhd ? f.sparseVhd.checked : false
                        }
                    }
                });
                wslConfigDirty = false;
                show("wsl-status", msg);
                toast("Saved .wslconfig", "ok");
            } catch (err) { show("wsl-status", String(err)); }
        });
    });

    // =========================================================================
    // 2. SMB SHARING CENTER (+ Permissions Editor + Copy UNC + Backup Interop)
    // =========================================================================
    let sharingState = null;
    let activePermShare = "";

    function openPermEditor(share) {
        const card = byId("sharing-perm-card");
        if (!card || !share) return;
        activePermShare = share.name;
        card.hidden = false;
        const title = byId("sharing-perm-title");
        if (title) title.textContent = `🔐 Share Permissions — ${share.name}`;
        const sub = byId("sharing-perm-sub");
        if (sub) sub.textContent = share.path
            ? `Folder: ${share.path} · Click a principal chip to edit or revoke its access.`
            : "Update Windows SMB share access for a user or group.";
        const chips = byId("sharing-perm-chips");
        if (chips) {
            chips.replaceChildren();
            const perms = share.permissions || [];
            if (!perms.length) {
                chips.append(element("span", "mod-card-sub", "No explicit SMB ACEs reported."));
            } else {
                for (const p of perms) {
                    const tone = /full|change/i.test(p.access) ? "ok" : "neutral";
                    const chip = actionButton(`${p.account}: ${p.access}`, () => {
                        const acc = byId("sharing-perm-account");
                        if (acc) acc.value = p.account;
                    });
                    chip.className = `diag-pill diag-${tone}`;
                    chip.style.cursor = "pointer";
                    chip.title = `Select ${p.account}`;
                    chips.append(chip);
                }
            }
        }
    }

    function renderSharing(state) {
        if (state) sharingState = state;
        const data = sharingState;
        if (!data) return;
        const kpi = byId("sharing-kpi");
        const customCount = data.shares.filter((s) => !s.isSpecial).length;
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Shares", data.shares.length),
                kpiChip("Custom", customCount, customCount ? "ok" : ""),
                kpiChip("System / Admin", data.shares.length - customCount),
                kpiChip("Mode", data.isAdmin ? "Admin" : "Read-Only", data.isAdmin ? "ok" : "warn")
            );
        }
        const q = (byId("sharing-search")?.value || "").trim().toLowerCase();
        const filtered = data.shares.filter((s) => !q
            || s.name.toLowerCase().includes(q)
            || (s.path || "").toLowerCase().includes(q)
            || (s.description || "").toLowerCase().includes(q)
            || (s.permissions || []).some((p) => p.account.toLowerCase().includes(q)));

        if (activePermShare) {
            const current = data.shares.find((s) => s.name === activePermShare);
            if (current) openPermEditor(current);
            else {
                activePermShare = "";
                const card = byId("sharing-perm-card");
                if (card) card.hidden = true;
            }
        }

        const tbody = byId("sharing-rows");
        tbody.replaceChildren();
        for (const s of filtered) {
            const tr = document.createElement("tr");
            const acts = element("div", "panel-actions");
            acts.append(actionButton("🔐 Perms", () => openPermEditor(s)));
            if (s.uncPath) {
                acts.append(actionButton("📋 UNC", () => {
                    navigator.clipboard?.writeText(s.uncPath)
                        .then(() => { show("sharing-status", `Copied ${s.uncPath}`); toast(`Copied ${s.uncPath}`, "ok"); })
                        .catch(() => show("sharing-status", "Clipboard access is unavailable."));
                }));
            }
            if (s.path) {
                acts.append(actionButton("📂 Open", () => {
                    invoke("sharing_action", { action: { kind: "open_folder", path: s.path } })
                        .then(([, m]) => show("sharing-status", m))
                        .catch((e) => show("sharing-status", String(e)));
                }));
            }
            if (!s.isSpecial && s.path) {
                acts.append(actionButton("💾 Backup", () => {
                    void Promise.resolve(window.cwApp?.selectView?.("backup")).then(() => {
                        const src = byId("backup-src-input");
                        if (src) {
                            src.value = s.path;
                            src.dispatchEvent(new Event("input", { bubbles: true }));
                        }
                        toast(`Loaded ${s.path} into Backup & Sync`, "ok");
                    });
                }));
            }
            if (!s.isSpecial) {
                const rem = actionButton("Remove", async () => {
                    if (!(await confirmDashboardAction(`Remove Share '${s.name}'?`, "Stop sharing this folder over the network? Files on disk will not be deleted.", "Remove Share"))) return;
                    await withBusy("sharing-mut", rem, async () => {
                        try {
                            const [next, msg] = await invoke("sharing_action", { action: { kind: "remove", name: s.name } });
                            renderSharing(next);
                            show("sharing-status", msg);
                        } catch (err) { show("sharing-status", String(err)); }
                    });
                });
                rem.className = "console-clear-btn btn-danger";
                acts.append(rem);
            }
            const nameTd = document.createElement("td");
            nameTd.append(element("div", "", s.name));
            if (s.uncPath) nameTd.append(element("div", "mod-card-sub mod-mono", s.uncPath));
            const permTd = document.createElement("td");
            const permList = element("div", "panel-actions");
            const perms = s.permissions || [];
            if (!perms.length) {
                permTd.append(element("span", "mod-card-sub", "—"));
            } else {
                for (const p of perms) {
                    const tone = /full|change/i.test(p.access) ? "ok" : "neutral";
                    permList.append(pill(`${p.account}: ${p.access}`, tone));
                }
                permTd.append(permList);
            }
            tr.append(
                nameTd,
                (() => { const td = document.createElement("td"); td.append(pill(s.shareType, s.isSpecial ? "neutral" : "ok")); return td; })(),
                element("td", "mod-card-sub", s.path || "—"),
                permTd,
                element("td", "mod-card-sub", s.description || "—"),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
        show("sharing-status", `Showing ${filtered.length} of ${data.shares.length} SMB share(s) · ${data.isAdmin ? "Administrator" : "Read-Only (Admin required to edit)"}.`);
    }

    async function loadSharing() {
        await withBusy("sharing-load", byId("sharing-refresh-btn"), async () => {
            show("sharing-status", "Loading Windows SMB shares…");
            try { renderSharing(await invoke("sharing_list")); }
            catch (err) { show("sharing-status", String(err)); }
        });
    }

    byId("sharing-refresh-btn")?.addEventListener("click", () => void loadSharing());
    byId("sharing-search")?.addEventListener("input", () => renderSharing());
    byId("sharing-perm-close")?.addEventListener("click", () => {
        activePermShare = "";
        const card = byId("sharing-perm-card");
        if (card) card.hidden = true;
    });
    for (const btn of document.querySelectorAll("[data-perm-access]")) {
        btn.addEventListener("click", () => {
            if (!activePermShare) return;
            const account = (byId("sharing-perm-account")?.value || "").trim();
            if (!account) { show("sharing-status", "Enter an account or group name first."); return; }
            const access = btn.dataset.permAccess;
            void withBusy("sharing-mut", btn, async () => {
                try {
                    const [next, msg] = await invoke("sharing_action", {
                        action: { kind: "set_permissions", name: activePermShare, account, access }
                    });
                    renderSharing(next);
                    show("sharing-status", msg);
                    toast(msg, "ok");
                } catch (err) { show("sharing-status", String(err)); }
            });
        });
    }
    byId("sharing-browse-path")?.addEventListener("click", (ev) => void withBusy("sharing-browse", ev.currentTarget, async () => {
        const input = byId("sharing-path-input");
        const picked = await invoke("pick_folder", { initial: input?.value || "" }).catch(() => null);
        if (picked && input) input.value = picked;
    }));
    byId("sharing-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        const access = f.access?.value || "read";
        const account = (f.account?.value || "").trim() || "Everyone";
        await withBusy("sharing-mut", submitBtn, async () => {
            try {
                const [next, msg] = await invoke("sharing_action", {
                    action: {
                        kind: "create",
                        name: f.name.value,
                        path: f.path.value,
                        description: f.description.value,
                        account,
                        access,
                        full_access: access === "full"
                    }
                });
                renderSharing(next);
                show("sharing-status", msg);
                f.reset();
                if (f.account) f.account.value = "Everyone";
            } catch (err) { show("sharing-status", String(err)); }
        });
    });

    // =========================================================================
    // 3. DEVICES & DRIVERS TREE (PnP Left-Join + Code 1..52 + Filters + Sort)
    // =========================================================================
    let devicesReport = null;
    let devFilter = "all";
    let devShowAll = false;
    const devSort = { key: "status", dir: 1 };

    function renderDevices() {
        if (!devicesReport) return;
        const kpi = byId("devices-kpi");
        if (kpi) {
            kpi.replaceChildren(
                kpiChip("Devices", devicesReport.total),
                kpiChip("Issues", devicesReport.problemCount, devicesReport.problemCount ? "crit" : "ok"),
                kpiChip("Aging (>3y)", devicesReport.outdatedCount, devicesReport.outdatedCount ? "warn" : "ok"),
                kpiChip("Disabled", devicesReport.disabledCount || 0)
            );
        }
        const tbody = byId("devices-rows");
        const q = (byId("devices-search")?.value || "").trim().toLowerCase();
        const cls = byId("devices-class-filter")?.value || "";
        const list = devicesReport.devices.filter((d) => {
            if (cls && d.class !== cls) return false;
            if (devFilter === "problems" && (d.errorCode === 0 || d.disabled)) return false;
            if (devFilter === "outdated" && !d.outdated) return false;
            if (devFilter === "disabled" && !d.disabled) return false;
            return !q || d.name.toLowerCase().includes(q) || d.manufacturer.toLowerCase().includes(q) || d.class.toLowerCase().includes(q) || (d.errorDetail || "").toLowerCase().includes(q);
        });
        list.sort((a, b) => {
            const d = devSort.dir;
            if (devSort.key === "class") return a.class.localeCompare(b.class) * d;
            if (devSort.key === "manufacturer") return a.manufacturer.localeCompare(b.manufacturer) * d;
            if (devSort.key === "version") return a.driverVersion.localeCompare(b.driverVersion) * d;
            if (devSort.key === "date") return a.driverDate.localeCompare(b.driverDate) * d;
            if (devSort.key === "status") return ((b.errorCode !== 0) - (a.errorCode !== 0)) * d || a.name.localeCompare(b.name);
            return a.name.localeCompare(b.name) * d;
        });
        const limit = devShowAll ? list.length : 300;
        tbody.replaceChildren();
        show("devices-status", `Showing ${Math.min(limit, list.length)} of ${list.length} matching (${devicesReport.total} total) PnP devices · ${devicesReport.problemCount} issue(s) · ${devicesReport.outdatedCount} aging (>3 yr).`);
        for (const d of list.slice(0, limit)) {
            const tr = document.createElement("tr");
            const tone = d.disabled ? "neutral" : d.errorCode !== 0 ? "crit" : d.outdated ? "warn" : "ok";
            const nameTd = document.createElement("td");
            nameTd.append(element("div", "", d.name));
            if (d.errorDetail) nameTd.append(element("div", "mod-card-sub", `⚠ ${d.errorDetail}`));
            const statusTd = document.createElement("td");
            const p = pill(d.status, tone);
            if (d.errorDetail) p.title = d.errorDetail;
            statusTd.append(p);
            const actsTd = document.createElement("td");
            const acts = element("div", "panel-actions");
            acts.append(actionButton("📋 Copy", () => {
                const summary = `${d.name} | ${d.class} | ${d.manufacturer} | v${d.driverVersion} (${d.driverDate}) | ${d.status}`;
                navigator.clipboard?.writeText(summary)
                    .then(() => { show("devices-status", `Copied ${d.name}`); toast(`Copied ${d.name}`, "ok"); })
                    .catch(() => show("devices-status", "Clipboard access is unavailable."));
            }));
            if (d.instanceId) {
                acts.append(actionButton("🔄 Restart", async () => {
                    try {
                        const m = await invoke("devices_action", { action: { kind: "restart_device", instance_id: d.instanceId } });
                        show("devices-status", m);
                        toast(m, "ok");
                        await loadDevices();
                    } catch (e) {
                        show("devices-status", String(e));
                        toast(String(e), "crit");
                    }
                }));
                acts.append(actionButton(d.disabled ? "▶ Enable" : "⏸ Disable", async () => {
                    try {
                        const kind = d.disabled ? "enable_device" : "disable_device";
                        const m = await invoke("devices_action", { action: { kind, instance_id: d.instanceId } });
                        show("devices-status", m);
                        toast(m, "ok");
                        await loadDevices();
                    } catch (e) {
                        show("devices-status", String(e));
                        toast(String(e), "crit");
                    }
                }));
            }
            if (d.errorCode !== 0 && !d.disabled) {
                acts.append(actionButton("🩺 DiagX", () => {
                    void window.cwApp?.selectView?.("diagx");
                }));
            }
            const mfg = (d.manufacturer || "").toLowerCase();
            const vendorKey = mfg.includes("nvidia") ? "nvidia"
                : mfg.includes("amd") || mfg.includes("advanced micro") ? "amd"
                : mfg.includes("intel") ? "intel"
                : mfg.includes("realtek") ? "realtek" : "";
            if (vendorKey) {
                acts.append(actionButton("↗ Driver", () => {
                    invoke("devices_action", { action: { kind: "open_vendor", vendor: vendorKey } })
                        .then((m) => show("devices-status", m))
                        .catch((e) => show("devices-status", String(e)));
                }));
            }
            actsTd.append(acts);
            tr.append(
                nameTd,
                element("td", "", d.class),
                element("td", "mod-card-sub", d.manufacturer),
                element("td", "mod-mono", d.driverVersion),
                element("td", "", d.driverDate + (d.ageYears != null ? ` (${d.ageYears}y)` : "")),
                statusTd,
                actsTd
            );
            tbody.append(tr);
        }
        const moreWrap = byId("devices-show-all-wrap");
        if (moreWrap) {
            moreWrap.replaceChildren();
            moreWrap.hidden = list.length <= 300 || devShowAll;
            if (!moreWrap.hidden) {
                moreWrap.append(actionButton(`Show all ${list.length} devices`, () => {
                    devShowAll = true;
                    renderDevices();
                }));
            }
        }
    }

    async function loadDevices() {
        await withBusy("devices-load", byId("devices-refresh-btn"), async () => {
            show("devices-status", "Scanning Windows PnP devices & signed drivers…");
            try {
                devicesReport = await invoke("devices_scan");
                devShowAll = false;
                const sel = byId("devices-class-filter");
                const prevClass = sel.value;
                sel.replaceChildren(new Option("All Device Classes", ""));
                for (const c of devicesReport.classes) sel.append(new Option(c, c));
                if ([...sel.options].some((o) => o.value === prevClass)) sel.value = prevClass;
                renderDevices();
            } catch (err) { show("devices-status", String(err)); }
        });
    }

    wireSortHeaders("devices-table", devSort, renderDevices);
    for (const btn of document.querySelectorAll("[data-dev-filter]")) {
        btn.addEventListener("click", () => {
            devFilter = btn.dataset.devFilter;
            for (const b of document.querySelectorAll("[data-dev-filter]")) b.classList.toggle("active", b === btn);
            renderDevices();
        });
    }
    byId("devices-refresh-btn")?.addEventListener("click", () => void loadDevices());
    byId("devices-search")?.addEventListener("input", renderDevices);
    byId("devices-class-filter")?.addEventListener("change", renderDevices);
    for (const btn of document.querySelectorAll("[data-driver-vendor]")) {
        btn.addEventListener("click", () => {
            invoke("devices_action", { action: { kind: "open_vendor", vendor: btn.dataset.driverVendor } })
                .then((m) => show("devices-status", m))
                .catch((e) => show("devices-status", String(e)));
        });
    }

    // Peripheral Recovery Sub-Tab (Print Spooler, Audio Stack, Bluetooth & PnP Rescan)
    let prLoaded = false;
    async function loadPeripheralRecovery() {
        await withBusy("pr-load", byId("pr-refresh-btn"), async () => {
            show("devices-status", "Querying Windows Audio, Bluetooth, Print Spooler & print queues…");
            try {
                const snap = await invoke("peripheral_recovery_snapshot");
                prLoaded = true;
                const adminBtns = [
                    "pr-restart-audio-btn",
                    "pr-restart-bt-btn",
                    "pr-restart-spooler-btn",
                    "pr-purge-spool-btn",
                    "pr-rescan-pnp-btn"
                ];
                for (const id of adminBtns) {
                    const b = byId(id);
                    if (!b) continue;
                    b.disabled = !snap.isAdmin;
                    b.title = snap.isAdmin
                        ? b.textContent.trim()
                        : "Restart CoreWatch as Administrator to perform this recovery action";
                }
                const svcHost = byId("pr-services");
                if (svcHost) {
                    svcHost.replaceChildren(...(snap.services || []).map((s) => {
                        const chip = element("span", `mod-kpi-chip ${s.running ? "tone-ok" : "tone-crit"}`);
                        chip.append(
                            document.createTextNode(`${s.displayName}: `),
                            element("strong", "", `${s.statusText} (${s.startType})`)
                        );
                        return chip;
                    }));
                    const privChip = element("span", `mod-kpi-chip ${snap.isAdmin ? "tone-ok" : "tone-purple"}`);
                    privChip.append(document.createTextNode("Privilege: "), element("strong", "", snap.isAdmin ? "Administrator" : "Standard User"));
                    svcHost.append(privChip);
                }
                const spoolBadge = byId("pr-spool-badge");
                if (spoolBadge) {
                    spoolBadge.textContent = `${snap.spoolStuckFiles} stuck file(s)`;
                    spoolBadge.className = "diag-pill " + (snap.spoolStuckFiles > 0 ? "diag-crit" : "diag-ok");
                }
                const audioHost = byId("pr-audio-list");
                if (audioHost) {
                    audioHost.replaceChildren();
                    if (!snap.audioSinks?.length) {
                        audioHost.append(element("div", "mod-card-sub", "No active audio output devices detected."));
                    } else {
                        for (const sink of snap.audioSinks) {
                            const row = element("div", "mod-card-head");
                            row.style.padding = "5px 7px";
                            row.style.borderRadius = "4px";
                            row.style.border = "1px solid var(--cw-border)";
                            row.append(element("span", "mod-card-sub", sink.name));
                            if (sink.isDefault) {
                                row.append(pill("DEFAULT", "ok"));
                            } else {
                                const btn = actionButton("Set Default", () => void runPrAction({ kind: "set_default_audio", endpoint_id: sink.id }, btn));
                                btn.className = "console-clear-btn";
                                row.append(btn);
                            }
                            audioHost.append(row);
                        }
                    }
                }
                const pBody = byId("pr-printers-rows");
                if (pBody) {
                    pBody.replaceChildren();
                    if (!snap.printers?.length) {
                        const tr = document.createElement("tr");
                        const td = element("td", "driver-text-node", "No printers installed.");
                        td.colSpan = 5;
                        tr.append(td);
                        pBody.append(tr);
                    } else {
                        for (const p of snap.printers) {
                            const tr = document.createElement("tr");
                            const nameTd = element("td", "", p.name);
                            if (p.isDefault) nameTd.append(document.createTextNode(" "), pill("DEFAULT", "ok"));
                            const actTd = document.createElement("td");
                            const purgeBtn = actionButton("Purge Queue", async () => {
                                if (!(await confirmDashboardAction(`Purge queue for '${p.name}'?`, "Delete all pending print jobs on this printer?", "Purge"))) return;
                                await runPrAction({ kind: "purge_printer_queue", printer_name: p.name }, purgeBtn);
                            });
                            purgeBtn.className = "console-clear-btn btn-danger";
                            purgeBtn.disabled = p.jobCount === 0;
                            actTd.append(purgeBtn);
                            tr.append(
                                nameTd,
                                element("td", "", p.portName || "—"),
                                element("td", "", p.offline ? pill("OFFLINE", "crit") : pill(p.statusText.toUpperCase(), "ok")),
                                element("td", "", String(p.jobCount)),
                                actTd
                            );
                            pBody.append(tr);
                        }
                    }
                }
                const jBody = byId("pr-jobs-rows");
                if (jBody) {
                    jBody.replaceChildren();
                    if (!snap.printJobs?.length) {
                        const tr = document.createElement("tr");
                        const td = element("td", "driver-text-node", "Print queue is clear — zero active jobs.");
                        td.colSpan = 7;
                        tr.append(td);
                        jBody.append(tr);
                    } else {
                        for (const j of snap.printJobs) {
                            const tr = document.createElement("tr");
                            const actTd = document.createElement("td");
                            const cancelBtn = actionButton("Cancel", () => void runPrAction({ kind: "cancel_print_job", printer_name: j.printerName, job_id: j.jobId }, cancelBtn));
                            cancelBtn.className = "console-clear-btn btn-danger";
                            actTd.append(cancelBtn);
                            tr.append(
                                element("td", "", `#${j.jobId}`),
                                element("td", "", j.printerName),
                                element("td", "", j.document),
                                element("td", "", j.owner),
                                element("td", "", `${j.pages} pg · ${j.sizeKb} KB`),
                                element("td", "", j.status),
                                actTd
                            );
                            jBody.append(tr);
                        }
                    }
                }
                show("devices-status", `Recovery ready — ${snap.audioSinks.length} audio sink(s), ${snap.printers.length} printer(s), ${snap.printJobs.length} queued job(s).`);
            } catch (err) {
                show("devices-status", String(err));
                toast(String(err), "crit");
            }
        });
    }

    async function runPrAction(action, btn = null) {
        await withBusy("pr-action", btn, async () => {
            try {
                const msg = await invoke("peripheral_recovery_action", { action });
                show("devices-status", msg);
                toast(msg, "ok");
                await loadPeripheralRecovery();
            } catch (err) {
                show("devices-status", String(err));
                toast(String(err), "crit");
            }
        });
    }

    for (const tabBtn of document.querySelectorAll("#devices-subtabs [data-dev-tab]")) {
        tabBtn.addEventListener("click", () => {
            const tab = tabBtn.dataset.devTab;
            for (const b of document.querySelectorAll("#devices-subtabs [data-dev-tab]")) {
                b.classList.toggle("active", b === tabBtn);
            }
            const hw = byId("devices-pane-hardware");
            const rec = byId("devices-pane-recovery");
            if (hw) hw.hidden = tab !== "hardware";
            if (rec) rec.hidden = tab !== "recovery";
            if (tab === "recovery" && !prLoaded) void loadPeripheralRecovery();
        });
    }

    byId("pr-refresh-btn")?.addEventListener("click", () => void loadPeripheralRecovery());
    byId("pr-restart-audio-btn")?.addEventListener("click", async (ev) => {
        if (!(await confirmDashboardAction("Restart Audio Stack?", "Audio playback will pause briefly while AudioEndpointBuilder and Audiosrv restart.", "Restart Audio"))) return;
        await runPrAction({ kind: "restart_audio_stack" }, ev.currentTarget);
    });
    byId("pr-restart-bt-btn")?.addEventListener("click", async (ev) => {
        if (!(await confirmDashboardAction("Restart Bluetooth Service?", "Paired Bluetooth headsets and controllers will briefly reconnect.", "Restart Bluetooth"))) return;
        await runPrAction({ kind: "restart_bluetooth_stack" }, ev.currentTarget);
    });
    byId("pr-restart-spooler-btn")?.addEventListener("click", async (ev) => {
        if (!(await confirmDashboardAction("Restart Print Spooler?", "Restart the Windows Print Spooler service without deleting queued files.", "Restart Spooler"))) return;
        await runPrAction({ kind: "restart_spooler", clear_stuck_files: false }, ev.currentTarget);
    });
    byId("pr-purge-spool-btn")?.addEventListener("click", async (ev) => {
        if (!(await confirmDashboardAction("Purge Stuck Spool Files?", "Stop Print Spooler, delete orphaned .spl/.shd files in spool\\PRINTERS, and restart the service.", "Purge & Restart"))) return;
        await runPrAction({ kind: "restart_spooler", clear_stuck_files: true }, ev.currentTarget);
    });
    byId("pr-rescan-pnp-btn")?.addEventListener("click", (ev) => void runPrAction({ kind: "rescan_pnp_hardware" }, ev.currentTarget));

    // =========================================================================
    // 4. FILE ORGANIZER (Known Folder Chips + Recursive + Skip Duplicates)
    // =========================================================================
    function renderOrganizer(state, moves = null) {
        const undoBtn = byId("org-undo-btn");
        if (undoBtn) {
            undoBtn.disabled = !state.canUndo;
            undoBtn.textContent = state.canUndo ? `↩️ Undo Last (${state.lastUndoCount})` : "↩️ Undo Last";
        }
        const chipsEl = byId("org-known-folders");
        if (chipsEl && Array.isArray(state.knownFolders)) {
            chipsEl.replaceChildren();
            for (const kf of state.knownFolders) {
                const btn = element("button", "mod-filter-pill", `📂 ${kf.label} (${kf.fileCount})`);
                btn.type = "button";
                btn.title = kf.path;
                btn.addEventListener("click", () => {
                    const src = byId("org-source-input");
                    if (src) src.value = kf.path;
                    const dupeDir = byId("org-dupe-dir");
                    if (dupeDir) dupeDir.value = kf.path;
                    show("org-status", `Selected folder: ${kf.path}`);
                });
                chipsEl.append(btn);
            }
        }
        const tbody = byId("org-rules-rows");
        tbody.replaceChildren();
        for (const r of state.rules) {
            const tr = document.createElement("tr");
            const acts = element("div", "panel-actions");
            const togBtn = actionButton(r.enabled ? "Disable" : "Enable", () => void runOrganizer({ kind: "toggle_rule", id: r.id, enabled: !r.enabled }, togBtn));
            const delBtn = actionButton("Delete", async () => {
                if (!(await confirmDashboardAction(`Delete Rule '${r.name}'?`, "Remove this file organizer rule?", "Delete"))) return;
                await runOrganizer({ kind: "delete_rule", id: r.id }, delBtn);
            });
            delBtn.className = "console-clear-btn btn-danger";
            acts.append(togBtn, delBtn);
            tr.append(
                element("td", "", r.name),
                element("td", "", r.folder + "/"),
                element("td", "mod-card-sub", r.extensions.join(", ")),
                (() => { const td = document.createElement("td"); td.append(pill(r.enabled ? "ACTIVE" : "OFF", r.enabled ? "ok" : "crit")); return td; })(),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
        if (moves !== null) {
            const pre = byId("org-preview-pre");
            const totalBytes = moves.reduce((acc, m) => acc + (m.bytes || 0), 0);
            pre.textContent = moves.length
                ? `Planned ${moves.length} file(s) · ${fmtBytes(totalBytes)}\n`
                    + moves.map((m) => `[${m.ruleName}]  ${m.fileName} (${fmtBytes(m.bytes || 0)})  →  ${m.to}`).join("\n")
                : "No files in the source folder matched the active rules.";
        }
    }

    async function runOrganizer(action, btn = null) {
        return withBusy("organizer", btn, async () => {
            try {
                const res = await invoke("organizer_action", { action });
                renderOrganizer(res.state, res.moves);
                show("org-status", res.message);
                return true;
            } catch (err) {
                show("org-status", String(err));
                toast(String(err), "crit");
                return false;
            }
        });
    }

    async function loadOrganizer() {
        try {
            const state = await invoke("organizer_state");
            const prefs = await invoke("dashboard_preferences").catch(() => null);
            const destInput = byId("org-dest-input");
            if (destInput && !destInput.value && prefs?.settings?.directories?.organizerDestRoot) {
                destInput.value = prefs.settings.directories.organizerDestRoot;
            }
            renderOrganizer(state);
        } catch (err) { show("org-status", String(err)); }
    }

    byId("org-preview-btn")?.addEventListener("click", (ev) => void runOrganizer({
        kind: "preview",
        source: byId("org-source-input").value,
        dest: byId("org-dest-input").value,
        recursive: Boolean(byId("org-recursive")?.checked)
    }, ev.currentTarget));
    byId("org-apply-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Organize Files Now?", "Move matched files from the source folder into categorized destination subfolders? (1-click Undo is available afterward.)", "Organize"))) return;
        await runOrganizer({
            kind: "apply",
            source: byId("org-source-input").value,
            dest: byId("org-dest-input").value,
            recursive: Boolean(byId("org-recursive")?.checked),
            skip_duplicates: Boolean(byId("org-skip-dupes")?.checked)
        }, btn);
    });
    byId("org-undo-btn")?.addEventListener("click", (ev) => void runOrganizer({ kind: "undo_last" }, ev.currentTarget));
    byId("org-reset-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Reset Organizer Rules?", "Restore default file categorization rules?", "Reset"))) return;
        await runOrganizer({ kind: "reset_defaults" }, btn);
    });
    for (const [btnId, inputId] of [["org-browse-src", "org-source-input"], ["org-browse-dst", "org-dest-input"], ["org-dupe-browse", "org-dupe-dir"]]) {
        byId(btnId)?.addEventListener("click", (ev) => void withBusy("org-browse", ev.currentTarget, async () => {
            const cur = byId(inputId)?.value || "";
            const picked = await invoke("pick_folder", { initial: cur }).catch(() => null);
            if (picked) byId(inputId).value = picked;
        }));
    }
    for (const [btnId, inputId] of [["org-open-src", "org-source-input"], ["org-open-dst", "org-dest-input"], ["org-open-dupe", "org-dupe-dir"]]) {
        byId(btnId)?.addEventListener("click", (ev) => void withBusy("org-open", ev.currentTarget, async () => {
            let folder = byId(inputId)?.value?.trim() || "";
            if (!folder && inputId === "org-dest-input") {
                folder = byId("org-source-input")?.value?.trim() || "";
            }
            if (!folder) {
                show("org-status", "Enter or pick a folder first.");
                return;
            }
            const res = await invoke("organizer_action", { action: { kind: "open_folder", path: folder } });
            if (res?.message) show("org-status", res.message);
        }));
    }
    byId("org-add-rule-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        const ok = await runOrganizer({
            kind: "save_rule",
            rule: { id: "", name: f.name.value, folder: f.folder.value, extensions: f.extensions.value.split(",").map((s) => s.trim()).filter(Boolean), enabled: true }
        }, submitBtn);
        if (ok) f.reset();
    });

    // Duplicate Finder & Side-by-Side Comparison
    let orgDupeReport = null;
    let activeDupeHash = null;
    const dupePreviewCache = new Map();

    function setOrgTab(tab) {
        const isDupes = tab === "dupes";
        const sortPane = byId("org-pane-sort");
        const dupesPane = byId("org-pane-dupes");
        if (sortPane) sortPane.hidden = isDupes;
        if (dupesPane) dupesPane.hidden = !isDupes;
        byId("org-tab-sort")?.classList.toggle("active", !isDupes);
        byId("org-tab-dupes")?.classList.toggle("active", isDupes);
        byId("org-tab-sort")?.setAttribute("aria-selected", String(!isDupes));
        byId("org-tab-dupes")?.setAttribute("aria-selected", String(isDupes));
        if (isDupes) {
            const dupeDir = byId("org-dupe-dir");
            const src = byId("org-source-input");
            if (dupeDir && !dupeDir.value && src?.value) dupeDir.value = src.value;
        }
    }
    byId("org-subtabs")?.addEventListener("click", (ev) => {
        const btn = ev.target.closest("button[data-org-tab]");
        if (btn) setOrgTab(btn.dataset.orgTab);
    });

    const fmtDateMs = (ms) => ms ? new Date(ms).toLocaleString() : "—";

    async function loadFilePreviewInto(hostEl, file) {
        if (!hostEl || !file) return;
        const cached = dupePreviewCache.get(file.path);
        const renderPreview = (prev) => {
            hostEl.replaceChildren();
            if (prev?.kind === "image" && prev.imageDataUrl) {
                const img = document.createElement("img");
                img.src = prev.imageDataUrl;
                img.alt = file.fileName;
                hostEl.append(img);
            } else if (prev?.kind === "text" && prev.textSnippet != null) {
                const pre = document.createElement("pre");
                pre.textContent = prev.textSnippet + (prev.truncated ? "\n… (truncated at 4 KB)" : "");
                hostEl.append(pre);
            } else {
                const wrap = element("div", "panel-actions");
                const ico = document.createElement("img");
                ico.className = "cw-app-icon";
                ico.alt = "";
                ico.src = `http://corewatch-icon.localhost/?path=${encodeURIComponent(file.path)}`;
                ico.addEventListener("error", () => { ico.hidden = true; });
                wrap.append(ico, element("span", "mod-card-sub", `${file.extension ? `.${file.extension.toUpperCase()} ` : ""}Binary file · ${fmtBytes(file.size)}`));
                hostEl.append(wrap);
            }
        };
        if (cached) {
            renderPreview(cached);
            return;
        }
        if (!file.isImage && !file.isText) {
            renderPreview({ kind: "binary" });
            return;
        }
        hostEl.textContent = "Loading preview…";
        try {
            const res = await invoke("organizer_action", { action: { kind: "preview_file", path: file.path } });
            if (res.filePreview) {
                dupePreviewCache.set(file.path, res.filePreview);
                if (hostEl.isConnected) renderPreview(res.filePreview);
            }
        } catch {
            if (hostEl.isConnected) renderPreview({ kind: "binary" });
        }
    }

    async function recycleDupePaths(paths, triggerBtn) {
        if (!paths.length) return;
        const ok = await confirmDashboardAction(
            `Recycle ${paths.length} Duplicate File(s)?`,
            `Move ${paths.length} duplicate copy/copies to the Windows Recycle Bin? You can still restore them from the Recycle Bin if needed.`,
            "Move to Recycle Bin"
        );
        if (!ok) return;
        await withBusy("organizer", triggerBtn, async () => {
            try {
                const res = await invoke("organizer_action", { action: { kind: "recycle_duplicates", paths } });
                show("org-status", res.message);
                toast(res.message, "ok");
                const removed = new Set(paths);
                if (orgDupeReport) {
                    for (const g of orgDupeReport.groups) {
                        g.files = g.files.filter((f) => !removed.has(f.path));
                        g.reclaimableBytes = g.files.length > 1 ? g.size * (g.files.length - 1) : 0;
                    }
                    orgDupeReport.groups = orgDupeReport.groups.filter((g) => g.files.length >= 2);
                    orgDupeReport.groupCount = orgDupeReport.groups.length;
                    orgDupeReport.duplicateFileCount = orgDupeReport.groups.reduce((s, g) => s + (g.files.length - 1), 0);
                    orgDupeReport.reclaimableBytes = orgDupeReport.groups.reduce((s, g) => s + g.reclaimableBytes, 0);
                    renderDupeReport(orgDupeReport);
                    const nextGroup = orgDupeReport.groups.find((g) => g.hash === activeDupeHash) || null;
                    renderDupeCompare(nextGroup, 0, 1);
                }
            } catch (err) {
                show("org-status", String(err));
                toast(String(err), "crit");
            }
        });
    }

    function renderDupeCompare(group, leftIdx = 0, rightIdx = 1) {
        const panel = byId("org-dupe-compare");
        if (!panel) return;
        if (!group || group.files.length < 2) {
            activeDupeHash = null;
            panel.hidden = true;
            panel.replaceChildren();
            return;
        }
        activeDupeHash = group.hash;
        const lIdx = Math.min(Math.max(0, leftIdx), group.files.length - 1);
        let rIdx = Math.min(Math.max(0, rightIdx), group.files.length - 1);
        if (rIdx === lIdx) rIdx = lIdx === 0 ? 1 : 0;

        panel.hidden = false;
        panel.replaceChildren();

        const head = element("div", "mod-card-head");
        const titleWrap = element("div", "panel-actions");
        titleWrap.append(
            element("strong", "", `⚖️ Side-by-Side Comparison · ${group.files[0].fileName}`),
            pill(`${group.files.length} identical copies`, "warn"),
            pill(`${fmtBytes(group.size)} each`, "neutral"),
            pill(`SHA-256 ${group.hash.slice(0, 12)}`, "neutral")
        );
        head.append(titleWrap, actionButton("✕ Close", () => renderDupeCompare(null)));
        panel.append(head);

        if (group.files.length > 2) {
            const pickBar = element("div", "mod-toolbar");
            const mkSel = (curIdx, otherIdx, onPick) => {
                const sel = document.createElement("select");
                sel.className = "tab-sort-select";
                group.files.forEach((f, idx) => {
                    sel.append(new Option(`#${idx + 1} ${f.fileName} (${f.parentDir})`, String(idx), idx === curIdx, idx === curIdx));
                });
                sel.addEventListener("change", () => onPick(Number(sel.value)));
                return sel;
            };
            pickBar.append(
                element("span", "mod-card-sub", "Left:"),
                mkSel(lIdx, rIdx, (n) => renderDupeCompare(group, n, rIdx)),
                element("span", "mod-card-sub", "Right:"),
                mkSel(rIdx, lIdx, (n) => renderDupeCompare(group, lIdx, n))
            );
            panel.append(pickBar);
        }

        const grid = element("div", "org-compare-grid");
        const buildSide = (file, idx, sideLabel) => {
            const card = element("div", "org-compare-side");
            const sHead = element("div", "mod-card-head");
            const badges = element("div", "panel-actions");
            badges.append(element("strong", "", `${sideLabel}: ${file.fileName}`));
            if (idx === 0) badges.append(pill("OLDEST", "ok"));
            else if (idx === group.files.length - 1) badges.append(pill("NEWEST", "neutral"));
            sHead.append(badges);

            const prevBox = element("div", "org-compare-preview");
            void loadFilePreviewInto(prevBox, file);

            const meta = element("div", "org-compare-meta");
            meta.append(
                element("span", "", "Full Path"), element("span", "mod-mono", file.path),
                element("span", "", "Folder"), element("span", "", file.parentDir),
                element("span", "", "Size"), element("span", "", fmtBytes(file.size)),
                element("span", "", "Modified"), element("span", "", fmtDateMs(file.modifiedMs)),
                element("span", "", "Created"), element("span", "", fmtDateMs(file.createdMs))
            );

            const acts = element("div", "panel-actions");
            const keepBtn = actionButton(
                group.files.length === 2 ? "✅ Keep This (Recycle Other)" : `✅ Keep This (Recycle ${group.files.length - 1} Others)`,
                () => {
                    const others = group.files.filter((f) => f.path !== file.path).map((f) => f.path);
                    void recycleDupePaths(others, keepBtn);
                }
            );
            keepBtn.className = "console-clear-btn btn-accent-action";

            const delThisBtn = actionButton("🗑️ Recycle This", () => void recycleDupePaths([file.path], delThisBtn));
            delThisBtn.className = "console-clear-btn btn-danger";

            acts.append(
                keepBtn,
                delThisBtn,
                actionButton("📂 Reveal", () => {
                    invoke("organizer_action", { action: { kind: "reveal_file", path: file.path } }).catch((e) => show("org-status", String(e)));
                }),
                actionButton("↗ Open", () => {
                    invoke("organizer_action", { action: { kind: "open_file", path: file.path } }).catch((e) => show("org-status", String(e)));
                })
            );

            card.append(sHead, prevBox, meta, acts);
            return card;
        };

        grid.append(
            buildSide(group.files[lIdx], lIdx, `Copy #${lIdx + 1}`),
            buildSide(group.files[rIdx], rIdx, `Copy #${rIdx + 1}`)
        );
        panel.append(grid);
        byId("org-scroll")?.scrollTo({ top: 0, behavior: "smooth" });
    }

    function renderDupeReport(report) {
        const kpi = byId("org-dupe-kpi");
        if (kpi && report) {
            kpi.replaceChildren(
                kpiChip("Files Scanned", report.scannedFiles),
                kpiChip("Duplicate Groups", report.groupCount, report.groupCount ? "warn" : "ok"),
                kpiChip("Extra Copies", report.duplicateFileCount, report.duplicateFileCount ? "warn" : "ok"),
                kpiChip("Reclaimable", fmtBytes(report.reclaimableBytes), report.reclaimableBytes ? "ok" : "")
            );
        }
        const tbody = byId("org-dupe-rows");
        if (!tbody) return;
        tbody.replaceChildren();
        if (!report || !report.groups.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", report ? "No duplicate files found in this directory." : "Pick a folder above and click Scan for Duplicates.");
            td.colSpan = 6;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const g of report.groups) {
            const tr = document.createElement("tr");
            const sample = g.files[0];
            const nameTd = document.createElement("td");
            nameTd.append(element("div", "", sample.fileName), element("div", "mod-card-sub mod-mono", `SHA-256 ${g.hash.slice(0, 12)}`));
            const folders = [...new Set(g.files.map((f) => f.parentDir))];
            const folderText = folders.length <= 2 ? folders.join(" · ") : `${folders[0]} (+${folders.length - 1} folders)`;
            const acts = element("div", "panel-actions");
            const cmpBtn = actionButton("⚖️ Compare", () => renderDupeCompare(g, 0, g.files.length - 1));
            cmpBtn.className = "console-clear-btn btn-accent-action";
            acts.append(cmpBtn);
            tr.append(
                nameTd,
                (() => { const td = document.createElement("td"); td.append(pill(`${g.files.length} copies`, "warn")); return td; })(),
                element("td", "mod-mono", fmtBytes(g.size)),
                element("td", "mod-mono", fmtBytes(g.reclaimableBytes)),
                element("td", "mod-card-sub", folderText),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
    }

    byId("org-dupe-scan-btn")?.addEventListener("click", (ev) => {
        const dir = (byId("org-dupe-dir")?.value || "").trim();
        if (!dir) { show("org-status", "Select or enter a directory to scan for duplicates."); return; }
        void withBusy("organizer", ev.currentTarget, async () => {
            show("org-status", `Scanning ${dir} for duplicate files (SHA-256)…`);
            try {
                const res = await invoke("organizer_action", {
                    action: {
                        kind: "scan_duplicates",
                        source: dir,
                        recursive: Boolean(byId("org-dupe-recursive")?.checked),
                        min_bytes: Number(byId("org-dupe-min-size")?.value || 1)
                    }
                });
                dupePreviewCache.clear();
                orgDupeReport = res.duplicates || null;
                renderDupeReport(orgDupeReport);
                renderDupeCompare(null);
                show("org-status", res.message);
                toast(res.message, orgDupeReport?.groupCount ? "warn" : "ok");
            } catch (err) {
                show("org-status", String(err));
                toast(String(err), "crit");
            }
        });
    });

    // =========================================================================
    // 5. APP INSTALLER (Curated WinGet Apps + Instant Filter + Select Essentials)
    // =========================================================================
    const selectedPkgIds = new Set();
    let appCatalog = [];

    function updateBatchBtn() {
        const btn = byId("appstore-install-btn");
        if (btn) {
            btn.disabled = selectedPkgIds.size === 0 || busyKeys.has("appstore-install");
            btn.textContent = `⬇️ Install Selected (${selectedPkgIds.size})`;
        }
    }

    const CATALOG_SECTIONS = [
        { key: "Developer",     label: "Developer Tools",     icon: "🛠️" },
        { key: "Runtimes",      label: "Runtimes & SDKs",     icon: "⚙️" },
        { key: "Gaming",        label: "Gaming",              icon: "🎮" },
        { key: "Game Dev",      label: "Game Dev",            icon: "🕹️" },
        { key: "Utilities",     label: "PC Utilities",        icon: "🧰" },
        { key: "Networking",    label: "Networking & Remote", icon: "🌐" },
        { key: "Media",         label: "Media & Creative",    icon: "🎬" },
        { key: "Browsers",      label: "Browsers",            icon: "🌍" },
        { key: "Communication", label: "Communication",       icon: "💬" },
    ];
    const CATALOG_SECTION_MAP = new Map(CATALOG_SECTIONS.map((s) => [s.key, s]));
    const collapsedCatalogSections = new Set();

    function buildCatalogCard(app) {
        {
            const versions = Array.isArray(app.versions) && app.versions.length > 1 ? app.versions : null;
            let activeVer = versions
                ? (versions.find((v) => v.installed) || versions[0])
                : {
                    id: app.id,
                    label: "",
                    installed: app.installed,
                    installedVersion: app.installedVersion,
                    installedAppId: app.installedAppId,
                    launchTarget: app.launchTarget,
                };

            const card = element("div", "mod-card appstore-card" + (selectedPkgIds.has(activeVer.id) ? " is-active" : "") + (activeVer.installed ? " is-installed" : ""));
            const head = element("div", "mod-card-head appstore-card-head");
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.className = "appstore-card-check";
            cb.title = `Select ${app.name} for batch install/uninstall`;
            cb.setAttribute("aria-label", `Select ${app.name}`);
            cb.checked = selectedPkgIds.has(activeVer.id);
            cb.addEventListener("change", () => {
                if (cb.checked) selectedPkgIds.add(activeVer.id);
                else selectedPkgIds.delete(activeVer.id);
                card.classList.toggle("is-active", cb.checked);
                updateBatchBtn();
            });
            const titleEl = element("strong", "appstore-card-title", app.name);
            titleEl.title = app.name;
            head.append(titleEl, cb);

            const badges = element("div", "appstore-card-badges");
            const descEl = element("div", "mod-card-sub appstore-card-desc", app.description);
            card.append(head, badges, descEl);

            let verSel = null;
            if (versions) {
                const verRow = element("div", "appstore-ver-row");
                const verLbl = element("span", "mod-card-sub", "Version:");
                verSel = document.createElement("select");
                verSel.className = "tab-sort-select appstore-ver-select";
                verSel.setAttribute("aria-label", `${app.name} version`);
                for (const v of versions) {
                    const opt = document.createElement("option");
                    opt.value = v.id;
                    opt.textContent = v.installed ? `✓ ${v.label}` : v.label;
                    verSel.append(opt);
                }
                verSel.value = activeVer.id;
                verRow.append(verLbl, verSel);
                card.append(verRow);
            }

            const foot = element("div", "mod-card-head appstore-card-foot");
            const renderCardState = () => {
                badges.replaceChildren();
                if (activeVer.installed) {
                    const instPill = pill("✓ Installed", "ok");
                    if (activeVer.installedVersion) instPill.title = `Installed version: ${activeVer.installedVersion}`;
                    badges.append(instPill);
                } else if (app.essential) {
                    const essPill = pill("★ Recommended", "ok");
                    essPill.title = "Recommended essential tool";
                    badges.append(essPill);
                }
                badges.append(pill(CATALOG_SECTION_MAP.get(app.category)?.label || app.category, "neutral"));
                cb.checked = selectedPkgIds.has(activeVer.id);
                card.classList.toggle("is-active", cb.checked);
                card.classList.toggle("is-installed", Boolean(activeVer.installed));

                foot.replaceChildren();
                const pkgText = activeVer.installedVersion ? `${activeVer.id} · v${activeVer.installedVersion}` : activeVer.id;
                const pkgLabel = element("div", "mod-card-sub mod-mono appstore-pkg-id", pkgText);
                pkgLabel.title = pkgText;
                const footBtns = element("div", "appstore-foot-actions");
                foot.append(pkgLabel, footBtns);
                if (activeVer.launchTarget) {
                    const launchBtn = actionButton("▶ Launch", (ev) => {
                        ev.preventDefault();
                        ev.stopPropagation();
                        invoke("app_installer_action", { action: { kind: "launch", target: activeVer.launchTarget } })
                            .then((msg) => {
                                show("appstore-status", String(msg));
                                toast(String(msg), "ok");
                            })
                            .catch((err) => {
                                show("appstore-status", String(err));
                                toast(String(err), "crit");
                            });
                    });
                    launchBtn.className = "console-clear-btn btn-accent-action appstore-launch-btn";
                    launchBtn.title = `Launch ${app.name} (${activeVer.launchTarget})`;
                    footBtns.append(launchBtn);
                }
                if (activeVer.installed) {
                    const unBtn = actionButton("🗑 Uninstall", async (ev) => {
                        ev.preventDefault();
                        ev.stopPropagation();
                        if (busyKeys.has("appstore-install")) {
                            toast("Another package operation is currently running — please wait.", "info");
                            return;
                        }
                        if (!(await confirmDashboardAction(`Uninstall ${app.name}?`, `Uninstall ${app.name} (${activeVer.id}) via WinGet / Windows uninstaller?`, "Uninstall"))) return;
                        await withBusy("appstore-install", unBtn, async () => {
                            show("appstore-status", `Uninstalling ${app.name} (${activeVer.id})…`);
                            window.cwAppCenterLog?.start(`Uninstalling ${app.name} (${activeVer.id})…`);
                            try {
                                const out = await invoke("app_installer_action", {
                                    action: {
                                        kind: "uninstall",
                                        id: activeVer.id,
                                        installed_app_id: activeVer.installedAppId || null,
                                    },
                                });
                                window.cwAppCenterLog?.finish(`Uninstalled ${app.name}`, String(out), true);
                                await loadAppStore(true);
                                window.dispatchEvent(new CustomEvent("cw-apps-changed"));
                                show("appstore-status", String(out));
                                toast(`Uninstalled ${app.name}`, "ok");
                            } catch (err) {
                                const msg = String(err);
                                window.cwAppCenterLog?.finish(`Uninstall failed: ${app.name}`, msg, false);
                                show("appstore-status", msg);
                                toast(msg, "crit", 4500);
                            }
                        });
                    });
                    unBtn.className = "console-clear-btn btn-danger appstore-launch-btn";
                    unBtn.title = `Uninstall ${app.name}`;
                    footBtns.append(unBtn);
                } else {
                    const instBtn = actionButton("⬇ Install", async (ev) => {
                        ev.preventDefault();
                        ev.stopPropagation();
                        if (busyKeys.has("appstore-install")) {
                            toast("Another package operation is currently running — please wait.", "info");
                            return;
                        }
                        await withBusy("appstore-install", instBtn, async () => {
                            show("appstore-status", `Installing ${app.name} (${activeVer.id}) via WinGet / Choco / Scoop…`);
                            window.cwAppCenterLog?.start(`Installing ${app.name} (${activeVer.id}) via App Center smart installer…`);
                            try {
                                const logOut = await invoke("app_installer_action", {
                                    action: { kind: "install_batch", ids: [activeVer.id], manager: "auto" },
                                });
                                window.cwAppCenterLog?.finish(`Installed ${app.name}`, String(logOut), true);
                                selectedPkgIds.delete(activeVer.id);
                                await loadAppStore(true);
                                window.dispatchEvent(new CustomEvent("cw-apps-changed"));
                                show("appstore-status", String(logOut));
                                toast(`Installed ${app.name}`, "ok");
                            } catch (err) {
                                const msg = String(err);
                                window.cwAppCenterLog?.finish(`Install failed: ${app.name}`, msg, false);
                                show("appstore-status", msg);
                                toast(msg, "crit", 4500);
                            }
                        });
                    });
                    instBtn.className = "console-clear-btn btn-accent-action appstore-launch-btn";
                    instBtn.title = `Install ${app.name} (${activeVer.id}) via WinGet (with Chocolatey / Scoop fallback)`;
                    footBtns.append(instBtn);
                }
            };
            if (verSel) {
                verSel.addEventListener("change", () => {
                    const next = versions.find((v) => v.id === verSel.value);
                    if (next) {
                        activeVer = next;
                        renderCardState();
                    }
                });
            }
            renderCardState();
            card.append(foot);
            return card;
        }
    }

    function renderCatalog() {
        const host = byId("appstore-catalog-grid");
        if (!host) return;
        const cat = byId("appstore-cat-filter")?.value || "";
        const q = (byId("appstore-local-filter")?.value || "").trim().toLowerCase();
        const matches = appCatalog.filter((a) => {
            if (cat && a.category !== cat) return false;
            if (!q) return true;
            const secLabel = (CATALOG_SECTION_MAP.get(a.category)?.label || "").toLowerCase();
            return a.name.toLowerCase().includes(q)
                || a.description.toLowerCase().includes(q)
                || a.id.toLowerCase().includes(q)
                || a.category.toLowerCase().includes(q)
                || secLabel.includes(q);
        });
        const installedCount = appCatalog.filter((a) => a.installed).length;
        host.replaceChildren();

        if (!matches.length) {
            host.append(element("div", "mod-card appstore-empty", "No curated packages match your filter."));
            show("appstore-status", `Showing 0 of ${appCatalog.length} curated packages (WinGet · Choco · Scoop) · ${installedCount} installed · ${selectedPkgIds.size} selected.`);
            updateBatchBtn();
            return;
        }

        const grouped = new Map();
        for (const a of matches) {
            if (!grouped.has(a.category)) grouped.set(a.category, []);
            grouped.get(a.category).push(a);
        }

        const orderedKeys = [];
        for (const s of CATALOG_SECTIONS) {
            if (grouped.has(s.key)) orderedKeys.push(s.key);
        }
        const extraKeys = [...grouped.keys()]
            .filter((k) => !CATALOG_SECTION_MAP.has(k))
            .sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
        orderedKeys.push(...extraKeys);

        const forceExpand = Boolean(cat || q);
        for (const key of orderedKeys) {
            const apps = grouped.get(key)
                .slice()
                .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
            const meta = CATALOG_SECTION_MAP.get(key) || { key, label: key, icon: "📦" };
            const secInstalled = apps.filter((a) => a.installed).length;
            const isCollapsed = !forceExpand && collapsedCatalogSections.has(key);

            const section = document.createElement("section");
            section.className = "appstore-section" + (isCollapsed ? " is-collapsed" : "");

            const header = document.createElement("button");
            header.type = "button";
            header.className = "appstore-section-head";
            header.setAttribute("aria-expanded", String(!isCollapsed));
            const titleWrap = element("span", "appstore-section-title");
            const chev = element("span", "appstore-section-chev", isCollapsed ? "▸" : "▾");
            titleWrap.append(chev, element("span", "", `${meta.icon} ${meta.label}`));
            const metaWrap = element("span", "appstore-section-meta");
            metaWrap.append(
                pill(`${apps.length} ${apps.length === 1 ? "app" : "apps"}`, "neutral"),
                ...(secInstalled > 0 ? [pill(`${secInstalled} installed`, "ok")] : [])
            );
            header.append(titleWrap, metaWrap);

            const sectionGrid = element("div", "mod-grid appstore-section-grid");
            sectionGrid.hidden = isCollapsed;
            header.addEventListener("click", () => {
                if (forceExpand) return;
                const nextCollapsed = !collapsedCatalogSections.has(key);
                if (nextCollapsed) collapsedCatalogSections.add(key);
                else collapsedCatalogSections.delete(key);
                section.classList.toggle("is-collapsed", nextCollapsed);
                sectionGrid.hidden = nextCollapsed;
                chev.textContent = nextCollapsed ? "▸" : "▾";
                header.setAttribute("aria-expanded", String(!nextCollapsed));
            });

            for (const app of apps) sectionGrid.append(buildCatalogCard(app));
            section.append(header, sectionGrid);
            host.append(section);
        }

        show("appstore-status", `Showing ${matches.length} of ${appCatalog.length} curated packages across ${orderedKeys.length} ${orderedKeys.length === 1 ? "section" : "sections"} (WinGet · Choco · Scoop) · ${installedCount} installed · ${selectedPkgIds.size} selected.`);
        updateBatchBtn();
    }

    let pkgManagers = [];
    async function loadPackageManagers(force = false) {
        const strip = byId("appmgr-managers-strip");
        if (!strip) return;
        try {
            if (!pkgManagers.length || force) {
                pkgManagers = await invoke("app_installer_managers");
            }
            strip.replaceChildren(...pkgManagers.map((m) => {
                const btn = document.createElement("button");
                btn.type = "button";
                if (m.available) {
                    btn.className = "diag-pill diag-ok appmgr-pill-btn";
                    btn.textContent = `${m.name}: ON`;
                    btn.title = `${m.name} (${m.version || "detected"})`;
                    btn.disabled = true;
                } else {
                    btn.className = "diag-pill diag-crit appmgr-pill-btn is-installable";
                    btn.textContent = `${m.name}: OFF`;
                    btn.title = `Click to install ${m.name}`;
                    btn.addEventListener("click", async () => {
                        if (busyKeys.has("appstore-mgr-install")) {
                            toast("Another package manager install is running — please wait.", "info");
                            return;
                        }
                        const hint = m.id === "choco"
                            ? "Chocolatey requires CoreWatch to be running as Administrator."
                            : m.id === "scoop"
                                ? "Scoop will be installed for your user profile via get.scoop.sh."
                                : "WinGet (App Installer) will be downloaded and registered.";
                        if (!(await confirmDashboardAction(`Install ${m.name}?`, hint, `Install ${m.name}`))) return;
                        await withBusy("appstore-mgr-install", btn, async () => {
                            btn.disabled = true;
                            btn.textContent = `⏳ ${m.name}…`;
                            window.cwAppCenterLog?.start(`Installing package manager: ${m.name}…`);
                            try {
                                const out = await invoke("app_installer_action", { action: { kind: "install_manager", manager: m.id } });
                                window.cwAppCenterLog?.finish(`Installed ${m.name}`, String(out), true);
                                toast(`${m.name} installed`, "ok", 3500);
                                await loadPackageManagers(true);
                            } catch (err) {
                                const msg = String(err);
                                window.cwAppCenterLog?.finish(`Failed to install ${m.name}`, msg, false);
                                toast(msg, "crit", 5000);
                                await loadPackageManagers(true);
                            }
                        });
                    });
                }
                return btn;
            }));
        } catch { /* ignore */ }
    }

    async function loadAppStore(forceReload = false) {
        void loadPackageManagers(forceReload);
        try {
            if (!appCatalog.length || forceReload) {
                appCatalog = await invoke("app_installer_catalog");
                const sel = byId("appstore-cat-filter");
                const prev = sel?.value || "";
                sel.replaceChildren(new Option(`All Categories (${appCatalog.length})`, ""));
                const counts = new Map();
                for (const a of appCatalog) counts.set(a.category, (counts.get(a.category) || 0) + 1);
                for (const s of CATALOG_SECTIONS) {
                    const n = counts.get(s.key) || 0;
                    if (n > 0) sel.append(new Option(`${s.label} (${n})`, s.key));
                }
                const extraCats = [...counts.keys()]
                    .filter((k) => !CATALOG_SECTION_MAP.has(k))
                    .sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
                for (const c of extraCats) sel.append(new Option(`${c} (${counts.get(c)})`, c));
                if (prev) sel.value = prev;
            }
            renderCatalog();
        } catch (err) {
            show("appstore-status", String(err));
        }
    }
    window.addEventListener("cw-appmgr-pane", (ev) => {
        if (ev.detail === "managers") void loadPackageManagers(false);
        else if (ev.detail === "install" || ev.detail === "packages" || ev.detail === "catalog") void loadAppStore(false);
    });
    window.addEventListener("cw-appmgr-refresh", () => void loadAppStore(true));

    byId("appstore-cat-filter")?.addEventListener("change", renderCatalog);
    byId("appstore-local-filter")?.addEventListener("input", renderCatalog);
    byId("appstore-essentials-btn")?.addEventListener("click", () => {
        for (const a of appCatalog) if (a.essential && !a.installed) selectedPkgIds.add(a.id);
        renderCatalog();
    });
    byId("appstore-clear-sel-btn")?.addEventListener("click", () => {
        selectedPkgIds.clear();
        renderCatalog();
    });
    byId("appstore-install-btn")?.addEventListener("click", (ev) => {
        if (busyKeys.has("appstore-install")) {
            toast("Another package install is currently running — please wait.", "info");
            return;
        }
        void withBusy("appstore-install", ev.currentTarget, async () => {
            const ids = [...selectedPkgIds];
            if (!ids.length) return;
            show("appstore-status", `Installing ${ids.length} package(s) via WinGet / Choco / Scoop…`);
            window.cwAppCenterLog?.start(`Installing ${ids.length} curated package(s) via App Center smart installer: ${ids.join(", ")}`);
            try {
                const logOut = await invoke("app_installer_action", { action: { kind: "install_batch", ids, manager: "auto" } });
                window.cwAppCenterLog?.finish("Curated batch install finished", String(logOut), true);
                selectedPkgIds.clear();
                await loadAppStore(true);
                window.dispatchEvent(new CustomEvent("cw-apps-changed"));
                show("appstore-status", "Batch install finished — Installed Apps refreshed.");
                toast("Batch install finished", "ok");
            } catch (err) {
                const msg = String(err);
                window.cwAppCenterLog?.finish("Curated batch install failed", msg, false);
                show("appstore-status", msg);
                toast(msg, "crit", 4500);
            }
        }).finally(() => updateBatchBtn());
    });

    byId("appstore-search-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const query = byId("appstore-search-input").value.trim();
        if (!query) return;
        const manager = byId("appstore-mgr-select")?.value || "all";
        const submitBtn = ev.currentTarget.querySelector('button[type="submit"]');
        await withBusy("appstore-search", submitBtn, async () => {
            show("appstore-status", `Searching ${manager} for '${query}'…`);
            try {
                const results = await invoke("app_installer_action", { action: { kind: "search", query, manager } });
                const wrap = byId("appstore-search-wrap");
                const tbody = byId("appstore-search-rows");
                tbody.replaceChildren();
                if (wrap) wrap.hidden = !results.length;
                for (const r of results) {
                    const tr = document.createElement("tr");
                    const pkgMgr = r.source || manager;
                    const inst = actionButton("Install", () => {
                        if (busyKeys.has("appstore-install")) {
                            toast("Another package install is currently running — please wait.", "info");
                            return;
                        }
                        void withBusy("appstore-install", inst, async () => {
                            show("appstore-status", `Installing ${r.id} via ${pkgMgr}…`);
                            window.cwAppCenterLog?.start(`Installing ${r.name || r.id} (${r.id}) via ${pkgMgr}…`);
                            try {
                                const out = await invoke("app_installer_action", { action: { kind: "install_batch", ids: [r.id], manager: pkgMgr } });
                                window.cwAppCenterLog?.finish(`Installed ${r.name || r.id}`, String(out), true);
                                await loadAppStore(true);
                                window.dispatchEvent(new CustomEvent("cw-apps-changed"));
                                show("appstore-status", `Finished ${r.id} via ${pkgMgr} — Installed Apps refreshed.`);
                                toast(`Installed ${r.name || r.id}`, "ok");
                            } catch (err) {
                                const msg = String(err);
                                window.cwAppCenterLog?.finish(`Install failed: ${r.name || r.id}`, msg, false);
                                show("appstore-status", msg);
                                toast(msg, "crit", 4500);
                            }
                        }).finally(() => updateBatchBtn());
                    });
                    inst.className = "console-clear-btn btn-accent-action";
                    tr.append(
                        element("td", "", r.name),
                        element("td", "mod-card-sub mod-mono", r.id),
                        element("td", "", r.version),
                        (() => { const td = document.createElement("td"); td.append(pill(pkgMgr.toUpperCase(), "neutral")); return td; })(),
                        (() => { const td = document.createElement("td"); td.append(inst); return td; })()
                    );
                    tbody.append(tr);
                }
                show("appstore-status", `Found ${results.length} ${manager} package(s).`);
            } catch (err) { show("appstore-status", String(err)); }
        });
    });

    // =========================================================================
    // 6. GITHUB MANAGER (Parallel Scan + Ahead/Behind + Pull All + Filter)
    // =========================================================================
    let lastGitHubData = null;

    function renderGitHub() {
        if (!lastGitHubData) return;
        const data = lastGitHubData;
        const kpi = byId("github-kpi");
        if (kpi) {
            const dirtyCnt = data.repos.filter((r) => r.dirtyFiles > 0).length;
            const behindCnt = data.repos.filter((r) => r.behind > 0).length;
            const aheadCnt = data.repos.filter((r) => r.ahead > 0).length;
            kpi.replaceChildren(
                kpiChip("Repos", data.repos.length),
                kpiChip("Dirty", dirtyCnt, dirtyCnt ? "warn" : "ok"),
                kpiChip("Behind", behindCnt, behindCnt ? "warn" : "ok"),
                kpiChip("Ahead", aheadCnt)
            );
        }
        const q = (byId("github-search")?.value || "").trim().toLowerCase();
        const list = data.repos.filter((r) => !q || r.name.toLowerCase().includes(q) || r.branch.toLowerCase().includes(q) || (r.lastCommit || "").toLowerCase().includes(q));
        const grid = byId("github-repos-grid");
        grid.replaceChildren();
        if (!list.length) {
            grid.append(element("div", "mod-card", data.repos.length
                ? "No local Git repositories match your filter."
                : `No Git repositories found under ${data.projectsRoot}. Update Default Git / Projects root in Settings → Directories or clone one above.`));
        } else {
            for (const r of list) {
                const card = element("div", "mod-card");
                const head = element("div", "mod-card-head");
                const badges = element("span", "panel-actions");
                badges.append(pill(r.dirtyFiles ? `${r.branch} · ${r.dirtyFiles} dirty` : r.branch, r.dirtyFiles ? "warn" : "ok"));
                if (r.ahead) badges.append(pill(`↑${r.ahead}`, "neutral"));
                if (r.behind) badges.append(pill(`↓${r.behind}`, "warn"));
                head.append(element("strong", "", `🐙 ${r.name}`), badges);
                const acts = element("div", "panel-actions");
                const ed = actionButton("Editor", () => {
                    invoke("github_action", { action: { kind: "open_editor", path: r.path } }).then((m) => show("github-status", m)).catch((e) => show("github-status", String(e)));
                });
                ed.className = "console-clear-btn btn-accent-action";
                const pullBtn = actionButton("Pull", () => void withBusy("github-mut", pullBtn, async () => {
                    show("github-status", `Pulling ${r.name}…`);
                    let errMsg = null;
                    try {
                        byId("github-output-pre").textContent = await invoke("github_action", { action: { kind: "git_pull", path: r.path } });
                    } catch (e) {
                        errMsg = String(e);
                        byId("github-output-pre").textContent = errMsg;
                    }
                    await loadGitHub();
                    if (errMsg) show("github-status", errMsg);
                }));
                const openBtn = actionButton("📂", () => {
                    invoke("github_action", { action: { kind: "open_folder", path: r.path } }).catch((e) => show("github-status", String(e)));
                });
                openBtn.title = "Open repository folder";
                openBtn.setAttribute("aria-label", `Open folder for ${r.name}`);
                acts.append(
                    ed,
                    actionButton("Terminal", () => {
                        invoke("github_action", { action: { kind: "open_terminal", path: r.path } }).then((m) => show("github-status", m)).catch((e) => show("github-status", String(e)));
                    }),
                    pullBtn,
                    openBtn
                );
                if (r.remoteUrl) {
                    acts.append(actionButton("GitHub", () => {
                        invoke("github_action", { action: { kind: "open_remote", url: r.remoteUrl } }).catch((e) => show("github-status", String(e)));
                    }));
                }
                let buildSub = null;
                if (r.buildConfig) {
                    const bc = r.buildConfig;
                    const buildLabel = bc.label || "🔨 Build";
                    const summaryParts = [
                        bc.runner === "custom" ? (bc.customExecutable || "custom") : bc.runner,
                        bc.scriptPath,
                        bc.args,
                    ].filter(Boolean);
                    buildSub = element("div", "mod-card-sub mod-mono", `Build: ${summaryParts.join(" · ")}`);
                    const runBuildBtn = actionButton(buildLabel, () => void withBusy("github-build-" + r.path, runBuildBtn, async () => {
                        show("github-status", `Launching build for ${r.name}…`);
                        try {
                            const msg = await invoke("github_action", { action: { kind: "run_build", path: r.path } });
                            byId("github-output-pre").textContent = msg;
                            show("github-status", msg);
                            toast(`Build launched for ${r.name}`, "ok");
                        } catch (e) {
                            const errMsg = String(e);
                            byId("github-output-pre").textContent = errMsg;
                            show("github-status", errMsg);
                            toast(errMsg, "crit");
                        }
                    }));
                    runBuildBtn.className = "console-clear-btn btn-accent-action";
                    runBuildBtn.title = `Run ${summaryParts.join(" ")}`;
                    const cfgBtn = actionButton("⚙️", () => openGitHubBuildModal(r));
                    cfgBtn.title = "Configure custom build";
                    cfgBtn.setAttribute("aria-label", `Configure custom build for ${r.name}`);
                    acts.append(runBuildBtn, cfgBtn);
                } else {
                    const setBuildBtn = actionButton("🔨 Set Build", () => openGitHubBuildModal(r));
                    setBuildBtn.title = "Configure a build script or compiler for this repository";
                    acts.append(setBuildBtn);
                }
                card.append(
                    head,
                    element("div", "mod-card-sub", r.lastCommit ? `Commit: ${r.lastCommit}` : r.path),
                    element("div", "mod-card-sub mod-mono", r.path),
                );
                if (buildSub) card.append(buildSub);
                card.append(acts);
                grid.append(card);
            }
        }
        show("github-status", `${list.length} of ${data.repos.length} local Git repo(s) in ${data.projectsRoot}.`);
    }

    let currentBuildRepo = null;
    function setBuildModalError(msg) {
        const el = byId("ghb-error");
        if (!el) return;
        el.textContent = msg || "";
        el.hidden = !msg;
    }

    function openGitHubBuildModal(repo) {
        const dlg = byId("githubBuildModal");
        if (!dlg) return;
        currentBuildRepo = repo;
        const bc = repo.buildConfig || {};
        byId("ghb-title").textContent = `🔨 Build Settings — ${repo.name}`;
        byId("ghb-repo-path").textContent = repo.path;
        byId("ghb-script").value = bc.scriptPath || "";
        const runner = bc.runner || "auto";
        byId("ghb-runner").value = runner;
        byId("ghb-custom-exe").value = bc.customExecutable || "";
        byId("ghb-custom-row").hidden = runner !== "custom";
        byId("ghb-args").value = bc.args || "";
        byId("ghb-label").value = bc.label || "";
        byId("ghb-clear").hidden = !repo.buildConfig;
        setBuildModalError("");
        if (!dlg.open) dlg.showModal();
    }

    function readBuildModalConfig() {
        const runner = byId("ghb-runner")?.value || "auto";
        const customExe = (byId("ghb-custom-exe")?.value || "").trim();
        const label = (byId("ghb-label")?.value || "").trim();
        return {
            scriptPath: (byId("ghb-script")?.value || "").trim(),
            runner,
            customExecutable: runner === "custom" && customExe ? customExe : null,
            args: (byId("ghb-args")?.value || "").trim(),
            label: label || null,
        };
    }

    async function saveGitHubBuildModal(andRun) {
        if (!currentBuildRepo) return;
        const dlg = byId("githubBuildModal");
        const repo = currentBuildRepo;
        setBuildModalError("");
        try {
            const config = readBuildModalConfig();
            const msg = await invoke("github_action", {
                action: { kind: "set_build_config", path: repo.path, config },
            });
            show("github-status", msg);
            if (dlg?.open) dlg.close();
            await loadGitHub();
            if (andRun) {
                const runMsg = await invoke("github_action", {
                    action: { kind: "run_build", path: repo.path },
                });
                byId("github-output-pre").textContent = runMsg;
                show("github-status", runMsg);
                toast(`Build launched for ${repo.name}`, "ok");
            } else {
                toast("Build settings saved", "ok");
            }
        } catch (err) {
            setBuildModalError(String(err));
        }
    }

    byId("ghb-runner")?.addEventListener("change", (ev) => {
        const row = byId("ghb-custom-row");
        if (row) row.hidden = ev.currentTarget.value !== "custom";
    });
    byId("ghb-browse-script")?.addEventListener("click", async () => {
        if (!currentBuildRepo) return;
        const picked = await invoke("pick_file", { initial: currentBuildRepo.path }).catch(() => null);
        if (!picked) return;
        const base = currentBuildRepo.path.replace(/[\\/]+$/, "");
        const lowerBase = base.toLowerCase();
        const lowerPicked = picked.toLowerCase();
        if (lowerPicked.startsWith(lowerBase + "\\") || lowerPicked.startsWith(lowerBase + "/")) {
            byId("ghb-script").value = picked.slice(base.length + 1);
        } else {
            byId("ghb-script").value = picked;
        }
    });
    byId("ghb-browse-exe")?.addEventListener("click", async () => {
        if (!currentBuildRepo) return;
        const picked = await invoke("pick_file", { initial: currentBuildRepo.path }).catch(() => null);
        if (picked) byId("ghb-custom-exe").value = picked;
    });
    byId("ghb-close")?.addEventListener("click", () => byId("githubBuildModal")?.close());
    byId("ghb-cancel")?.addEventListener("click", () => byId("githubBuildModal")?.close());
    byId("githubBuildModal")?.addEventListener("click", (ev) => {
        if (ev.target === ev.currentTarget) ev.currentTarget.close();
    });
    byId("ghb-form")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        void saveGitHubBuildModal(false);
    });
    byId("ghb-save-run")?.addEventListener("click", () => void saveGitHubBuildModal(true));
    byId("ghb-clear")?.addEventListener("click", async () => {
        if (!currentBuildRepo) return;
        const repo = currentBuildRepo;
        setBuildModalError("");
        try {
            const msg = await invoke("github_action", {
                action: { kind: "set_build_config", path: repo.path, config: null },
            });
            show("github-status", msg);
            byId("githubBuildModal")?.close();
            await loadGitHub();
            toast("Build settings cleared", "info");
        } catch (err) {
            setBuildModalError(String(err));
        }
    });

    async function loadGitHub() {
        await withBusy("github-load", byId("github-refresh-btn"), async () => {
            show("github-status", "Scanning configured Projects folder in parallel…");
            try {
                lastGitHubData = await invoke("github_state");
                renderGitHub();
            } catch (err) { show("github-status", String(err)); }
        });
    }

    byId("github-search")?.addEventListener("input", renderGitHub);
    byId("github-refresh-btn")?.addEventListener("click", () => void loadGitHub());
    byId("github-pull-all-btn")?.addEventListener("click", (ev) => void withBusy("github-mut", ev.currentTarget, async () => {
        show("github-status", "Running parallel git pull --ff-only across all local repos…");
        try {
            const out = await invoke("github_action", { action: { kind: "pull_all" } });
            byId("github-output-pre").textContent = out;
            await loadGitHub();
            toast("Pull All complete", "ok");
        } catch (err) {
            byId("github-output-pre").textContent = String(err);
            show("github-status", String(err));
        }
    }));
    byId("github-clone-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const url = byId("github-clone-url").value.trim();
        if (!url) return;
        const submitBtn = ev.currentTarget.querySelector('button[type="submit"]');
        await withBusy("github-mut", submitBtn, async () => {
            show("github-status", `Cloning ${url}…`);
            try {
                const msg = await invoke("github_action", { action: { kind: "clone", url } });
                byId("github-clone-url").value = "";
                byId("github-output-pre").textContent = msg;
                await loadGitHub();
            } catch (err) {
                byId("github-output-pre").textContent = String(err);
                show("github-status", String(err));
            }
        });
    });
    byId("github-releases-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        const slug = await askDashboard("Inspect GitHub Releases", "Enter owner/repo:", { label: "Repository", value: "jonathan820612/RustCoreWatch-Host-Engine" });
        if (!slug) return;
        await withBusy("github-releases", btn, async () => {
            show("github-status", `Fetching releases for ${slug}…`);
            try {
                byId("github-output-pre").textContent = await invoke("github_action", { action: { kind: "fetch_releases", owner_repo: slug } });
                show("github-status", `Loaded releases for ${slug}.`);
            } catch (err) { show("github-status", String(err)); }
        });
    });

    // =========================================================================
    // 7. JIRA MANAGER (JQL Presets + Rich Inspector + Subtasks + Uploads + History)
    // =========================================================================
    let jiraIssues = [];
    let jiraLastConfig = null;
    let jiraConfigDirty = false;
    let jiraActivityTab = "all";
    const jiraForm = byId("jira-config-form");
    jiraForm?.addEventListener("input", () => { jiraConfigDirty = true; });

    async function inspectJiraIssue(key, triggerBtn = null) {
        await withBusy("jira", triggerBtn, async () => {
            show("jira-status", `Loading ${key} details, attachments & history…`);
            try {
                const r = await invoke("jira_action", { action: { kind: "get_issue_detail", key } });
                renderJiraDetail(r.detail || null);
                show("jira-status", r.message);
                byId("jira-scroll")?.scrollTo({ top: 0, behavior: "smooth" });
            } catch (e) { show("jira-status", String(e)); }
        });
    }

    function renderJiraDetail(detail) {
        const panel = byId("jira-detail-panel");
        if (!panel) return;
        if (!detail) {
            panel.hidden = true;
            panel.replaceChildren();
            return;
        }
        panel.hidden = false;
        panel.replaceChildren();

        const head = element("div", "mod-card-head");
        const titleWrap = element("div", "panel-actions");
        titleWrap.append(
            pill(`${detail.issueType || "Issue"} · ${detail.key}`, "neutral"),
            element("strong", "", detail.summary)
        );
        const headActs = element("div", "panel-actions");
        const assignBtn = actionButton("🙋 Assign to Me", () => void withBusy("jira", assignBtn, async () => {
            show("jira-status", `Assigning ${detail.key} to you…`);
            try {
                const r = await invoke("jira_action", { action: { kind: "assign_to_me", key: detail.key } });
                if (r.detail) renderJiraDetail(r.detail);
                show("jira-status", r.message);
                toast(r.message, "ok");
            } catch (e) { show("jira-status", String(e)); }
        }));
        headActs.append(
            assignBtn,
            actionButton("📋 Copy Key", () => {
                navigator.clipboard?.writeText(detail.key)
                    .then(() => toast(`Copied ${detail.key}`, "ok"))
                    .catch(() => {});
            }),
            actionButton("🌐 Open in Jira", () => {
                invoke("jira_action", { action: { kind: "open_issue", key: detail.key } }).catch((e) => show("jira-status", String(e)));
            }),
            actionButton("✕ Close", () => renderJiraDetail(null))
        );
        head.append(titleWrap, headActs);

        const meta = element("div", "mod-kpi-strip");
        meta.append(
            kpiChip("Status", detail.status, detail.status.toLowerCase().includes("done") ? "ok" : "warn"),
            kpiChip("Priority", detail.priority || "—"),
            kpiChip("Assignee", detail.assignee || "Unassigned"),
            kpiChip("Reporter", detail.reporter || "—"),
            kpiChip("Created", detail.created || "—"),
            kpiChip("Updated", detail.updated || "—")
        );
        if (detail.labels?.length) meta.append(kpiChip("Labels", detail.labels.join(", ")));

        const transRow = element("div", "mod-toolbar");
        if (detail.transitions?.length) {
            transRow.append(element("span", "mod-card-sub", "Move to:"));
            for (const tr of detail.transitions) {
                const tBtn = actionButton(tr.name, () => void withBusy("jira", tBtn, async () => {
                    show("jira-status", `Transitioning ${detail.key} → ${tr.name}…`);
                    try {
                        const r = await invoke("jira_action", { action: { kind: "transition_issue", key: detail.key, transition_id: tr.id } });
                        show("jira-status", r.message);
                        toast(r.message, "ok");
                        if (r.detail) renderJiraDetail(r.detail);
                    } catch (e) { show("jira-status", String(e)); }
                }));
                tBtn.className = "console-clear-btn btn-accent-action";
                transRow.append(tBtn);
            }
        }

        panel.append(head, meta, transRow, element("div", "jira-detail-desc", detail.description || "(No description)"));

        // Subtasks & Attachments side-by-side grid
        const grid = element("div", "jira-section-grid");

        const subCard = element("div", "jira-subcard");
        const subHead = element("div", "mod-card-head");
        subHead.append(element("h4", "mod-subhead", `SUBTASKS (${detail.subtasks?.length || 0})`));
        subCard.append(subHead);
        const subForm = document.createElement("form");
        subForm.className = "jira-subtask-form";
        const subInput = document.createElement("input");
        subInput.className = "tab-search-input flex-fill";
        subInput.placeholder = `Add subtask under ${detail.key}…`;
        subInput.required = true;
        const subSubmit = document.createElement("button");
        subSubmit.type = "submit";
        subSubmit.className = "console-clear-btn btn-accent-action";
        subSubmit.textContent = "+ Add Subtask";
        subForm.append(subInput, subSubmit);
        subForm.addEventListener("submit", (ev) => {
            ev.preventDefault();
            const summary = subInput.value.trim();
            if (!summary) return;
            void withBusy("jira", subSubmit, async () => {
                show("jira-status", `Creating subtask under ${detail.key}…`);
                try {
                    const r = await invoke("jira_action", { action: { kind: "create_subtask", parent_key: detail.key, summary } });
                    show("jira-status", r.message);
                    toast(r.message, "ok");
                    if (r.detail) renderJiraDetail(r.detail);
                } catch (e) { show("jira-status", String(e)); }
            });
        });
        subCard.append(subForm);
        if (detail.subtasks?.length) {
            for (const st of detail.subtasks) {
                const row = element("div", "jira-history-item");
                const top = element("div", "mod-card-head");
                const left = element("div", "panel-actions");
                left.append(element("span", "mod-mono", st.key), element("span", "", st.summary));
                const right = element("div", "panel-actions");
                right.append(
                    pill(st.status, st.status.toLowerCase().includes("done") ? "ok" : "warn"),
                    actionButton("Inspect", () => void inspectJiraIssue(st.key))
                );
                top.append(left, right);
                row.append(top);
                subCard.append(row);
            }
        } else {
            subCard.append(element("div", "mod-card-sub", "No subtasks yet."));
        }

        const attCard = element("div", "jira-subcard");
        const attHead = element("div", "mod-card-head");
        const uploadBtn = actionButton("📎 Upload File", () => void withBusy("jira-upload", uploadBtn, async () => {
            const filePath = await invoke("pick_file", { initial: "" }).catch(() => null);
            if (!filePath) return;
            show("jira-status", `Uploading attachment to ${detail.key}…`);
            try {
                const r = await invoke("jira_action", { action: { kind: "upload_attachment", key: detail.key, file_path: filePath } });
                show("jira-status", r.message);
                toast(r.message, "ok");
                if (r.detail) renderJiraDetail(r.detail);
            } catch (e) { show("jira-status", String(e)); }
        }));
        uploadBtn.className = "console-clear-btn btn-accent-action";
        attHead.append(element("h4", "mod-subhead", `ATTACHMENTS (${detail.attachments?.length || 0})`), uploadBtn);
        attCard.append(attHead);
        if (detail.attachments?.length) {
            for (const a of detail.attachments) {
                const row = element("div", "jira-history-item");
                const top = element("div", "mod-card-head");
                const info = element("div", "");
                info.append(
                    element("div", "", a.filename),
                    element("div", "mod-card-sub", `${fmtBytes(a.size)} · ${a.author} · ${a.created}`)
                );
                top.append(info, actionButton("↗ Open", () => {
                    if (!a.contentUrl) return;
                    invoke("jira_action", { action: { kind: "open_attachment", url: a.contentUrl } }).catch((e) => show("jira-status", String(e)));
                }));
                row.append(top);
                attCard.append(row);
            }
        } else {
            attCard.append(element("div", "mod-card-sub", "No attachments."));
        }
        grid.append(subCard, attCard);
        panel.append(grid);

        // Linked Work Items
        if (detail.links?.length) {
            const linkCard = element("div", "jira-subcard");
            linkCard.append(element("h4", "mod-subhead", `LINKED WORK ITEMS (${detail.links.length})`));
            for (const l of detail.links) {
                const row = element("div", "jira-history-item");
                const top = element("div", "mod-card-head");
                const left = element("div", "panel-actions");
                left.append(pill(l.relationship, "neutral"), element("span", "mod-mono", l.key), element("span", "", l.summary));
                const right = element("div", "panel-actions");
                right.append(
                    pill(l.status, l.status.toLowerCase().includes("done") ? "ok" : "warn"),
                    actionButton("Inspect", () => void inspectJiraIssue(l.key))
                );
                top.append(left, right);
                row.append(top);
                linkCard.append(row);
            }
            panel.append(linkCard);
        }

        // Activity: Inline Comment Composer + Comments & Change History Tabs
        const actCard = element("div", "jira-subcard");
        const actHead = element("div", "mod-card-head");
        const commentsCount = detail.comments?.length || 0;
        const historyCount = detail.history?.length || 0;
        actHead.append(element("h4", "mod-subhead", `ACTIVITY (${commentsCount} comments · ${historyCount} changes)`));
        const actTabs = element("div", "mod-filter-bar");
        for (const [id, label] of [["all", "All"], ["comments", `Comments (${commentsCount})`], ["history", `History (${historyCount})`]]) {
            const tabBtn = document.createElement("button");
            tabBtn.type = "button";
            tabBtn.className = "mod-filter-pill" + (jiraActivityTab === id ? " active" : "");
            tabBtn.textContent = label;
            tabBtn.addEventListener("click", () => {
                jiraActivityTab = id;
                renderJiraDetail(detail);
            });
            actTabs.append(tabBtn);
        }
        actHead.append(actTabs);
        actCard.append(actHead);

        const composer = document.createElement("div");
        composer.className = "jira-comment-composer";
        const commentBox = document.createElement("textarea");
        commentBox.className = "tab-search-input";
        commentBox.rows = 4;
        commentBox.placeholder = `Add a comment to ${detail.key}… (Ctrl+Enter to post)`;
        const postBtn = document.createElement("button");
        postBtn.type = "button";
        postBtn.className = "console-clear-btn btn-accent-action";
        postBtn.textContent = "💬 Post Comment";
        const submitInlineComment = () => {
            const body = commentBox.value.trim();
            if (!body) { show("jira-status", "Write a comment first."); return; }
            void withBusy("jira-comment", postBtn, async () => {
                show("jira-status", `Posting comment to ${detail.key}…`);
                try {
                    const r = await invoke("jira_action", { action: { kind: "add_comment", key: detail.key, body } });
                    show("jira-status", r.message);
                    toast(r.message, "ok");
                    if (r.detail) renderJiraDetail(r.detail);
                } catch (e) { show("jira-status", String(e)); }
            });
        };
        postBtn.addEventListener("click", submitInlineComment);
        commentBox.addEventListener("keydown", (ev) => {
            if (ev.key === "Enter" && (ev.ctrlKey || ev.metaKey)) {
                ev.preventDefault();
                submitInlineComment();
            }
        });
        composer.append(commentBox, postBtn);
        actCard.append(composer);

        if (jiraActivityTab === "all" || jiraActivityTab === "comments") {
            for (const c of (detail.comments || [])) {
                const item = element("div", "jira-comment-item");
                item.append(element("div", "mod-card-sub", `💬 ${c.author} · ${c.created}`), element("div", "", c.body));
                actCard.append(item);
            }
        }
        if (jiraActivityTab === "all" || jiraActivityTab === "history") {
            for (const h of (detail.history || [])) {
                const item = element("div", "jira-history-item");
                item.append(element("div", "mod-card-sub", `🕘 ${h.author} · ${h.created}`));
                for (const ch of h.items) {
                    item.append(element("div", "", `${ch.field}: ${ch.from} → ${ch.to}`));
                }
                actCard.append(item);
            }
        }
        if (!commentsCount && !historyCount) {
            actCard.append(element("div", "mod-card-sub", "No comments or change history recorded yet."));
        }
        panel.append(actCard);
    }

    function renderJira(resp, updateFormFields = true) {
        if (resp?.config) jiraLastConfig = resp.config;
        const cfg = resp?.config ?? jiraLastConfig;
        if (jiraForm && cfg && updateFormFields) {
            jiraForm.baseUrl.value = cfg.baseUrl || "";
            jiraForm.email.value = cfg.email || "";
            jiraForm.jql.value = cfg.jql || "";
            jiraForm.apiToken.placeholder = cfg.hasToken ? "•••••••• (DPAPI encrypted — leave blank to keep)" : "Atlassian API Token / PAT";
            jiraConfigDirty = false;
            const connDetails = byId("jira-conn-details");
            if (connDetails) connDetails.open = !cfg.hasToken;
        }
        const issues = resp?.issues ?? jiraIssues;
        const kpi = byId("jira-kpi");
        if (kpi) {
            const done = issues.filter((i) => i.status.toLowerCase().includes("done")).length;
            const inProg = issues.filter((i) => i.status.toLowerCase().includes("progress")).length;
            const high = issues.filter((i) => /high/i.test(i.priority)).length;
            kpi.replaceChildren(
                kpiChip("Issues", issues.length),
                kpiChip("Open", Math.max(0, issues.length - done), issues.length - done ? "warn" : "ok"),
                kpiChip("In Progress", inProg),
                kpiChip("Done", done, done ? "ok" : ""),
                kpiChip("High Priority", high, high ? "crit" : "")
            );
        }
        const tbody = byId("jira-rows");
        if (!tbody) return;
        tbody.replaceChildren();
        const q = (byId("jira-search")?.value || "").trim().toLowerCase();
        const visible = issues.filter((i) => !q
            || i.key.toLowerCase().includes(q)
            || i.summary.toLowerCase().includes(q)
            || i.status.toLowerCase().includes(q)
            || i.priority.toLowerCase().includes(q)
            || (i.assignee || "").toLowerCase().includes(q)
            || (i.lastChange || "").toLowerCase().includes(q));
        if (!visible.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", issues.length
                ? "No issues match your filter."
                : cfg?.hasToken ? "Click Fetch Issues to query Jira." : "Enter your Jira site URL, email, and API token above to connect.");
            td.colSpan = 7;
            tr.append(td);
            tbody.append(tr);
            return;
        }
        for (const issue of visible) {
            const tr = document.createElement("tr");
            const acts = element("div", "panel-actions");
            const inspectBtn = actionButton("Inspect", () => void inspectJiraIssue(issue.key, inspectBtn));
            inspectBtn.className = "console-clear-btn btn-accent-action";
            const commentBtn = actionButton("Comment", async () => {
                const body = await askDashboard(
                    `Comment on ${issue.key}`,
                    issue.summary,
                    { label: "Comment", value: "", multiline: true, placeholder: "Write a Jira comment…" },
                    0,
                    "Post Comment"
                );
                if (!body || !body.trim()) return;
                await withBusy("jira-comment", commentBtn, async () => {
                    try {
                        const r = await invoke("jira_action", { action: { kind: "add_comment", key: issue.key, body } });
                        show("jira-status", r.message);
                        toast(r.message, "ok");
                        if (r.detail) renderJiraDetail(r.detail);
                    } catch (e) { show("jira-status", String(e)); }
                });
            });
            acts.append(
                inspectBtn,
                actionButton("Open", () => {
                    invoke("jira_action", { action: { kind: "open_issue", key: issue.key } }).catch((e) => show("jira-status", String(e)));
                }),
                commentBtn
            );
            tr.append(
                element("td", "mod-mono", issue.key),
                element("td", "", issue.summary),
                (() => { const td = document.createElement("td"); td.append(pill(issue.status, issue.status.toLowerCase().includes("done") ? "ok" : "warn")); return td; })(),
                element("td", "", issue.priority),
                element("td", "mod-card-sub", issue.assignee || "—"),
                element("td", "mod-card-sub", issue.lastChange || issue.updated || "—"),
                (() => { const td = document.createElement("td"); td.append(acts); return td; })()
            );
            tbody.append(tr);
        }
    }

    byId("jira-search")?.addEventListener("input", () => renderJira(null, false));

    async function loadJira() {
        try {
            const config = await invoke("jira_config");
            renderJira({ config, issues: jiraIssues }, !jiraConfigDirty);
            show("jira-status", config.hasToken
                ? (jiraIssues.length ? `${jiraIssues.length} issue(s) loaded from ${config.baseUrl}` : `Connected to ${config.baseUrl}`)
                : "Configure Jira Cloud or Data Center credentials above.");
        } catch (err) { show("jira-status", String(err)); }
    }

    for (const btn of document.querySelectorAll("[data-jql]")) {
        btn.addEventListener("click", () => {
            if (jiraForm?.jql) jiraForm.jql.value = btn.dataset.jql;
            byId("jira-fetch-btn")?.click();
        });
    }
    jiraForm?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const submitBtn = f.querySelector('button[type="submit"]');
        await withBusy("jira", submitBtn, async () => {
            try {
                const resp = await invoke("jira_action", {
                    action: { kind: "save_config", base_url: f.baseUrl.value, email: f.email.value, api_token: f.apiToken.value, jql: f.jql.value }
                });
                f.apiToken.value = "";
                renderJira({ config: resp.config, issues: jiraIssues }, true);
                show("jira-status", resp.message);
                toast("Jira connection saved (DPAPI)", "ok");
            } catch (err) { show("jira-status", String(err)); }
        });
    });

    byId("jira-fetch-btn")?.addEventListener("click", (ev) => void withBusy("jira", ev.currentTarget, async () => {
        show("jira-status", "Fetching Jira issues…");
        try {
            const resp = await invoke("jira_action", { action: { kind: "fetch_issues", jql: jiraForm?.jql?.value || null } });
            jiraIssues = resp.issues || [];
            renderJira(resp, !jiraConfigDirty);
            show("jira-status", resp.message);
        } catch (err) { show("jira-status", String(err)); }
    }));

    byId("jira-clear-btn")?.addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (!(await confirmDashboardAction("Sign Out of Jira?", "Clear saved Jira site URL, email, and DPAPI-encrypted API token?", "Sign Out"))) return;
        await withBusy("jira", btn, async () => {
            try {
                const resp = await invoke("jira_action", { action: { kind: "clear_config" } });
                jiraIssues = [];
                renderJiraDetail(null);
                renderJira(resp, true);
                show("jira-status", resp.message);
            } catch (err) { show("jira-status", String(err)); }
        });
    });

    const loaders = {
        wsl: loadWsl,
        sharing: loadSharing,
        devices: loadDevices,
        organizer: loadOrganizer,
        appstore: () => {
            window.selectAppMgrPane?.("install");
            return loadAppStore(false);
        },
        github: loadGitHub,
        jira: loadJira
    };

    return {
        async show(viewName) {
            const fn = loaders[viewName];
            if (fn) await fn();
        },
        leave(viewName) {
            if (viewName === "devices") {
                devicesReport = null;
                byId("devices-rows")?.replaceChildren();
            } else if (viewName === "github") {
                lastGitHubData = null;
            } else if (viewName === "jira") {
                jiraIssues = [];
                renderJiraDetail(null);
                byId("jira-rows")?.replaceChildren();
            } else if (viewName === "appstore") {
                byId("appstore-search-rows")?.replaceChildren();
                byId("appstore-catalog-grid")?.replaceChildren();
            }
        }
    };
}
