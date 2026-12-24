"use strict";

let confirmDestructiveActions = true;
function confirmDashboardAction(title, message, label = "Apply") {
    return confirmDestructiveActions ? askDashboard(title, message, null, 0, label) : Promise.resolve(true);
}

function createAppSettings(core, save, modulesChanged, status, onOpenWizard) {
    const invoke = (action) => core.invoke("settings_action", { action });
    const fieldNames = [
        ["startWithWindows", "Start with Windows", "Register RustCoreWatch in Windows Run at logon."],
        ["startMinimized", "Start minimized to tray", "Launch quietly in the notification area with watchdog active."],
        ["minimizeToTrayOnClose", "Minimize to tray on EXIT", "Keep Smart Alerts & RGB Thermal running when clicking EXIT."],
        ["confirmDestructiveActions", "Confirm before destructive actions", "Show a confirmation dialog before restarts, kills, wipes, or resets."],
        ["autoCheckCoreWatchUpdates", "Auto-check for updates", "Check GitHub releases automatically in the background on launch."],
        ["lowMemoryMode", "Low-Memory Mode (Disable WebView2 GPU)", "Disables WebView2 GPU compositor, sets WebView2 low-memory target, caps V8/cache/DOM buffers, and disables software blur (~180–260 MB RAM saved; restart required)."]
    ];
    const paths = [
        ["projectsRoot", "projects", "Default Git / Projects root", "Scanned by GitHub Manager for local repositories."],
        ["exportsRoot", "exports", "Exports & Support Bundles", "Default save location for diagnostics and snapshot exports."],
        ["wslInstallRoot", "wsl", "WSL install / export folder", "Default folder for WSL rootfs tarballs and distros."],
        ["organizerDestRoot", "organizer", "File Organizer destination", "Default root directory for rule-based file sorting."],
        ["editorPath", "editor", "Code Editor executable", "Used by GitHub Manager and WSL to open repositories."]
    ];
    const privacyInputs = new Map();
    const moduleRestarts = new Set();
    const hardwareModules = new Set(["rgbstudio", "thermal"]);
    const historyDays = byId("settings-history-days");
    function formatHeaderVersion(version) {
        if (!version) return "";
        const beta = version.match(/^(\d+\.\d+)(?:\.\d+)?-beta(?:\.(\d+))?/i);
        if (beta) return beta[2] ? `v${beta[1]} Beta ${beta[2]}` : `v${beta[1]} Beta`;
        return `v${version}`;
    }
    const fontScales = {
        small:  { body: "0.88", header: "0.94" },
        normal: { body: "1",    header: "1" },
        large:  { body: "1.12", header: "1.06" },
        xlarge: { body: "1.24", header: "1.10" }
    };
    const fontRadios = [...document.querySelectorAll('input[name="cwFontSize"]')];
    const privRadios = [...document.querySelectorAll('input[name="cwLaunchPrivilege"]')];
    const privSessionEl = byId("settings-priv-session");
    const privRestartBtn = byId("settings-priv-restart");
    function applyFontSize(size) {
        const key = Object.prototype.hasOwnProperty.call(fontScales, size) ? size : "normal";
        const scale = fontScales[key];
        document.documentElement.dataset.fontSize = key;
        document.documentElement.style.setProperty("--cw-font-scale", scale.body);
        document.documentElement.style.setProperty("--cw-header-font-scale", scale.header);
        for (const radio of fontRadios) radio.checked = radio.value === key;
    }
    for (const radio of fontRadios) {
        radio.addEventListener("change", () => {
            if (!radio.checked) return;
            applyFontSize(radio.value);
            void change((cur) => ({ general: { ...cur.general, fontSize: radio.value } }));
        });
    }
    function syncPrivilegeUi() {
        const wantAdmin = Boolean(settings?.general?.runAsAdmin);
        for (const radio of privRadios) radio.checked = (radio.value === "admin") === wantAdmin;
        const elevated = Boolean(catalog?.elevated);
        if (privSessionEl) {
            privSessionEl.textContent = catalog
                ? (elevated ? "Current session: Administrator" : "Current session: Standard User")
                : "Current session: Checking…";
            privSessionEl.className = "diag-pill " + (elevated ? "diag-ok" : "diag-neutral");
        }
        if (privRestartBtn) {
            const mismatch = Boolean(catalog && !catalog.smoke && wantAdmin !== elevated);
            privRestartBtn.hidden = !mismatch;
            privRestartBtn.textContent = wantAdmin ? "🛡️ Restart as Administrator" : "👤 Restart as Standard User";
        }
    }
    for (const radio of privRadios) {
        radio.addEventListener("change", async () => {
            if (!radio.checked) return;
            const wantAdmin = radio.value === "admin";
            for (const r of privRadios) r.disabled = true;
            try {
                await change((cur) => ({ general: { ...cur.general, runAsAdmin: wantAdmin }, runAsAdmin: wantAdmin }));
                void refreshStartup();
                if (!catalog?.smoke) {
                    const elevated = Boolean(catalog?.elevated);
                    if (wantAdmin && !elevated) {
                        window.showToast?.("Administrator mode saved — click Restart as Administrator to elevate now.", "ok", 4200);
                    } else if (!wantAdmin && elevated) {
                        window.showToast?.("Standard User mode saved — click Restart as Standard User or reopen normally.", "info", 4200);
                    }
                }
            } finally {
                for (const r of privRadios) r.disabled = false;
                syncPrivilegeUi();
            }
        });
    }
    privRestartBtn?.addEventListener("click", async () => {
        const wantAdmin = Boolean(settings?.general?.runAsAdmin);
        privRestartBtn.disabled = true;
        try {
            await pending;
            if (wantAdmin) {
                await core.invoke("elevate");
            } else {
                await core.invoke("relaunch_unelevated");
            }
        } catch (error) {
            report(error);
            window.showToast?.(String(error), "warn", 4500);
            privRestartBtn.disabled = false;
        }
    });
    byId("settings-open-wizard")?.addEventListener("click", () => {
        onOpenWizard?.();
    });
    const generalInputs = new Map();
    const pathInputs = new Map();
    const reportNameInputs = new Map();
    const tabs = [...byId("settings-tabs").querySelectorAll("button")];
    let settings;
    let catalog;
    let startupStatus;
    let bootLowMemoryMode = null;
    let lowMemoryRestartBtn = null;
    let updateStarted = false;
    let pending = Promise.resolve();

    function action(label, click) {
        const button = actionButton(label, click);
        button.className = "console-clear-btn";
        return button;
    }

    function select(name) {
        for (const tab of tabs) {
            const selected = tab.dataset.settingsTab === name;
            tab.classList.toggle("active", selected);
            tab.setAttribute("aria-selected", String(selected));
            tab.tabIndex = selected ? 0 : -1;
            byId(tab.getAttribute("aria-controls")).hidden = !selected;
        }
        if (name === "general") void refreshStartup();
    }

    tabs.forEach((tab, index) => {
        tab.addEventListener("click", () => select(tab.dataset.settingsTab));
        tab.addEventListener("keydown", (event) => {
            const targets = { ArrowLeft: (index + tabs.length - 1) % tabs.length, ArrowRight: (index + 1) % tabs.length, Home: 0, End: tabs.length - 1 };
            const next = tabs[targets[event.key]];
            if (!next) return;
            event.preventDefault();
            select(next.dataset.settingsTab);
            next.focus();
        });
    });

    function report(error) { status.textContent = String(error); }

    let startupSeq = 0;
    async function refreshStartup() {
        const seq = ++startupSeq;
        let nextStatus;
        try { nextStatus = await invoke({ kind: "startup" }); }
        catch (error) { nextStatus = { enabled: false, detail: String(error) }; }
        if (seq !== startupSeq) return;
        startupStatus = nextStatus;
        const item = generalInputs.get("startWithWindows");
        if (!item.input.disabled) item.input.checked = startupStatus.enabled;
        item.badge.textContent = startupStatus.detail;
        item.badge.classList.toggle("diag-ok", startupStatus.enabled);
        item.badge.classList.toggle("diag-neutral", !startupStatus.enabled);
    }

    function change(patch) {
        const operation = pending.then(async () => {
            if (!settings) return;
            status.textContent = "Saving…";
            try {
                apply(await save(patch(settings)));
                status.textContent = "Saved";
                return true;
            } catch (error) {
                apply(settings);
                report(error);
                return false;
            }
        });
        pending = operation.catch(() => {});
        return operation;
    }

    for (const [key, caption, hint] of fieldNames) {
        const container = element("div", "settings-check-row");
        const row = element("label", "settings-check");
        const input = element("input", "");
        input.type = "checkbox";
        input.dataset.generalSetting = key;
        const badge = element("span", "diag-pill diag-neutral", "Checking…");
        const wrap = element("span", "settings-check-wrap");
        wrap.append(element("span", "", caption), element("small", "settings-check-hint", hint));
        row.append(input, wrap);
        container.append(row);
        const startup = key === "startWithWindows";
        const lowMem = key === "lowMemoryMode";
        if (startup) container.append(badge);
        if (lowMem) {
            lowMemoryRestartBtn = action("Restart Now", async () => {
                lowMemoryRestartBtn.disabled = true;
                try {
                    await pending;
                    await core.invoke("relaunch_app");
                } catch (error) {
                    report(error);
                    lowMemoryRestartBtn.disabled = false;
                }
            });
            lowMemoryRestartBtn.hidden = true;
            lowMemoryRestartBtn.title = "Restart RustCoreWatch now to apply Low-Memory Mode";
            container.append(lowMemoryRestartBtn);
        }
        input.addEventListener("change", async () => {
            const checked = input.checked;
            input.disabled = true;
            try {
                await change((settings) => startup ? { startWithWindows: checked } : { general: { ...settings.general, [key]: checked } });
                if (lowMem && !catalog?.smoke) {
                    const needsRestart = bootLowMemoryMode !== null && checked !== bootLowMemoryMode;
                    if (lowMemoryRestartBtn) lowMemoryRestartBtn.hidden = !needsRestart;
                    if (needsRestart) {
                        window.showToast?.(
                            checked
                                ? "Low-Memory Mode enabled — click Restart Now to free ~200 MB GPU RAM."
                                : "Low-Memory Mode disabled — restart RustCoreWatch to re-enable GPU acceleration.",
                            "ok",
                            4200
                        );
                    }
                }
            } finally {
                input.disabled = false;
                if (startup) await refreshStartup();
            }
        });
        generalInputs.set(key, { input, badge });
        const panel = key === "autoCheckCoreWatchUpdates" ? "settings-privacy-network" : "settings-general-fields";
        byId(panel).append(container);
    }

    for (const [key, title, hint, target] of [
        ["autoPublicIp", "Automatically look up public IPv4",
            "The dashboard can contact ipify, icanhazip, or Cloudflare. Each service contacted sees your public IP. Manual lookup is always available.",
            "settings-privacy-network"],
        ["recordHistory", "Record telemetry history",
            "Save hardware readings and timestamps on this PC for trend charts. Live readings continue when recording is off.",
            "settings-privacy-history"]
    ]) {
        const label = element("label", "settings-check");
        const input = element("input", "");
        input.type = "checkbox";
        input.dataset.privacySetting = key;
        input.disabled = true;
        const text = element("span", "settings-check-wrap");
        text.append(element("span", "", title), element("small", "settings-check-hint", hint));
        label.append(input, text);
        byId(target).append(label);
        privacyInputs.set(key, input);
        input.addEventListener("change", () => {
            const checked = input.checked;
            void change((current) => ({ privacy: { ...current.privacy, [key]: checked } }));
        });
    }
    historyDays.addEventListener("change", async () => {
        if (!settings) return;
        const days = Number(historyDays.value);
        if (days < settings.privacy.historyDays &&
            !await askDashboard("Shorten history retention?", "Logged samples older than the new limit will be cleared.", null, 0, "Change retention")) {
            historyDays.value = String(settings.privacy.historyDays);
            return;
        }
        await change((current) => ({ privacy: { ...current.privacy, historyDays: days } }));
    });
    byId("settings-clear-history").addEventListener("click", async (event) => {
        const button = event.currentTarget;
        if (!await askDashboard("Clear telemetry history?", "This deletes the readings saved by RustCoreWatch on this PC. Existing CSV exports stay in their export folders.", null, 0, "Clear history")) return;
        button.disabled = true;
        try {
            await pending;
            await core.invoke("historian_clear");
            status.textContent = "Telemetry history cleared";
        } catch (error) {
            report(error);
        } finally {
            button.disabled = false;
        }
    });
    byId("settings-privacy-data").addEventListener("click", () => invoke({ kind: "open_data" }).catch(report));

    for (const [key, location, caption, hint] of paths) {
        const field = element("fieldset", "dashboard-option-group settings-path");
        const input = element("input", "tab-search-input");
        input.type = "text";
        input.dataset.directory = key;
        input.setAttribute("aria-label", caption);
        const set = (value) => change((settings) => ({ directories: { ...settings.directories, [key]: value.trim().replace(/^"|"$/g, "") } }));
        input.addEventListener("change", () => set(input.value));
        const buttons = element("div", "panel-actions");
        const run = (request, result) => async (event) => {
            const button = event.currentTarget;
            button.disabled = true;
            try { await pending; await result(await invoke(request)); }
            catch (error) { report(error); }
            finally { button.disabled = false; }
        };
        buttons.append(action("Browse…", run({ kind: "browse", location }, (path) => path && set(path))),
            action("Open", run({ kind: "open", location }, () => {})));
        if (location === "editor") {
            for (const [editor, label] of [["vs_code", "VS Code"], ["cursor", "Cursor"]]) {
                buttons.append(action(`Detect ${label}`, run({ kind: "detect", editor }, (path) => {
                    if (!path) { status.textContent = `${label} was not found.`; return; }
                    return set(path);
                })));
            }
        }
        field.append(element("legend", "", caption), element("small", "settings-check-hint", hint), input, buttons);
        byId("settings-directories").append(field);
        pathInputs.set(key, input);
    }

    const REPORT_CATALOG = [
        ["ultimadiagx", "UltimaDiagX Full Diagnostics", "corewatch-ultimadiagx-report.md", "System event logs, crash dumps, driver health, and diagnostic findings."],
        ["snapshots", "System Snapshot & Diff", "corewatch-snapshots-report.md", "Point-in-time hardware, process, and configuration baseline exports."],
        ["battery", "Battery & Power Health", "corewatch-battery-report.md", "Battery capacity, cycle count, chemistry, and Windows power report summary."],
        ["security_audit", "Security & Defender Audit", "corewatch-security-audit.md", "TPM, Secure Boot, HVCI, Defender exclusions, threats, and anti-cheat readiness."],
        ["diagnostic_brief", "Quick Diagnostic Brief", "corewatch-diagnostic-brief.md", "Compact combined security posture and UltimaDiagX overview."]
    ];
    const reportsList = byId("settings-reports-list");
    if (reportsList) {
        for (const [kind, title, defaultName, desc] of REPORT_CATALOG) {
            const row = element("div", "settings-report-row");
            const meta = element("div", "settings-report-meta");
            meta.append(element("strong", "", title), element("small", "settings-check-hint", desc));
            const controls = element("div", "settings-report-controls");
            const input = element("input", "tab-search-input");
            input.type = "text";
            input.dataset.reportKind = kind;
            input.placeholder = defaultName;
            input.setAttribute("aria-label", `${title} filename`);
            input.addEventListener("change", () => {
                const raw = input.value.trim().replace(/[\\/:*?"<>|]/g, "") || defaultName;
                const clean = raw.endsWith(".md") ? raw : `${raw}.md`;
                input.value = clean;
                void change((current) => ({
                    reportNames: { ...(current.reportNames || {}), [kind]: clean }
                }));
            });
            const exportBtn = action("📄 Export", async () => {
                exportBtn.disabled = true;
                status.textContent = `Generating ${title}…`;
                try {
                    await pending;
                    const saved = await core.invoke("export_named_report", { kind, redacted: false });
                    if (saved) {
                        status.textContent = `Exported to ${saved}`;
                        window.showToast?.(`Exported ${title}: ${saved}`, "ok", 3200);
                    } else {
                        status.textContent = "Export cancelled";
                    }
                } catch (error) {
                    report(error);
                } finally {
                    exportBtn.disabled = false;
                }
            });
            controls.append(input, exportBtn);
            row.append(meta, controls);
            reportsList.append(row);
            reportNameInputs.set(kind, { input, defaultName });
        }
    }

    async function checkUpdates(interactive, opts = {}) {
        const button = byId("settings-check-update");
        const hdrVer = byId("header-version");
        if (button.disabled) return;
        button.disabled = true;
        if (hdrVer) hdrVer.disabled = true;
        show("settings-update-status", "Checking GitHub releases…");
        if (opts.fromHeader) window.showToast?.("Checking GitHub for RustCoreWatch updates…", "info", 2000);
        try {
            const result = await invoke({ kind: "check_updates" });
            const release = result.rustRelease ?? result.rust_release;
            const updateAvailable = Boolean(result.updateAvailable);
            const message = release
                ? updateAvailable
                    ? `RustCoreWatch update available: ${release} (installed: v${result.current}).`
                    : `Up to date — installed v${result.current} · latest Rust release: ${release}.`
                : result.latest
                    ? `Installed v${result.current} · no newer RustCoreWatch package published yet (latest tag: ${result.latest}).`
                    : "No CoreWatch releases found.";
            show("settings-update-status", message);
            const oldInst = byId("settings-install-update-btn");
            if (oldInst) oldInst.remove();
            if (updateAvailable && result.installerUrl) {
                const instBtn = action("⬇️ Download, Verify SHA-256 & Install", async (ev) => {
                    const b = ev.currentTarget;
                    b.disabled = true;
                    show("settings-update-status", "Downloading update and verifying publisher signature…");
                    try {
                        const res = await invoke({ kind: "install_update" });
                        show("settings-update-status", res?.message || "Verified installer launched.");
                    } catch (e) {
                        show("settings-update-status", String(e));
                        b.disabled = false;
                    }
                });
                instBtn.id = "settings-install-update-btn";
                instBtn.classList.add("btn-accent-action");
                byId("settings-check-update")?.insertAdjacentElement("afterend", instBtn);
            }
            if (opts.fromHeader) {
                window.showToast?.(message, updateAvailable ? "warn" : "ok", 4200);
                if (updateAvailable) {
                    const panel = byId("preferences-panel");
                    if (panel && !panel.matches(":popover-open")) byId("preferences-toggle")?.click();
                    setTimeout(() => {
                        document.querySelector('[data-settings-tab="general"]')?.click();
                        byId("settings-check-update")?.scrollIntoView({ block: "nearest" });
                    }, 30);
                }
            }
            if (!interactive && updateAvailable) log(message);
        } catch (error) {
            show("settings-update-status", String(error));
            if (opts.fromHeader) window.showToast?.("Update check failed: " + String(error), "crit", 3500);
        }
        finally {
            button.disabled = false;
            if (hdrVer) hdrVer.disabled = false;
        }
    }

    byId("settings-check-update").addEventListener("click", () => checkUpdates(true));
    byId("header-version")?.addEventListener("click", () => checkUpdates(true, { fromHeader: true }));
    for (const [id, kind] of [["settings-data-folder", "open_data"], ["settings-open-releases", "open_releases"], ["settings-open-kofi", "open_kofi"]]) {
        byId(id).addEventListener("click", () => invoke({ kind }).catch(report));
    }

    const modSearch = byId("settings-modules-search");
    modSearch?.addEventListener("input", () => filterModules());
    byId("settings-modules-enable-all")?.addEventListener("click", async () => {
        if (!settings?.modules.disabled.length) return;
        await change((current) => ({ modules: { ...current.modules, disabled: [] } }));
    });

    function filterModules() {
        const q = (modSearch?.value || "").trim().toLowerCase();
        const container = byId("settings-modules");
        if (!container) return;
        for (const row of container.querySelectorAll(".settings-module-row")) {
            const text = row.dataset.searchText || "";
            row.hidden = Boolean(q && !text.includes(q));
        }
        for (const hdr of container.querySelectorAll(".settings-module-group-title")) {
            const group = hdr.dataset.group;
            const anyShown = [...container.querySelectorAll(`.settings-module-row[data-group="${CSS.escape(group)}"]`)].some((r) => !r.hidden);
            hdr.hidden = !anyShown;
        }
    }

    function renderModules() {
        const container = byId("settings-modules");
        if (!container || !catalog || !settings) return;
        const focusedMod = document.activeElement?.dataset?.module || null;
        const disabled = settings.modules.disabled;
        const uninstalled = settings.modules.uninstalled || [];
        const groups = new Map();
        for (const module of catalog.modules) {
            const g = module.group || "Other";
            if (!groups.has(g)) groups.set(g, []);
            groups.get(g).push(module);
        }
        const nodes = [];
        for (const [groupName, items] of groups) {
            const header = element("div", "settings-module-group-title", `${groupName} (${items.length})`);
            header.dataset.group = groupName;
            nodes.push(header);
            for (const module of items) {
                const removed = uninstalled.includes(module.id);
                const hidden = disabled.includes(module.id);
                const row = element("div", "settings-module-row");
                row.dataset.group = groupName;
                row.dataset.searchText = `${module.shortName} ${module.group} ${module.id}`.toLowerCase();
                const name = element("div", "settings-module-name");
                name.append(element("strong", "", `${module.icon} ${module.shortName}`), element("small", "", module.description));
                const restart = !removed && moduleRestarts.has(module.id);
                const badgeText = removed ? "Uninstalled" : restart ? "Restart required" : hidden ? "Hidden" : "Installed";
                const badgeTone = removed ? "diag-neutral" : restart || hidden ? "diag-warn" : "diag-ok";
                const controls = element("div", "settings-module-actions");
                const addControl = (label, handler, focusTarget = false) => {
                    const button = action(label, handler);
                    if (focusTarget) button.dataset.module = module.id;
                    button.setAttribute("aria-label", `${label} ${module.shortName}`);
                    controls.append(button);
                    return button;
                };
                if (removed) {
                    addControl("Install", async () => {
                        const needsRestart = hardwareModules.has(module.id);
                        if (needsRestart) moduleRestarts.add(module.id);
                        const saved = await change((current) => ({
                            modules: {
                                disabled: current.modules.disabled.filter((id) => id !== module.id),
                                uninstalled: (current.modules.uninstalled || []).filter((id) => id !== module.id)
                            }
                        }));
                        if (!saved && needsRestart) moduleRestarts.delete(module.id);
                    }, true);
                } else {
                    addControl(hidden ? "Show" : "Hide", () => change((current) => ({
                        modules: {
                            ...current.modules,
                            disabled: hidden
                                ? current.modules.disabled.filter((id) => id !== module.id)
                                : [...current.modules.disabled, module.id]
                        }
                    })), true);
                    addControl("Uninstall", async () => {
                        if (!await askDashboard(`Uninstall ${module.shortName}?`,
                            "This disables the feature for this profile and keeps its settings for reinstall.", null, 0, "Uninstall")) return;
                        await change((current) => ({
                            modules: {
                                ...current.modules,
                                uninstalled: [...(current.modules.uninstalled || []), module.id]
                            }
                        }));
                    });
                    if (restart) addControl("Restart", () => core.invoke("relaunch_app").catch(report));
                }
                row.append(name, element("span", "diag-pill " + badgeTone, badgeText), controls);
                nodes.push(row);
            }
        }
        container.replaceChildren(...nodes);
        filterModules();
        if (focusedMod) {
            container.querySelector(`[data-module="${CSS.escape(focusedMod)}"]`)?.focus({ preventScroll: true });
        }
    }

    function apply(next) {
        settings = next;
        if (bootLowMemoryMode === null) bootLowMemoryMode = Boolean(next.general.lowMemoryMode);
        if (lowMemoryRestartBtn) {
            lowMemoryRestartBtn.hidden = Boolean(catalog?.smoke) || Boolean(next.general.lowMemoryMode) === bootLowMemoryMode;
        }
        confirmDestructiveActions = next.general.confirmDestructiveActions;
        applyFontSize(next.general.fontSize || "normal");
        const exitBtn = byId("exit");
        if (exitBtn) {
            exitBtn.title = next.general.minimizeToTrayOnClose
                ? "Minimize RustCoreWatch to System Tray (change in Settings)"
                : "Exit RustCoreWatch";
        }
        for (const [key, item] of generalInputs) item.input.checked = key === "startWithWindows" && startupStatus ? startupStatus.enabled : next.general[key];
        for (const [key, input] of pathInputs) if (document.activeElement !== input) input.value = next.directories[key];
        for (const [kind, item] of reportNameInputs) {
            if (document.activeElement !== item.input) {
                item.input.value = (next.reportNames && next.reportNames[kind]) || item.defaultName;
            }
        }
        syncPrivilegeUi();
        for (const [key, input] of privacyInputs) {
            input.disabled = false;
            input.checked = next.privacy[key];
        }
        historyDays.value = String(next.privacy.historyDays);
        modulesChanged([...new Set([...next.modules.disabled, ...(next.modules.uninstalled || []), ...moduleRestarts])], next.privacy);
        renderModules();
    }

    async function initialize() {
        try {
            catalog = await invoke({ kind: "catalog" });
            const lowMem = Boolean(catalog.lowMemoryActive);
            document.documentElement.dataset.lowMemory = lowMem ? "on" : "off";
            if (bootLowMemoryMode === null && typeof catalog.lowMemoryActive === "boolean") {
                bootLowMemoryMode = lowMem;
            }
            if (lowMem) {
                const box = byId("console-box");
                while (box && box.childElementCount > 80) box.firstElementChild.remove();
            }
            const hdrVer = byId("header-version");
            if (hdrVer) hdrVer.textContent = formatHeaderVersion(catalog.version);
            byId("settings-version").textContent = `RustCoreWatch v${catalog.version} · Native Rust + WebView2`;
            if (modSearch && Array.isArray(catalog.modules)) {
                modSearch.placeholder = `Filter ${catalog.modules.length} modules by name or group…`;
            }
            syncPrivilegeUi();
            renderModules();
            if (!updateStarted && !catalog.smoke && settings?.general.autoCheckCoreWatchUpdates) {
                updateStarted = true;
                void checkUpdates(false);
            }
        } catch (error) { report(error); }
    }

    select("general");
    window.addEventListener("focus", () => {
        if (byId("preferences-panel").matches(":popover-open") && !byId("settings-pane-general").hidden) void refreshStartup();
    });
    return {
        apply,
        initialize,
        opened: refreshStartup,
        getCatalog: () => catalog,
        getSettings: () => settings,
        setFontSize(size) {
            applyFontSize(size);
            void change((cur) => ({ general: { ...cur.general, fontSize: size } }));
            window.showToast?.(`Font size: ${size}`, "ok");
        },
        settled: () => pending
    };
}
