"use strict";

function createGameStores(invoke) {
    const byId = (id) => document.getElementById(id);
    const toast = (msg, tone = "info", ms = 2800) => window.showToast?.(msg, tone, ms);

    function el(tag, cls = "", text = "") {
        const n = document.createElement(tag);
        if (cls) n.className = cls;
        if (text !== "") n.textContent = text;
        return n;
    }
    function pill(text, tone = "neutral") {
        const map = { ok: "diag-ok", warn: "diag-warn", crit: "diag-crit", info: "task-proto-tcp", neutral: "diag-neutral" };
        return el("span", "diag-pill " + (map[tone] || "diag-neutral"), text);
    }
    function kpiChip(label, value, tone = "") {
        const chip = el("span", "mod-kpi-chip" + (tone ? " is-" + tone : ""));
        chip.append(document.createTextNode(label + ": "), el("strong", "", String(value)));
        return chip;
    }
    function fmtBytes(bytes) {
        if (!bytes) return "—";
        const gb = bytes / (1024 * 1024 * 1024);
        if (gb >= 1) return `${gb.toFixed(1)} GB`;
        const mb = bytes / (1024 * 1024);
        return `${Math.round(mb)} MB`;
    }
    function fmtHours(mins) {
        if (!mins) return "0.0 h";
        const h = mins / 60;
        return h >= 100 ? `${Math.round(h)} h` : `${h.toFixed(1)} h`;
    }

    const STORE_META = {
        epic: { name: "Epic Games", launcher: "Epic Games Launcher", icon: "🏪", winget: "EpicGames.EpicGamesLauncher", note: "Installed games are read from Epic's local manifest files." },
        gog: { name: "GOG", launcher: "GOG Galaxy", icon: "🌌", winget: "GOG.Galaxy", note: "Installed GOG games launch DRM-free directly via their .exe." },
        ea: { name: "EA", launcher: "EA app", icon: "🟠", winget: "ElectronicArts.EADesktop", note: "Installed EA games are detected from the EA / Origin registry." },
        ubisoft: { name: "Ubisoft", launcher: "Ubisoft Connect", icon: "🌀", winget: "Ubisoft.Connect", note: "Installed Ubisoft games are detected from Ubisoft Connect registry entries." }
    };

    function syncOpenLauncherButton() {
        const btn = byId("gl-open-store-client");
        if (!btn) return;
        const meta = STORE_META[activeTab];
        const info = storesSnap?.stores?.find((s) => s.id === activeTab);
        if (!meta || !info?.installed) {
            btn.hidden = true;
            return;
        }
        btn.hidden = false;
        btn.textContent = `🚀 Open ${meta.launcher}`;
        btn.title = `Open ${meta.launcher}`;
    }

    let activeTab = "steam";
    let storesSnap = null;
    let steamSnap = null;
    let loadingStores = false;
    let loadingSteam = false;
    const installingStores = new Set();
    let storeSearch = "";
    let storeSort = "name";
    let rouletteStoreFilter = "all";
    let roulettePoolFilter = "all";
    let spinTimer = 0;
    let lastScanAt = 0;

    async function loadStores(force = false, showToast = false) {
        if (loadingStores && !force) return;
        loadingStores = true;
        const refreshBtn = byId("gl-stores-refresh");
        if (refreshBtn && showToast) {
            refreshBtn.disabled = true;
            refreshBtn.textContent = "Scanning…";
        }
        try {
            storesSnap = await invoke("game_stores_load");
            lastScanAt = Date.now();
            if (showToast) {
                const n = storesSnap?.totalInstalled || 0;
                toast(`Rescanned game libraries — ${n} game(s) detected.`, "ok");
            }
        } catch (err) {
            toast(String(err), "crit", 4200);
        } finally {
            loadingStores = false;
            if (refreshBtn && showToast) {
                refreshBtn.disabled = false;
                refreshBtn.textContent = "↻ Rescan Stores";
            }
        }
        if (activeTab !== "steam" && activeTab !== "roulette") renderStorePane(activeTab);
        if (activeTab === "roulette") renderRoulettePane();
        syncOpenLauncherButton();
    }

    async function loadSteamForRoulette(force = false) {
        if (loadingSteam || (steamSnap && !force)) return;
        loadingSteam = true;
        try {
            steamSnap = await invoke("steam_profile_load", { query: null });
        } catch {
            // Leave steamSnap null; other stores still work in Roulette.
        } finally {
            loadingSteam = false;
        }
        if (activeTab === "roulette") renderRoulettePane();
    }

    async function runStoreAction(action) {
        try {
            const msg = await invoke("game_stores_action", { action });
            toast(msg, "ok");
            return true;
        } catch (err) {
            toast(String(err), "crit", 4500);
            return false;
        }
    }

    async function runSteamAction(action) {
        try {
            const msg = await invoke("steam_profile_action", { action });
            toast(msg, "ok");
            return true;
        } catch (err) {
            toast(String(err), "crit", 4500);
            return false;
        }
    }

    async function installStore(storeId) {
        if (installingStores.has(storeId)) return;
        const meta = STORE_META[storeId] || { name: storeId };
        installingStores.add(storeId);
        renderStorePane(storeId);
        toast(`Installing ${meta.name} via WinGet…`, "info", 4500);
        const ok = await runStoreAction({ kind: "install_store", store_id: storeId });
        installingStores.delete(storeId);
        if (ok) {
            await loadStores(true);
        } else {
            renderStorePane(storeId);
        }
    }

    function launchUnifiedGame(g) {
        if (g.storeId === "steam") {
            if (g.installed) return void runSteamAction({ kind: "launch_game", app_id: Number(g.gameId) });
            return void runSteamAction({ kind: "install_game", app_id: Number(g.gameId) });
        }
        return void runStoreAction({
            kind: "launch_game",
            store_id: g.storeId,
            game_id: g.gameId,
            exe_path: g.exePath || null,
            launch_uri: g.launchUri || null
        });
    }

    function openUnifiedFolder(g) {
        if (!g.installPath) return;
        if (g.storeId === "steam") {
            return void runSteamAction({ kind: "open_install_folder", path: g.installPath });
        }
        return void runStoreAction({ kind: "open_install_folder", path: g.installPath });
    }

    async function addLibraryFolder(storeId) {
        try {
            const picked = await invoke("pick_folder", { initial: null });
            if (!picked) return;
            const ok = await runStoreAction({ kind: "add_library_folder", store_id: storeId, path: picked });
            if (ok) await loadStores(true);
        } catch (err) {
            toast(String(err), "crit", 4200);
        }
    }

    function buildFoldersBar(storeId, customDirs) {
        const bar = el("div", "gl-folders-bar");
        bar.append(el("span", "mod-card-sub", "📁 Library Folders:"));
        const dirs = Array.isArray(customDirs) ? customDirs : [];
        for (const dir of dirs) {
            const chip = el("span", "gl-folder-chip");
            chip.title = dir;
            chip.append(el("span", "mod-mono", dir));
            const del = el("button", "gl-folder-del", "✕");
            del.type = "button";
            del.title = `Remove ${dir}`;
            del.addEventListener("click", async () => {
                const ok = await runStoreAction({ kind: "remove_library_folder", store_id: storeId, path: dir });
                if (ok) await loadStores(true);
            });
            chip.append(del);
            bar.append(chip);
        }
        const addBtn = el("button", "console-clear-btn", "+ Add Library Folder…");
        addBtn.type = "button";
        addBtn.addEventListener("click", () => void addLibraryFolder(storeId));
        bar.append(addBtn);
        return bar;
    }

    function renderStorePane(storeId) {
        const pane = byId("gl-pane-store");
        if (!pane) return;
        pane.replaceChildren();
        const meta = STORE_META[storeId] || { name: storeId, icon: "🎮", winget: "", note: "" };

        if (!storesSnap) {
            pane.append(el("p", "mod-status", `Scanning ${meta.name} installation…`));
            return;
        }
        const info = (storesSnap.stores || []).find((s) => s.id === storeId);
        if (!info || (!info.installed && !info.games.length)) {
            const card = el("div", "mod-card gl-install-card");
            const head = el("div", "mod-card-head");
            head.append(el("strong", "", `${meta.icon} ${meta.name} Not Installed`), pill("Not Detected", "neutral"));
            const desc = el("div", "mod-card-sub", `${meta.name} was not detected on this PC. Install it directly via WinGet (${info?.wingetId || meta.winget}) or add an existing game folder below.`);
            const btn = el("button", "console-clear-btn btn-accent-action", installingStores.has(storeId) ? `⏳ Installing ${meta.name}…` : `⬇️ Install ${meta.name}`);
            btn.type = "button";
            btn.disabled = installingStores.has(storeId);
            btn.addEventListener("click", () => void installStore(storeId));
            card.append(head, desc, btn, buildFoldersBar(storeId, info?.customDirs));
            pane.append(card);
            return;
        }

        const kpi = el("div", "mod-kpi-strip");
        kpi.append(
            kpiChip("Installed Games", info.games.length, info.games.length ? "ok" : ""),
            kpiChip("Disk Size", fmtBytes(info.totalInstalledBytes)),
            kpiChip("Launcher", info.installed ? "Detected" : "Not Found", info.installed ? "ok" : "warn")
        );
        pane.append(el("p", "mod-status", meta.note), kpi, buildFoldersBar(storeId, info.customDirs));

        const card = el("div", "mod-card gl-table-card");
        const bar = el("div", "mod-toolbar");
        bar.style.marginBottom = "8px";
        const searchInp = el("input", "tab-search-input flex-fill");
        searchInp.placeholder = `Filter ${meta.name} games…`;
        searchInp.value = storeSearch;
        const sortSel = el("select", "tab-sort-select");
        for (const [val, label] of [["name", "Sort: Name (A–Z)"], ["size", "Sort: Disk Size"]]) {
            const opt = document.createElement("option");
            opt.value = val;
            opt.textContent = label;
            if (val === storeSort) opt.selected = true;
            sortSel.append(opt);
        }
        bar.append(searchInp, sortSel);

        const wrap = el("div", "mod-table-wrap");
        const table = el("table", "mod-table");
        const thead = document.createElement("thead");
        const hr = document.createElement("tr");
        for (const h of ["Game", "Status", "Disk Size", "Version", "Actions"]) hr.append(el("th", "", h));
        thead.append(hr);
        const tbody = document.createElement("tbody");
        table.append(thead, tbody);
        wrap.append(table);

        const renderRows = () => {
            const q = storeSearch.trim().toLowerCase();
            const list = info.games.filter((g) => !q || g.name.toLowerCase().includes(q) || g.gameId.toLowerCase().includes(q));
            list.sort((a, b) => storeSort === "size"
                ? b.sizeOnDisk - a.sizeOnDisk || a.name.localeCompare(b.name)
                : a.name.localeCompare(b.name));
            tbody.replaceChildren();
            if (!list.length) {
                const tr = document.createElement("tr");
                const td = el("td", "mod-card-sub", info.games.length ? "No games match your filter." : `No installed ${meta.name} games detected.`);
                td.colSpan = 5;
                tr.append(td);
                tbody.append(tr);
                return;
            }
            for (const g of list) {
                const tr = document.createElement("tr");
                const nameTd = document.createElement("td");
                const wrapCell = el("div", "sp-game-title-wrap");
                wrapCell.append(el("span", "sp-game-title", g.name));
                if (g.installPath) wrapCell.append(el("span", "mod-card-sub mod-mono", g.installPath));
                nameTd.append(wrapCell);

                const statusTd = document.createElement("td");
                statusTd.append(pill(g.libraryDrive ? `Installed (${g.libraryDrive})` : "Installed", "ok"));
                if (g.exePath) statusTd.append(document.createTextNode(" "), pill("DRM-Free", "info"));

                const acts = el("div", "panel-actions");
                if (g.exePath || g.launchUri) {
                    const playBtn = el("button", "console-clear-btn btn-accent-action", "▶ Play");
                    playBtn.type = "button";
                    playBtn.addEventListener("click", () => launchUnifiedGame(g));
                    acts.append(playBtn);
                }
                if (g.installPath) {
                    const fldBtn = el("button", "console-clear-btn", "📂");
                    fldBtn.type = "button";
                    fldBtn.title = g.installPath;
                    fldBtn.addEventListener("click", () => openUnifiedFolder(g));
                    acts.append(fldBtn);
                }
                const actTd = document.createElement("td");
                actTd.append(acts);

                tr.append(nameTd, statusTd, el("td", "", fmtBytes(g.sizeOnDisk)), el("td", "mod-mono", g.version || "—"), actTd);
                tbody.append(tr);
            }
        };

        searchInp.addEventListener("input", () => { storeSearch = searchInp.value; renderRows(); });
        sortSel.addEventListener("change", () => { storeSort = sortSel.value; renderRows(); });
        renderRows();

        card.append(bar, wrap);
        pane.append(card);
    }

    function buildUnifiedGames() {
        const list = [];
        for (const g of (steamSnap?.games || [])) {
            list.push({
                storeId: "steam",
                storeName: "Steam",
                gameId: String(g.appId),
                name: g.name,
                installed: Boolean(g.installed),
                sizeOnDisk: g.sizeOnDisk || 0,
                playtimeMinutes: g.playtimeMinutes || 0,
                installPath: g.installPath || null,
                libraryDrive: g.libraryDrive || null,
                headerImage: g.headerImage || null,
                exePath: null,
                launchUri: null
            });
        }
        for (const store of (storesSnap?.stores || [])) {
            for (const g of (store.games || [])) {
                list.push({
                    storeId: g.storeId,
                    storeName: g.storeName,
                    gameId: g.gameId,
                    name: g.name,
                    installed: true,
                    sizeOnDisk: g.sizeOnDisk || 0,
                    playtimeMinutes: null,
                    installPath: g.installPath || null,
                    libraryDrive: g.libraryDrive || null,
                    headerImage: null,
                    exePath: g.exePath || null,
                    launchUri: g.launchUri || null
                });
            }
        }
        return list;
    }

    function getRoulettePool(allGames) {
        return allGames.filter((g) => {
            if (rouletteStoreFilter !== "all" && g.storeId !== rouletteStoreFilter) return false;
            if (roulettePoolFilter === "installed" && !g.installed) return false;
            if (roulettePoolFilter === "not_installed" && g.installed) return false;
            if (roulettePoolFilter === "unplayed" && g.playtimeMinutes !== 0) return false;
            return true;
        });
    }

    function renderRoulettePick(stage, game, pool, spinning = false) {
        stage.classList.toggle("is-spinning", spinning);
        if (!game) {
            const empty = el("div", "sp-roulette-empty");
            const spinBtn = el("button", "console-clear-btn btn-accent-action", "🎰 Spin Game Roulette");
            spinBtn.type = "button";
            spinBtn.disabled = !pool.length;
            spinBtn.addEventListener("click", () => spinRoulette(stage, pool));
            empty.append(
                el("span", "", pool.length
                    ? "Click Spin Game Roulette to randomly pick a game across your libraries!"
                    : "No games match the selected store/status filter."),
                spinBtn
            );
            stage.replaceChildren(empty);
            return;
        }
        const wrap = el("div", "sp-roulette-result");
        const info = el("div", "sp-roulette-info");
        if (game.headerImage) {
            const img = document.createElement("img");
            img.src = game.headerImage;
            img.alt = game.name;
            img.className = "gl-roulette-thumb";
            img.referrerPolicy = "no-referrer";
            img.loading = "lazy";
            img.onerror = () => { img.style.display = "none"; };
            info.append(img);
        }
        const text = el("div", "sp-roulette-text");
        const badges = el("div", "panel-actions");
        badges.append(
            pill(game.storeName, "info"),
            pill(game.installed ? `Installed (${game.libraryDrive || "Local"} · ${fmtBytes(game.sizeOnDisk)})` : "Not Installed", game.installed ? "ok" : "neutral")
        );
        if (game.playtimeMinutes != null) badges.append(pill(`Playtime: ${fmtHours(game.playtimeMinutes)}`, "neutral"));
        text.append(el("div", "sp-roulette-title", game.name), badges);
        info.append(text);

        const acts = el("div", "panel-actions");
        if (!spinning) {
            const actionBtn = el("button", "console-clear-btn btn-accent-action", game.installed ? "▶ Play Now" : "⬇️ Install via Steam");
            actionBtn.type = "button";
            actionBtn.addEventListener("click", () => launchUnifiedGame(game));
            acts.append(actionBtn);
            if (game.installPath) {
                const fldBtn = el("button", "console-clear-btn", "📂 Folder");
                fldBtn.type = "button";
                fldBtn.addEventListener("click", () => openUnifiedFolder(game));
                acts.append(fldBtn);
            }
        }
        const againBtn = el("button", "console-clear-btn", spinning ? "Rolling…" : "🎰 Spin Again");
        againBtn.type = "button";
        againBtn.disabled = spinning;
        againBtn.addEventListener("click", () => spinRoulette(stage, pool));
        acts.append(againBtn);

        wrap.append(info, acts);
        stage.replaceChildren(wrap);
    }

    function spinRoulette(stage, pool) {
        if (!pool.length) return toast("No games match the selected Roulette filters.", "warn");
        if (spinTimer) { clearTimeout(spinTimer); spinTimer = 0; }
        let step = 0;
        const total = 10;
        const tick = () => {
            const pick = pool[Math.floor(Math.random() * pool.length)];
            step++;
            if (step < total) {
                renderRoulettePick(stage, pick, pool, true);
                spinTimer = setTimeout(tick, 45 + step * 14);
            } else {
                renderRoulettePick(stage, pick, pool, false);
                toast(`Picked: ${pick.name} (${pick.storeName})`, "ok");
            }
        };
        tick();
    }

    function renderRoulettePane() {
        const pane = byId("gl-pane-roulette");
        if (!pane) return;
        pane.replaceChildren();

        const allGames = buildUnifiedGames();
        const pool = getRoulettePool(allGames);
        const byStore = (id) => allGames.filter((g) => g.storeId === id).length;

        const rCard = el("div", "mod-card gl-roulette-card");
        const head = el("div", "mod-card-head");
        head.append(el("strong", "", "🎰 Cross-Store Game Roulette"), el("span", "mod-card-sub", "Installed across all stores + Steam owned/uninstalled"));
        rCard.append(head);

        const storeRow = el("div", "gl-filter-row");
        for (const [id, label] of [
            ["all", `All Stores (${allGames.length})`],
            ["steam", `Steam (${byStore("steam")})`],
            ["epic", `Epic (${byStore("epic")})`],
            ["gog", `GOG (${byStore("gog")})`],
            ["ea", `EA (${byStore("ea")})`],
            ["ubisoft", `Ubisoft (${byStore("ubisoft")})`]
        ]) {
            const b = el("button", "mod-filter-pill" + (rouletteStoreFilter === id ? " active" : ""), label);
            b.type = "button";
            b.addEventListener("click", () => { rouletteStoreFilter = id; renderRoulettePane(); });
            storeRow.append(b);
        }

        const poolRow = el("div", "gl-filter-row");
        const scoped = allGames.filter((g) => rouletteStoreFilter === "all" || g.storeId === rouletteStoreFilter);
        for (const [id, label] of [
            ["all", `All (${scoped.length})`],
            ["installed", `Installed (${scoped.filter((g) => g.installed).length})`],
            ["not_installed", `Not Installed (${scoped.filter((g) => !g.installed).length})`],
            ["unplayed", `Unplayed 0h (${scoped.filter((g) => g.playtimeMinutes === 0).length})`]
        ]) {
            const b = el("button", "mod-filter-pill" + (roulettePoolFilter === id ? " active" : ""), label);
            b.type = "button";
            b.addEventListener("click", () => { roulettePoolFilter = id; renderRoulettePane(); });
            poolRow.append(b);
        }

        const stage = el("div", "sp-roulette-stage");
        renderRoulettePick(stage, null, pool, false);
        rCard.append(storeRow, poolRow, stage);
        pane.append(rCard);

        const poolCard = el("div", "mod-card gl-roulette-pool-card");
        const pHead = el("div", "mod-card-head");
        pHead.append(el("strong", "", `Eligible Pool (${pool.length} game${pool.length === 1 ? "" : "s"})`));
        const wrap = el("div", "mod-table-wrap");
        const table = el("table", "mod-table");
        const thead = document.createElement("thead");
        const hr = document.createElement("tr");
        for (const h of ["Game", "Store", "Status", "Size", "Playtime", "Action"]) hr.append(el("th", "", h));
        thead.append(hr);
        const tbody = document.createElement("tbody");
        for (const g of pool.slice(0, 300)) {
            const tr = document.createElement("tr");
            const gameTd = document.createElement("td");
            const cell = el("div", "gl-store-cell");
            if (g.headerImage) {
                const img = document.createElement("img");
                img.src = g.headerImage;
                img.alt = "";
                img.className = "gl-game-thumb";
                img.referrerPolicy = "no-referrer";
                img.loading = "lazy";
                img.onerror = () => { img.style.display = "none"; };
                cell.append(img);
            }
            cell.append(el("span", "sp-game-title", g.name));
            gameTd.append(cell);

            const statusTd = document.createElement("td");
            statusTd.append(pill(g.installed ? "Installed" : "Not Installed", g.installed ? "ok" : "neutral"));
            const acts = el("div", "panel-actions");
            if (g.installed && (g.storeId === "steam" || g.exePath || g.launchUri)) {
                const pb = el("button", "console-clear-btn btn-accent-action", "▶ Play");
                pb.type = "button";
                pb.addEventListener("click", () => launchUnifiedGame(g));
                acts.append(pb);
            } else if (!g.installed && g.storeId === "steam") {
                const ib = el("button", "console-clear-btn btn-accent-action", "⬇️ Install");
                ib.type = "button";
                ib.addEventListener("click", () => launchUnifiedGame(g));
                acts.append(ib);
            }
            const actTd = document.createElement("td");
            actTd.append(acts);
            tr.append(
                gameTd,
                el("td", "", g.storeName),
                statusTd,
                el("td", "", g.installed ? fmtBytes(g.sizeOnDisk) : "—"),
                el("td", "", g.playtimeMinutes != null ? fmtHours(g.playtimeMinutes) : "—"),
                actTd
            );
            tbody.append(tr);
        }
        table.append(thead, tbody);
        wrap.append(table);
        poolCard.append(pHead, wrap);
        pane.append(poolCard);
    }

    function setTab(tab) {
        activeTab = tab;
        for (const btn of document.querySelectorAll("#gl-provider-tabs [data-gl-tab]")) {
            const on = btn.dataset.glTab === tab;
            btn.classList.toggle("active", on);
            btn.setAttribute("aria-selected", on ? "true" : "false");
        }
        const isSteam = tab === "steam";
        const isRoulette = tab === "roulette";
        const pSteam = byId("gl-pane-steam");
        const pStore = byId("gl-pane-store");
        const pRoulette = byId("gl-pane-roulette");
        const tSteam = byId("gl-steam-toolbar");
        const tStore = byId("gl-store-toolbar");
        if (pSteam) pSteam.hidden = !isSteam;
        if (pStore) pStore.hidden = isSteam || isRoulette;
        if (pRoulette) pRoulette.hidden = !isRoulette;
        if (tSteam) tSteam.hidden = !isSteam;
        if (tStore) tStore.hidden = isSteam;

        if (!isSteam) {
            if (!storesSnap) void loadStores();
            else if (isRoulette) renderRoulettePane();
            else renderStorePane(tab);
        }
        if (isRoulette && !steamSnap) {
            void loadSteamForRoulette();
        }
        syncOpenLauncherButton();
    }

    for (const btn of document.querySelectorAll("#gl-provider-tabs [data-gl-tab]")) {
        btn.addEventListener("click", () => setTab(btn.dataset.glTab || "steam"));
    }
    byId("gl-open-steam")?.addEventListener("click", () => {
        void runStoreAction({ kind: "open_store_client", store_id: "steam" });
    });
    byId("gl-open-store-client")?.addEventListener("click", () => {
        if (STORE_META[activeTab]) {
            void runStoreAction({ kind: "open_store_client", store_id: activeTab });
        }
    });
    byId("gl-stores-refresh")?.addEventListener("click", () => {
        void loadStores(true, true);
        if (activeTab === "roulette") void loadSteamForRoulette(true);
    });

    window.addEventListener("focus", () => {
        if (byId("viewSteamProfilePanel")?.hidden || activeTab === "steam") return;
        if (Date.now() - lastScanAt >= 8000) {
            void loadStores(true);
        }
    });

    return {
        show() {
            void loadStores();
        },
        leave() {
            if (spinTimer) { clearTimeout(spinTimer); spinTimer = 0; }
        },
        refresh() {
            void loadStores(true);
        }
    };
}
