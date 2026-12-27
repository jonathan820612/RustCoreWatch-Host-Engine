"use strict";

function createDashboardPreferences(core, nativeWindow, temperatureChanged, modulesChanged, panels) {
    const panelIds = ["layout", "appearance", "preferences"];
    const profile = byId("dashboard-polling-profile");
    const unit = byId("dashboard-temperature-unit");
    const status = byId("preferences-save-status");
    const pin = byId("pin");
    const lockBtn = byId("lock-window");
    const layoutPin = byId("layout-window-pin");
    const opacity = byId("layout-opacity");
    let windowLockMode = "none";
    let telemetry = { pollingProfile: "balanced", temperatureUnit: "C" };
    let pending = Promise.resolve();
    let openPanel = null;
    let latestSettings = null;
    let savedProfiles = [];
    let cardStylesBootSynced = false;

    function enqueue(operation) {
        const next = pending.then(operation);
        pending = next.catch(() => {});
        return next;
    }

    const save = (changes) => enqueue(() => core.invoke("save_dashboard_preferences", { changes }));
    const layout = createDashboardLayout(save, panels);
    const appearance = createDashboardAppearance(core, save);
    let setupWizard = null;
    let setupWizardLoading = null;
    async function ensureSetupWizard() {
        if (setupWizard) return setupWizard;
        if (!setupWizardLoading) {
            setupWizardLoading = (async () => {
                if (typeof createSetupWizard !== "function" && window.cwAssets) {
                    await Promise.all([
                        window.cwAssets.ensureStyle("module-hub.css"),
                        window.cwAssets.ensureStyle("setup-wizard.css"),
                        window.cwAssets.ensureScript("module-hub.js"),
                        window.cwAssets.ensureScript("setup-wizard.js")
                    ]);
                }
                if (typeof createSetupWizard === "function") {
                    setupWizard = createSetupWizard(core, {
                        save,
                        applySettings: (next) => apply(next),
                        previewTheme: (theme) => appearance.previewTheme(theme),
                        previewLayout: (nextLayout) => layout.apply(nextLayout),
                        refreshStartup: () => settingsPanel.opened()
                    });
                }
                return setupWizard;
            })().finally(() => { setupWizardLoading = null; });
        }
        return setupWizardLoading;
    }
    async function openSetupWizard(startStep = 0) {
        if (panels.kind) return;
        closePanel();
        const wizard = await ensureSetupWizard();
        wizard?.open(settingsPanel.getSettings(), settingsPanel.getCatalog(), startStep);
    }
    const settingsPanel = createAppSettings(core, save, modulesChanged, status, () => void openSetupWizard(0));

    function closePanel(restoreFocus = false) {
        if (!openPanel) return;
        const name = openPanel;
        openPanel = null;
        byId(name + "-panel").hidePopover();
        const trigger = byId(name + "-toggle");
        trigger.setAttribute("aria-expanded", "false");
        trigger.classList.remove("active");
        if (name === "layout") layout.editing(false);
        if (name === "appearance") appearance.commit();
        if (restoreFocus) closeMoreFocusFallback(trigger);
    }

    function open(name, toggle = false) {
        if (panels.kind) return;
        if (openPanel === name && !toggle) return;
        const alreadyOpen = openPanel === name;
        closePanel();
        if (alreadyOpen) return;
        window.dispatchEvent(new CustomEvent("cw-close-overlays", { detail: { except: name + "-panel" } }));
        const panel = byId(name + "-panel");
        const trigger = byId(name + "-toggle");
        openPanel = name;
        panel.showPopover();
        if (panel.style.left && typeof panel._clampPosition === "function") {
            panel._clampPosition();
        }
        panel.querySelector(".panel-dismiss").focus({ preventScroll: true });
        trigger.setAttribute("aria-expanded", "true");
        trigger.classList.add("active");
        if (name === "layout") layout.editing(true);
        if (name === "preferences") void settingsPanel.opened();
    }
    function closeMoreFocusFallback(trigger) {
        if (!trigger) return;
        if (trigger.offsetParent) trigger.focus();
        else byId("btnHeaderMore")?.focus();
    }

    for (const name of panelIds) {
        const panel = byId(name + "-panel");
        const trigger = byId(name + "-toggle");
        panel.querySelector(".panel-dismiss").addEventListener("click", () => closePanel(true));
        trigger.addEventListener("click", async () => {
            if (name === "layout" && byId("viewDashboardGrid")?.hidden && window.cwApp?.selectView) {
                await window.cwApp.selectView("dashboard");
                open("layout", false);
                return;
            }
            open(name, true);
        });
    }
    window.addEventListener("cw-close-overlays", (ev) => {
        if (openPanel && ev.detail?.except !== openPanel + "-panel") closePanel();
    });
    document.addEventListener("keydown", (event) => {
        const dpOpen = byId("diskPartitionerModal")?.matches(":popover-open");
        if (event.ctrlKey && event.key === "," && !document.querySelector("dialog[open]") && !dpOpen) {
            event.preventDefault();
            open("preferences");
        }
        if (event.key === "Escape" && openPanel && !document.querySelector("dialog[open]")) {
            event.preventDefault();
            closePanel(true);
        }
    });
    void window.__TAURI__.event.listen("open-settings", () => open("preferences")).catch((error) => log(String(error)));
    enablePanelDrag(byId("appearance-panel"));
    enablePanelDrag(byId("layout-panel"));

    function applyTelemetry(next) {
        telemetry = next;
        profile.value = next.pollingProfile;
        unit.value = next.temperatureUnit;
        temperatureChanged(next.temperatureUnit);
    }

    const dragRegions = [...document.querySelectorAll("[data-tauri-drag-region]")];
    const lockIconEl = byId("lock-window-icon");
    const lockLabelEl = byId("lock-window-label");
    const pinLabelEl = byId("pin-state-label");
    const moreBtnEl = byId("btnHeaderMore");
    function syncMoreActiveDot() {
        if (!moreBtnEl) return;
        const hudOpen = byId("btnHeaderHud")?.classList.contains("active");
        const streamerOn = byId("btnStreamerMode")?.classList.contains("active");
        const overflowed = byId("navHeaderMoreOverflow")?.childElementCount > 0;
        moreBtnEl.classList.toggle("has-active-dot", Boolean(overflowed && (hudOpen || streamerOn)));
    }
    window.cwSyncMoreActiveDot = syncMoreActiveDot;
    function showLockMode(mode) {
        windowLockMode = mode || "none";
        document.documentElement.dataset.windowLock = windowLockMode;
        const locked = !document.documentElement.dataset.popoutKind && windowLockMode !== "none";
        for (const el of dragRegions) {
            if (locked) el.removeAttribute("data-tauri-drag-region");
            else el.setAttribute("data-tauri-drag-region", "");
        }
        if (!lockBtn) return;
        const labels = {
            none: ["🔓", "Window Lock: Unlocked", "Window Unlocked — Click to lock position"],
            position: ["🔒", "Window Lock: Position", "Window Position Locked — Click to lock position & size"],
            all: ["🔐", "Window Lock: Pos & Size", "Window Position & Size Locked — Click to unlock"]
        };
        const [icon, menuText, title] = labels[windowLockMode] || labels.none;
        if (lockIconEl && lockLabelEl) {
            lockIconEl.textContent = icon;
            lockLabelEl.textContent = menuText;
        } else {
            lockBtn.textContent = icon;
        }
        lockBtn.title = title;
        lockBtn.classList.toggle("lock-pos", windowLockMode === "position");
        lockBtn.classList.toggle("lock-all", windowLockMode === "all");
        lockBtn.classList.toggle("active", locked);
        lockBtn.setAttribute("aria-pressed", String(locked));
        syncMoreActiveDot();
    }

    async function cycleLockMode() {
        const order = ["none", "position", "all"];
        const next = order[(order.indexOf(windowLockMode) + 1) % order.length];
        if (lockBtn) lockBtn.disabled = true;
        try {
            const saved = await core.invoke("set_window_lock_mode", { mode: next });
            showLockMode(saved);
            const names = { none: "Window unlocked", position: "Window position locked", all: "Window position & size locked" };
            window.showToast?.(names[saved] || saved, "info");
        } catch (error) {
            log("Window lock: " + String(error));
        } finally {
            if (lockBtn) lockBtn.disabled = false;
        }
    }
    lockBtn?.addEventListener("click", () => void cycleLockMode());

    const profileNameInput = byId("layout-profile-name");
    const profileSaveBtn = byId("layout-profile-save");
    const profileListEl = byId("layout-profile-list");
    const FONT_SIZE_NAMES = { small: "Small", normal: "Normal", large: "Large", xlarge: "X-Large" };

    function summarizeProfile(profile) {
        const parts = [`Font: ${FONT_SIZE_NAMES[profile.fontSize] || "Normal"}`];
        const l = profile.layout || {};
        if (l.docked?.length) parts.push(`${l.docked.length} docked`);
        if (l.hidden?.length) parts.push(`${l.hidden.length} hidden`);
        const customFonts = Object.keys(profile.cardStyles || {}).length;
        if (customFonts) parts.push(`${customFonts} card style${customFonts === 1 ? "" : "s"}`);
        if (typeof profile.opacity === "number" && profile.opacity < 100) parts.push(`${profile.opacity}% opacity`);
        return parts.join(" · ");
    }

    function slugifyProfileId(name) {
        const slug = String(name || "")
            .trim()
            .toLowerCase()
            .replace(/[^a-z0-9_-]+/g, "-")
            .replace(/^-+|-+$/g, "")
            .slice(0, 48);
        return slug || ("profile-" + Date.now().toString(36));
    }

    function buildProfileSnapshot(name, existingId = null) {
        const curGeneral = settingsPanel.getSettings()?.general || latestSettings?.general || {};
        return {
            id: existingId || slugifyProfileId(name),
            name,
            layout: layout.getLayout(),
            fontSize: curGeneral.fontSize || document.documentElement.dataset.fontSize || "normal",
            cardStyles: layout.getCardStyles(),
            opacity: Number(opacity.value) || 100,
            alwaysOnTop: pin?.getAttribute("aria-pressed") === "true",
            savedAt: new Date().toISOString()
        };
    }

    async function persistProfiles(nextProfiles, successToast) {
        status.textContent = "Saving profile…";
        try {
            const saved = await save({ layoutProfiles: nextProfiles });
            savedProfiles = Array.isArray(saved.layoutProfiles) ? saved.layoutProfiles : [];
            renderSavedProfiles();
            status.textContent = "Saved";
            if (successToast) window.showToast?.(successToast, "ok", 2200);
        } catch (error) {
            status.textContent = String(error);
            window.showToast?.("Could not save layout profile: " + String(error), "warn", 3200);
        }
    }

    async function applySavedProfile(profileId) {
        const target = savedProfiles.find((p) => p.id === profileId);
        if (!target) return;
        status.textContent = "Applying profile…";
        const prevPinned = pin?.getAttribute("aria-pressed") === "true";
        const nextPinned = Boolean(target.alwaysOnTop);
        try {
            if (prevPinned !== nextPinned) {
                await nativeWindow.setAlwaysOnTop(nextPinned).catch(() => {});
            }
            const curGeneral = settingsPanel.getSettings()?.general || latestSettings?.general || {};
            const saved = await save({
                layout: target.layout,
                general: { ...curGeneral, fontSize: target.fontSize || "normal" },
                cardStyles: target.cardStyles || {},
                opacity: typeof target.opacity === "number" ? target.opacity : 100,
                alwaysOnTop: nextPinned
            });
            apply(saved);
            showPin(Boolean(saved.alwaysOnTop));
            status.textContent = "Applied " + target.name;
            window.showToast?.(`Applied layout profile: ${target.name}`, "ok", 2400);
        } catch (error) {
            if (prevPinned !== nextPinned) {
                await nativeWindow.setAlwaysOnTop(prevPinned).catch(() => {});
            }
            status.textContent = String(error);
            window.showToast?.("Could not apply layout profile: " + String(error), "warn", 3200);
        }
    }

    function renderSavedProfiles() {
        if (!profileListEl) return;
        profileListEl.replaceChildren();
        if (!savedProfiles.length) {
            profileListEl.append(element("li", "layout-profile-empty", "No saved profiles yet — name and save your current layout above."));
            return;
        }
        for (const profile of savedProfiles) {
            const li = element("li", "layout-profile-item");
            li.dataset.profileId = profile.id;
            const meta = element("div", "layout-profile-meta");
            meta.append(element("strong", "", profile.name), element("small", "", summarizeProfile(profile)));
            const actions = element("div", "layout-profile-actions");
            const applyBtn = element("button", "console-clear-btn btn-accent-action", "Apply");
            applyBtn.type = "button";
            applyBtn.dataset.profileApply = profile.id;
            applyBtn.title = `Apply saved layout & font profile "${profile.name}"`;
            applyBtn.addEventListener("click", () => void applySavedProfile(profile.id));
            const updateBtn = element("button", "console-clear-btn", "↻");
            updateBtn.type = "button";
            updateBtn.dataset.profileUpdate = profile.id;
            updateBtn.title = `Overwrite "${profile.name}" with current layout & fonts`;
            updateBtn.setAttribute("aria-label", `Update ${profile.name}`);
            updateBtn.addEventListener("click", () => {
                const nextProfiles = savedProfiles.map((p) => (p.id === profile.id ? buildProfileSnapshot(profile.name, profile.id) : p));
                void persistProfiles(nextProfiles, `Updated layout profile: ${profile.name}`);
            });
            const delBtn = element("button", "console-clear-btn btn-danger", "✕");
            delBtn.type = "button";
            delBtn.dataset.profileDelete = profile.id;
            delBtn.title = `Delete "${profile.name}"`;
            delBtn.setAttribute("aria-label", `Delete ${profile.name}`);
            delBtn.addEventListener("click", () => {
                const nextProfiles = savedProfiles.filter((p) => p.id !== profile.id);
                void persistProfiles(nextProfiles, `Deleted layout profile: ${profile.name}`);
            });
            actions.append(applyBtn, updateBtn, delBtn);
            li.append(meta, actions);
            profileListEl.append(li);
        }
    }

    function saveCurrentAsProfile() {
        const raw = profileNameInput?.value.trim() || "";
        const name = (raw || `Layout ${savedProfiles.length + 1}`).slice(0, 48);
        const existingIndex = savedProfiles.findIndex((p) => p.name.toLowerCase() === name.toLowerCase());
        let nextProfiles;
        let toast;
        if (existingIndex >= 0) {
            const existing = savedProfiles[existingIndex];
            nextProfiles = savedProfiles.map((p, i) => (i === existingIndex ? buildProfileSnapshot(name, existing.id) : p));
            toast = `Updated layout profile: ${name}`;
        } else {
            let candidateId = slugifyProfileId(name);
            let n = 2;
            while (savedProfiles.some((p) => p.id === candidateId)) {
                candidateId = `${slugifyProfileId(name).slice(0, 42)}-${n++}`;
            }
            nextProfiles = [buildProfileSnapshot(name, candidateId), ...savedProfiles].slice(0, 20);
            toast = `Saved layout profile: ${name}`;
        }
        if (profileNameInput) profileNameInput.value = "";
        void persistProfiles(nextProfiles, toast);
    }
    profileSaveBtn?.addEventListener("click", saveCurrentAsProfile);
    profileNameInput?.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter") {
            ev.preventDefault();
            saveCurrentAsProfile();
        }
    });

    function apply(settings) {
        latestSettings = settings;
        savedProfiles = Array.isArray(settings.layoutProfiles) ? settings.layoutProfiles : [];
        if (!cardStylesBootSynced) {
            cardStylesBootSynced = true;
            if (settings.cardStyles && Object.keys(settings.cardStyles).length) {
                layout.setCardStyles(settings.cardStyles, { persist: false });
            } else if (Object.keys(layout.getCardStyles()).length) {
                void save({ cardStyles: layout.getCardStyles() });
            }
        } else if (settings.cardStyles) {
            layout.setCardStyles(settings.cardStyles, { persist: false });
        }
        layout.apply(settings.layout);
        applyTelemetry(settings.telemetry);
        appearance.setTheme(settings.theme);
        settingsPanel.apply(settings);
        showLockMode(settings.windowLockMode || "none");
        opacity.value = settings.opacity;
        show("layout-opacity-value", opacity.value + "%");
        renderSavedProfiles();
    }

    async function changeTelemetry() {
        const next = { pollingProfile: profile.value, temperatureUnit: unit.value };
        profile.disabled = unit.disabled = true;
        status.textContent = "Saving…";
        try {
            const settings = await save({ telemetry: next });
            applyTelemetry(settings.telemetry);
            status.textContent = "Saved";
        } catch (error) {
            applyTelemetry(telemetry);
            status.textContent = String(error);
        } finally {
            profile.disabled = unit.disabled = false;
        }
    }
    profile.addEventListener("change", changeTelemetry);
    unit.addEventListener("change", changeTelemetry);

    byId("import-dashboard-settings").addEventListener("click", async (event) => {
        const button = event.currentTarget;
        if (!await askDashboard("Import dashboard preferences",
            "Apply the Legacy PowerShell Edition’s layout, colors, directories, and telemetry preferences to RustCoreWatch?")) return;
        button.disabled = true;
        try {
            apply(await enqueue(() => core.invoke("import_dashboard_preferences")));
            status.textContent = "Imported";
        } catch (error) {
            status.textContent = String(error);
        } finally {
            button.disabled = false;
        }
    });

    function showPin(pinned) {
        pin.setAttribute("aria-pressed", String(pinned));
        pin.classList.toggle("active", pinned);
        pin.title = pinned ? "Always on Top: On — Click to unpin" : "Keep CoreWatch on top";
        if (pinLabelEl) pinLabelEl.textContent = pinned ? "Always on Top: On" : "Always on Top: Off";
        layoutPin.checked = pinned;
        syncMoreActiveDot();
    }

    async function togglePin() {
        const previous = pin.getAttribute("aria-pressed") === "true";
        pin.disabled = layoutPin.disabled = true;
        try {
            await nativeWindow.setAlwaysOnTop(!previous);
            try {
                await save({ alwaysOnTop: !previous });
            } catch (error) {
                await nativeWindow.setAlwaysOnTop(previous);
                throw error;
            }
            showPin(!previous);
            window.showToast?.(!previous ? "Pinned Always on Top" : "Unpinned Always on Top", "info");
        } catch (error) {
            showPin(previous);
            log("Always on top: " + String(error));
        } finally {
            pin.disabled = layoutPin.disabled = false;
        }
    }
    pin.addEventListener("click", togglePin);
    layoutPin.addEventListener("change", togglePin);
    opacity.addEventListener("input", () => show("layout-opacity-value", opacity.value + "%"));
    opacity.addEventListener("change", async () => {
        opacity.disabled = true;
        const feedback = byId("layout-save-status");
        try {
            const saved = await save({ opacity: Number(opacity.value) });
            opacity.value = saved.opacity;
            feedback.textContent = "Saved";
        } catch (error) {
            const initial = await core.invoke("dashboard_preferences").catch(() => null);
            if (initial) opacity.value = initial.settings.opacity;
            feedback.textContent = String(error);
        } finally {
            show("layout-opacity-value", opacity.value + "%");
            opacity.disabled = false;
        }
    });

    async function restore() {
        try {
            const initial = await core.invoke("dashboard_preferences");
            apply(initial.settings);
            appearance.setWallpaperVersion(initial.wallpaperVersion);
            if (panels.kind) return;
            await settingsPanel.initialize();
            if (initial.settings.alwaysOnTop) {
                await nativeWindow.setAlwaysOnTop(true);
                showPin(true);
            }
            if (!initial.initialized) {
                let hidden;
                try {
                    hidden = JSON.parse(localStorage.getItem("corewatch-dashboard-hidden") ?? "null");
                } catch { /* Older Rust builds may have invalid or inaccessible webview storage. */ }
                if (Array.isArray(hidden) && hidden.length) {
                    const restored = await save({
                        layout: { ...initial.settings.layout, hidden: hidden.filter((value) => typeof value === "string") }
                    });
                    layout.apply(restored.layout);
                    settingsPanel.apply(restored);
                }
            }
            const currentCatalog = settingsPanel.getCatalog();
            const currentSettings = settingsPanel.getSettings() || initial.settings;
            if (!currentCatalog?.smoke && !currentSettings.general?.onboardingCompleted) {
                openSetupWizard(0);
            }
        } catch (error) {
            status.textContent = String(error);
            log("Dashboard preferences: " + String(error));
        }
    }

    return {
        restore,
        syncPopouts: layout.syncPopouts,
        openPanel: open,
        openSetupWizard,
        closeSetupWizardWithoutSave: () => setupWizard?.closeWithoutSave(),
        isLiveSystemConsoleEnabled: () => Boolean(settingsPanel.getSettings()?.general?.liveSystemConsole),
        setLiveSystemConsole: async (enabled) => {
            const cur = settingsPanel.getSettings();
            if (!cur) return;
            try {
                const saved = await save({ general: { ...cur.general, liveSystemConsole: Boolean(enabled) }, liveSystemConsole: Boolean(enabled) });
                settingsPanel.apply(saved);
            } catch (error) {
                log("Live console preference: " + String(error));
            }
        },
        cycleLockMode,
        togglePin,
        toggleDock: () => layout.toggleDock(),
        applyThemePreset: (id) => appearance.applyPresetById(id),
        setFontSize: (size) => settingsPanel.setFontSize(size),
        getModuleState: () => {
            const m = settingsPanel.getSettings()?.modules;
            return {
                disabled: Array.isArray(m?.disabled) ? [...m.disabled] : [],
                uninstalled: Array.isArray(m?.uninstalled) ? [...m.uninstalled] : []
            };
        },
        setDisabledModules: async (disabledModules, uninstalledModules = null) => {
            const cur = settingsPanel.getSettings()?.modules || { disabled: [], uninstalled: [] };
            const nextDisabled = Array.isArray(disabledModules) ? [...new Set(disabledModules.map(String))] : (cur.disabled || []);
            const nextUninstalled = Array.isArray(uninstalledModules) ? [...new Set(uninstalledModules.map(String))] : (cur.uninstalled || []);
            const saved = await save({ modules: { disabled: nextDisabled, uninstalled: nextUninstalled } });
            apply(saved);
            settingsPanel.apply(saved);
            return saved;
        },
        settled: async () => { await settingsPanel.settled(); await pending; },
        async flush() {
            try { appearance.commit(); } catch { /* Do not block shutdown on appearance commit errors. */ }
            await settingsPanel.settled().catch(() => {});
            await pending.catch(() => {});
        },
        viewChanged(isDashboard) {
            byId("refresh").hidden = !isDashboard;
            if (!isDashboard && openPanel === "layout") closePanel();
        }
    };
}

function enablePanelDrag(panel, options = {}) {
    const header = panel.querySelector(".draggable-panel-header");
    if (!header) return;
    const storageKey = options.storageKey || null;
    let drag = null;
    function setFloating(floating) {
        panel.classList.toggle("is-floating", floating);
        options.onFloatChange?.(floating);
    }
    function position(x, y, persist = false) {
        const w = panel.offsetWidth || 400;
        const h = panel.offsetHeight || 260;
        const minTop = typeof options.minTop === "function" ? options.minTop() : (options.minTop ?? 8);
        const maxX = Math.max(8, window.innerWidth - w - 8);
        const maxY = Math.max(minTop, window.innerHeight - h - 8);
        const clampedX = Math.round(Math.min(maxX, Math.max(8, x)));
        const clampedY = Math.round(Math.min(maxY, Math.max(minTop, y)));
        panel.style.margin = "0";
        panel.style.transform = "none";
        panel.style.left = clampedX + "px";
        panel.style.top = clampedY + "px";
        panel.style.right = "auto";
        panel.style.bottom = "auto";
        setFloating(true);
        if (persist && storageKey) {
            try { localStorage.setItem(storageKey, JSON.stringify({ x: clampedX, y: clampedY })); } catch {}
        }
    }
    panel._clampPosition = () => {
        if (panel.style.left) {
            position(parseFloat(panel.style.left), parseFloat(panel.style.top), false);
        } else if (storageKey) {
            try {
                const saved = JSON.parse(localStorage.getItem(storageKey) || "null");
                if (saved && Number.isFinite(saved.x) && Number.isFinite(saved.y)) {
                    position(saved.x, saved.y, false);
                }
            } catch {}
        }
    };
    panel._resetPosition = () => {
        panel.style.left = "";
        panel.style.top = "";
        panel.style.right = "";
        panel.style.bottom = "";
        setFloating(false);
        if (storageKey) {
            try { localStorage.removeItem(storageKey); } catch {}
        }
    };
    header.addEventListener("pointerdown", (event) => {
        if (event.button !== 0 || event.target.closest("button") || panel.classList.contains("is-maximized")) return;
        const rect = panel.getBoundingClientRect();
        drag = { x: event.clientX - rect.left, y: event.clientY - rect.top, moved: false };
        try { header.setPointerCapture(event.pointerId); } catch { /* Fallback to window pointerup. */ }
    });
    header.addEventListener("pointermove", (event) => {
        if (!drag) return;
        drag.moved = true;
        position(event.clientX - drag.x, event.clientY - drag.y, false);
    });
    const endDrag = () => {
        if (drag?.moved && panel.style.left) {
            position(parseFloat(panel.style.left), parseFloat(panel.style.top), true);
        }
        drag = null;
    };
    header.addEventListener("lostpointercapture", endDrag);
    window.addEventListener("pointerup", endDrag);
    window.addEventListener("pointercancel", endDrag);
    window.addEventListener("resize", () => {
        if (panel.matches(":popover-open") && panel.style.left) {
            position(parseFloat(panel.style.left), parseFloat(panel.style.top), false);
        }
    });
}

async function verifyDashboardPreferences(core, preferences, events, maximized) {
    const require = (condition, message) => {
        if (!condition) throw new Error(message);
    };
    const grid = byId("viewDashboardGrid");
    const header = document.querySelector(".app-header-deck");
    require(header.scrollWidth <= header.clientWidth + 1, "Dashboard header overflowed.");
    require(grid.scrollWidth <= grid.clientWidth + 1, "Dashboard cards overflowed horizontally.");
    const warmthRow = byId("night-warmth-row").getBoundingClientRect();
    const slider = byId("night-warmth").getBoundingClientRect();
    const warmthValue = byId("night-warmth-value").getBoundingClientRect();
    require(slider.height === 4 && slider.width > 20 && warmthRow.height <= 18 && warmthValue.right <= warmthRow.right + 1,
        "Night Light did not use the reference slider dimensions.");
    const orientation = byId("lblMonOrientation");
    const orientationLabel = orientation.textContent;
    orientation.textContent = "Landscape (flipped)";
    for (const control of grid.querySelectorAll(".display-setting")) {
        const area = control.getBoundingClientRect();
        require(area.height === 18 && area.right <= control.parentElement.getBoundingClientRect().right + 1,
            "A display setting exceeded its compact row.");
    }
    orientation.textContent = orientationLabel;
    const sidebar = byId("cwSidebar");
    const tools = header.querySelector(".header-right-group").getBoundingClientRect();
    const clockEl = byId("headerClockMarquee");
    const clockRect = clockEl?.getBoundingClientRect();
    if (sidebar && !sidebar.hidden) {
        const sbRect = sidebar.getBoundingClientRect();
        require(sbRect.width >= 48 && sbRect.top >= header.getBoundingClientRect().bottom - 2,
            "Collapsible navigation sidebar did not sit cleanly below the top header.");
    }
    require(header.scrollWidth <= header.clientWidth + 1, "Dashboard header overflowed horizontally.");
    if (clockRect) {
        const leftEl = header.querySelector(".header-left-group");
        const leftRect = leftEl.getBoundingClientRect();
        const deckRect = header.getBoundingClientRect();
        require(leftEl.contains(byId("cmd-palette-toggle")) && leftEl.contains(byId("lock-window")) && leftEl.contains(byId("pin")),
            "Window Lock and Always on Top were not placed next to Ctrl+K in header-left-group.");
        const row1Heights = ["cmd-palette-toggle", "lock-window", "pin", "preferences-toggle", "btnHeaderMore"]
            .map((id) => byId(id)?.getBoundingClientRect().height || 0)
            .filter((h) => h > 0);
        require(row1Heights.length === 5 && (Math.max(...row1Heights) - Math.min(...row1Heights)) <= 1.5,
            "Header Row 1 utility buttons did not maintain uniform height.");
        require(clockRect.left >= leftRect.right - 1 && clockRect.right <= tools.left + 1,
            "Header clock overlapped adjacent Row 1 controls.");
        if (header.dataset.headerDensity !== "minimal") {
            const clockMid = clockRect.left + clockRect.width * 0.5;
            const deckMid = deckRect.left + deckRect.width * 0.5;
            require(Math.abs(clockMid - deckMid) <= 6 && clockEl.classList.contains("is-true-center-top"),
                "Header clock was not centered on Row 1.");
        }
    }
    const moreBtn = byId("btnHeaderMore");
    const moreMenu = byId("navHeaderMoreMenu");
    const modeMenu = byId("navModePillMenu");
    if (moreBtn && moreMenu) {
        moreBtn.click();
        require(moreMenu.classList.contains("open") && moreMenu.getClientRects().length > 0,
            "Header More menu did not open.");
        if (modeMenu) {
            require(getComputedStyle(modeMenu).display === "none",
                "Nested Mode menu leaked open when More menu opened.");
        }
        const layoutItem = byId("layout-toggle");
        const r = layoutItem.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width * 0.5, r.top + r.height * 0.5);
        require(hit && layoutItem.contains(hit), "More menu item was obstructed by an overlapping overlay.");
        if (byId("navHeaderMoreOverflow")?.contains(byId("btnHeaderModePill")) && modeMenu) {
            byId("btnHeaderModePill").click();
            require(getComputedStyle(modeMenu).display !== "none" && getComputedStyle(modeMenu).position === "static"
                && moreMenu.classList.contains("open"),
                "Overflow Mode submenu did not expand inline inside the More menu.");
            byId("btnHeaderModePill").click();
            require(getComputedStyle(modeMenu).display === "none", "Overflow Mode submenu did not collapse.");
        }
        moreBtn.click();
        require(!moreMenu.classList.contains("open"), "Clicking More button a second time did not close the More menu.");
        moreBtn.click();
        require(moreMenu.classList.contains("open"), "Reopening More menu failed.");
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        require(!moreMenu.classList.contains("open"), "Escape did not close the More menu.");
    }
    if (innerWidth <= 760) {
        const columns = getComputedStyle(grid).gridTemplateColumns.split(" ");
        require(columns.length === 1, "Dashboard cards did not stack at narrow width.");
    }

    const menu = byId("cwInlineDropdown");
    const networkTab = byId("tabNetwork");
    const rightClick = (node, x = innerWidth - 1, y = innerHeight - 1) => node.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y })
    );
    const escape = () => document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    require(!rightClick(networkTab), "The Network tab did not handle right-click.");
    const menuBounds = menu.getBoundingClientRect();
    require(menu.matches(":popover-open") && menu.querySelector('[role="menuitem"][data-dropdown-value="popout-tab"]')
        && menuBounds.right <= innerWidth && menuBounds.bottom <= innerHeight,
        "The tab context menu did not open within the viewport.");
    escape();
    require(!menu.matches(":popover-open") && document.activeElement === networkTab, "Escape did not restore tab focus.");
    require(!rightClick(grid) && menu.querySelector('[data-dropdown-value="refresh"]'),
        "The dashboard background did not open the CoreWatch menu.");
    escape();
    const modal = byId("dashboard-dialog");
    modal.showModal();
    require(!rightClick(modal) && menu.closest("dialog") === modal && menu.matches(":popover-open")
        && menu.contains(document.activeElement), "The CoreWatch menu was inactive inside a modal.");
    escape();
    modal.close();

    await core.invoke("window_menu_action", { action: "show" });
    for (let attempt = 0; menu.getAttribute("aria-label") !== "Window commands" && attempt < 100; attempt++) {
        await new Promise((resolve) => setTimeout(resolve, 25));
    }
    require(menu.matches(":popover-open") && menu.querySelector('[data-dropdown-value="move_window"]')
        && menu.querySelector('[data-dropdown-value="close-window"]'),
        "The native Windows menu event did not open the CoreWatch window commands.");
    require(menu.querySelector('[data-dropdown-value="restore"]').disabled === !maximized,
        "The Restore command did not reflect the window state.");
    escape();

    const consoleCard = grid.querySelector('[data-card-id="console"]');
    const consoleHeading = consoleCard.querySelector("h2");
    consoleHeading.focus({ preventScroll: true });
    consoleHeading.dispatchEvent(new KeyboardEvent("keydown", { key: "F10", shiftKey: true, bubbles: true, cancelable: true }));
    require(menu.matches(":popover-open") && menu.querySelector('[data-dropdown-value="latest-log"]'),
        "The Console context menu did not open from the keyboard.");
    escape();
    require(document.activeElement === consoleHeading, "Escape did not restore card heading focus.");

    const box = byId("console-box");
    const popoutRoot = document.documentElement;
    const toolbar = byId("popout-toolbar");
    const hidden = [...grid.children].filter((card) => card !== consoleCard && !card.hidden);
    const bodyHeight = document.body.style.height;
    const testLines = element("div", "", "Console resize check\n".repeat(100));
    try {
        hidden.forEach((card) => { card.hidden = true; });
        toolbar.hidden = false;
        popoutRoot.dataset.popoutKind = "card";
        popoutRoot.dataset.popoutCard = "console";
        box.append(testLines);
        document.body.style.height = "300px";
        const shortConsole = box.clientHeight;
        require(shortConsole > 80 && box.scrollHeight > shortConsole && grid.scrollHeight <= grid.clientHeight + 1,
            "The Console did not keep long logs independently scrollable in a small pop-out.");
        document.body.style.height = "570px";
        require(box.clientHeight >= shortConsole + 260, "A taller pop-out did not give its Console more log space.");
        const selection = window.getSelection();
        const range = document.createRange();
        range.selectNodeContents(testLines);
        selection.addRange(range);
        require(!rightClick(testLines) && menu.querySelector('[data-dropdown-value="copy-selection"]')
            && menu.querySelector('[data-dropdown-value="copy-logs"]'),
            "The Console did not replace the WebView menu with its copy actions.");
        escape();
        selection.removeAllRanges();
    } finally {
        testLines.remove();
        document.body.style.height = bodyHeight;
        delete popoutRoot.dataset.popoutKind;
        delete popoutRoot.dataset.popoutCard;
        toolbar.hidden = true;
        hidden.forEach((card) => { card.hidden = false; });
    }

    byId("layout-toggle").click();
    require(grid.classList.contains("layout-edit-mode"), "Layout controls did not open.");
    document.querySelector('[data-layout-preset="network"]').click();
    const networkCard = grid.querySelector('[data-card-id="network"]');
    require(grid.firstElementChild === networkCard && networkCard.classList.contains("card-wide"),
        "The Network preset did not move and widen its card.");
    require(grid.querySelector('[data-metric-key="hw-pagefile"]').classList.contains("metric-hidden"),
        "The Network preset did not hide the pagefile metric.");
    const networkRow = byId("layout-cards").querySelector('[data-layout-card="network"]');
    networkCard.querySelector(".ctrl-collapse").click();
    networkRow.querySelector('button[aria-label$="down"]').click();
    await preferences.settled();
    const layout = (await core.invoke("dashboard_preferences")).settings.layout;
    require(layout.order[1] === "network" && layout.collapsed.includes("network"),
        "Card order or collapse state did not round-trip through IPC.");
    networkRow.querySelector('button[aria-label^="Dock "]').click();
    await preferences.settled();
    require(byId("dock-cards").contains(networkCard) && (await core.invoke("dashboard_preferences")).settings.layout.docked.includes("network"),
        "The frame did not move to the telemetry dock.");
    byId("dock-toggle").click();
    require(byId("dashboard-dock").matches(":popover-open"), "The telemetry dock did not open.");
    require(Boolean(byId("dashboard-dock").querySelector(".draggable-panel-header")) && typeof byId("dashboard-dock")._resetPosition === "function",
        "The telemetry dock header is not movable.");
    byId("dock-close").click();
    const pullTab = byId("sideDockPullTab");
    if (pullTab && !pullTab.hidden) {
        const ptRect = pullTab.getBoundingClientRect();
        const hdrRect = header.getBoundingClientRect();
        require(ptRect.top >= hdrRect.bottom - 1, "Telemetry dock pull tab overlapped the header.");
        require(Number(getComputedStyle(pullTab).zIndex) > Number(getComputedStyle(header).zIndex),
            "Telemetry dock pull tab z-index must exceed the header.");
    }
    byId("dock-toggle").click();
    require(byId("dashboard-dock").matches(":popover-open"), "The telemetry dock did not reopen.");
    byId("dock-close").click();
    const ready = new Set();
    const stopListening = await events.listen("dashboard-popout-ready", ({ payload }) => ready.add(payload));
    const waitFor = async (predicate, message) => {
        for (let attempt = 0; attempt < 150; attempt++) {
            if (await predicate()) return;
            await new Promise((resolve) => setTimeout(resolve, 35));
        }
        throw new Error(message);
    };
    try {
        byId("dock-toggle").click();
        rightClick(networkCard.querySelector("h2"));
        require(menu.matches(":popover-open") && byId("dashboard-dock").matches(":popover-open"),
            "Opening a context menu dismissed the card's dock.");
        menu.querySelector('[data-dropdown-value="popout"]').click();
        await waitFor(() => ready.has("popout-card-network") && networkCard.hidden,
            "The docked Network card did not open as a native pop-out.");
        await core.invoke("close_dashboard_popout", { target: "card-network" });
        await waitFor(() => !networkCard.hidden && byId("dock-cards").contains(networkCard),
            "Closing a pop-out did not restore the frame to the dock.");
        rightClick(consoleHeading);
        menu.querySelector('[data-dropdown-value="popout"]').click();
        await waitFor(() => ready.has("popout-card-console") && consoleCard.hidden,
            "The Console did not open as a native pop-out from its context menu.");
        await core.invoke("close_dashboard_popout", { target: "card-console" });
        await waitFor(() => !consoleCard.hidden && grid.contains(consoleCard),
            "Closing the Console pop-out did not restore it to the dashboard.");
        await core.invoke("open_dashboard_popout", { target: "tab-tasks", title: "Tasks & Ports", subview: { pane: "socket" } });
        await waitFor(() => ready.has("popout-tab-tasks"), "Tasks & Ports did not open as a native tab pop-out.");
        await core.invoke("close_dashboard_popout", { target: "tab-tasks" });
        await waitFor(async () => (await core.invoke("dashboard_popouts")).length === 0,
            "The closed tab pop-out remained registered.");
    } finally {
        stopListening();
    }
    byId("layout-cards").querySelector('[data-layout-card="console"] button[aria-label^="Dock "]').click();
    await preferences.settled();
    require(byId("dock-cards").contains(consoleCard), "The Console did not move to the telemetry dock.");
    byId("dock-toggle").click();
    require(byId("dashboard-dock").matches(":popover-open"), "The telemetry dock did not open for the docked Console.");
    require(consoleCard.querySelector(".console-header-row").getBoundingClientRect().height <= 42,
        "Docked Log Console header wrapped past a single row.");
    const consoleOptBtn = byId("console-options-btn");
    require(getComputedStyle(consoleOptBtn).display !== "none",
        "Docked Log Console Options dropdown button is hidden.");
    consoleOptBtn.click();
    require(menu.matches(":popover-open") && byId("dashboard-dock").matches(":popover-open"),
        "Opening docked Log Console Options dismissed the telemetry dock.");
    escape();
    byId("dock-close").click();
    const smokeFontLarge = document.querySelector('input[name="cwFontSize"][value="large"]');
    const smokeFontNormal = document.querySelector('input[name="cwFontSize"][value="normal"]');
    smokeFontLarge.click();
    await preferences.settled();
    document.querySelector('[data-layout-preset="network"]').click();
    await preferences.settled();
    byId("layout-profile-name").value = "Smoke Profile";
    byId("layout-profile-save").click();
    await preferences.settled();
    const afterSave = await core.invoke("dashboard_preferences");
    const savedSmoke = afterSave.settings.layoutProfiles.find((p) => p.name === "Smoke Profile");
    require(savedSmoke && savedSmoke.fontSize === "large" && savedSmoke.layout.hiddenMetrics.includes("hw-pagefile"),
        "Saved layout profile did not persist font size and layout snapshot through IPC.");
    byId("reset-dashboard-layout").click();
    smokeFontNormal.click();
    await preferences.settled();
    require(document.documentElement.dataset.fontSize === "normal" && !grid.querySelector('[data-metric-key="hw-pagefile"]').classList.contains("metric-hidden"),
        "Baseline reset before applying saved layout profile failed.");
    byId("layout-profile-list").querySelector(`[data-profile-apply="${savedSmoke.id}"]`).click();
    await preferences.settled();
    require(document.documentElement.dataset.fontSize === "large" && grid.querySelector('[data-metric-key="hw-pagefile"]').classList.contains("metric-hidden"),
        "Applying saved layout profile did not restore font size and layout.");
    byId("layout-profile-list").querySelector(`[data-profile-delete="${savedSmoke.id}"]`).click();
    smokeFontNormal.click();
    await preferences.settled();
    const opacity = byId("layout-opacity");
    opacity.value = "90";
    opacity.dispatchEvent(new Event("change"));
    await preferences.settled();
    require((await core.invoke("dashboard_preferences")).settings.opacity === 90, "Window opacity did not apply.");
    opacity.value = "100";
    opacity.dispatchEvent(new Event("change"));
    await preferences.settled();
    byId("reset-dashboard-layout").click();
    await preferences.settled();
    byId("layout-toggle").click();

    const root = document.documentElement;
    const thermalColor = getComputedStyle(byId("badgeCpuTemp")).color;
    byId("appearance-toggle").click();
    byId("theme-collapse").click();
    require(byId("appearance-panel").classList.contains("studio-collapsed"), "Theme Studio did not collapse.");
    byId("theme-collapse").click();
    document.querySelector('[data-studio-tab="wallpaper"]').click();
    require(!byId("theme-wallpaper-pane").hidden && byId("theme-colors-pane").hidden, "Wallpaper controls did not open.");
    document.querySelector('[data-studio-tab="colors"]').click();
    document.querySelector('[data-palette="emerald"]').click();
    require(root.style.getPropertyValue("--cw-accent") === "#059669", "The theme preview did not apply.");
    require(getComputedStyle(byId("badgeCpuTemp")).color === thermalColor, "The theme changed a thermal color.");
    document.querySelector('[data-palette="midnight"]').click();
    byId("appearance-toggle").click();
    await preferences.settled();
    require((await core.invoke("dashboard_preferences")).settings.theme.presetId === "midnight",
        "The selected appearance did not round-trip through IPC.");

    const canvas = element("canvas", "");
    canvas.width = canvas.height = 1;
    const image = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
    const version = await core.invoke("set_dashboard_wallpaper", new Uint8Array(await image.arrayBuffer()));
    const wallpaper = new Image();
    wallpaper.src = core.convertFileSrc("wallpaper", "corewatch-wallpaper") + "?v=" + version;
    await wallpaper.decode();
    require(wallpaper.naturalWidth === 1, "WebView2 could not decode the stored wallpaper.");
    await core.invoke("remove_dashboard_wallpaper");

    document.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true }));
    require(byId("cwCommandPaletteModal").open, "Ctrl+K did not open Quick Command Palette.");
    byId("cwCommandPaletteModal").close();

    document.dispatchEvent(new KeyboardEvent("keydown", { key: ",", ctrlKey: true, bubbles: true }));
    require(byId("preferences-panel").matches(":popover-open"), "Ctrl+, did not open Settings.");
    const largeRadio = document.querySelector('input[name="cwFontSize"][value="large"]');
    largeRadio.click();
    await preferences.settled();
    require(document.documentElement.dataset.fontSize === "large" && document.documentElement.style.getPropertyValue("--cw-font-scale") === "1.12",
        "4-size Interface Font Size did not apply live.");
    document.querySelector('input[name="cwFontSize"][value="normal"]').click();
    await preferences.settled();
    require(document.documentElement.dataset.fontSize === "normal", "Interface Font Size did not restore to normal.");

    const behavior = document.querySelector('[data-general-setting="confirmDestructiveActions"]');
    behavior.click();
    for (let i = 0; confirmDestructiveActions && i < 100; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    require(!confirmDestructiveActions, "Confirmation settings did not apply live.");
    behavior.click();
    for (let i = 0; !confirmDestructiveActions && i < 100; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    require(confirmDestructiveActions, "Confirmation settings did not restore.");
    byId("settings-tab-directories").click();
    require(!byId("settings-pane-directories").hidden && document.querySelectorAll("[data-directory]").length === 5, "Directory settings did not open.");
    byId("preferences-toggle").click();
    byId("btnHeaderModuleHub").click();
    for (let i = 0; !document.querySelector('[data-mhub-toggle="tasksports"]') && i < 150; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    const taskModule = () => document.querySelector('[data-mhub-toggle="tasksports"]');
    require(taskModule(), "Tasks & Ports was missing from Module Hub.");
    taskModule().click();
    for (let i = 0; !byId("tabTasksPorts").hidden && i < 100; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    require(byId("tabTasksPorts").hidden && taskModule().textContent.includes("Show"), "Hiding Tasks & Ports in Module Hub did not update navigation.");
    taskModule().click();
    for (let i = 0; byId("tabTasksPorts").hidden && i < 100; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    require(!byId("tabTasksPorts").hidden, "Showing Tasks & Ports in Module Hub did not update navigation.");
    document.querySelector('[data-mhub-uninstall="tasksports"]').click();
    byId("dashboard-dialog").close("confirm");
    for (let i = 0; !taskModule().textContent.includes("Install") && i < 100; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    require(byId("tabTasksPorts").hidden && taskModule().textContent.includes("Install"), "Uninstall did not replace Tasks & Ports with an install control.");
    const gated = await core.invoke("tasks_snapshot").then(() => false, (error) => String(error).includes("Install this module"));
    require(gated, "An uninstalled Tasks & Ports module still accepted commands.");
    taskModule().click();
    for (let i = 0; byId("tabTasksPorts").hidden && i < 100; i++) await new Promise((resolve) => setTimeout(resolve, 20));
    require(!byId("tabTasksPorts").hidden, "Reinstall did not restore Tasks & Ports.");
    await core.invoke("tasks_snapshot");
    byId("moduleHubModal")?.close();
    byId("preferences-toggle").click();
    byId("settings-tab-privacy").click();
    const ipLookup = document.querySelector('[data-privacy-setting="autoPublicIp"]');
    const record = document.querySelector('[data-privacy-setting="recordHistory"]');
    require(!byId("settings-pane-privacy").hidden && !ipLookup.checked && record.checked, "Privacy controls did not display their defaults.");
    record.click();
    await preferences.settled();
    require(!(await core.invoke("dashboard_preferences")).settings.privacy.recordHistory, "History opt-out did not persist through IPC.");
    record.click();
    await preferences.settled();

    byId("settings-tab-telemetry").click();
    const unit = byId("dashboard-temperature-unit");
    unit.value = "F";
    byId("dashboard-polling-profile").value = "eco";
    unit.dispatchEvent(new Event("change"));
    await preferences.settled();
    const snapshot = await core.invoke("snapshot", { after: 0 });
    require(snapshot.pollIntervalMs === 1000 && byId("lblCpuTempUnit").textContent === "°F",
        "Telemetry cadence and temperature unit did not apply.");
    byId("preferences-toggle").click();
}
