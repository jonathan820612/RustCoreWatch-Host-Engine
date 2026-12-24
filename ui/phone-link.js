"use strict";

function createPhoneLink(invoke) {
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

    let snap = null;
    let loading = false;

    let screenshotModal = null;
    function openScreenshotLightbox(savedPath, b64) {
        if (!screenshotModal) {
            screenshotModal = document.createElement("dialog");
            screenshotModal.className = "mhub-detail-dialog";
            screenshotModal.addEventListener("click", (ev) => {
                if (ev.target === screenshotModal) screenshotModal.close();
            });
            document.body.append(screenshotModal);
        }
        const shell = el("div", "mhub-detail-shell");
        const head = el("div", "mhub-detail-head");
        const closeBtn = el("button", "console-clear-btn", "✕");
        closeBtn.type = "button";
        closeBtn.addEventListener("click", () => screenshotModal.close());
        head.append(el("strong", "", "📸 Android Screenshot"), closeBtn);
        const img = document.createElement("img");
        img.src = `data:image/png;base64,${b64}`;
        img.alt = "Android Screenshot";
        img.style.cssText = "max-width:100%; max-height:70vh; border-radius:6px; border:1px solid var(--cw-border); align-self:center;";
        const pathNote = el("div", "mod-card-sub mod-mono", `Saved to: ${savedPath}`);
        shell.append(head, img, pathNote);
        screenshotModal.replaceChildren(shell);
        if (!screenshotModal.open) screenshotModal.showModal();
    }

    async function runAction(action, refreshAfter = false) {
        try {
            const msg = await invoke("phone_link_action", { action });
            if (typeof msg === "string" && msg.startsWith("SCREENSHOT_READY|")) {
                const rest = msg.slice("SCREENSHOT_READY|".length);
                const sep = rest.indexOf("|");
                const savedPath = sep >= 0 ? rest.slice(0, sep) : "";
                const b64 = sep >= 0 ? rest.slice(sep + 1) : "";
                if (b64) openScreenshotLightbox(savedPath, b64);
                const niceMsg = `Saved screenshot: ${savedPath}`;
                show("pl-status", niceMsg);
                toast(niceMsg, "ok");
                return niceMsg;
            }
            show("pl-status", msg);
            toast(msg, "ok");
            if (refreshAfter) await loadSnapshot();
            return msg;
        } catch (err) {
            const msg = String(err);
            show("pl-status", msg);
            toast(msg, "crit", 4500);
            return null;
        }
    }

    function updateToolPill(btn, label, available, path, toolId) {
        if (!btn) return;
        if (available) {
            btn.className = "diag-pill diag-ok appmgr-pill-btn";
            btn.textContent = `${label}: ON`;
            btn.title = path || `${label} detected`;
            btn.disabled = true;
            btn.onclick = null;
        } else {
            btn.className = "diag-pill diag-crit appmgr-pill-btn is-installable";
            btn.textContent = `${label}: OFF`;
            btn.title = `Click to install ${label} via WinGet`;
            btn.disabled = false;
            btn.onclick = async () => {
                btn.disabled = true;
                btn.textContent = `⏳ ${label}…`;
                await runAction({ kind: "install_tool", tool: toolId }, true);
            };
        }
    }

    function render() {
        if (!snap) return;
        updateToolPill(byId("pl-adb-pill"), "ADB", snap.adbAvailable, snap.adbPath, "adb");
        updateToolPill(byId("pl-scrcpy-pill"), "scrcpy", snap.scrcpyAvailable, snap.scrcpyPath, "scrcpy");
        show("pl-status", snap.statusNote || "Ready.");

        const grid = byId("pl-devices-grid");
        if (!grid) return;
        grid.replaceChildren();
        if (!snap.devices.length) {
            const card = el("div", "mod-card");
            card.append(
                el("strong", "", "No Android Devices Connected"),
                el("div", "mod-card-sub", "1. Enable Developer Options → USB Debugging (or Wireless Debugging) on your Android phone.\n2. Plug in via USB or click '📶 Wireless ADB' above to pair over Wi-Fi.\n3. Using an iPhone? Click '🪟 Windows Phone Link' above.")
            );
            grid.append(card);
            return;
        }

        for (const dev of snap.devices) {
            const card = el("div", "mod-card" + (dev.state === "device" ? " is-active" : ""));
            const head = el("div", "mod-card-head");
            const badges = el("span", "panel-actions");
            badges.append(pill(dev.transport, "info"));
            badges.append(pill(dev.state === "device" ? "READY" : dev.state.toUpperCase(), dev.state === "device" ? "ok" : "warn"));
            head.append(el("strong", "", `📱 ${dev.model}`), badges);

            const subParts = [`Serial: ${dev.serial}`];
            if (dev.androidVersion) subParts.push(`Android ${dev.androidVersion}`);
            if (dev.ipAddress) subParts.push(`IP ${dev.ipAddress}`);
            if (dev.storageSummary) subParts.push(`Storage: ${dev.storageSummary}`);
            card.append(head, el("div", "mod-card-sub", subParts.join(" · ")));

            if (dev.batteryPercent != null) {
                const tempTxt = dev.batteryTempC != null ? ` · ${dev.batteryTempC.toFixed(1)} °C` : "";
                const chgTxt = dev.charging ? " ⚡ Charging" : "";
                const batRow = el("div", "mod-card-sub", `🔋 Battery: ${dev.batteryPercent}%${chgTxt}${tempTxt}`);
                const bar = el("div", "gp-bat-bar");
                const fill = el("div", "gp-bat-fill" + (dev.batteryPercent <= 15 ? " is-low" : dev.batteryPercent <= 35 ? " is-warn" : ""));
                fill.style.width = `${Math.max(4, Math.min(100, dev.batteryPercent))}%`;
                bar.append(fill);
                card.append(batRow, bar);
            }

            if (dev.state === "device") {
                const acts = el("div", "panel-actions");
                const mirrorBtn = el("button", "console-clear-btn btn-accent-action", "🖥️ Mirror Screen");
                mirrorBtn.type = "button";
                mirrorBtn.addEventListener("click", () => {
                    void runAction({
                        kind: "mirror_screen",
                        serial: dev.serial,
                        stay_awake: Boolean(byId("pl-opt-awake")?.checked),
                        turn_screen_off: Boolean(byId("pl-opt-screenoff")?.checked),
                        max_fps: Number(byId("pl-opt-fps")?.value || 60),
                    });
                });
                const shotBtn = el("button", "console-clear-btn", "📸 Screenshot");
                shotBtn.type = "button";
                shotBtn.addEventListener("click", () => void runAction({ kind: "take_screenshot", serial: dev.serial }));
                acts.append(mirrorBtn, shotBtn);

                if (dev.transport === "USB") {
                    const wifiBtn = el("button", "console-clear-btn", "📶 Switch to Wi-Fi");
                    wifiBtn.type = "button";
                    wifiBtn.title = "Enable Wireless ADB on port 5555 so you can unplug USB";
                    wifiBtn.addEventListener("click", async () => {
                        await runAction({ kind: "enable_tcpip", serial: dev.serial });
                        if (dev.ipAddress) {
                            const connInp = byId("pl-connect-addr");
                            if (connInp) connInp.value = `${dev.ipAddress}:5555`;
                            const wcard = byId("pl-wireless-card");
                            if (wcard) wcard.hidden = false;
                        }
                    });
                    acts.append(wifiBtn);
                } else {
                    const discBtn = el("button", "console-clear-btn btn-danger", "🔌 Disconnect");
                    discBtn.type = "button";
                    discBtn.addEventListener("click", () => void runAction({ kind: "disconnect_device", addr: dev.serial }, true));
                    acts.append(discBtn);
                }
                card.append(acts);

                const remote = el("div", "pl-remote-row");
                const keys = [
                    ["⏯", "play_pause", "Play / Pause"],
                    ["⏮", "prev", "Previous Track"],
                    ["⏭", "next", "Next Track"],
                    ["🔉", "vol_down", "Volume Down"],
                    ["🔊", "vol_up", "Volume Up"],
                    ["⏻", "wake", "Wake Screen"],
                    ["🏠", "home", "Home"],
                    ["◀", "back", "Back"]
                ];
                for (const [glyph, key, title] of keys) {
                    const kb = el("button", "console-clear-btn", glyph);
                    kb.type = "button";
                    kb.title = title;
                    kb.addEventListener("click", () => void runAction({ kind: "media_control", serial: dev.serial, key }));
                    remote.append(kb);
                }
                card.append(remote);

                const pushForm = el("form", "pl-push-form");
                const pathInp = el("input", "tab-search-input flex-fill");
                pathInp.placeholder = "Local file path to send to phone (/sdcard/Download/)…";
                const pushBtn = el("button", "console-clear-btn", "📤 Send File");
                pushBtn.type = "submit";
                pushForm.addEventListener("submit", (ev) => {
                    ev.preventDefault();
                    const lp = pathInp.value.trim();
                    if (!lp) return;
                    void runAction({ kind: "push_file", serial: dev.serial, local_path: lp });
                });
                pushForm.append(pathInp, pushBtn);
                card.append(pushForm);
            } else if (dev.state === "unauthorized") {
                card.append(el("div", "mod-card-sub", "⚠ Check your phone screen and tap 'Allow USB Debugging' to authorize this PC."));
            }
            grid.append(card);
        }
    }

    async function loadSnapshot() {
        if (loading) return;
        loading = true;
        show("pl-status", "Scanning connected Android devices via ADB…");
        try {
            snap = await invoke("phone_link_snapshot");
            render();
        } catch (err) {
            show("pl-status", String(err));
        } finally {
            loading = false;
        }
    }

    byId("pl-refresh-btn")?.addEventListener("click", () => void loadSnapshot());
    byId("pl-wireless-toggle")?.addEventListener("click", () => {
        const card = byId("pl-wireless-card");
        if (card) card.hidden = !card.hidden;
    });
    byId("pl-winphone-btn")?.addEventListener("click", () => void runAction({ kind: "open_windows_phone_link" }));
    byId("pl-pair-form")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        const addr = byId("pl-pair-addr")?.value.trim() || "";
        const code = byId("pl-pair-code")?.value.trim() || "";
        void runAction({ kind: "wireless_pair", addr, code }, true);
    });
    byId("pl-connect-form")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        const addr = byId("pl-connect-addr")?.value.trim() || "";
        void runAction({ kind: "wireless_connect", addr }, true);
    });

    return {
        show() { return loadSnapshot(); },
        leave() {}
    };
}
