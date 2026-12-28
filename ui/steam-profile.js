"use strict";

function createSteamProfile(invoke) {
    const byId = (id) => document.getElementById(id);
    const toast = (msg, tone = "info", ms = 2600) => window.showToast?.(msg, tone, ms);
    const show = (id, text) => { const n = byId(id); if (n) n.textContent = text; };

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
    function isLikelyApiKey(s) {
        return /^[a-f0-9]{32}$/i.test((s || "").trim());
    }

    let snapshot = null;
    let activeFilter = "all";
    let roulettePool = "all";
    let showLimit = 250;
    let spinTimer = null;
    let loadingInFlight = false;

    async function runSteamAction(action, reloadAfter = false) {
        try {
            const msg = await invoke("steam_profile_action", { action });
            show("sp-status", msg);
            toast(msg, "ok");
            if (reloadAfter) await loadSnapshot();
            return msg;
        } catch (err) {
            const msg = String(err);
            show("sp-status", msg);
            toast(msg, "crit", 4200);
            return null;
        }
    }

    function renderAccountsStrip() {
        const strip = byId("sp-accounts-strip");
        if (!strip || !snapshot) return;
        strip.replaceChildren();
        const currentId = snapshot.profile?.steamId || "";

        if (snapshot.localAccounts?.length) {
            strip.append(el("span", "mod-card-sub", "Local Steam Accounts:"));
            for (const acc of snapshot.localAccounts) {
                const btn = el(
                    "button",
                    "mod-filter-pill" + (acc.steamId === currentId ? " active" : ""),
                    `👤 ${acc.personaName || acc.accountName}`
                );
                btn.type = "button";
                btn.title = `${acc.accountName} (${acc.steamId})`;
                btn.addEventListener("click", () => {
                    const inp = byId("sp-search-input");
                    if (inp) inp.value = acc.steamId;
                    void loadSnapshot(acc.steamId);
                });
                strip.append(btn);
            }
        }
        if (snapshot.bookmarks?.length) {
            strip.append(el("span", "mod-card-sub", "Saved:"));
            for (const bm of snapshot.bookmarks) {
                const btn = el(
                    "button",
                    "mod-filter-pill" + (bm.steamId === currentId ? " active" : ""),
                    `★ ${bm.label || bm.steamId}`
                );
                btn.type = "button";
                btn.title = bm.steamId;
                btn.addEventListener("click", () => {
                    const inp = byId("sp-search-input");
                    if (inp) inp.value = bm.steamId;
                    void loadSnapshot(bm.steamId);
                });
                strip.append(btn);
            }
        }
    }

    function renderProfileCard() {
        const card = byId("sp-profile-card");
        if (!card || !snapshot) return;
        const p = snapshot.profile;
        if (!p) {
            card.hidden = true;
            card.replaceChildren();
            return;
        }
        card.hidden = false;
        const hero = el("div", "sp-profile-hero");
        const left = el("div", "sp-profile-left");

        const makeFallback = () => {
            const initials = (p.personaName || "ST").trim().slice(0, 2).toUpperCase();
            return el("div", "sp-avatar-fallback", initials);
        };
        if (p.avatarUrl) {
            const img = document.createElement("img");
            img.src = p.avatarUrl;
            img.alt = `${p.personaName} avatar`;
            img.className = "sp-avatar";
            img.referrerPolicy = "no-referrer";
            img.loading = "lazy";
            img.onerror = () => {
                if (img.parentNode) img.replaceWith(makeFallback());
            };
            left.append(img);
        } else {
            left.append(makeFallback());
        }

        const meta = el("div", "sp-profile-meta");
        const nameRow = el("div", "sp-profile-name-row");
        nameRow.append(el("strong", "sp-profile-name", p.personaName));
        if (p.steamLevel != null) nameRow.append(pill(`LVL ${p.steamLevel}`, "info"));
        nameRow.append(pill(p.onlineState, p.currentGame ? "ok" : p.onlineState === "Offline" ? "neutral" : "info"));
        nameRow.append(pill(p.visibility, p.visibility === "Public" ? "ok" : "warn"));
        if (p.vacBanned) nameRow.append(pill("VAC Ban", "crit"));
        if (p.isLocalAccount) nameRow.append(pill("Local PC Account", "ok"));

        const subParts = [`SteamID64: ${p.steamId}`];
        if (p.memberSince) subParts.push(p.memberSince);
        subParts.push(snapshot.dataSource);
        meta.append(nameRow, el("div", "mod-card-sub", subParts.join(" · ")));
        left.append(meta);

        const acts = el("div", "panel-actions");
        const isBookmarked = (snapshot.bookmarks || []).some((b) => b.steamId === p.steamId);
        const bmBtn = el("button", "console-clear-btn", isBookmarked ? "★ Saved" : "☆ Bookmark");
        bmBtn.type = "button";
        bmBtn.addEventListener("click", () => {
            void runSteamAction({ kind: "toggle_bookmark", steam_id: p.steamId, label: p.personaName }, true);
        });
        const openBtn = el("button", "console-clear-btn", "🌐 Steam Profile");
        openBtn.type = "button";
        openBtn.addEventListener("click", () => {
            void runSteamAction({ kind: "open_profile_url", url: p.profileUrl });
        });
        acts.append(bmBtn, openBtn);

        hero.append(left, acts);
        card.replaceChildren(hero);
    }

    function renderKpis() {
        const kpi = byId("sp-kpi");
        if (!kpi || !snapshot) return;
        const m = snapshot.metrics;
        const chips = [
            kpiChip("Owned Games", m.totalOwned),
            kpiChip("Installed", m.installedCount, m.installedCount ? "ok" : ""),
            kpiChip("Not Installed", m.notInstalledCount),
            kpiChip("Installed Size", fmtBytes(m.totalInstalledBytes)),
            kpiChip("Total Playtime", `${m.totalPlaytimeHours} h`, "ok"),
            kpiChip("Last 2 Weeks", `${m.recent2weeksHours} h`, m.recent2weeksHours > 0 ? "ok" : ""),
            kpiChip("Unplayed Backlog", `${m.unplayedCount} (${m.unplayedPct}%)`, m.unplayedPct >= 50 ? "warn" : "")
        ];
        if (m.staleInstalledCount > 0) {
            chips.push(kpiChip("Stale (>6mo)", `${m.staleInstalledCount} (${fmtBytes(m.staleInstalledBytes)})`, "warn"));
        }
        if (m.mostPlayedName) {
            chips.push(kpiChip("Top Game", `${m.mostPlayedName} (${m.mostPlayedHours} h)`));
        }
        kpi.replaceChildren(...chips);

        const poolCounts = {
            all: (snapshot.games || []).length,
            installed: m.installedCount,
            not_installed: m.notInstalledCount,
            unplayed: m.unplayedCount
        };
        const poolLabels = {
            all: `All Owned (${poolCounts.all})`,
            installed: `Installed (${poolCounts.installed})`,
            not_installed: `Not Installed (${poolCounts.not_installed})`,
            unplayed: `Unplayed 0h (${poolCounts.unplayed})`
        };
        for (const btn of document.querySelectorAll("[data-sp-roulette-pool]")) {
            const k = btn.dataset.spRoulettePool;
            if (poolLabels[k]) btn.textContent = poolLabels[k];
        }
    }

    function getRouletteCandidates() {
        const games = snapshot?.games || [];
        return games.filter((g) => {
            if (roulettePool === "installed") return g.installed;
            if (roulettePool === "not_installed") return !g.installed;
            if (roulettePool === "unplayed") return g.playtimeMinutes === 0;
            return true;
        });
    }

    function renderRoulettePick(game, spinning = false) {
        const stage = byId("sp-roulette-stage");
        if (!stage) return;
        stage.classList.toggle("is-spinning", spinning);
        if (!game) {
            stage.replaceChildren(
                (() => {
                    const empty = el("div", "sp-roulette-empty");
                    empty.append(
                        el("span", "", "No games match the selected Roulette pool. Switch pool or refresh your library."),
                        (() => {
                            const b = el("button", "console-clear-btn btn-accent-action", "🎲 Spin Game Roulette");
                            b.type = "button";
                            b.addEventListener("click", spinRoulette);
                            return b;
                        })()
                    );
                    return empty;
                })()
            );
            return;
        }

        const wrap = el("div", "sp-roulette-result");
        const info = el("div", "sp-roulette-info");
        const img = document.createElement("img");
        img.src = game.headerImage;
        img.alt = game.name;
        img.className = "sp-roulette-thumb";
        img.referrerPolicy = "no-referrer";
        img.loading = "lazy";
        img.onerror = () => { img.style.display = "none"; };

        const text = el("div", "sp-roulette-text");
        text.append(
            el("div", "sp-roulette-title", game.name),
            (() => {
                const row = el("div", "panel-actions");
                row.append(
                    pill(game.installed ? `Installed (${game.libraryDrive || "Local"} · ${fmtBytes(game.sizeOnDisk)})` : "Not Installed", game.installed ? "ok" : "neutral"),
                    pill(`Playtime: ${fmtHours(game.playtimeMinutes)}`, "info")
                );
                return row;
            })()
        );
        info.append(img, text);

        const acts = el("div", "panel-actions");
        if (!spinning) {
            if (game.installed) {
                const playBtn = el("button", "console-clear-btn btn-accent-action", "▶ Play Now");
                playBtn.type = "button";
                playBtn.addEventListener("click", () => void runSteamAction({ kind: "launch_game", app_id: game.appId }));
                acts.append(playBtn);
            } else {
                const instBtn = el("button", "console-clear-btn btn-accent-action", "⬇️ Install via Steam");
                instBtn.type = "button";
                instBtn.addEventListener("click", () => void runSteamAction({ kind: "install_game", app_id: game.appId }));
                acts.append(instBtn);
            }
            const storeBtn = el("button", "console-clear-btn", "🛒 Store");
            storeBtn.type = "button";
            storeBtn.addEventListener("click", () => void runSteamAction({ kind: "open_store_page", app_id: game.appId }));
            acts.append(storeBtn);
        }
        const againBtn = el("button", "console-clear-btn", spinning ? "Rolling…" : "🎲 Spin Again");
        againBtn.type = "button";
        againBtn.disabled = spinning;
        againBtn.addEventListener("click", spinRoulette);
        acts.append(againBtn);

        wrap.append(info, acts);
        stage.replaceChildren(wrap);
    }

    function spinRoulette() {
        const pool = getRouletteCandidates();
        if (!pool.length) {
            renderRoulettePick(null, false);
            toast("No Steam games in the selected Roulette pool.", "warn");
            return;
        }
        if (spinTimer) {
            clearTimeout(spinTimer);
            spinTimer = null;
        }
        let step = 0;
        const totalSteps = 10;
        const tick = () => {
            const pick = pool[Math.floor(Math.random() * pool.length)];
            step++;
            if (step < totalSteps) {
                renderRoulettePick(pick, true);
                spinTimer = setTimeout(tick, 45 + step * 14);
            } else {
                renderRoulettePick(pick, false);
                show("sp-status", `Game Roulette picked: ${pick.name} (${pick.installed ? "Installed" : "Not Installed"}).`);
            }
        };
        tick();
    }

    function renderLibraryTable() {
        const tbody = byId("sp-lib-rows");
        if (!tbody || !snapshot) return;
        const q = (byId("sp-lib-search")?.value || "").trim().toLowerCase();
        const sortBy = byId("sp-lib-sort")?.value || "playtime";

        const filtered = (snapshot.games || []).filter((g) => {
            if (activeFilter === "installed" && !g.installed) return false;
            if (activeFilter === "not_installed" && g.installed) return false;
            if (activeFilter === "unplayed" && g.playtimeMinutes > 0) return false;
            if (activeFilter === "recent" && g.playtime2weeksMinutes === 0) return false;
            if (activeFilter === "updates" && !g.needsUpdate) return false;
            return !q || g.name.toLowerCase().includes(q) || String(g.appId).includes(q);
        });

        filtered.sort((a, b) => {
            if (sortBy === "recent") return b.playtime2weeksMinutes - a.playtime2weeksMinutes || b.playtimeMinutes - a.playtimeMinutes;
            if (sortBy === "size") return b.sizeOnDisk - a.sizeOnDisk || a.name.localeCompare(b.name);
            if (sortBy === "installed") return Number(b.installed) - Number(a.installed) || b.playtimeMinutes - a.playtimeMinutes;
            if (sortBy === "name") return a.name.localeCompare(b.name);
            return b.playtimeMinutes - a.playtimeMinutes || Number(b.installed) - Number(a.installed) || a.name.localeCompare(b.name);
        });

        tbody.replaceChildren();
        if (!filtered.length) {
            const tr = document.createElement("tr");
            const td = el("td", "mod-card-sub", "No Steam games match the current filter.");
            td.colSpan = 5;
            tr.append(td);
            tbody.append(tr);
        } else {
            for (const g of filtered.slice(0, showLimit)) {
                const tr = document.createElement("tr");

                const gameTd = document.createElement("td");
                const cell = el("div", "sp-game-cell");
                const img = document.createElement("img");
                img.src = g.headerImage;
                img.alt = "";
                img.className = "sp-game-thumb";
                img.referrerPolicy = "no-referrer";
                img.loading = "lazy";
                img.onerror = () => { img.style.display = "none"; };
                const titleWrap = el("div", "sp-game-title-wrap");
                titleWrap.append(
                    el("span", "sp-game-title", g.name),
                    el("span", "mod-card-sub mod-mono", `AppID ${g.appId}`)
                );
                cell.append(img, titleWrap);
                gameTd.append(cell);

                const statusTd = document.createElement("td");
                if (g.installed) {
                    statusTd.append(pill(g.libraryDrive ? `Installed (${g.libraryDrive})` : "Installed", "ok"));
                    if (g.needsUpdate) statusTd.append(document.createTextNode(" "), pill("Update Queued", "warn"));
                } else {
                    statusTd.append(pill("Not Installed", "neutral"));
                }

                const playTd = document.createElement("td");
                playTd.textContent = g.playtime2weeksMinutes > 0
                    ? `${fmtHours(g.playtimeMinutes)} (${fmtHours(g.playtime2weeksMinutes)} / 2w)`
                    : fmtHours(g.playtimeMinutes);

                const acts = el("div", "panel-actions");
                if (g.installed) {
                    const playBtn = el("button", "console-clear-btn btn-accent-action", "▶ Play");
                    playBtn.type = "button";
                    playBtn.title = `Launch ${g.name} via Steam`;
                    playBtn.addEventListener("click", () => void runSteamAction({ kind: "launch_game", app_id: g.appId }));
                    acts.append(playBtn);

                    const verBtn = el("button", "console-clear-btn", "✓ Verify");
                    verBtn.type = "button";
                    verBtn.title = "Verify integrity of game files in Steam";
                    verBtn.addEventListener("click", () => void runSteamAction({ kind: "verify_game", app_id: g.appId }));
                    acts.append(verBtn);

                    if (g.installPath) {
                        const fldBtn = el("button", "console-clear-btn", "📂");
                        fldBtn.type = "button";
                        fldBtn.title = g.installPath;
                        fldBtn.setAttribute("aria-label", `Open folder for ${g.name}`);
                        fldBtn.addEventListener("click", () => void runSteamAction({ kind: "open_install_folder", path: g.installPath }));
                        acts.append(fldBtn);
                    }

                    const unBtn = el("button", "console-clear-btn btn-danger", "🗑");
                    unBtn.type = "button";
                    unBtn.title = `Uninstall ${g.name} via Steam`;
                    unBtn.setAttribute("aria-label", `Uninstall ${g.name}`);
                    unBtn.addEventListener("click", () => void runSteamAction({ kind: "uninstall_game", app_id: g.appId }));
                    acts.append(unBtn);
                } else {
                    const instBtn = el("button", "console-clear-btn btn-accent-action", "⬇️ Install");
                    instBtn.type = "button";
                    instBtn.title = `Open Steam to install ${g.name}`;
                    instBtn.addEventListener("click", () => void runSteamAction({ kind: "install_game", app_id: g.appId }));
                    acts.append(instBtn);
                }

                const storeBtn = el("button", "console-clear-btn", "🛒");
                storeBtn.type = "button";
                storeBtn.title = `Open ${g.name} on Steam Store`;
                storeBtn.setAttribute("aria-label", `Open store page for ${g.name}`);
                storeBtn.addEventListener("click", () => void runSteamAction({ kind: "open_store_page", app_id: g.appId }));
                acts.append(storeBtn);

                const actTd = document.createElement("td");
                actTd.append(acts);

                tr.append(
                    gameTd,
                    statusTd,
                    el("td", "", g.installed ? fmtBytes(g.sizeOnDisk) : "—"),
                    playTd,
                    actTd
                );
                tbody.append(tr);
            }
        }

        const moreWrap = byId("sp-show-more-wrap");
        if (moreWrap) {
            moreWrap.replaceChildren();
            moreWrap.hidden = filtered.length <= showLimit;
            if (!moreWrap.hidden) {
                const moreBtn = el("button", "console-clear-btn", `Show all ${filtered.length} games`);
                moreBtn.type = "button";
                moreBtn.addEventListener("click", () => {
                    showLimit = filtered.length;
                    renderLibraryTable();
                });
                moreWrap.append(moreBtn);
            }
        }
    }

    async function loadSnapshot(queryOverride = null) {
        if (loadingInFlight) return;
        loadingInFlight = true;
        show("sp-status", "Scanning local Steam manifests & fetching Steam profile…");
        try {
            const q = queryOverride !== null ? queryOverride : (byId("sp-search-input")?.value?.trim() || null);
            snapshot = await invoke("steam_profile_load", { query: q || null });

            const keyBadge = byId("sp-apikey-badge");
            if (keyBadge) {
                keyBadge.className = "diag-pill " + (snapshot.hasApiKey ? "diag-ok" : "diag-neutral");
                keyBadge.textContent = snapshot.hasApiKey ? "Encrypted Key Saved" : "Not Set";
            }
            const keyCard = byId("sp-apikey-card");
            if (keyCard) {
                keyCard.hidden = Boolean(snapshot.hasApiKey);
            }

            renderAccountsStrip();
            renderProfileCard();
            renderKpis();
            showLimit = 250;
            renderLibraryTable();

            const statusMsg = snapshot.warning
                ? `${snapshot.warning} · Showing ${snapshot.games.length} game(s).`
                : `Loaded ${snapshot.games.length} Steam game(s) (${snapshot.metrics.installedCount} installed) via ${snapshot.dataSource}.`;
            show("sp-status", statusMsg);
        } catch (err) {
            show("sp-status", String(err));
            toast(String(err), "crit");
        } finally {
            loadingInFlight = false;
        }
    }

    byId("sp-search-form")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        const inp = byId("sp-search-input");
        const q = inp?.value.trim() || "";
        if (!q) {
            toast("Enter a SteamID64, vanity name, or Steam profile URL.", "info");
            return;
        }
        if (isLikelyApiKey(q)) {
            if (inp) inp.value = "";
            const keyCard = byId("sp-apikey-card");
            if (keyCard) keyCard.hidden = false;
            byId("sp-apikey-input")?.focus();
            toast("That looks like a Steam Web API key — paste it in 🔑 API Key instead.", "warn", 4200);
            return;
        }
        void loadSnapshot(q);
    });
    byId("sp-refresh-btn")?.addEventListener("click", () => void loadSnapshot());
    byId("sp-apikey-toggle")?.addEventListener("click", () => {
        const card = byId("sp-apikey-card");
        if (card) card.hidden = !card.hidden;
    });
    byId("sp-apikey-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const key = byId("sp-apikey-input")?.value.trim() || "";
        if (!key) return;
        const searchInp = byId("sp-search-input");
        if (searchInp && isLikelyApiKey(searchInp.value)) searchInp.value = "";
        const ok = await runSteamAction({ kind: "save_api_key", api_key: key }, true);
        if (ok) {
            const inp = byId("sp-apikey-input");
            if (inp) inp.value = "";
            const card = byId("sp-apikey-card");
            if (card) card.hidden = true;
        }
    });
    byId("sp-apikey-get")?.addEventListener("click", () => void runSteamAction({ kind: "open_api_key_page" }));
    byId("sp-apikey-clear")?.addEventListener("click", () => void runSteamAction({ kind: "clear_api_key" }, true));
    byId("sp-roulette-spin")?.addEventListener("click", spinRoulette);
    for (const btn of document.querySelectorAll("[data-sp-roulette-pool]")) {
        btn.addEventListener("click", () => {
            roulettePool = btn.dataset.spRoulettePool || "all";
            for (const b of document.querySelectorAll("[data-sp-roulette-pool]")) {
                b.classList.toggle("active", b === btn);
            }
            const pool = getRouletteCandidates();
            if (!pool.length) renderRoulettePick(null, false);
        });
    }
    byId("sp-lib-search")?.addEventListener("input", renderLibraryTable);
    byId("sp-lib-sort")?.addEventListener("change", renderLibraryTable);
    for (const btn of document.querySelectorAll("[data-sp-filter]")) {
        btn.addEventListener("click", () => {
            activeFilter = btn.dataset.spFilter || "all";
            for (const b of document.querySelectorAll("[data-sp-filter]")) {
                b.classList.toggle("active", b === btn);
            }
            showLimit = 250;
            renderLibraryTable();
        });
    }

    return {
        show() {
            return loadSnapshot();
        },
        leave() {
            if (spinTimer) {
                clearTimeout(spinTimer);
                spinTimer = null;
            }
        }
    };
}
