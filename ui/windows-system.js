"use strict";

function createWindowsSystem(invoke, helpers = {}) {
    const toast = (msg, tone = "info") => window.showToast?.(msg, tone);
    const kpiChip = (label, val, tone = "") => {
        const chip = element("span", "mod-kpi-chip" + (tone ? ` tone-${tone}` : ""));
        chip.append(document.createTextNode(label + ": "), element("strong", "", String(val)));
        return chip;
    };
    const tierLabel = (tier) => tier === "safe" ? "🟢 Safe" : tier === "standard" ? "🟡 Standard" : "🟠 Advanced";

    let snapshot = null;
    let activeCat = "all";
    let activeTier = "all";
    let searchQuery = "";
    let pendingChanges = new Map(); // id -> boolean
    let busy = false;
    let wired = false;

    function setBusy(next) {
        busy = next;
        for (const id of ["ws-refresh", "ws-restart-explorer", "ws-undo-last", "ws-restore-all", "ws-lockout-apply", "ws-pending-apply"]) {
            const el = byId(id);
            if (el) el.disabled = next;
        }
    }

    function updatePendingBar() {
        const bar = byId("ws-pending-bar");
        const countEl = byId("ws-pending-count");
        if (!bar || !countEl) return;
        const n = pendingChanges.size;
        bar.hidden = n === 0;
        countEl.textContent = n === 1 ? "1 pending change" : `${n} pending changes`;
        const noteEl = byId("ws-pending-note");
        if (noteEl && snapshot) {
            const hasAdv = [...pendingChanges.keys()].some((id) => snapshot.tweaks.find((t) => t.id === id)?.tier === "advanced");
            noteEl.textContent = hasAdv
                ? "Includes Advanced settings — you will be asked to confirm before applying. Snapshots are captured automatically."
                : "Snapshots are captured automatically before applying so you can revert anytime.";
        }
    }

    function renderKpis() {
        const kpi = byId("ws-kpi");
        if (!kpi || !snapshot) return;
        const activeCount = snapshot.tweaks.filter((t) => t.applicable && t.enabled).length;
        const totalCount = snapshot.tweaks.filter((t) => t.applicable).length;
        const osStr = `${snapshot.osCaption}${snapshot.osDisplayVersion ? " " + snapshot.osDisplayVersion : ""} (Build ${snapshot.osBuild || "?"})`;
        kpi.replaceChildren(
            kpiChip("OS", osStr, snapshot.isWin11 ? "ok" : "neutral"),
            kpiChip("Privilege", snapshot.isAdmin ? "Administrator" : "Standard User", snapshot.isAdmin ? "ok" : "purple"),
            kpiChip("RDP", snapshot.rdpEnabled ? "Enabled" : "Disabled", snapshot.rdpEnabled ? "ok" : "crit"),
            kpiChip("Active Tweaks", `${activeCount} / ${totalCount}`, "info"),
            kpiChip("Backups", snapshot.backupCount, snapshot.backupCount > 0 ? "ok" : "neutral")
        );
        if (snapshot.helloPinConfigured != null) {
            kpi.append(kpiChip("Windows Hello PIN", snapshot.helloPinConfigured ? "Configured" : "Not Set", snapshot.helloPinConfigured ? "ok" : "crit"));
        }

        const undoBtn = byId("ws-undo-last");
        if (undoBtn) {
            undoBtn.disabled = busy || snapshot.lastBatchCount === 0;
            undoBtn.textContent = snapshot.lastBatchCount > 0 ? `↩ Undo Last (${snapshot.lastBatchCount})` : "↩ Undo Last";
        }
        const restoreBtn = byId("ws-restore-all");
        if (restoreBtn) {
            restoreBtn.disabled = busy || snapshot.backupCount === 0;
            restoreBtn.textContent = snapshot.backupCount > 0 ? `⟲ Restore All (${snapshot.backupCount})` : "⟲ Restore All Backups";
        }
    }

    function renderLockoutBar() {
        if (!snapshot) return;
        const summary = byId("ws-lockout-summary");
        const rdpWarn = byId("ws-rdp-warn");
        const sel = byId("ws-lockout-select");
        const applyBtn = byId("ws-lockout-apply");
        const p = snapshot.lockoutPolicy;
        if (summary) {
            if (!p.rawOk) {
                summary.textContent = "Could not query net accounts policy.";
            } else {
                const thresh = p.threshold === 0 ? "Never (Disabled)" : `${p.threshold} failed attempts`;
                const pwAge = p.maxPwAgeUnlimited ? "Unlimited" : `${p.maxPwAgeDays ?? "?"} days`;
                summary.textContent = `Threshold: ${thresh} · Duration: ${p.durationMin}m · Window: ${p.windowMin}m · Max PW Age: ${pwAge}`;
            }
        }
        if (rdpWarn) rdpWarn.hidden = !snapshot.rdpEnabled;
        if (sel) {
            const v = String(p.threshold);
            if ([...sel.options].some((o) => o.value === v)) sel.value = v;
            else sel.value = "10";
            sel.disabled = !snapshot.isAdmin || busy;
        }
        if (applyBtn) {
            applyBtn.disabled = !snapshot.isAdmin || busy;
            applyBtn.title = snapshot.isAdmin
                ? "Apply lockout threshold via net accounts (backed up automatically)"
                : "Restart CoreWatch as Administrator to change lockout policy";
        }
    }

    function renderPresets() {
        const host = byId("ws-presets");
        if (!host || !snapshot) return;
        host.replaceChildren(element("span", "ws-presets-label", "Presets:"));
        for (const preset of snapshot.presets) {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "console-clear-btn";
            btn.title = preset.description;
            btn.textContent = `${preset.icon} ${preset.name}`;
            btn.addEventListener("click", () => stagePreset(preset));
            host.append(btn);
        }
    }

    function stagePreset(preset) {
        if (!snapshot) return;
        let staged = 0;
        let skippedAdmin = 0;
        for (const [id, want] of Object.entries(preset.tweaks || {})) {
            const tweak = snapshot.tweaks.find((t) => t.id === id);
            if (!tweak || !tweak.applicable) continue;
            if (tweak.requiresAdmin && !snapshot.isAdmin) {
                if (tweak.enabled !== want) skippedAdmin++;
                continue;
            }
            if (tweak.enabled === want) pendingChanges.delete(id);
            else {
                pendingChanges.set(id, want);
                staged++;
            }
        }
        renderGrid();
        updatePendingBar();
        if (staged === 0 && skippedAdmin === 0) {
            toast(`${preset.name}: already matches live Windows state.`, "ok");
        } else {
            const note = skippedAdmin > 0 ? ` (${skippedAdmin} require Admin and were skipped)` : "";
            toast(`Staged ${staged} change(s) from ${preset.name}${note}. Review & click Apply.`, skippedAdmin > 0 ? "warn" : "info");
        }
    }

    function renderGrid() {
        const grid = byId("ws-grid");
        if (!grid || !snapshot) return;
        const q = searchQuery.trim().toLowerCase();
        const filtered = snapshot.tweaks.filter((t) => {
            if (activeCat !== "all" && t.category !== activeCat) return false;
            if (activeTier !== "all" && t.tier !== activeTier) return false;
            if (q && !(`${t.title} ${t.description} ${t.id} ${t.liveDetail}`.toLowerCase().includes(q))) return false;
            return true;
        });

        grid.replaceChildren();
        if (!filtered.length) {
            grid.append(element("div", "ws-empty", "No Windows System tweaks match the current filter."));
            return;
        }

        for (const t of filtered) {
            const hasPending = pendingChanges.has(t.id);
            const displayState = hasPending ? pendingChanges.get(t.id) : t.enabled;
            const locked = !t.applicable || (t.requiresAdmin && !snapshot.isAdmin);

            const card = element(
                "article",
                `ws-card ws-tier-${t.tier}` + (hasPending ? " is-staged" : "") + (!t.applicable ? " is-inapplicable" : "")
            );

            const top = element("div", "ws-card-top");
            const titleWrap = element("div", "ws-card-title-wrap");
            titleWrap.append(element("div", "ws-card-title", t.title));

            const badges = element("div", "ws-card-badges");
            badges.append(element("span", `ws-mini-pill tier-${t.tier}`, tierLabel(t.tier)));
            if (t.requiresAdmin) {
                const adminPill = element(
                    "span",
                    `ws-mini-pill ${snapshot.isAdmin ? "state-on" : "state-off"}`,
                    snapshot.isAdmin ? "Admin" : "Admin Required"
                );
                adminPill.title = snapshot.isAdmin
                    ? "Running as Administrator — setting unlocked"
                    : "Requires Administrator — restart CoreWatch as Administrator";
                badges.append(adminPill);
            }
            if (t.win11Only) badges.append(element("span", "ws-mini-pill", t.applicable ? "Win 11" : "Win 11 Only"));
            if (t.needsExplorerRestart) badges.append(element("span", "ws-mini-pill", "Explorer Restart"));
            if (t.needsReboot) badges.append(element("span", "ws-mini-pill", "Reboot"));
            if (hasPending) {
                badges.append(element("span", "ws-mini-pill state-staged", `Staged → ${displayState ? "ON" : "OFF"}`));
            } else {
                badges.append(element("span", `ws-mini-pill ${t.enabled ? "state-on" : "state-off"}`, t.enabled ? "Live: ON" : "Live: OFF"));
            }
            titleWrap.append(badges);

            const sw = element("label", "ws-switch");
            sw.title = !t.applicable
                ? "Not applicable to this Windows build"
                : locked
                    ? "Restart CoreWatch as Administrator to change this setting"
                    : `Toggle ${t.title}`;
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.checked = displayState;
            cb.disabled = locked;
            cb.setAttribute("aria-label", t.title);
            cb.addEventListener("change", () => {
                const want = cb.checked;
                if (want === t.enabled) pendingChanges.delete(t.id);
                else pendingChanges.set(t.id, want);
                renderGrid();
                updatePendingBar();
            });
            sw.append(cb, element("span", "ws-switch-track"));

            top.append(titleWrap, sw);
            card.append(top, element("div", "ws-card-desc", t.description));

            if (t.warning) {
                card.append(element("div", "ws-card-warn", `⚠ ${t.warning}`));
            } else if (t.id === "disable_account_lockout" && snapshot.rdpEnabled) {
                card.append(element("div", "ws-card-warn", "⚠ RDP is enabled on this PC. Keep lockout enabled if exposed to LAN/Internet."));
            }

            const foot = element("div", "ws-card-foot");
            foot.append(element("span", "ws-detail", t.liveDetail));
            if (t.hasBackup) {
                const revBtn = document.createElement("button");
                revBtn.type = "button";
                revBtn.className = "console-clear-btn ws-revert-btn";
                revBtn.textContent = "↩ Revert";
                revBtn.disabled = locked || busy;
                revBtn.title = "Restore this setting to its original pre-CoreWatch state";
                revBtn.addEventListener("click", () => void revertOne(t));
                foot.append(revBtn);
            }
            card.append(foot);
            grid.append(card);
        }
    }

    function applySnapshot(next, statusMsg = null, warnList = []) {
        snapshot = next;
        renderKpis();
        renderLockoutBar();
        renderPresets();
        renderGrid();
        updatePendingBar();
        if (statusMsg) {
            const suffix = warnList.length ? ` · Warnings: ${warnList.join(" | ")}` : "";
            show("ws-status", statusMsg + suffix);
        } else {
            const adminNote = snapshot.isAdmin
                ? "Running elevated — all HKCU, HKLM, service, and policy tweaks available."
                : "Running as Standard User — HKCU Safe tweaks work immediately; restart as Administrator for HKLM/policy/service tweaks.";
            show("ws-status", adminNote);
        }
    }

    async function load() {
        setBusy(true);
        try {
            const next = await invoke("windows_system_snapshot");
            applySnapshot(next);
        } catch (err) {
            show("ws-status", `Failed to inspect Windows System state: ${String(err)}`);
            toast(String(err), "crit");
        } finally {
            setBusy(false);
            renderKpis();
            renderLockoutBar();
            renderGrid();
        }
    }

    async function runAction(action, fallbackMsg = null) {
        setBusy(true);
        try {
            const res = await invoke("windows_system_action", { action });
            const warns = res.warnings || [];
            applySnapshot(res.snapshot, res.message || fallbackMsg, warns);
            if (warns.length) {
                for (const w of warns) window.cwLog?.(`Windows System: ${w}`, "warn");
                toast(`${res.message} (${warns.length} warning(s))`, "warn");
            } else {
                toast(res.message, "ok");
            }
            if (res.snapshot?.needsExplorerRestart) {
                toast("Tip: Click 'Restart Explorer' above so shell/menu changes take effect.", "info");
            } else if (res.snapshot?.needsReboot) {
                toast("Tip: Reboot Windows for HAGS/kernel changes to take full effect.", "info");
            }
            return true;
        } catch (err) {
            show("ws-status", String(err));
            toast(String(err), "crit");
            return false;
        } finally {
            setBusy(false);
            renderKpis();
            renderLockoutBar();
            renderGrid();
        }
    }

    async function revertOne(tweak) {
        const ok = await helpers.confirmAction?.(
            `Revert "${tweak.title}"?`,
            "Restore this Windows setting to the exact value captured before CoreWatch changed it.",
            "Revert"
        );
        if (ok === false) return;
        pendingChanges.delete(tweak.id);
        await runAction({ kind: "revert_one", id: tweak.id });
    }

    async function applyPending() {
        if (!snapshot || !pendingChanges.size) return;
        const advItems = [...pendingChanges.keys()]
            .map((id) => snapshot.tweaks.find((t) => t.id === id))
            .filter((t) => t && t.tier === "advanced");
        if (advItems.length) {
            const detail = advItems
                .map((t) => `• ${t.title}: ${t.warning || t.description}`)
                .join("\n");
            const ok = await helpers.confirmAction?.(
                `Apply ${advItems.length} Advanced Windows setting(s)?`,
                detail,
                "Apply Anyway"
            );
            if (!ok) return;
        }
        const changes = Object.fromEntries(pendingChanges.entries());
        const success = await runAction({ kind: "apply_batch", changes });
        if (success) {
            pendingChanges.clear();
            updatePendingBar();
            renderGrid();
        }
    }

    function exportPreset() {
        if (!snapshot) return;
        const tweaks = {};
        for (const t of snapshot.tweaks) {
            if (pendingChanges.has(t.id)) tweaks[t.id] = pendingChanges.get(t.id);
            else if (t.applicable) tweaks[t.id] = t.enabled;
        }
        const payload = {
            schema: "corewatch.windows-system.preset.v1",
            exportedAt: new Date().toISOString(),
            osBuild: snapshot.osBuild,
            tweaks,
        };
        const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = "corewatch-windows-system-preset.json";
        a.click();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
        toast("Exported Windows System preset JSON.", "ok");
    }

    async function importPresetFile(file) {
        if (!file || !snapshot) return;
        try {
            const parsed = JSON.parse(await file.text());
            const map = parsed?.tweaks && typeof parsed.tweaks === "object" ? parsed.tweaks : null;
            if (!map) throw new Error("Invalid preset JSON (missing 'tweaks' object).");
            let staged = 0;
            for (const [id, val] of Object.entries(map)) {
                if (typeof val !== "boolean") continue;
                const t = snapshot.tweaks.find((x) => x.id === id);
                if (!t || !t.applicable) continue;
                if (t.requiresAdmin && !snapshot.isAdmin) continue;
                if (t.enabled === val) pendingChanges.delete(id);
                else {
                    pendingChanges.set(id, val);
                    staged++;
                }
            }
            renderGrid();
            updatePendingBar();
            toast(`Imported preset: staged ${staged} change(s) for review.`, "info");
        } catch (err) {
            toast(`Import failed: ${String(err)}`, "crit");
        }
    }

    function wireOnce() {
        if (wired) return;
        wired = true;

        byId("ws-refresh")?.addEventListener("click", () => void load());
        byId("ws-restart-explorer")?.addEventListener("click", async () => {
            const ok = await helpers.confirmAction?.(
                "Restart Windows Explorer?",
                "The taskbar and open Explorer windows will briefly close and relaunch to apply shell changes.",
                "Restart Explorer"
            );
            if (ok) await runAction({ kind: "restart_explorer" });
        });
        byId("ws-undo-last")?.addEventListener("click", async () => {
            const ok = await helpers.confirmAction?.(
                "Undo last applied batch?",
                "Revert all tweaks from the most recent Apply action back to their pre-CoreWatch state.",
                "Undo Last"
            );
            if (ok) {
                pendingChanges.clear();
                await runAction({ kind: "undo_last_batch" });
            }
        });
        byId("ws-restore-all")?.addEventListener("click", async () => {
            const ok = await helpers.confirmAction?.(
                "Restore ALL saved backups?",
                "Revert every Windows System tweak that CoreWatch has backed up back to its original value.",
                "Restore All"
            );
            if (ok) {
                pendingChanges.clear();
                await runAction({ kind: "restore_all_backups" });
            }
        });
        byId("ws-lockout-apply")?.addEventListener("click", async () => {
            const sel = byId("ws-lockout-select");
            if (!sel) return;
            const threshold = Number(sel.value);
            if (threshold === 0) {
                const msg = snapshot?.rdpEnabled
                    ? "RDP is enabled on this PC! Setting lockout threshold to Never (0) removes brute-force protection."
                    : "Setting lockout threshold to Never (0) prevents local account lockouts after repeated failed passwords, which reduces brute-force resistance.";
                const ok = await helpers.confirmAction?.("Disable Account Lockout?", msg, "Disable Lockout");
                if (!ok) return;
            }
            await runAction({ kind: "set_lockout_policy", threshold, durationMin: 15, windowMin: 15 });
        });

        byId("ws-export-preset")?.addEventListener("click", () => exportPreset());
        const importInput = byId("ws-import-file");
        byId("ws-import-preset")?.addEventListener("click", () => importInput?.click());
        importInput?.addEventListener("change", () => {
            const file = importInput.files?.[0];
            importInput.value = "";
            if (file) void importPresetFile(file);
        });

        for (const pill of document.querySelectorAll("#ws-cats [data-ws-cat]")) {
            pill.addEventListener("click", () => {
                activeCat = pill.dataset.wsCat || "all";
                for (const p of document.querySelectorAll("#ws-cats [data-ws-cat]")) {
                    p.classList.toggle("active", p === pill);
                }
                renderGrid();
            });
        }
        byId("ws-tier-filter")?.addEventListener("change", (ev) => {
            activeTier = ev.target.value || "all";
            renderGrid();
        });
        byId("ws-search")?.addEventListener("input", (ev) => {
            searchQuery = ev.target.value || "";
            renderGrid();
        });
        byId("ws-pending-discard")?.addEventListener("click", () => {
            pendingChanges.clear();
            renderGrid();
            updatePendingBar();
        });
        byId("ws-pending-apply")?.addEventListener("click", () => void applyPending());
    }

    return {
        async show() {
            wireOnce();
            await load();
        },
        leave() {
            // Keep pendingChanges staged in case user switches tabs briefly
        },
    };
}
