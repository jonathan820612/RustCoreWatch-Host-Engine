"use strict";

const fullDashboardLayout = {
    order: ["hardware", "identity", "storage", "infra", "network", "security", "console"],
    wide: ["network", "security", "console"],
    quarter: [],
    hidden: [],
    docked: [],
    collapsed: [],
    hiddenMetrics: [],
    heights: {}
};

const dashboardPresets = {
    Full: fullDashboardLayout,
    Hardware: {
        ...fullDashboardLayout,
        order: ["hardware", "storage", "infra", "identity", "network", "security", "console"],
        wide: ["hardware"],
        hidden: ["identity", "network", "security", "console"]
    },
    Network: {
        ...fullDashboardLayout,
        order: ["network", "security", "hardware", "storage", "console", "identity", "infra"],
        hidden: ["identity", "infra"],
        hiddenMetrics: ["hw-pagefile"]
    },
    Compact: {
        ...fullDashboardLayout,
        order: ["hardware", "storage", "network", "security", "identity", "infra", "console"],
        wide: ["network"],
        hidden: ["identity", "infra", "security", "console"],
        hiddenMetrics: ["hw-pagefile", "net-speedtest"]
    },
    QuickHealth: {
        ...fullDashboardLayout,
        order: ["hardware", "storage", "network", "security", "identity", "infra", "console"],
        wide: ["network"],
        hidden: ["identity", "infra", "security", "console"],
        hiddenMetrics: ["hw-vram", "hw-pagefile", "hw-topproc", "net-drivers", "net-speedtest"]
    }
};

const dashboardMetricLabels = {
    "hw-cpu": "Processor",
    "hw-gpu": "Graphics",
    "hw-vram": "VRAM allocation",
    "hw-ram": "RAM and cache",
    "hw-pagefile": "Pagefile",
    "hw-topproc": "Top process",
    "id-host": "Host and domain",
    "id-os": "Windows version",
    "id-runtime": "Runtime and boot",
    "id-java": "Java version",
    "id-telemetry": "Windows telemetry",
    "id-stability": "Privilege and stability",
    "infra-board": "Motherboard and BIOS",
    "infra-power": "Power plan and uptime",
    "infra-audio": "Audio devices",
    "infra-display": "Displays",
    "net-dnsarp": "DNS and ARP",
    "net-drivers": "Adapter drivers and status",
    "net-speedtest": "Speed test",
    "net-bandwidth": "Live throughput",
    "sec-defender": "Windows Defender & Threat Protection",
    "sec-platform": "Windows Platform & System Security"
};

function createDashboardLayout(save, panels) {
    const grid = byId("viewDashboardGrid");
    const list = byId("layout-cards");
    const presetBar = byId("layout-presets");
    const status = byId("layout-save-status");
    const dock = byId("dock-cards");
    const dockPanel = byId("dashboard-dock");
    const dockToggle = byId("dock-toggle");
    const sidePullTab = byId("sideDockPullTab");
    const cards = new Map([...grid.querySelectorAll(":scope > [data-card-id]")].map((card) => [card.dataset.cardId, card]));
    const controls = new Map();
    const metricChecks = new Map();
    const presetButtons = new Map();
    let layout = fullDashboardLayout;
    let pointerDrag = null;
    let isEditing = false;

    const clearPointerDragIndicators = () => {
        for (const other of cards.values()) {
            other.classList.remove("is-dragging", "drag-before", "drag-after");
        }
        document.body.classList.remove("cw-card-dragging");
        if (pointerDrag?.ghost) pointerDrag.ghost.remove();
    };

    const hitTestGridCard = (clientX, clientY, draggedId) => {
        const visibleGridCards = [...cards.entries()].filter(
            ([cid, c]) => cid !== draggedId && c.parentElement === grid && !c.hidden
        );
        for (const [cid, c] of visibleGridCards) {
            const r = c.getBoundingClientRect();
            if (clientX >= r.left && clientX <= r.right && clientY >= r.top && clientY <= r.bottom) {
                return [cid, c, r];
            }
        }
        let best = null;
        let bestDist = Infinity;
        for (const [cid, c] of visibleGridCards) {
            const r = c.getBoundingClientRect();
            const dx = clientX < r.left ? r.left - clientX : clientX > r.right ? clientX - r.right : 0;
            const dy = clientY < r.top ? r.top - clientY : clientY > r.bottom ? clientY - r.bottom : 0;
            const dist = dx * dx + dy * dy;
            if (dist < bestDist) {
                bestDist = dist;
                best = [cid, c, r];
            }
        }
        return best;
    };

    const beginPointerDrag = (id, card, header, ev) => {
        if (ev.button !== 0 || panels.card || layout.docked.includes(id)) return;
        if (ev.target.closest("button, select, input, a, [contenteditable]")) return;
        pointerDrag = {
            id,
            card,
            title: card.dataset.cardTitle || id,
            startX: ev.clientX,
            startY: ev.clientY,
            draggedRect: card.getBoundingClientRect(),
            started: false,
            targetId: null,
            after: false,
            ghost: null
        };
    };

    window.addEventListener("pointermove", (ev) => {
        if (!pointerDrag) return;
        if (!pointerDrag.started) {
            if (Math.hypot(ev.clientX - pointerDrag.startX, ev.clientY - pointerDrag.startY) < 6) return;
            pointerDrag.started = true;
            pointerDrag.card.classList.add("is-dragging");
            document.body.classList.add("cw-card-dragging");
            const ghost = element("div", "card-drag-ghost", `⠿ ${pointerDrag.title}`);
            document.body.append(ghost);
            pointerDrag.ghost = ghost;
        }
        if (pointerDrag.ghost) {
            pointerDrag.ghost.style.left = `${Math.round(ev.clientX + 12)}px`;
            pointerDrag.ghost.style.top = `${Math.round(ev.clientY + 12)}px`;
        }
        for (const other of cards.values()) other.classList.remove("drag-before", "drag-after");
        const hit = hitTestGridCard(ev.clientX, ev.clientY, pointerDrag.id);
        if (!hit) {
            pointerDrag.targetId = null;
            return;
        }
        const [targetId, targetCard, rect] = hit;
        const dr = pointerDrag.draggedRect;
        const sameRow = Math.min(dr.bottom, rect.bottom) - Math.max(dr.top, rect.top) > Math.min(dr.height, rect.height) * 0.35;
        const after = sameRow
            ? ev.clientX > rect.left + rect.width / 2
            : ev.clientY > rect.top + rect.height / 2;
        pointerDrag.targetId = targetId;
        pointerDrag.after = after;
        targetCard.classList.toggle("drag-before", !after);
        targetCard.classList.toggle("drag-after", after);
    });

    const endPointerDrag = (commit) => {
        if (!pointerDrag) return;
        const drag = pointerDrag;
        clearPointerDragIndicators();
        pointerDrag = null;
        if (!commit || !drag.started || !drag.targetId || drag.targetId === drag.id) return;
        const order = layout.order.filter((value) => value !== drag.id);
        const idx = order.indexOf(drag.targetId);
        if (idx >= 0) {
            order.splice(idx + (drag.after ? 1 : 0), 0, drag.id);
            void change({ ...layout, order });
        }
    };
    window.addEventListener("pointerup", () => endPointerDrag(true));
    window.addEventListener("pointercancel", () => endPointerDrag(false));

    const CARD_STYLES_KEY = "cw-card-styles-v1";
    const LEGACY_SCALE_MAP = { "1.28": "1.3", "1.14": "1.15", "0.9": "0.85", "0.82": "0.7" };
    const normalizeScaleValue = (val) => {
        if (val == null || val === "") return "";
        const s = String(val);
        return LEGACY_SCALE_MAP[s] ?? s;
    };
    const loadCardStyles = () => {
        try {
            const parsed = JSON.parse(localStorage.getItem(CARD_STYLES_KEY) || "{}");
            return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
        } catch {
            return {};
        }
    };
    const saveCardStyles = (styles) => {
        try { localStorage.setItem(CARD_STYLES_KEY, JSON.stringify(styles)); } catch {}
    };
    let cardStyles = loadCardStyles();
    const persistCardStyles = (styles) => {
        saveCardStyles(styles);
        void save({ cardStyles: styles });
    };
    const hasCustomCardStyle = (cfg) => Boolean(
        cfg && (cfg.fontScale || cfg.family || cfg.font || cfg.density || cfg.surface || cfg.header)
    );
    const applyStyleConfigToElement = (el, cfg = {}) => {
        if (!el) return;
        const scale = normalizeScaleValue(cfg.fontScale);
        if (scale) el.style.setProperty("--cw-font-scale", scale);
        else el.style.removeProperty("--cw-font-scale");
        const family = (cfg.family || "").trim();
        if (family) {
            const safeFamily = family.replace(/["\\]/g, "");
            el.style.setProperty(
                "--cw-card-font-family",
                `"${safeFamily}", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif`
            );
            el.dataset.cardFamily = "custom";
        } else {
            el.style.removeProperty("--cw-card-font-family");
            delete el.dataset.cardFamily;
        }
        if (cfg.font) el.dataset.cardFont = cfg.font;
        else delete el.dataset.cardFont;
        if (cfg.density) el.dataset.cardDensity = cfg.density;
        else delete el.dataset.cardDensity;
        if (cfg.surface) el.dataset.cardSurface = cfg.surface;
        else delete el.dataset.cardSurface;
        if (cfg.header) el.dataset.cardHeader = cfg.header;
        else delete el.dataset.cardHeader;
    };
    const applyCardStyle = (card, id) => {
        if (!card) return;
        const cfg = cardStyles[id] || {};
        applyStyleConfigToElement(card, cfg);
        const styleBtn = controls.get(id)?.styleBtn;
        if (styleBtn) {
            const custom = hasCustomCardStyle(cfg);
            styleBtn.classList.toggle("has-custom", custom);
            styleBtn.setAttribute("aria-pressed", String(custom));
        }
    };
    const applyAllCardStyles = () => {
        for (const [id, card] of cards) applyCardStyle(card, id);
    };

    const styleDialog = byId("card-style-dialog");
    const styleTitleEl = byId("card-style-title");
    const styleScaleSel = byId("card-style-scale");
    const styleFamilySel = byId("card-style-family");
    const styleFontSel = byId("card-style-font");
    const styleDensitySel = byId("card-style-density");
    const styleSurfaceSel = byId("card-style-surface");
    const styleHeaderSel = byId("card-style-header");
    const stylePreviewEl = byId("card-style-preview");
    let localFontsCache = null;
    let activeStyleCardId = null;

    const populateLocalFontSelect = (fonts, selectedFamily = "") => {
        if (!styleFamilySel) return;
        const prev = selectedFamily || styleFamilySel.value || "";
        const frag = document.createDocumentFragment();
        const defOpt = document.createElement("option");
        defOpt.value = "";
        defOpt.textContent = "Default (Theme Font)";
        frag.append(defOpt);
        const list = [...fonts];
        if (prev && !list.includes(prev)) list.unshift(prev);
        for (const name of list) {
            const opt = document.createElement("option");
            opt.value = name;
            opt.textContent = name;
            frag.append(opt);
        }
        styleFamilySel.replaceChildren(frag);
        styleFamilySel.value = prev;
    };
    const ensureLocalFontsLoaded = async (selectedFamily = "") => {
        if (!styleFamilySel) return;
        if (Array.isArray(localFontsCache)) {
            populateLocalFontSelect(localFontsCache, selectedFamily);
            return;
        }
        try {
            const fonts = await invoke("list_local_fonts");
            if (Array.isArray(fonts) && fonts.length) {
                localFontsCache = fonts;
                populateLocalFontSelect(localFontsCache, selectedFamily);
                return;
            }
        } catch {}
        localFontsCache = [
            "Arial", "Bahnschrift", "Calibri", "Cambria", "Cascadia Code",
            "Cascadia Mono", "Consolas", "Courier New", "Georgia", "Impact",
            "Lucida Console", "Segoe UI", "Segoe UI Variable", "Tahoma",
            "Times New Roman", "Trebuchet MS", "Verdana"
        ];
        populateLocalFontSelect(localFontsCache, selectedFamily);
    };

    const syncStyleDialogFields = (id) => {
        const cfg = cardStyles[id] || {};
        if (styleScaleSel) styleScaleSel.value = normalizeScaleValue(cfg.fontScale);
        if (styleFamilySel) {
            const family = cfg.family || "";
            if (family && ![...styleFamilySel.options].some((o) => o.value === family)) {
                const extra = document.createElement("option");
                extra.value = family;
                extra.textContent = family;
                styleFamilySel.append(extra);
            }
            styleFamilySel.value = family;
        }
        if (styleFontSel) styleFontSel.value = cfg.font || "";
        if (styleDensitySel) styleDensitySel.value = cfg.density || "";
        if (styleSurfaceSel) styleSurfaceSel.value = cfg.surface || "";
        if (styleHeaderSel) styleHeaderSel.value = cfg.header || "";
        applyStyleConfigToElement(stylePreviewEl, cfg);
    };
    const openCardStyleDialog = (id) => {
        const card = cards.get(id);
        if (!card || !styleDialog) return;
        activeStyleCardId = id;
        const cardTitle = card.dataset.cardTitle || id;
        if (styleTitleEl) styleTitleEl.textContent = "Card Font & Style — " + cardTitle;
        const previewHeading = stylePreviewEl?.querySelector("h2");
        if (previewHeading) previewHeading.textContent = cardTitle.toUpperCase();
        syncStyleDialogFields(id);
        void ensureLocalFontsLoaded(cardStyles[id]?.family || "");
        if (!styleDialog.open) styleDialog.showModal();
    };
    const readStyleFields = () => ({
        fontScale: normalizeScaleValue(styleScaleSel?.value || ""),
        family: styleFamilySel?.value || "",
        font: styleFontSel?.value || "",
        density: styleDensitySel?.value || "",
        surface: styleSurfaceSel?.value || "",
        header: styleHeaderSel?.value || ""
    });
    const commitActiveCardStyle = () => {
        if (!activeStyleCardId) return;
        const nextCfg = readStyleFields();
        const nextAll = { ...cardStyles };
        if (hasCustomCardStyle(nextCfg)) nextAll[activeStyleCardId] = nextCfg;
        else delete nextAll[activeStyleCardId];
        cardStyles = nextAll;
        persistCardStyles(cardStyles);
        applyCardStyle(cards.get(activeStyleCardId), activeStyleCardId);
        applyStyleConfigToElement(stylePreviewEl, nextCfg);
    };
    for (const sel of [styleScaleSel, styleFamilySel, styleFontSel, styleDensitySel, styleSurfaceSel, styleHeaderSel]) {
        sel?.addEventListener("change", commitActiveCardStyle);
    }
    byId("card-style-reset")?.addEventListener("click", () => {
        if (!activeStyleCardId) return;
        const nextAll = { ...cardStyles };
        delete nextAll[activeStyleCardId];
        cardStyles = nextAll;
        persistCardStyles(cardStyles);
        syncStyleDialogFields(activeStyleCardId);
        applyCardStyle(cards.get(activeStyleCardId), activeStyleCardId);
        window.showToast?.("Reset card font & style to defaults", "info", 1800);
    });
    byId("card-style-apply-all")?.addEventListener("click", () => {
        const cfg = readStyleFields();
        const nextAll = {};
        if (hasCustomCardStyle(cfg)) {
            for (const id of cards.keys()) nextAll[id] = { ...cfg };
        }
        cardStyles = nextAll;
        persistCardStyles(cardStyles);
        applyAllCardStyles();
        window.showToast?.("Applied style settings to all Dashboard cards", "ok", 2000);
    });
    byId("card-style-reset-all")?.addEventListener("click", () => {
        cardStyles = {};
        persistCardStyles(cardStyles);
        if (activeStyleCardId) syncStyleDialogFields(activeStyleCardId);
        applyAllCardStyles();
        window.showToast?.("Reset all Dashboard cards to global defaults", "info", 1800);
    });
    byId("card-style-done")?.addEventListener("click", () => styleDialog?.close());
    styleDialog?.addEventListener("click", (ev) => {
        if (ev.target === styleDialog) styleDialog.close();
    });
    window.addEventListener("storage", (ev) => {
        if (ev.key !== CARD_STYLES_KEY) return;
        cardStyles = loadCardStyles();
        applyAllCardStyles();
        if (activeStyleCardId && styleDialog?.open) syncStyleDialogFields(activeStyleCardId);
    });

    const empty = element("div", "dashboard-empty");
    empty.append(element("p", "", "All dashboard cards are hidden."),
        actionButton("Show all cards on grid", () => change({ ...layout, hidden: [], docked: [] })));
    grid.append(empty);

    function cardSize(id) {
        if (layout.wide.includes(id)) return "wide";
        if (layout.quarter?.includes(id)) return "quarter";
        return "half";
    }
    function setCardSize(id, size) {
        const wide = layout.wide.filter((v) => v !== id);
        const quarter = (layout.quarter ?? []).filter((v) => v !== id);
        if (size === "wide") wide.push(id);
        else if (size === "quarter") quarter.push(id);
        void change({ ...layout, wide, quarter });
    }
    function cycleCardSize(id, reverse = false) {
        const current = cardSize(id);
        const nextSize = reverse
            ? (current === "quarter" ? "half" : current === "half" ? "wide" : "quarter")
            : (current === "wide" ? "half" : current === "half" ? "quarter" : "wide");
        setCardSize(id, nextSize);
    }
    function toggle(key, id) {
        const existing = layout[key];
        const values = existing.includes(id) ? existing.filter((value) => value !== id) : [...existing, id];
        void change({ ...layout, [key]: values });
    }

    async function place(id, location) {
        if (isPopped(id)) {
            try {
                await panels.close("card-" + id);
            } catch (error) {
                window.showToast?.(String(error), "warn");
                return;
            }
        }
        const hidden = layout.hidden.filter((other) => other !== id);
        const docked = layout.docked.filter((other) => other !== id);
        if (location === "hide") hidden.push(id);
        if (location === "dock") docked.push(id);
        void change({ ...layout, hidden, docked });
    }

    const snapRightBtn = byId("dock-snap-right");
    if (typeof enablePanelDrag === "function") {
        enablePanelDrag(dockPanel, {
            storageKey: "cw-dock-pos-v1",
            onFloatChange(floating) {
                if (snapRightBtn) snapRightBtn.hidden = !floating;
            }
        });
    }
    snapRightBtn?.addEventListener("click", () => dockPanel._resetPosition?.());
    dockPanel.querySelector(".draggable-panel-header")?.addEventListener("dblclick", (ev) => {
        if (!ev.target.closest("button")) dockPanel._resetPosition?.();
    });

    // Vertically movable right-edge pull tab (clamped cleanly below header)
    const TAB_Y_KEY = "cw-dock-tab-y-v1";
    function clampPullTabY(y) {
        const headerBottom = Math.ceil(document.querySelector(".app-header-deck")?.getBoundingClientRect().bottom || 92);
        const tabH = sidePullTab?.offsetHeight || 48;
        const minY = headerBottom + 12;
        const maxY = Math.max(minY, window.innerHeight - tabH - 16);
        return Math.round(Math.min(maxY, Math.max(minY, y)));
    }
    function applySavedPullTabY() {
        if (!sidePullTab) return;
        let saved = null;
        try {
            const raw = localStorage.getItem(TAB_Y_KEY);
            if (raw != null && Number.isFinite(Number(raw))) saved = Number(raw);
        } catch {}
        if (saved != null) {
            sidePullTab.style.top = clampPullTabY(saved) + "px";
        } else {
            sidePullTab.style.top = clampPullTabY(Math.round(window.innerHeight * 0.66)) + "px";
        }
    }
    let tabDrag = null;
    let suppressNextTabClick = false;
    if (sidePullTab) {
        sidePullTab.addEventListener("pointerdown", (ev) => {
            if (ev.button !== 0) return;
            const rect = sidePullTab.getBoundingClientRect();
            tabDrag = { startY: ev.clientY, offsetY: ev.clientY - rect.top, moved: false };
            try { sidePullTab.setPointerCapture(ev.pointerId); } catch {}
        });
        sidePullTab.addEventListener("pointermove", (ev) => {
            if (!tabDrag) return;
            if (!tabDrag.moved && Math.abs(ev.clientY - tabDrag.startY) < 5) return;
            tabDrag.moved = true;
            sidePullTab.style.top = clampPullTabY(ev.clientY - tabDrag.offsetY) + "px";
        });
        const finishTabDrag = () => {
            if (!tabDrag) return;
            if (tabDrag.moved) {
                suppressNextTabClick = true;
                try { localStorage.setItem(TAB_Y_KEY, String(parseFloat(sidePullTab.style.top) || 0)); } catch {}
            }
            tabDrag = null;
        };
        sidePullTab.addEventListener("lostpointercapture", finishTabDrag);
        window.addEventListener("pointerup", finishTabDrag);
        window.addEventListener("resize", () => {
            if (!sidePullTab.hidden) applySavedPullTabY();
        });
    }

    const isPopped = (id) => panels.targets.has("card-" + id);
    const dockCount = () => layout.docked.filter((id) => !isPopped(id)).length;

    function syncPullTab() {
        if (!sidePullTab) return;
        const dockOpen = dockPanel.matches(":popover-open");
        sidePullTab.hidden = !dockCount() || dockOpen;
        show("sideDockPullCount", dockCount());
        if (!sidePullTab.hidden) applySavedPullTabY();
    }

    function showDock(showIt) {
        if (showIt && !dockCount()) return;
        if (showIt) window.dispatchEvent(new CustomEvent("cw-close-overlays", { detail: { except: "dashboard-dock" } }));
        if (showIt && !dockPanel.matches(":popover-open")) {
            dockPanel.showPopover();
            dockPanel._clampPosition?.();
        }
        if (!showIt && dockPanel.matches(":popover-open")) dockPanel.hidePopover();
        dockToggle.setAttribute("aria-expanded", String(showIt));
        dockToggle.classList.toggle("active", showIt);
        syncPullTab();
    }
    dockToggle.addEventListener("click", () => showDock(!dockPanel.matches(":popover-open")));
    sidePullTab?.addEventListener("click", () => {
        if (suppressNextTabClick) { suppressNextTabClick = false; return; }
        showDock(true);
    });
    byId("dock-close").addEventListener("click", () => showDock(false));
    byId("dock-open-layout")?.addEventListener("click", () => {
        showDock(false);
        byId("layout-toggle")?.click();
    });
    window.addEventListener("cw-close-overlays", (ev) => {
        if (ev.detail?.except !== "dashboard-dock" && dockPanel.matches(":popover-open")) showDock(false);
    });
    document.addEventListener("keydown", (event) => {
        if (event.key === "Escape" && dockPanel.matches(":popover-open") && !document.querySelector("dialog[open]")) {
            event.preventDefault();
            showDock(false);
        }
    });

    function move(id, offset) {
        const order = [...layout.order];
        const start = order.indexOf(id);
        const end = start + offset;
        if (start < 0 || end < 0 || end >= order.length) return;
        [order[start], order[end]] = [order[end], order[start]];
        void change({ ...layout, order });
    }

    async function change(next) {
        const previous = layout;
        apply(next);
        status.textContent = "Saving…";
        try {
            await save({ layout: next });
            if (layout === next) status.textContent = "Saved";
        } catch (error) {
            if (layout === next) {
                apply(previous);
                status.textContent = "Layout could not be saved. " + String(error);
            }
        }
    }

    function applyCardHeight(card, id, heightsMap) {
        const custom = heightsMap && Number.isFinite(heightsMap[id]) ? Math.round(heightsMap[id]) : null;
        if (custom && custom >= 110) {
            card.classList.add("has-custom-height");
            if (id === "console") {
                card.style.height = custom + "px";
                card.style.minHeight = custom + "px";
            } else {
                card.style.minHeight = custom + "px";
                card.style.height = "auto";
            }
        } else {
            card.classList.remove("has-custom-height");
            card.style.minHeight = "";
            card.style.height = "";
        }
    }

    function apply(next) {
        const orderChanged = layout.order.join() !== next.order.join() || layout.docked.join() !== (next.docked ?? []).join();
        const nextWide = next.wide ?? [];
        const nextQuarter = (next.quarter ?? []).filter((cid) => !nextWide.includes(cid));
        layout = {
            ...next,
            wide: nextWide,
            quarter: nextQuarter,
            docked: next.docked ?? [],
            heights: next.heights ? { ...next.heights } : {}
        };
        for (const [id, card] of cards) {
            const visible = panels.card ? panels.card === id : !layout.hidden.includes(id) && !isPopped(id);
            const wide = panels.card === id || layout.wide.includes(id);
            const quarter = !wide && layout.quarter.includes(id);
            const half = !wide && !quarter;
            const collapsed = !panels.card && layout.collapsed.includes(id);
            const inDock = !panels.card && layout.docked.includes(id);
            const control = controls.get(id);
            const index = layout.order.indexOf(id);
            card.hidden = !visible;
            card.classList.toggle("card-wide", wide);
            card.classList.toggle("card-half", half);
            card.classList.toggle("card-quarter", quarter);
            card.classList.toggle("card-collapsed", collapsed);
            const hdr = card.querySelector(":scope > .card-header-bar, :scope > .console-header-row");
            if (hdr) hdr.draggable = false;
            if (!collapsed && !inDock && !panels.card) applyCardHeight(card, id, layout.heights);
            else {
                card.classList.remove("has-custom-height");
                card.style.minHeight = "";
                card.style.height = "";
            }
            for (const [placement, button] of control.placements) {
                const selected = placement === (isPopped(id) ? "popout" : !visible ? "hide" : inDock ? "dock" : "grid");
                button.classList.toggle("active", selected);
                button.setAttribute("aria-pressed", String(selected));
            }
            control.rowWidth.textContent = wide ? "Wide" : quarter ? "Quarter" : "Half";
            control.rowWidth.title = "Cycle width (Wide → Half → Quarter) for " + card.dataset.cardTitle;
            control.rowWidth.disabled = inDock;
            control.up.disabled = index === 0;
            control.down.disabled = index === layout.order.length - 1;
            const collapseLabel = (collapsed ? "Expand " : "Collapse ") + card.dataset.cardTitle;
            control.collapse.textContent = collapsed ? "+" : "-";
            control.collapse.classList.toggle("is-expand", collapsed);
            control.collapse.classList.toggle("is-collapse", !collapsed);
            control.collapse.setAttribute("aria-expanded", String(!collapsed));
            control.collapse.setAttribute("aria-label", collapseLabel);
            control.collapse.title = collapseLabel;
            control.dockCollapse.textContent = collapsed ? "+" : "-";
            control.dockCollapse.classList.toggle("is-expand", collapsed);
            control.dockCollapse.classList.toggle("is-collapse", !collapsed);
            control.dockCollapse.setAttribute("aria-expanded", String(!collapsed));
            control.dockCollapse.setAttribute("aria-label", collapseLabel);
            control.dockCollapse.title = collapseLabel;
            const curSym = wide ? "↔" : quarter ? "¼" : "½";
            const nextSym = wide ? "½" : quarter ? "↔" : "¼";
            const curName = wide ? "Wide" : quarter ? "Quarter" : "Half";
            const nextName = wide ? "Half (½)" : quarter ? "Wide (↔)" : "Quarter (¼)";
            const prevName = wide ? "Quarter (¼)" : quarter ? "Half (½)" : "Wide (↔)";
            control.width.textContent = "";
            control.width.dataset.current = curSym;
            control.width.dataset.next = nextSym;
            control.width.title = `${card.dataset.cardTitle}: ${curName} — Left-click: ${nextName} · Right-click: ${prevName}`;
            control.width.setAttribute("aria-label", `Switch ${card.dataset.cardTitle} width from ${curName} (left-click: ${nextName}, right-click: ${prevName})`);
        }
        if (orderChanged) {
            const focused = document.activeElement;
            for (const id of layout.order) {
                const card = cards.get(id);
                if (!card) continue;
                if (!panels.card && layout.docked.includes(id)) dock.append(card);
                else grid.insertBefore(card, empty);
                list.append(controls.get(id).row);
            }
            if (focused instanceof HTMLElement && list.contains(focused)) {
                const target = focused.disabled ? focused.closest("li")?.querySelector("button:not(:disabled)") : focused;
                target?.focus({ preventScroll: true });
            }
        }
        for (const card of cards.values()) {
            for (const node of card.querySelectorAll("[data-metric-key]")) node.classList.toggle("metric-hidden", layout.hiddenMetrics.includes(node.dataset.metricKey));
        }
        for (const [key, checkbox] of metricChecks) checkbox.checked = !layout.hiddenMetrics.includes(key);
        const presetKeys = ["order", "wide", "quarter", "hidden", "docked", "collapsed", "hiddenMetrics"];
        for (const [preset, button] of presetButtons) {
            const active = presetKeys.every((key) => (preset[key] || []).join() === (layout[key] || []).join());
            button.classList.toggle("active", active);
            button.setAttribute("aria-pressed", String(active));
        }
        const gridEmpty = ![...cards.values()].some((card) => !card.hidden && card.parentElement === grid);
        empty.hidden = panels.card || !gridEmpty;
        empty.querySelector("p").textContent = dockCount() || panels.targets.size ? "No frames are assigned to the grid." : "All dashboard cards are hidden.";
        dockToggle.hidden = !dockCount();
        show("dock-count", dockCount());
        if (!dockCount()) showDock(false);
        else syncPullTab();
        window.cwApp?.syncAdaptiveLabels?.(true);
        window.dispatchEvent(new CustomEvent("cw-layout-changed"));
    }

    for (const [name, preset] of Object.entries(dashboardPresets)) {
        const labels = {
            Full: "🖥 Full Diagnostic",
            Hardware: "⚡ Hardware Bench",
            Network: "📡 NetOps Focus",
            Compact: "🎯 Compact Strip",
            QuickHealth: "🩺 Quick Health"
        };
        const button = actionButton(labels[name], () => change(preset));
        button.className = "filter-pill";
        button.dataset.layoutPreset = name.toLowerCase();
        presetBar.append(button);
        presetButtons.set(preset, button);
    }

    function layoutOption(labelText, title, action) {
        const label = element("label", "layout-card-option");
        const input = element("input", "");
        input.type = "checkbox";
        input.setAttribute("aria-label", title);
        input.addEventListener("change", action);
        label.append(input, document.createTextNode(labelText));
        return [label, input];
    }

    function controlButton(label, name, action, extra = "") {
        const button = actionButton(label, action);
        button.className = "card-ctrl-btn" + (extra ? " " + extra : "");
        button.setAttribute("aria-label", name);
        button.title = name;
        return button;
    }

    for (const [id, card] of cards) {
        const title = card.dataset.cardTitle;
        let header = card.querySelector(":scope > .console-header-row");
        if (!header) {
            const heading = card.querySelector(":scope > h2");
            header = element("div", "card-header-bar");
            heading.replaceWith(header);
            header.append(heading);
        }
        const edits = element("div", "card-edit-controls");
        const grip = element("span", "card-drag-grip", "⠿");
        grip.draggable = false;
        grip.title = "Drag " + title;
        grip.setAttribute("aria-hidden", "true");
        const collapse = controlButton("-", "Collapse " + title, () => toggle("collapsed", id), "ctrl-collapse is-collapse");
        const width = controlButton("↔", "Cycle width (Wide → Half → Quarter) for " + title, () => cycleCardSize(id, false), "ctrl-width");
        width.addEventListener("contextmenu", (ev) => {
            ev.preventDefault();
            ev.stopPropagation();
            cycleCardSize(id, true);
        });
        const hide = controlButton("×", "Hide " + title, () => place(id, "hide"), "ctrl-hide");
        const sendToDock = controlButton("◫", "Dock " + title, () => place(id, "dock"));
        const popOut = () => panels.open("card-" + id, title);
        edits.append(grip, width, sendToDock, controlButton("↗", "Pop out " + title, popOut), hide, collapse);
        const dockCtrls = element("div", "dock-card-controls");
        const dockReturn = controlButton("↩ Grid", "Return " + title + " to grid", () => place(id, "grid"));
        const dockCollapse = controlButton("-", "Collapse " + title, () => toggle("collapsed", id), "ctrl-collapse is-collapse");
        dockCtrls.append(dockReturn, controlButton("↗", "Pop out " + title, popOut), dockCollapse);
        header.append(dockCtrls, edits);

        function resetHeight() {
            const nextHeights = { ...layout.heights };
            delete nextHeights[id];
            void change({ ...layout, heights: nextHeights });
            window.showToast?.(`${title} height reset to auto-fit`, "info", 1800);
        }

        const heading = header.querySelector("h2");
        heading.tabIndex = 0;
        bindContextMenu(heading, title + " actions", () => {
            const items = [];
            if (panels.card) {
                items.push({ id: "return", name: "↩ Return to Dashboard", run: () => byId("popout-return").click() });
            } else {
                const docked = layout.docked.includes(id);
                const collapsed = layout.collapsed.includes(id);
                items.push(
                    { id: "popout", name: "↗ Pop Out Card", run: popOut },
                    docked
                        ? { id: "grid", name: "↩ Return to Grid", run: () => place(id, "grid") }
                        : { id: "dock", name: "◫ Dock Card", run: () => place(id, "dock") },
                    { id: "collapse", name: collapsed ? "▾ Expand Card" : "▴ Collapse Card", run: () => toggle("collapsed", id) }
                );
                if (!docked && id in layout.heights) {
                    items.push({ id: "reset-height", name: "↕ Reset Card Height", run: resetHeight });
                }
                items.push(
                    { id: "card-style", name: "🎨 Card font & style…", run: () => openCardStyleDialog(id) },
                    { id: "hide-card", name: "🙈 Hide Card", run: () => place(id, "hide") },
                    { id: "edit-layout", name: "✏️ Dashboard Layout…", run: () => byId("layout-toggle")?.click() }
                );
            }
            if (panels.card) {
                items.push({ id: "card-style", name: "🎨 Card font & style…", run: () => openCardStyleDialog(id) });
            }
            if (id === "console" && (panels.card || !layout.collapsed.includes(id))) {
                const box = byId("console-box");
                items.push(
                    { id: "log-sources", name: "📎 External Log Sources…", run: () => byId("console-sources-btn")?.click() },
                    { id: "copy-logs", name: "📋 Copy Displayed Logs", run: () => byId("copy-logs").click() },
                    { id: "latest-log", name: "⬇ Jump to Newest Log", run: () => { box.scrollTop = box.scrollHeight; } }
                );
            }
            return items;
        }, header);

        // Vertical-only resize handle at bottom of each frame (zero scrollbars, double-click resets to auto-fit)
        const resizeHandle = element("div", "card-resize-handle");
        resizeHandle.setAttribute("role", "separator");
        resizeHandle.setAttribute("aria-orientation", "horizontal");
        resizeHandle.setAttribute("aria-label", "Adjust " + title + " height vertically");
        resizeHandle.title = "Drag up/down to resize frame vertically · Double-click to auto-fit";
        resizeHandle.append(element("span", "card-resize-grip"));
        let resizeState = null;
        resizeHandle.addEventListener("pointerdown", (ev) => {
            if (ev.button !== 0 || card.classList.contains("card-collapsed") || layout.docked.includes(id)) return;
            ev.preventDefault();
            ev.stopPropagation();
            const startRect = card.getBoundingClientRect();
            // Measure natural minimum content height (temporarily clearing minHeight for non-console cards)
            let naturalMin = 120;
            if (id !== "console") {
                const prevMin = card.style.minHeight;
                const prevH = card.style.height;
                card.style.minHeight = "";
                card.style.height = "auto";
                naturalMin = Math.max(120, Math.ceil(card.getBoundingClientRect().height));
                card.style.minHeight = prevMin;
                card.style.height = prevH;
            }
            resizeState = {
                startY: ev.clientY,
                startHeight: Math.round(startRect.height),
                minHeight: naturalMin,
                currentHeight: Math.round(startRect.height),
                moved: false
            };
            card.classList.add("is-resizing-v");
            try { resizeHandle.setPointerCapture(ev.pointerId); } catch {}
        });
        resizeHandle.addEventListener("pointermove", (ev) => {
            if (!resizeState) return;
            const dy = ev.clientY - resizeState.startY;
            if (!resizeState.moved && Math.abs(dy) < 3) return;
            resizeState.moved = true;
            const nextH = Math.max(resizeState.minHeight, Math.min(1400, Math.round(resizeState.startHeight + dy)));
            resizeState.currentHeight = nextH;
            applyCardHeight(card, id, { [id]: nextH });
        });
        const finishResize = () => {
            if (!resizeState) return;
            const finalH = resizeState.currentHeight;
            const moved = resizeState.moved;
            const minH = resizeState.minHeight;
            resizeState = null;
            card.classList.remove("is-resizing-v");
            if (!moved) return;
            const nextHeights = { ...(layout.heights || {}) };
            if (id !== "console" && finalH <= minH + 4) {
                delete nextHeights[id];
            } else {
                nextHeights[id] = finalH;
            }
            void change({ ...layout, heights: nextHeights });
        };
        resizeHandle.addEventListener("lostpointercapture", finishResize);
        window.addEventListener("pointerup", finishResize);
        window.addEventListener("pointercancel", finishResize);
        resizeHandle.addEventListener("dblclick", (ev) => {
            ev.stopPropagation();
            if (!layout.heights || !(id in layout.heights)) return;
            resetHeight();
        });
        card.append(resizeHandle);
        grip.addEventListener("pointerdown", (event) => beginPointerDrag(id, card, header, event));
        header.addEventListener("pointerdown", (event) => beginPointerDrag(id, card, header, event));

        const row = element("li", "layout-card-row");
        row.dataset.layoutCard = id;
        const placements = [["grid", "Grid"], ["dock", "Dock"], ["popout", "Pop out"], ["hide", "Hide"]]
            .map(([location, label]) => [location,
                controlButton(label, label + " " + title, location === "popout" ? popOut : () => place(id, location), "frame-location")]);
        const rowWidth = controlButton("Half", "Cycle width (Wide → Half → Quarter) for " + title, () => cycleCardSize(id), "layout-row-width-btn");
        const styleBtn = controlButton("Aa", "Font & style for " + title, () => openCardStyleDialog(id), "layout-card-style-btn");
        const up = controlButton("▲", "Move " + title + " up", () => move(id, -1));
        const down = controlButton("▼", "Move " + title + " down", () => move(id, 1));
        const options = element("div", "layout-row-controls");
        const locationBar = element("span", "layout-placements");
        locationBar.append(...placements.map(([, button]) => button));
        options.append(locationBar, styleBtn, up, down, rowWidth);
        row.append(element("strong", "", title), options);
        list.append(row);
        controls.set(id, { row, placements, rowWidth, styleBtn, up, down, collapse, dockCollapse, width });

        const keys = new Set([...card.querySelectorAll("[data-metric-key]")].map((node) => node.dataset.metricKey));
        if (!keys.size) continue;
        const details = element("details", "layout-metric-details");
        const metricGroup = element("div", "layout-metric-group");
        details.append(element("summary", "", title), metricGroup);
        for (const key of keys) {
            const caption = dashboardMetricLabels[key];
            const [label, input] = layoutOption(caption, "Show " + caption, () => toggle("hiddenMetrics", key));
            metricChecks.set(key, input);
            metricGroup.append(label);
        }
        byId("layout-metrics").append(details);
    }

    byId("reset-dashboard-layout").addEventListener("click", () => change(fullDashboardLayout));
    apply(fullDashboardLayout);
    applyAllCardStyles();
    return {
        apply,
        applyPreset: (name) => {
            const preset = dashboardPresets[name];
            if (!preset) return false;
            change(preset);
            return true;
        },
        isQuickHealth: () => {
            const qh = dashboardPresets.QuickHealth;
            const keys = ["order", "wide", "quarter", "hidden", "docked", "collapsed", "hiddenMetrics"];
            return keys.every((k) => (qh[k] || []).join() === (layout[k] || []).join());
        },
        getLayout: () => ({
            ...layout,
            order: [...layout.order],
            wide: [...layout.wide],
            quarter: [...(layout.quarter || [])],
            hidden: [...layout.hidden],
            docked: [...(layout.docked || [])],
            collapsed: [...layout.collapsed],
            hiddenMetrics: [...layout.hiddenMetrics],
            heights: { ...(layout.heights || {}) }
        }),
        getCardStyles: () => JSON.parse(JSON.stringify(cardStyles)),
        setCardStyles: (nextStyles, { persist = false } = {}) => {
            const cleaned = {};
            if (nextStyles && typeof nextStyles === "object" && !Array.isArray(nextStyles)) {
                for (const [id, cfg] of Object.entries(nextStyles)) {
                    if (cards.has(id) && hasCustomCardStyle(cfg)) cleaned[id] = { ...cfg };
                }
            }
            cardStyles = cleaned;
            if (persist) persistCardStyles(cardStyles);
            else saveCardStyles(cardStyles);
            applyAllCardStyles();
            if (activeStyleCardId && styleDialog?.open) syncStyleDialogFields(activeStyleCardId);
        },
        syncPopouts: () => apply(layout),
        toggleDock: () => showDock(!dockPanel.matches(":popover-open")),
        editing: (editing) => {
            isEditing = editing;
            grid.classList.toggle("layout-edit-mode", editing);
        }
    };
}
