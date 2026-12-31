"use strict";

function createCreatorStudio(invoke, helpers = {}) {
    const notify = (msg, tone = "info") => window.showToast?.(msg, tone);
    const openView = helpers.openView || null;

    let currentSubtab = "readiness";
    let config = null;
    let obsConfig = null;
    let obsStatus = null;
    let audioSnap = null;
    let micPollTimer = null;
    let obsPollTimer = null;
    let onAirActive = false;
    let lastObsLive = false;
    let chapterStartMs = 0;
    const chapters = [];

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
    const fmtBytes = (b) => {
        const n = Number(b) || 0;
        if (n < 1024) return `${n} B`;
        if (n < 1048576) return `${(n / 1024).toFixed(1)} KiB`;
        if (n < 1073741824) return `${(n / 1048576).toFixed(1)} MiB`;
        return `${(n / 1073741824).toFixed(2)} GiB`;
    };
    const fmtTimecode = (ms) => {
        const totalSec = Math.max(0, Math.floor(ms / 1000));
        const h = Math.floor(totalSec / 3600);
        const m = Math.floor((totalSec % 3600) / 60);
        const s = totalSec % 60;
        const pad = (v) => String(v).padStart(2, "0");
        return h > 0 ? `${pad(h)}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
    };

    async function callCreator(action, btn = null, silent = false) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("creator_studio_action", { action });
            if (!silent && resp?.message) show("cs-status", resp.message);
            return resp;
        } catch (err) {
            const msg = String(err);
            if (!silent) {
                show("cs-status", msg);
                notify(msg, "err");
            }
            return null;
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    async function callObs(action, btn = null, silent = false) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("obs_action", { action });
            if (!silent && resp?.message) show("cs-status", resp.message);
            return resp;
        } catch (err) {
            const msg = String(err);
            if (!silent) {
                show("cs-status", msg);
                notify(msg, "err");
            }
            return null;
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    function stopTimers() {
        if (micPollTimer) { clearInterval(micPollTimer); micPollTimer = null; }
        if (obsPollTimer) { clearInterval(obsPollTimer); obsPollTimer = null; }
    }

    function setSubtab(tab) {
        currentSubtab = tab;
        for (const name of ["readiness", "audio", "camera", "broadcast", "media"]) {
            const el = byId(`cs-pane-${name}`);
            if (el) el.hidden = name !== tab;
        }
        for (const b of document.querySelectorAll("#cs-subtabs [data-cs-tab]")) {
            b.classList.toggle("active", b.dataset.csTab === tab);
        }
        if (tab !== "camera") stopCameraPreview();
        if (tab === "camera") {
            void refreshCameras(false);
        }
        if (tab === "audio") {
            void refreshAudio(false);
            if (!micPollTimer) {
                micPollTimer = setInterval(() => {
                    const p = byId("viewCreatorStudioPanel");
                    if (!p || p.hidden || currentSubtab !== "audio") {
                        clearInterval(micPollTimer);
                        micPollTimer = null;
                        return;
                    }
                    void refreshAudio(true);
                }, 450);
            }
        } else if (micPollTimer) {
            clearInterval(micPollTimer);
            micPollTimer = null;
        }

        if (tab === "broadcast") {
            void refreshObs(true);
            void refreshLights(true);
        } else if (tab === "media") {
            void scanNleCaches(true);
            void checkFfmpeg(true);
        }
    }

    async function triggerOnAir(active, btn = null) {
        onAirActive = Boolean(active);
        const topBtn = byId("cs-onair-btn");
        if (topBtn) {
            topBtn.classList.toggle("is-onair", onAirActive);
            topBtn.textContent = onAirActive ? "🔴 ON AIR (Click to End)" : "⚪ Start On-Air Mode";
        }
        if (btn) btn.disabled = true;
        try {
            const res = await invoke("creator_on_air_orchestrate", { active: onAirActive });
            if (res?.streamerMode != null && obsConfig?.autoStreamerMode) {
                window.cwSetStreamerMode?.(Boolean(onAirActive));
            }
            const summary = Array.isArray(res?.actions) && res.actions.length
                ? res.actions.join(" · ")
                : (onAirActive ? "On-Air Mode active" : "On-Air Mode ended");
            show("cs-status", `${onAirActive ? "🔴 ON AIR" : "⚪ Off Air"}: ${summary}`);
            notify(`${onAirActive ? "🔴 On-Air Mode ON" : "⚪ On-Air Mode OFF"} — ${summary}`, onAirActive ? "ok" : "info");
            if (currentSubtab === "broadcast") void refreshLights(true);
        } catch (err) {
            notify(String(err), "err");
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    // ---- Phase 1: Readiness Check & USB Controller Map ----
    async function runReadinessCheck(btn = null) {
        show("cs-status", "Running Go-Live / Pre-Record Readiness Check…");
        const resp = await callCreator({ kind: "run_readiness_check" }, btn);
        if (!resp?.data) return;
        const grid = byId("cs-readiness-grid");
        const kpi = byId("cs-kpi");
        const checks = resp.data.checks || [];
        if (kpi) {
            const okC = checks.filter((c) => c.status === "ok").length;
            const warnC = checks.filter((c) => c.status === "warn").length;
            const critC = checks.filter((c) => c.status === "crit").length;
            kpi.replaceChildren(
                kpiChip("Overall", resp.data.overall === "ok" ? "READY" : resp.data.overall === "warn" ? "ADVISORY" : "ACTION NEEDED", resp.data.overall),
                kpiChip("Passed", okC, "ok"),
                kpiChip("Warnings", warnC, warnC ? "warn" : "ok"),
                kpiChip("Critical", critC, critC ? "crit" : "ok")
            );
        }
        if (!grid) return;
        grid.replaceChildren();
        for (const c of checks) {
            const card = element("div", `mod-card cs-card cs-check-card tone-${c.status}`);
            const head = element("div", "mod-card-head");
            head.append(
                element("strong", "", c.title),
                pill(c.status === "ok" ? "PASS" : c.status === "warn" ? "WARN" : "FIX", c.status)
            );
            const sub = element("div", "mod-card-sub", c.detail);
            if (c.id === "network" || c.id === "storage") sub.dataset.sensitive = "true";
            card.append(head, sub);
            if (c.id === "usbsuspend" && c.status !== "ok") {
                card.append(mkBtn("⚡ Disable USB Selective Suspend", "console-clear-btn btn-accent-action", async (b) => {
                    const r = await callCreator({ kind: "set_usb_selective_suspend", enabled: false }, b);
                    if (r?.ok) { notify(r.message, "ok"); void runReadinessCheck(); void loadUsbTopology(); }
                }));
            } else if (c.id === "mic" && c.status === "crit") {
                card.append(mkBtn("🎙️ Unmute Microphone", "console-clear-btn btn-accent-action", async (b) => {
                    const r = await callCreator({ kind: "toggle_default_mic_mute" }, b);
                    if (r?.ok) { notify(r.message, "ok"); void runReadinessCheck(); }
                }));
            } else if (c.id === "devlock") {
                card.append(mkBtn("🔒 Restore Locked Audio", "console-clear-btn btn-accent-action", async (b) => {
                    const r = await callCreator({ kind: "restore_preferred_devices" }, b);
                    if (r?.ok) { notify(r.message, "ok"); void runReadinessCheck(); }
                }));
            }
            grid.append(card);
        }
    }

    async function loadUsbTopology(btn = null) {
        const resp = await callCreator({ kind: "usb_topology" }, btn, true);
        if (!resp?.data) return;
        const grid = byId("cs-usb-grid");
        const suspBadge = byId("cs-usb-suspend-badge");
        if (suspBadge) {
            const s = resp.data.usbSelectiveSuspend;
            suspBadge.textContent = s == null ? "USB Suspend: Unknown" : s ? "USB Suspend: ON (Risk)" : "USB Suspend: OFF (Safe)";
            suspBadge.className = `diag-pill diag-${s === false ? "ok" : s === true ? "warn" : "neutral"}`;
        }
        if (!grid) return;
        grid.replaceChildren();
        const ctrls = resp.data.controllers || [];
        if (!ctrls.length) {
            grid.append(element("div", "mod-card cs-card", "No active USB Host Controllers enumerated."));
            return;
        }
        for (const ctrl of ctrls) {
            const card = element("div", `mod-card cs-card cs-usb-card${ctrl.crowded ? " is-crowded" : ""}`);
            const head = element("div", "mod-card-head");
            head.append(
                element("strong", "", `🔌 ${ctrl.name}`),
                pill(
                    ctrl.crowded ? `⚠️ ${ctrl.heavyCount} Heavy Devices` : `${ctrl.deviceCount} device(s)`,
                    ctrl.crowded ? "warn" : "ok"
                )
            );
            const list = element("div", "cs-usb-dev-list");
            const devs = ctrl.devices || [];
            if (!devs.length) {
                list.append(element("div", "mod-card-sub", "No active creator peripherals attached (free bandwidth!)."));
            } else {
                for (const d of devs) {
                    const row = element("div", "cs-usb-dev-row");
                    row.append(
                        element("span", "", d.name || d.instanceId),
                        pill(d.category, d.heavy ? "info" : "neutral")
                    );
                    list.append(row);
                }
            }
            card.append(head, list);
            grid.append(card);
        }
    }

    // ---- Phase 1: WASAPI Audio Guard & Per-App Mixer ----
    async function refreshAudio(meterOnly = false) {
        const resp = await callCreator({ kind: "audio_snapshot" }, null, true);
        if (!resp?.data) return;
        audioSnap = resp.data;

        const defMic = (audioSnap.inputs || []).find((e) => e.default);
        const meterFill = byId("cs-mic-meter-fill");
        const meterLbl = byId("cs-mic-meter-lbl");
        const micMuteBtn = byId("cs-mic-mute-btn");
        if (defMic) {
            const pct = Math.min(100, Math.round((defMic.peak || 0) * 100));
            if (meterFill) meterFill.style.width = `${defMic.muted ? 0 : pct}%`;
            if (meterLbl) {
                meterLbl.textContent = defMic.muted
                    ? `🔇 ${defMic.name} — MUTED`
                    : `🎙️ ${defMic.name} · ${defMic.sampleRateHz || 0} Hz · Level ${pct}%`;
            }
            if (micMuteBtn) {
                micMuteBtn.textContent = defMic.muted ? "🎙️ Unmute Mic" : "🔇 Mute Mic";
                micMuteBtn.className = defMic.muted ? "console-clear-btn btn-danger" : "console-clear-btn btn-accent-action";
            }
        }
        if (meterOnly) return;

        const parityBanner = byId("cs-audio-parity-banner");
        if (parityBanner) {
            const issues = [];
            if (audioSnap.sampleRateMismatch) {
                issues.push(`Sample rate mismatch: Output ${audioSnap.defaultOutputHz} Hz vs Mic ${audioSnap.defaultInputHz} Hz (set both to 48000 Hz to prevent audio desync).`);
            }
            if (audioSnap.micDrift || audioSnap.outputDrift) {
                issues.push("Windows switched away from your locked preferred Mic or Playback device.");
            }
            parityBanner.hidden = issues.length === 0;
            parityBanner.replaceChildren();
            if (issues.length) {
                const head = element("div", "mod-card-head");
                head.append(element("strong", "", "⚠️ Audio Guard Alert"), mkBtn("🔒 Restore Locked Devices", "console-clear-btn btn-accent-action", async (b) => {
                    const r = await callCreator({ kind: "restore_preferred_devices" }, b);
                    if (r?.ok) { notify(r.message, "ok"); void refreshAudio(false); }
                }));
                parityBanner.append(head, element("div", "mod-card-sub", issues.join(" ")));
            }
        }

        const renderEndpointList = (containerId, list, isMic) => {
            const box = byId(containerId);
            if (!box) return;
            box.replaceChildren();
            if (!list.length) {
                box.append(element("div", "mod-card-sub", "No active Windows audio devices found."));
                return;
            }
            const lockedId = isMic ? audioSnap.preferredMicId : audioSnap.preferredOutputId;
            for (const ep of list) {
                const row = element("div", `cs-audio-row${ep.default ? " is-default" : ""}`);
                const meta = element("div", "cs-audio-meta");
                const top = element("div", "pve-name-cell");
                top.append(element("strong", "", ep.name));
                if (ep.default) top.append(pill("DEFAULT", "ok"));
                if (lockedId && lockedId === ep.id) top.append(pill("🔒 LOCKED", "info"));
                if (ep.sampleRateHz) {
                    top.append(pill(`${(ep.sampleRateHz / 1000).toFixed(1)} kHz`, ep.sampleRateHz === 48000 ? "neutral" : "warn"));
                }
                meta.append(top);

                const ctrls = element("div", "cs-audio-ctrls");
                const slider = document.createElement("input");
                slider.type = "range";
                slider.min = "0";
                slider.max = "100";
                slider.value = String(ep.volumePct ?? 100);
                slider.className = "cs-slider";
                const vLbl = element("span", "mod-mono mod-card-sub", `${slider.value}%`);
                slider.addEventListener("input", () => { vLbl.textContent = `${slider.value}%`; });
                slider.addEventListener("change", () => void callCreator({ kind: "set_endpoint_volume", endpoint_id: ep.id, volume_pct: Number(slider.value) }, null, true));
                ctrls.append(
                    slider,
                    vLbl,
                    mkBtn(ep.muted ? "Unmute" : "Mute", ep.muted ? "console-clear-btn btn-danger" : "console-clear-btn", async (b) => {
                        await callCreator({ kind: "set_endpoint_mute", endpoint_id: ep.id, muted: !ep.muted }, b, true);
                        void refreshAudio(false);
                    })
                );
                if (!ep.default) {
                    ctrls.append(mkBtn("Set Default", "console-clear-btn btn-accent-action", async (b) => {
                        const r = await callCreator({ kind: "set_default_endpoint", endpoint_id: ep.id }, b);
                        if (r?.ok) { notify(`Default switched to ${ep.name}`, "ok"); void refreshAudio(false); }
                    }));
                }
                ctrls.append(mkBtn(lockedId === ep.id ? "Unlock" : "🔒 Lock", "console-clear-btn", async (b) => {
                    const nextId = lockedId === ep.id ? "" : ep.id;
                    const payload = isMic
                        ? { kind: "set_preferred_devices", mic_id: nextId, output_id: null }
                        : { kind: "set_preferred_devices", mic_id: null, output_id: nextId };
                    const r = await callCreator(payload, b);
                    if (r?.ok) { notify(r.message, "ok"); void refreshAudio(false); }
                }));
                row.append(meta, ctrls);
                box.append(row);
            }
        };
        renderEndpointList("cs-audio-inputs", audioSnap.inputs || [], true);
        renderEndpointList("cs-audio-outputs", audioSnap.outputs || [], false);

        const sessBox = byId("cs-audio-sessions");
        if (sessBox) {
            sessBox.replaceChildren();
            const sessions = audioSnap.sessions || [];
            if (!sessions.length) {
                sessBox.append(element("div", "mod-card-sub", "No active per-app Windows audio sessions right now (play audio in a game, Discord, or browser to control it here)."));
            } else {
                for (const s of sessions) {
                    const row = element("div", "cs-audio-row");
                    const meta = element("div", "cs-audio-meta");
                    meta.append(element("strong", "", s.label), element("span", "mod-card-sub mod-mono", `${s.process} (PID ${s.pid})`));
                    const ctrls = element("div", "cs-audio-ctrls");
                    const slider = document.createElement("input");
                    slider.type = "range";
                    slider.min = "0";
                    slider.max = "100";
                    slider.value = String(s.volumePct ?? 100);
                    slider.className = "cs-slider";
                    const vLbl = element("span", "mod-mono mod-card-sub", `${slider.value}%`);
                    slider.addEventListener("input", () => { vLbl.textContent = `${slider.value}%`; });
                    slider.addEventListener("change", () => void callCreator({ kind: "set_app_volume", pid: s.pid, volume_pct: Number(slider.value), muted: null }, null, true));
                    ctrls.append(
                        slider,
                        vLbl,
                        mkBtn(s.muted ? "Unmute" : "Mute", s.muted ? "console-clear-btn btn-danger" : "console-clear-btn", async (b) => {
                            await callCreator({ kind: "set_app_volume", pid: s.pid, volume_pct: null, muted: !s.muted }, b, true);
                            void refreshAudio(false);
                        })
                    );
                    row.append(meta, ctrls);
                    sessBox.append(row);
                }
            }
        }
    }

    // ---- Phase 2: OBS WebSocket v5, Studio Lights, Virtual Control Deck & Chapters ----
    async function refreshObs(silent = false) {
        const resp = await callObs({ kind: "status" }, silent ? null : byId("cs-obs-refresh"), silent);
        const badge = byId("cs-obs-badge");
        const body = byId("cs-obs-live-body");
        if (!resp?.data?.connected) {
            obsStatus = null;
            if (badge) { badge.textContent = "OBS Disconnected"; badge.className = "diag-pill diag-crit"; }
            if (body) body.hidden = true;
            return;
        }
        obsStatus = resp.data;
        if (body) body.hidden = false;
        const streaming = Boolean(obsStatus.stream?.outputActive);
        const recording = Boolean(obsStatus.record?.outputActive);
        const liveNow = streaming || recording;
        if (badge) {
            badge.textContent = streaming && recording ? "LIVE + REC" : streaming ? "LIVE" : recording ? "RECORDING" : "OBS Connected";
            badge.className = `diag-pill diag-${liveNow ? "crit" : "ok"}`;
        }
        // Auto-trigger On-Air orchestration on OBS live transition
        if (obsConfig?.autoOnAirEnabled && liveNow !== lastObsLive) {
            lastObsLive = liveNow;
            void triggerOnAir(liveNow);
        } else {
            lastObsLive = liveNow;
        }
        if (recording && chapterStartMs === 0) {
            chapterStartMs = Date.now() - (Number(obsStatus.record?.outputDuration) || 0);
        }

        const triage = obsStatus.triage || {};
        const stats = obsStatus.stats || {};
        const healthStrip = byId("cs-obs-health");
        if (healthStrip) {
            healthStrip.replaceChildren(
                kpiChip("FPS", stats.activeFps ? Number(stats.activeFps).toFixed(1) : "—"),
                kpiChip("OBS CPU", stats.cpuUsage ? `${Number(stats.cpuUsage).toFixed(1)}%` : "—"),
                kpiChip("Net Drops", `${triage.networkDropped ?? 0} (${triage.networkDroppedPct ?? 0}%)`, (triage.networkDroppedPct ?? 0) >= 1 ? "crit" : "ok"),
                kpiChip("Encoding Lag", `${triage.encodingSkipped ?? 0} (${triage.encodingSkippedPct ?? 0}%)`, (triage.encodingSkippedPct ?? 0) >= 1 ? "crit" : "ok"),
                kpiChip("Render Miss", `${triage.renderMissed ?? 0} (${triage.renderMissedPct ?? 0}%)`, (triage.renderMissedPct ?? 0) >= 1 ? "warn" : "ok"),
                kpiChip("Rec Time", obsStatus.record?.outputTimecode || "00:00:00"),
                kpiChip("Stream Time", obsStatus.stream?.outputTimecode || "00:00:00")
            );
        }
        const triageMsg = byId("cs-obs-triage-msg");
        if (triageMsg) triageMsg.textContent = (triage.findings || []).join(" · ");

        // Scene buttons
        const scenesBox = byId("cs-obs-scenes");
        if (scenesBox) {
            scenesBox.replaceChildren();
            const list = [...(obsStatus.scenes || [])].reverse();
            for (const sc of list) {
                const name = sc.sceneName || "";
                const active = name === obsStatus.currentScene;
                const b = document.createElement("button");
                b.type = "button";
                b.className = `cs-scene-btn${active ? " is-active" : ""}`;
                b.textContent = active ? `● ${name}` : name;
                b.addEventListener("click", async () => {
                    const r = await callObs({ kind: "set_scene", scene_name: name }, b);
                    if (r?.ok) void refreshObs(true);
                });
                scenesBox.append(b);
            }
        }

        // Current scene sources visibility toggles
        const srcBox = byId("cs-obs-sources");
        if (srcBox) {
            srcBox.replaceChildren();
            const items = [...(obsStatus.sceneItems || [])].reverse();
            if (!items.length) {
                srcBox.append(element("div", "mod-card-sub", "No sources in active scene."));
            }
            for (const it of items.slice(0, 16)) {
                const vis = Boolean(it.sceneItemEnabled);
                const row = element("div", "cs-usb-dev-row");
                row.append(
                    element("span", "", it.sourceName || `Item ${it.sceneItemId}`),
                    mkBtn(vis ? "👁️ Visible" : "🙈 Hidden", vis ? "console-clear-btn btn-accent-action" : "console-clear-btn", async (b) => {
                        await callObs({ kind: "set_scene_item_enabled", scene_name: obsStatus.currentScene, scene_item_id: it.sceneItemId, enabled: !vis }, b, true);
                        void refreshObs(true);
                    })
                );
                srcBox.append(row);
            }
        }

        // OBS Audio Inputs
        const audBox = byId("cs-obs-audio");
        if (audBox) {
            audBox.replaceChildren();
            const inputs = obsStatus.audioInputs || [];
            if (!inputs.length) {
                audBox.append(element("div", "mod-card-sub", "No OBS audio inputs reported."));
            }
            for (const a of inputs) {
                const row = element("div", "cs-usb-dev-row");
                row.append(
                    element("span", "", a.name),
                    mkBtn(a.muted ? "🔇 Muted" : "🔊 Live", a.muted ? "console-clear-btn btn-danger" : "console-clear-btn", async (b) => {
                        await callObs({ kind: "set_input_mute", input_name: a.name, muted: !a.muted }, b, true);
                        void refreshObs(true);
                    })
                );
                audBox.append(row);
            }
        }
    }

    function renderDeck() {
        const grid = byId("cs-deck-grid");
        if (!grid) return;
        const buttons = config?.deckButtons || [];
        grid.replaceChildren();
        for (const btn of buttons) {
            const tile = document.createElement("button");
            tile.type = "button";
            tile.className = "cs-deck-tile";
            tile.style.setProperty("--cs-tile-color", btn.color || "#38bdf8");
            tile.append(element("span", "cs-deck-ico", btn.icon || "⚡"), element("span", "cs-deck-lbl", btn.label || "Action"));
            tile.addEventListener("click", () => void executeDeckButton(btn, tile));
            if (typeof bindContextMenu === "function") {
                bindContextMenu(tile, btn.label, () => [
                    { id: "run", name: "▶ Trigger Action", run: () => void executeDeckButton(btn, tile) },
                    { separator: true },
                    {
                        id: "del", name: "🗑 Remove Tile", tone: "danger",
                        run: async () => {
                            const next = (config?.deckButtons || []).filter((x) => x.id !== btn.id);
                            const r = await callCreator({ kind: "save_deck_buttons", buttons: next });
                            if (r?.data?.deckButtons) { config.deckButtons = r.data.deckButtons; renderDeck(); }
                        }
                    }
                ]);
            }
            grid.append(tile);
        }
    }

    async function executeDeckButton(btn, el) {
        switch (btn.actionKind) {
            case "obs_scene": {
                const r = await callObs({ kind: "set_scene", scene_name: btn.target }, el);
                if (r?.ok) { notify(r.message, "ok"); void refreshObs(true); }
                break;
            }
            case "obs_record": {
                const r = await callObs({ kind: "record_control", command: btn.target || "toggle" }, el);
                if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void refreshObs(true), 600); }
                break;
            }
            case "obs_stream": {
                const r = await callObs({ kind: "stream_control", command: btn.target || "toggle" }, el);
                if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void refreshObs(true), 600); }
                break;
            }
            case "obs_replay": {
                const r = await callObs({ kind: "save_replay_buffer" }, el);
                if (r?.ok) notify(r.message, "ok");
                break;
            }
            case "mic_mute": {
                const r = await callCreator({ kind: "toggle_default_mic_mute" }, el);
                if (r?.ok) notify(r.message, r.data?.muted ? "warn" : "ok");
                break;
            }
            case "lights_on":
            case "lights_off": {
                const r = await callCreator({ kind: "all_lights_power", on: btn.actionKind === "lights_on" }, el);
                if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); notify(r.message, "ok"); }
                break;
            }
            case "streamer_mode": {
                byId("btnStreamerMode")?.click();
                break;
            }
            case "chapter_marker": {
                addChapterMarker(btn.target || "Highlight");
                break;
            }
            case "profile": {
                if (btn.target) {
                    await invoke("profiles_action", { action: { kind: "activate", id: btn.target } })
                        .then(() => notify(`Activated profile '${btn.target}'`, "ok"))
                        .catch((e) => notify(String(e), "err"));
                }
                break;
            }
            default:
                notify(`Deck action '${btn.actionKind}' ready.`, "info");
        }
    }

    function addChapterMarker(labelText) {
        let tc = "00:00";
        if (obsStatus?.record?.outputActive && obsStatus.record.outputTimecode) {
            tc = String(obsStatus.record.outputTimecode).split(".")[0];
            if (tc.startsWith("00:")) tc = tc.slice(3);
        } else {
            if (!chapterStartMs) chapterStartMs = Date.now();
            tc = fmtTimecode(Date.now() - chapterStartMs);
        }
        chapters.push({ timecode: tc, label: (labelText || "Chapter").trim() });
        renderChapters();
        notify(`🔖 Marked ${tc} — ${labelText || "Chapter"}`, "ok");
    }

    function renderChapters() {
        const list = byId("cs-chapter-list");
        if (!list) return;
        list.replaceChildren();
        if (!chapters.length) {
            list.append(element("div", "mod-card-sub", "Drop markers while recording to generate YouTube chapters & DaVinci Resolve CSV markers."));
            return;
        }
        chapters.forEach((ch, idx) => {
            const row = element("div", "cs-chapter-row");
            const left = element("div", "pve-name-cell");
            left.append(pill(ch.timecode, "info"), element("span", "", ch.label));
            row.append(left, mkBtn("✕", "console-clear-btn", () => { chapters.splice(idx, 1); renderChapters(); }));
            list.append(row);
        });
    }

    async function refreshLights(silent = false) {
        if (!config?.lights?.length) { renderLights(); return; }
        const r = await callCreator({ kind: "refresh_lights" }, null, silent);
        if (r?.data?.lights) {
            config.lights = r.data.lights;
            renderLights();
        }
    }

    function renderLights() {
        const grid = byId("cs-lights-grid");
        if (!grid) return;
        const lights = config?.lights || [];
        grid.replaceChildren();
        if (!lights.length) {
            grid.append(element("div", "mod-card cs-card", "No Elgato Key Lights or WLED controllers added yet. Click '+ Add Studio Light' above."));
            return;
        }
        for (const l of lights) {
            const card = element("div", `mod-card cs-card cs-light-card${l.on ? " is-on" : ""}`);
            const head = element("div", "mod-card-head");
            head.append(
                element("strong", "", `${l.kind === "wled" ? "🌈" : "💡"} ${l.name}`),
                pill(l.on ? `ON · ${l.brightness}%` : "OFF", l.on ? "ok" : "crit")
            );
            const sub = element("div", "mod-card-sub mod-mono", `${l.kind.toUpperCase()} · ${l.host}:${l.port}`);
            sub.dataset.sensitive = "true";

            const ctrls = element("div", "cs-audio-ctrls");
            ctrls.append(mkBtn(l.on ? "Turn OFF" : "Turn ON", l.on ? "console-clear-btn" : "console-clear-btn btn-accent-action", async (b) => {
                const r = await callCreator({ kind: "control_light", id: l.id, on: !l.on, brightness: null, kelvin: null, color_hex: null }, b);
                if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); }
            }));
            const bri = document.createElement("input");
            bri.type = "range"; bri.min = "5"; bri.max = "100"; bri.value = String(l.brightness || 60); bri.className = "cs-slider"; bri.title = "Brightness %";
            bri.addEventListener("change", async () => {
                const r = await callCreator({ kind: "control_light", id: l.id, on: true, brightness: Number(bri.value), kelvin: null, color_hex: null }, null, true);
                if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); }
            });
            ctrls.append(bri);

            if (l.kind === "elgato") {
                const kel = document.createElement("input");
                kel.type = "range"; kel.min = "2900"; kel.max = "7000"; kel.step = "100"; kel.value = String(l.kelvin || 4500); kel.className = "cs-slider"; kel.title = "Color Temp (Kelvin)";
                const kLbl = element("span", "mod-mono mod-card-sub", `${kel.value}K`);
                kel.addEventListener("input", () => { kLbl.textContent = `${kel.value}K`; });
                kel.addEventListener("change", async () => {
                    const r = await callCreator({ kind: "control_light", id: l.id, on: true, brightness: null, kelvin: Number(kel.value), color_hex: null }, null, true);
                    if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); }
                });
                ctrls.append(kel, kLbl);
            } else {
                const col = document.createElement("input");
                col.type = "color"; col.value = l.colorHex || "#38bdf8"; col.title = "WLED Color";
                col.addEventListener("change", async () => {
                    const r = await callCreator({ kind: "control_light", id: l.id, on: true, brightness: null, kelvin: null, color_hex: col.value }, null, true);
                    if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); }
                });
                ctrls.append(col);
            }

            ctrls.append(mkBtn("🗑", "console-clear-btn btn-danger", async (b) => {
                const r = await callCreator({ kind: "delete_light", id: l.id }, b);
                if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); }
            }, "Remove light"));

            card.append(head, sub, ctrls);
            grid.append(card);
        }
    }

    // ---- Phase 3: NLE Media Cache Cleaner & FFmpeg Pipeline ----
    async function scanNleCaches(silent = false, btn = null) {
        const resp = await callCreator({ kind: "scan_nle_caches" }, btn, silent);
        if (!resp?.data) return;
        const totalEl = byId("cs-nle-total");
        if (totalEl) totalEl.textContent = `Reclaimable NLE / Creator Cache: ${fmtBytes(resp.data.totalBytes)}`;
        const tbody = byId("cs-nle-rows");
        if (!tbody) return;
        tbody.replaceChildren();
        for (const t of resp.data.targets || []) {
            const tr = document.createElement("tr");
            const pathTd = element("td", "mod-mono mod-card-sub", t.path);
            pathTd.dataset.sensitive = "true";
            const actTd = document.createElement("td");
            if (t.bytes > 0) {
                actTd.append(mkBtn("🧹 Clean", "console-clear-btn btn-danger", async (b) => {
                    if (!(await confirmDashboardAction(`Clean ${t.app} Cache?`, `Remove ${t.files} cached file(s) (${fmtBytes(t.bytes)}) from ${t.label}? Close ${t.app} first.`, "Clean Cache"))) return;
                    const r = await callCreator({ kind: "clean_nle_cache", target_id: t.id }, b);
                    if (r?.ok) { notify(r.message, "ok"); void scanNleCaches(true); }
                }));
            } else {
                actTd.append(pill(t.exists ? "CLEAN" : "NOT FOUND", "neutral"));
            }
            tr.append(
                element("td", "", t.app),
                element("td", "", t.label),
                pathTd,
                element("td", "mod-mono", String(t.files)),
                element("td", "mod-mono", fmtBytes(t.bytes)),
                actTd
            );
            tbody.append(tr);
        }
    }

    async function checkFfmpeg(silent = false) {
        const resp = await callCreator({ kind: "check_ffmpeg" }, null, silent);
        const installBtn = byId("cs-ffmpeg-install-btn");
        if (!resp?.data) return;
        const ok = Boolean(resp.data.available);
        const encs = (resp.data.hwEncoders || []).join(", ") || "CPU x264";
        if (installBtn) {
            installBtn.hidden = false;
            if (ok) {
                installBtn.className = "diag-pill diag-ok appmgr-pill-btn";
                installBtn.textContent = `✓ FFmpeg: ON (${encs})`;
                installBtn.title = `FFmpeg installed (${encs})`;
                installBtn.disabled = true;
            } else {
                installBtn.className = "diag-pill diag-crit appmgr-pill-btn is-installable";
                installBtn.textContent = "⬇ FFmpeg: OFF";
                installBtn.title = "Click to install FFmpeg in App Center";
                installBtn.disabled = false;
            }
        }
    }

    // ---- Event Bindings ----
    byId("cs-subtabs")?.addEventListener("click", (ev) => {
        const b = ev.target.closest("button[data-cs-tab]");
        if (b) setSubtab(b.dataset.csTab);
    });
    byId("cs-onair-btn")?.addEventListener("click", (ev) => void triggerOnAir(!onAirActive, ev.currentTarget));
    byId("cs-run-readiness")?.addEventListener("click", (ev) => void runReadinessCheck(ev.currentTarget));
    byId("cs-usb-refresh")?.addEventListener("click", (ev) => void loadUsbTopology(ev.currentTarget));
    byId("cs-mic-mute-btn")?.addEventListener("click", async (ev) => {
        const r = await callCreator({ kind: "toggle_default_mic_mute" }, ev.currentTarget);
        if (r?.ok) { notify(r.message, r.data?.muted ? "warn" : "ok"); void refreshAudio(false); }
    });
    byId("cs-audio-refresh")?.addEventListener("click", () => void refreshAudio(false));

    byId("cs-settings-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const r = await callCreator({
            kind: "save_settings",
            recording_dir: f.recordingDir.value.trim(),
            target_bitrate_mbps: Number(f.targetBitrateMbps.value) || 40,
            resolve_cache_dir: f.resolveCacheDir.value.trim()
        }, f.querySelector('button[type="submit"]'));
        if (r?.data) {
            config = r.data;
            notify(r.message, "ok");
            void runReadinessCheck();
        }
    });
    byId("cs-pick-recdir")?.addEventListener("click", async () => {
        const dir = await invoke("pick_folder", { title: "Select OBS / Recording Output Folder" }).catch(() => null);
        const inp = byId("cs-rec-dir-input");
        if (dir && inp) inp.value = dir;
    });

    // OBS settings & live controls
    byId("cs-obs-cfg-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const r = await callObs({
            kind: "save_config",
            config: {
                host: f.host.value.trim() || "127.0.0.1",
                port: Number(f.port.value) || 4455,
                password: f.password.value.trim() || null,
                hasPassword: Boolean(obsConfig?.hasPassword),
                autoOnAirEnabled: Boolean(f.autoOnAirEnabled.checked),
                autoQuietFans: Boolean(f.autoQuietFans.checked),
                autoKeyLights: Boolean(f.autoKeyLights.checked),
                autoStreamerMode: Boolean(f.autoStreamerMode.checked),
                quietThermalPreset: f.quietThermalPreset.value || "silent"
            }
        }, f.querySelector('button[type="submit"]'));
        if (r?.data) {
            obsConfig = r.data;
            f.password.value = "";
            notify(r.message, "ok");
            void refreshObs(false);
        }
    });
    byId("cs-obs-refresh")?.addEventListener("click", () => void refreshObs(false));
    byId("cs-obs-stream-toggle")?.addEventListener("click", async (ev) => {
        const r = await callObs({ kind: "stream_control", command: "toggle" }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void refreshObs(true), 600); }
    });
    byId("cs-obs-record-toggle")?.addEventListener("click", async (ev) => {
        const r = await callObs({ kind: "record_control", command: "toggle" }, ev.currentTarget);
        if (r?.ok) { notify(r.message, "ok"); setTimeout(() => void refreshObs(true), 600); }
    });
    byId("cs-obs-replay-btn")?.addEventListener("click", async (ev) => {
        const r = await callObs({ kind: "save_replay_buffer" }, ev.currentTarget);
        if (r?.ok) notify(r.message, "ok");
    });

    // Chapter markers
    byId("cs-chapter-form")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        addChapterMarker(f.label.value.trim() || "Chapter");
        f.label.value = "";
    });
    byId("cs-chapter-export")?.addEventListener("click", async (ev) => {
        const title = byId("cs-chapter-title")?.value?.trim() || "recording";
        const r = await callCreator({ kind: "export_chapters", title, chapters }, ev.currentTarget);
        if (r?.ok) notify(r.message, "ok");
    });
    byId("cs-chapter-clear")?.addEventListener("click", () => {
        chapters.length = 0;
        chapterStartMs = 0;
        renderChapters();
    });

    // Studio lights
    byId("cs-light-add-toggle")?.addEventListener("click", () => {
        const box = byId("cs-light-add-box");
        if (box) box.hidden = !box.hidden;
    });
    byId("cs-light-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const kind = f.kind.value;
        const r = await callCreator({
            kind: "save_light",
            light: {
                id: "",
                name: f.name.value.trim(),
                kind,
                host: f.host.value.trim(),
                port: Number(f.port.value) || (kind === "wled" ? 80 : 9123),
                on: false,
                brightness: 65,
                kelvin: 4500,
                colorHex: "#38bdf8"
            }
        }, f.querySelector('button[type="submit"]'));
        if (r?.data?.lights) {
            config.lights = r.data.lights;
            f.reset();
            const box = byId("cs-light-add-box");
            if (box) box.hidden = true;
            renderLights();
            notify("Added studio light", "ok");
        }
    });
    byId("cs-lights-on-all")?.addEventListener("click", async (ev) => {
        const r = await callCreator({ kind: "all_lights_power", on: true }, ev.currentTarget);
        if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); notify(r.message, "ok"); }
    });
    byId("cs-lights-off-all")?.addEventListener("click", async (ev) => {
        const r = await callCreator({ kind: "all_lights_power", on: false }, ev.currentTarget);
        if (r?.data?.lights) { config.lights = r.data.lights; renderLights(); notify(r.message, "ok"); }
    });

    // Add deck tile
    byId("cs-deck-add-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const next = [
            ...(config?.deckButtons || []),
            {
                id: `deck-${Date.now()}`,
                label: f.label.value.trim(),
                icon: f.icon.value.trim() || "⚡",
                color: f.color.value || "#38bdf8",
                actionKind: f.actionKind.value,
                target: f.target.value.trim()
            }
        ];
        const r = await callCreator({ kind: "save_deck_buttons", buttons: next }, f.querySelector('button[type="submit"]'));
        if (r?.data?.deckButtons) {
            config.deckButtons = r.data.deckButtons;
            f.label.value = "";
            f.target.value = "";
            renderDeck();
            notify("Added tile to Virtual Control Deck", "ok");
        }
    });

    // Phase 3: NLE Cache, Project Scaffolder, FFmpeg Pipeline
    byId("cs-nle-scan-btn")?.addEventListener("click", (ev) => void scanNleCaches(false, ev.currentTarget));
    byId("cs-proj-pick-dir")?.addEventListener("click", async () => {
        const dir = await invoke("pick_folder", { title: "Select Parent Folder for YouTube Projects" }).catch(() => null);
        const inp = byId("cs-proj-base-dir");
        if (dir && inp) inp.value = dir;
    });
    byId("cs-proj-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        const r = await callCreator({
            kind: "scaffold_project",
            base_dir: f.baseDir.value.trim(),
            project_name: f.projectName.value.trim()
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) { notify(r.message, "ok"); f.projectName.value = ""; }
    });
    byId("cs-ffmpeg-pick-file")?.addEventListener("click", async () => {
        const file = await invoke("pick_file", { title: "Select Video/Recording File for FFmpeg" }).catch(() => null);
        const inp = byId("cs-ffmpeg-input");
        if (file && inp) inp.value = file;
    });
    byId("cs-ffmpeg-install-btn")?.addEventListener("click", async () => {
        const btn = byId("cs-ffmpeg-install-btn");
        if (btn) {
            btn.disabled = true;
            btn.textContent = "⏳ FFmpeg…";
        }
        notify("Installing FFmpeg via App Center (WinGet / Choco / Scoop)…", "info");
        try {
            await invoke("app_installer_action", {
                action: { kind: "install_batch", ids: ["Gyan.FFmpeg"], manager: null }
            });
            await checkFfmpeg(true);
            notify("FFmpeg installed and ready.", "ok");
        } catch (err) {
            notify(String(err), "crit");
            await checkFfmpeg(true);
        }
    });
    byId("cs-ffmpeg-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        show("cs-status", `Running FFmpeg '${f.preset.value}' job…`);
        const r = await callCreator({
            kind: "run_ffmpeg_job",
            preset: f.preset.value,
            input_path: f.inputPath.value.trim(),
            fps: Number(f.fps.value) || 60
        }, f.querySelector('button[type="submit"]'));
        if (r?.ok) notify(r.message, "ok");
    });

    async function hydrateConfig() {
        const [stResp, obsResp] = await Promise.all([
            callCreator({ kind: "get_state" }, null, true),
            callObs({ kind: "get_config" }, null, true)
        ]);
        if (stResp?.data) {
            config = stResp.data;
            const sf = byId("cs-settings-form");
            if (sf) {
                sf.recordingDir.value = config.recordingDir || "";
                sf.targetBitrateMbps.value = String(config.targetBitrateMbps || 40);
                sf.resolveCacheDir.value = config.resolveCacheDir || "";
            }
            const pb = byId("cs-proj-base-dir");
            if (pb && !pb.value && config.recordingDir) pb.value = config.recordingDir;
            renderDeck();
            renderLights();
            renderChapters();
        }
        if (obsResp?.data) {
            obsConfig = obsResp.data;
            const of = byId("cs-obs-cfg-form");
            if (of) {
                of.host.value = obsConfig.host || "127.0.0.1";
                of.port.value = String(obsConfig.port || 4455);
                of.password.placeholder = obsConfig.hasPassword ? "•••• (saved encrypted — leave blank to keep)" : "OBS WebSocket password (optional)";
                of.autoOnAirEnabled.checked = Boolean(obsConfig.autoOnAirEnabled);
                of.autoQuietFans.checked = Boolean(obsConfig.autoQuietFans);
                of.autoKeyLights.checked = Boolean(obsConfig.autoKeyLights);
                of.autoStreamerMode.checked = Boolean(obsConfig.autoStreamerMode);
                of.quietThermalPreset.value = obsConfig.quietThermalPreset || "silent";
            }
        }
    }

    // ---- Native UVC Camera Control ----
    let camState = null;
    let selectedCamId = "";
    let camStream = null;
    const camDebounceTimers = new Map();

    function stopCameraPreview() {
        if (camStream) {
            for (const track of camStream.getTracks()) track.stop();
            camStream = null;
        }
        const video = byId("cs-cam-video");
        if (video) video.srcObject = null;
        const empty = byId("cs-cam-stage-empty");
        if (empty) empty.hidden = false;
        const btn = byId("cs-cam-preview-btn");
        if (btn) btn.textContent = "▶ Start Preview";
        const badge = byId("cs-cam-preview-badge");
        if (badge) {
            badge.textContent = "PREVIEW OFF";
            badge.className = "diag-pill diag-crit";
        }
    }

    async function callCamera(action, btn = null, silent = false) {
        if (btn) btn.disabled = true;
        try {
            const resp = await invoke("camera_control_action", { action });
            if (resp?.data) {
                camState = resp.data;
                if (!selectedCamId && camState.cameras.length) {
                    selectedCamId = camState.cameras[0].id;
                } else if (selectedCamId && !camState.cameras.some((c) => c.id === selectedCamId)) {
                    selectedCamId = camState.cameras[0]?.id || "";
                }
                renderCameraUi();
            }
            if (!silent && resp?.message) show("cs-status", resp.message);
            return resp;
        } catch (err) {
            const msg = String(err);
            if (!silent) {
                show("cs-status", msg);
                notify(msg, "crit");
            }
            return null;
        } finally {
            if (btn) btn.disabled = false;
        }
    }

    const camLockedProps = new Map();
    function clearCameraLocks(cameraId) {
        const prefix = `${cameraId}:`;
        for (const k of [...camLockedProps.keys()]) {
            if (k.startsWith(prefix)) camLockedProps.delete(k);
        }
    }

    async function refreshCameras(silent = false) {
        if (selectedCamId) clearCameraLocks(selectedCamId);
        else camLockedProps.clear();
        await callCamera({ kind: "scan" }, byId("cs-cam-refresh"), silent);
    }

    function sendCameraProp(cameraId, propKey, value, auto, immediate = false) {
        const key = `${cameraId}:${propKey}`;
        if (camDebounceTimers.has(key)) {
            clearTimeout(camDebounceTimers.get(key));
            camDebounceTimers.delete(key);
        }
        const exec = () => {
            void invoke("camera_control_action", {
                action: { kind: "set_property", camera_id: cameraId, prop_key: propKey, value, auto }
            }).then((resp) => {
                if (resp?.ok === false && resp?.rejectedProp) {
                    camLockedProps.set(`${cameraId}:${resp.rejectedProp}`, resp.lockReason || resp.message);
                    if (resp.data) camState = resp.data;
                    renderCameraUi();
                    notify(resp.message, "warn");
                    return;
                }
                if (resp?.ok && propKey === "zoom") {
                    camLockedProps.delete(`${cameraId}:pan`);
                    camLockedProps.delete(`${cameraId}:tilt`);
                    if (resp.data) {
                        camState = resp.data;
                        renderCameraUi();
                    }
                }
                if (resp?.message && immediate) show("cs-status", resp.message);
            }).catch((err) => notify(String(err), "crit"));
        };
        if (immediate) exec();
        else camDebounceTimers.set(key, setTimeout(() => { camDebounceTimers.delete(key); exec(); }, 45));
    }

    function renderCameraPropList(hostId, cam, props, emptyText) {
        const host = byId(hostId);
        if (!host) return;
        host.replaceChildren();
        if (!cam) {
            host.append(element("div", "mod-card-sub", "No webcam detected."));
            return;
        }
        if (!props.length) {
            host.append(element("div", "mod-card-sub", emptyText));
            return;
        }
        for (const p of props) {
            const lockKey = `${cam.id}:${p.key}`;
            const runtimeLock = camLockedProps.get(lockKey);
            const isStatic = p.writable === false || Boolean(runtimeLock);
            const lockTip = runtimeLock || p.lockReason || "Read-only / not adjustable on this camera";

            const row = element("div", "cs-cam-control-row" + (isStatic ? " is-static" : ""));
            if (isStatic) row.title = lockTip;
            const head = element("div", "cs-cam-control-head");
            head.append(element("strong", "", p.label));
            const rightMeta = element("div", "");
            rightMeta.style.display = "inline-flex";
            rightMeta.style.alignItems = "center";
            rightMeta.style.gap = "6px";
            if (isStatic) {
                const lockPill = element("span", "diag-pill diag-neutral", "🔒 Static");
                lockPill.title = lockTip;
                rightMeta.append(lockPill);
            }
            const valEl = element("span", "cs-cam-control-val", p.auto ? "Auto" : `${p.value}${p.unit}`);
            rightMeta.append(valEl);
            head.append(rightMeta);

            const inputs = element("div", "cs-cam-control-inputs");
            const slider = document.createElement("input");
            slider.type = "range";
            slider.className = "cs-cam-slider";
            slider.min = String(p.min);
            slider.max = String(p.max);
            slider.step = String(Math.max(1, p.step));
            slider.value = String(p.value);
            slider.disabled = isStatic || p.auto || !p.supportsManual;
            slider.setAttribute("aria-label", p.label);

            let autoChk = null;
            slider.addEventListener("input", () => {
                const v = Number(slider.value);
                p.value = v;
                valEl.textContent = `${v}${p.unit}`;
                sendCameraProp(cam.id, p.key, v, false, false);
            });
            slider.addEventListener("change", () => {
                const v = Number(slider.value);
                p.value = v;
                sendCameraProp(cam.id, p.key, v, false, true);
            });
            inputs.append(slider);

            if (p.supportsAuto) {
                const lbl = document.createElement("label");
                lbl.className = "settings-check";
                lbl.style.flexShrink = "0";
                autoChk = document.createElement("input");
                autoChk.type = "checkbox";
                autoChk.checked = Boolean(p.auto);
                autoChk.disabled = isStatic;
                autoChk.addEventListener("change", () => {
                    p.auto = autoChk.checked;
                    slider.disabled = isStatic || p.auto || !p.supportsManual;
                    valEl.textContent = p.auto ? "Auto" : `${slider.value}${p.unit}`;
                    sendCameraProp(cam.id, p.key, Number(slider.value), p.auto, true);
                });
                lbl.append(autoChk, document.createTextNode(" Auto"));
                inputs.append(lbl);
            }

            row.append(head, inputs);
            host.append(row);
        }
    }

    function renderCameraUi() {
        const sel = byId("cs-cam-select");
        const cams = camState?.cameras || [];
        if (sel) {
            sel.replaceChildren();
            if (!cams.length) {
                sel.append(new Option("No UVC cameras detected", ""));
                sel.disabled = true;
            } else {
                sel.disabled = false;
                for (const c of cams) {
                    const opt = new Option(c.name, c.id);
                    if (c.id === selectedCamId) opt.selected = true;
                    sel.append(opt);
                }
            }
        }
        const resetBtn = byId("cs-cam-reset");
        if (resetBtn) resetBtn.disabled = !cams.length;
        const activeCam = cams.find((c) => c.id === selectedCamId) || cams[0] || null;
        renderCameraPropList(
            "cs-cam-picture-controls",
            activeCam,
            activeCam ? activeCam.controls.filter((c) => c.group === "picture") : [],
            "This camera does not expose adjustable picture controls."
        );
        renderCameraPropList(
            "cs-cam-lens-controls",
            activeCam,
            activeCam ? activeCam.controls.filter((c) => c.group === "lens") : [],
            "This camera does not expose adjustable exposure, focus, or PTZ controls."
        );

        const presetsHost = byId("cs-cam-presets-list");
        if (presetsHost) {
            const presets = camState?.presets || [];
            const onAirId = camState?.onAirPresetId || null;
            presetsHost.replaceChildren();
            if (!presets.length) {
                presetsHost.append(element("div", "mod-card-sub", "No saved camera presets yet. Tune sliders above and click Save Current."));
            } else {
                for (const pr of presets) {
                    const row = element("div", "cs-cam-preset-row");
                    const meta = element("div", "");
                    meta.append(
                        element("strong", "", pr.name),
                        element("div", "mod-card-sub", `${pr.cameraName} · ${Object.keys(pr.values || {}).length} control(s)`)
                    );
                    const acts = element("div", "panel-actions");
                    acts.append(mkBtn("▶ Apply", "console-clear-btn btn-accent-action", async (b) => {
                        const r = await callCamera({ kind: "apply_preset", preset_id: pr.id, camera_id: activeCam?.id || pr.cameraId }, b);
                        if (r?.ok) notify(r.message, "ok");
                    }));
                    const isOnAir = pr.id === onAirId;
                    const onAirBtn = mkBtn(isOnAir ? "On-Air: ON" : "On-Air: OFF", isOnAir ? "diag-pill diag-ok appmgr-pill-btn" : "diag-pill diag-crit appmgr-pill-btn", async (b) => {
                        const r = await callCamera({ kind: "set_on_air_preset", preset_id: isOnAir ? null : pr.id }, b);
                        if (r?.ok) notify(r.message, isOnAir ? "info" : "ok");
                    }, "Automatically apply this camera preset when starting On-Air Mode");
                    acts.append(onAirBtn);
                    acts.append(mkBtn("🗑️", "console-clear-btn btn-danger", async (b) => {
                        const r = await callCamera({ kind: "delete_preset", preset_id: pr.id }, b);
                        if (r?.ok) notify(r.message, "info");
                    }, "Delete preset"));
                    row.append(meta, acts);
                    presetsHost.append(row);
                }
            }
        }
    }

    async function toggleCameraPreview() {
        if (camStream) {
            stopCameraPreview();
            notify("Camera preview stopped — device released.", "info");
            return;
        }
        if (!navigator.mediaDevices?.getUserMedia) {
            notify("Camera preview is unavailable in this WebView2 environment.", "warn");
            return;
        }
        const activeCam = camState?.cameras?.find((c) => c.id === selectedCamId);
        try {
            let constraints = { video: true, audio: false };
            const md = await navigator.mediaDevices.enumerateDevices().catch(() => []);
            const targetName = (activeCam?.name || "").toLowerCase();
            if (targetName) {
                const match = md.find((d) => d.kind === "videoinput" && d.label.toLowerCase().includes(targetName));
                if (match?.deviceId) constraints = { video: { deviceId: { exact: match.deviceId } }, audio: false };
            }
            camStream = await navigator.mediaDevices.getUserMedia(constraints);
            const video = byId("cs-cam-video");
            if (video) video.srcObject = camStream;
            const empty = byId("cs-cam-stage-empty");
            if (empty) empty.hidden = true;
            const btn = byId("cs-cam-preview-btn");
            if (btn) btn.textContent = "⏹ Stop Preview";
            const badge = byId("cs-cam-preview-badge");
            if (badge) {
                badge.textContent = "PREVIEW ON";
                badge.className = "diag-pill diag-ok";
            }
            notify(`Camera preview started${activeCam ? `: ${activeCam.name}` : ""}.`, "ok");
        } catch (err) {
            stopCameraPreview();
            notify(`Could not open preview (camera may be in use by OBS/Discord): ${String(err)}`, "warn");
        }
    }

    byId("cs-cam-select")?.addEventListener("change", (ev) => {
        selectedCamId = ev.target.value || "";
        stopCameraPreview();
        renderCameraUi();
    });
    byId("cs-cam-refresh")?.addEventListener("click", () => void refreshCameras(false));
    byId("cs-cam-reset")?.addEventListener("click", async (ev) => {
        if (!selectedCamId) return;
        clearCameraLocks(selectedCamId);
        const r = await callCamera({ kind: "reset_defaults", camera_id: selectedCamId }, ev.currentTarget);
        if (r?.ok) notify(r.message, "ok");
    });
    byId("cs-cam-preview-btn")?.addEventListener("click", () => void toggleCameraPreview());
    byId("cs-cam-preset-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const inp = byId("cs-cam-preset-name");
        const name = inp?.value?.trim() || "";
        if (!name || !selectedCamId) return;
        const r = await callCamera({ kind: "save_preset", name, camera_id: selectedCamId }, ev.currentTarget.querySelector('button[type="submit"]'));
        if (r?.ok) {
            notify(r.message, "ok");
            if (inp) inp.value = "";
        }
    });

    return {
        async show() {
            if (!config) await hydrateConfig();
            await Promise.all([runReadinessCheck(), loadUsbTopology()]);
        },
        leave() {
            stopTimers();
            stopCameraPreview();
        }
    };
}
