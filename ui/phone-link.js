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
    let selectedSerial = "";
    let activeHubTab = "notifs";
    let lastNotifications = [];
    let contacts = [];
    let threads = [];
    let activeThreadKey = "";
    let notifsLoadedFor = "";
    let smsLoadedFor = "";
    let autoRefreshTimer = 0;
    let smsWatchTimer = 0;
    let smsWatchInFlight = false;
    let lastSmsFingerprint = "";
    let justSentAt = 0;
    let activeThreadLoadingId = "";

    function fmtTimeMs(ms) {
        if (!ms) return "";
        try {
            return new Date(Number(ms)).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
        } catch {
            return "";
        }
    }

    function normalizePhoneKey(raw) {
        const digits = String(raw || "").replace(/\D/g, "");
        return digits.length >= 7 ? digits.slice(-10) : String(raw || "").trim().toLowerCase();
    }

    function findContactMatch(address) {
        const key = normalizePhoneKey(address);
        if (!key) return null;
        return contacts.find((c) =>
            normalizePhoneKey(c.phone) === key
            || c.name.trim().toLowerCase() === String(address || "").trim().toLowerCase()
        ) || null;
    }

    function mirrorOptions() {
        return {
            stay_awake: Boolean(byId("pl-opt-awake")?.checked),
            turn_screen_off: Boolean(byId("pl-opt-screenoff")?.checked),
            max_fps: Number(byId("pl-opt-fps")?.value || 60),
        };
    }

    async function runJsonAction(action) {
        try {
            const raw = await invoke("phone_link_action", { action });
            return typeof raw === "string" ? JSON.parse(raw) : raw;
        } catch (err) {
            const msg = String(err);
            show("pl-status", msg);
            toast(msg, "crit", 4500);
            return null;
        }
    }

    function stopAutoRefresh() {
        if (autoRefreshTimer) {
            clearInterval(autoRefreshTimer);
            autoRefreshTimer = 0;
        }
    }

    function stopSmsWatcher() {
        if (smsWatchTimer) {
            clearInterval(smsWatchTimer);
            smsWatchTimer = 0;
        }
    }

    function startSmsWatcher() {
        stopSmsWatcher();
        if (!selectedSerial) return;
        smsWatchTimer = setInterval(async () => {
            if (smsWatchInFlight || !selectedSerial || activeHubTab !== "sms" || byId("viewPhoneLinkPanel")?.hidden) {
                return;
            }
            smsWatchInFlight = true;
            try {
                const raw = await invoke("phone_link_action", {
                    action: { kind: "poll_sms_fingerprint", serial: selectedSerial }
                });
                const res = typeof raw === "string" ? JSON.parse(raw) : raw;
                const fp = res?.fingerprint || "";
                if (!fp) return;
                if (!lastSmsFingerprint) {
                    lastSmsFingerprint = fp;
                    return;
                }
                if (fp !== lastSmsFingerprint) {
                    const prevTop = threads[0]?.key || "";
                    lastSmsFingerprint = fp;
                    await loadSmsAndContacts(true);
                    const activeThread = threads.find((x) => x.key === activeThreadKey);
                    if (activeThread?.threadId) {
                        await loadThreadMessages(activeThread, true);
                    }
                    const newest = threads[0];
                    const streamerOn = document.documentElement.dataset.streamerMode === "on";
                    if (newest && Date.now() - justSentAt > 6000) {
                        if (streamerOn) {
                            toast("💬 New Phone Link message", "info", 3400);
                        } else if (newest.key !== prevTop) {
                            toast(`💬 New message from ${newest.title}`, "info", 3800);
                        } else {
                            toast(`💬 New message in ${newest.title}`, "info", 3200);
                        }
                    }
                }
            } catch {
                // Silent background watch; manual Refresh surfaces errors.
            } finally {
                smsWatchInFlight = false;
            }
        }, 3000);
    }

    function syncAutoRefresh() {
        stopAutoRefresh();
        const wantNotifs = Boolean(byId("pl-notifs-auto")?.checked);
        if (!wantNotifs) return;
        autoRefreshTimer = setInterval(() => {
            if (!selectedSerial || byId("viewPhoneLinkPanel")?.hidden) return;
            if (activeHubTab === "notifs" && wantNotifs) void loadNotifications(true);
        }, 10000);
    }

    function setHubTab(tab) {
        activeHubTab = tab;
        for (const btn of document.querySelectorAll("[data-pl-tab]")) {
            btn.classList.toggle("active", btn.dataset.plTab === tab);
        }
        const pNotifs = byId("pl-pane-notifs");
        const pSms = byId("pl-pane-sms");
        const pClip = byId("pl-pane-clip");
        if (pNotifs) pNotifs.hidden = tab !== "notifs";
        if (pSms) pSms.hidden = tab !== "sms";
        if (pClip) pClip.hidden = tab !== "clip";

        if (selectedSerial) {
            if (tab === "notifs" && notifsLoadedFor !== selectedSerial) void loadNotifications();
            if (tab === "sms") {
                if (smsLoadedFor !== selectedSerial) void loadSmsAndContacts();
                startSmsWatcher();
            } else {
                stopSmsWatcher();
            }
        } else {
            stopSmsWatcher();
        }
    }

    function syncHubDevices() {
        const card = byId("pl-hub-card");
        const sel = byId("pl-hub-device");
        if (!card || !sel) return;
        const ready = (snap?.devices || []).filter((d) => d.state === "device");
        if (!ready.length) {
            card.hidden = true;
            selectedSerial = "";
            stopAutoRefresh();
            stopSmsWatcher();
            return;
        }
        card.hidden = false;
        const prevSerial = selectedSerial;
        if (!ready.some((d) => d.serial === selectedSerial)) {
            selectedSerial = ready[0].serial;
        }
        sel.replaceChildren();
        for (const d of ready) {
            const opt = document.createElement("option");
            opt.value = d.serial;
            opt.textContent = `${d.model} (${d.transport})`;
            if (d.serial === selectedSerial) opt.selected = true;
            sel.append(opt);
        }
        if (selectedSerial !== prevSerial) {
            lastSmsFingerprint = "";
            if (activeHubTab === "notifs" && notifsLoadedFor !== selectedSerial) void loadNotifications();
            if (activeHubTab === "sms" && smsLoadedFor !== selectedSerial) void loadSmsAndContacts();
        }
        syncAutoRefresh();
        if (activeHubTab === "sms") startSmsWatcher();
        else stopSmsWatcher();
    }

    function renderNotifications() {
        const list = byId("pl-notifs-list");
        const status = byId("pl-notifs-status");
        if (!list) return;
        const showOngoing = Boolean(byId("pl-notifs-ongoing")?.checked);
        const visible = lastNotifications.filter((n) => showOngoing || !n.ongoing);
        if (status) {
            status.textContent = lastNotifications.length
                ? `Showing ${visible.length} of ${lastNotifications.length} active notification(s).`
                : "No active notifications returned.";
        }
        list.replaceChildren();
        if (!visible.length) {
            list.append(el("div", "mod-card-sub", "Nothing to display (try toggling 'Show Ongoing' or refreshing)."));
            return;
        }
        for (const n of visible) {
            const card = el("div", "mod-card");
            const head = el("div", "mod-card-head");
            const badges = el("span", "panel-actions");
            if (n.ongoing) badges.append(pill("Ongoing", "info"));
            if (n.postTimeMs) badges.append(el("span", "mod-card-sub", fmtTimeMs(n.postTimeMs)));
            head.append(el("strong", "", n.appName || n.package), badges);
            card.append(head);
            if (n.title) card.append(el("div", "", n.title));
            if (n.text) card.append(el("div", "mod-card-sub", n.text));
            if (n.subText) card.append(el("div", "mod-card-sub mod-mono", n.subText));
            list.append(card);
        }
    }

    async function loadNotifications(silent = false) {
        if (!selectedSerial) return !silent && toast("Connect an authorized Android device first.", "warn");
        if (!silent) show("pl-notifs-status", "Fetching notifications from Android…");
        const res = await runJsonAction({ kind: "fetch_notifications", serial: selectedSerial });
        if (!res) return;
        notifsLoadedFor = selectedSerial;
        lastNotifications = Array.isArray(res.notifications) ? res.notifications : [];
        renderNotifications();
    }

    function resolveDisplayName(addr) {
        const contact = findContactMatch(addr);
        return contact ? contact.name : (addr || "Unknown");
    }

    function buildThreads(phoneThreads, smsList, notifList) {
        if (Array.isArray(phoneThreads) && phoneThreads.length > 0) {
            const byTid = new Map();
            for (const m of (smsList || [])) {
                if (!m.threadId) continue;
                if (!byTid.has(m.threadId)) byTid.set(m.threadId, []);
                byTid.get(m.threadId).push(m);
            }
            const prevMessagesByKey = new Map(threads.map((t) => [t.key, t.messages]));
            return phoneThreads.map((pt) => {
                const key = `tid:${pt.threadId}`;
                const addrs = Array.isArray(pt.addresses) ? pt.addresses : [];
                const names = addrs.map(resolveDisplayName).filter(Boolean);
                const title = names.length ? names.join(", ") : `Thread ${pt.threadId}`;
                const primaryPhone = addrs.find((a) => /\d{3,}/.test(a)) || addrs[0] || "";
                const loaded = byTid.get(pt.threadId) || [];
                const existing = prevMessagesByKey.get(key) || [];
                const messages = existing.length >= loaded.length ? existing : loaded;
                messages.sort((a, b) => (a.dateMs || 0) - (b.dateMs || 0));
                const isMms = pt.source === "mms" || messages.some((m) => m.source === "mms");
                return {
                    key,
                    threadId: pt.threadId,
                    title,
                    addresses: addrs,
                    phone: primaryPhone,
                    snippet: pt.snippet || (messages[messages.length - 1]?.body || ""),
                    appName: isMms ? "RCS / MMS" : "SMS",
                    source: isMms ? "mms" : "sms",
                    messages,
                    latestMs: pt.dateMs || 0
                };
            });
        }

        const map = new Map();
        const combined = [...(smsList || []), ...(notifList || [])];
        for (const m of combined) {
            const contact = findContactMatch(m.address);
            const displayName = contact ? contact.name : (m.address || m.appName || "Unknown");
            const key = contact ? `c:${normalizePhoneKey(contact.phone)}` : `a:${normalizePhoneKey(m.address || displayName)}`;
            if (!map.has(key)) {
                map.set(key, {
                    key,
                    threadId: m.threadId || "",
                    title: displayName,
                    addresses: m.address ? [m.address] : [],
                    phone: contact ? contact.phone : (/\d{3,}/.test(m.address || "") ? m.address : ""),
                    snippet: "",
                    appName: m.appName || (m.source === "sms" ? "SMS" : "Notification"),
                    source: m.source || "sms",
                    messages: [],
                    latestMs: 0
                });
            }
            const t = map.get(key);
            t.messages.push(m);
            if ((m.dateMs || 0) > t.latestMs) t.latestMs = m.dateMs || 0;
        }
        const arr = [...map.values()];
        for (const t of arr) {
            t.messages.sort((a, b) => (a.dateMs || 0) - (b.dateMs || 0));
            t.snippet = t.messages[t.messages.length - 1]?.body || "";
        }
        arr.sort((a, b) => b.latestMs - a.latestMs);
        return arr;
    }

    async function loadThreadMessages(thread, silent = false) {
        if (!selectedSerial || !thread?.threadId) return;
        if (!silent) activeThreadLoadingId = thread.threadId;
        const res = await runJsonAction({
            kind: "fetch_thread",
            serial: selectedSerial,
            thread_id: thread.threadId,
            limit: 80
        });
        if (activeThreadLoadingId === thread.threadId) activeThreadLoadingId = "";
        if (!res || !Array.isArray(res.messages)) return;
        const target = threads.find((t) => t.threadId === thread.threadId);
        if (target) {
            target.messages = res.messages;
            const last = res.messages[res.messages.length - 1];
            if (last?.body && !target.snippet) target.snippet = last.body;
            if (target.messages.some((m) => m.source === "mms")) {
                target.source = "mms";
                target.appName = "RCS / MMS";
            }
            if (target.key === activeThreadKey) renderThreadView();
        }
    }

    function renderThreadView() {
        const titleEl = byId("pl-sms-thread-title");
        const badgeEl = byId("pl-sms-thread-badge");
        const threadEl = byId("pl-sms-thread");
        const phoneInp = byId("pl-sms-phone");
        if (!threadEl) return;

        const t = threads.find((x) => x.key === activeThreadKey) || null;
        if (!t) {
            if (titleEl) titleEl.textContent = "New Message";
            if (badgeEl) {
                badgeEl.className = "diag-pill diag-neutral";
                badgeEl.textContent = "New";
            }
            threadEl.replaceChildren(
                el("div", "mod-card-sub", "Select a conversation or contact on the left, or enter a recipient number below.")
            );
            return;
        }

        if (titleEl) titleEl.textContent = t.phone && t.phone !== t.title ? `${t.title} · ${t.phone}` : t.title;
        if (badgeEl) {
            badgeEl.className = "diag-pill " + (t.source === "sms" ? "diag-ok" : t.source === "mms" ? "task-proto-tcp" : "diag-neutral");
            badgeEl.textContent = t.source === "sms" ? "SMS" : t.appName;
        }
        if (phoneInp && t.phone) phoneInp.value = t.phone;

        threadEl.replaceChildren();
        if (!t.messages.length) {
            threadEl.append(el("div", "mod-card-sub", activeThreadLoadingId === t.threadId ? "Loading conversation…" : "No text messages loaded in this thread yet."));
            return;
        }
        for (const m of t.messages) {
            const bubble = el("div", "pl-bubble " + (m.direction === "sent" ? "is-sent" : "is-inbox"));
            bubble.append(el("div", "", m.body || "(no text)"));
            const metaParts = [];
            if (m.direction === "sent") metaParts.push("Sent");
            else if (m.source === "notification") metaParts.push(`${m.appName || "App"} notification`);
            else if (m.source === "mms") metaParts.push("RCS / MMS");
            else metaParts.push("Received");
            if (m.dateMs) metaParts.push(fmtTimeMs(m.dateMs));
            bubble.append(el("div", "pl-bubble-meta", metaParts.join(" · ")));
            threadEl.append(bubble);
        }
        threadEl.scrollTop = threadEl.scrollHeight;
    }

    function renderConversationsAndContacts() {
        const convWrap = byId("pl-sms-convs");
        const contactWrap = byId("pl-sms-contacts");
        if (convWrap) {
            convWrap.replaceChildren();
            if (!threads.length) {
                convWrap.append(el("div", "mod-card-sub", "No active text threads or message notifications yet."));
            } else {
                for (const t of threads) {
                    const item = el("button", "pl-sms-conv-item" + (t.key === activeThreadKey ? " is-active" : ""));
                    item.type = "button";
                    const top = el("div", "pl-sms-conv-top");
                    top.append(
                        el("strong", "", t.title),
                        pill(t.source === "sms" ? "SMS" : t.appName, t.source === "sms" ? "ok" : "info")
                    );
                    const preview = t.snippet || t.messages[t.messages.length - 1]?.body || "";
                    item.append(top, el("div", "pl-sms-conv-preview", preview));
                    item.addEventListener("click", () => {
                        activeThreadKey = t.key;
                        renderConversationsAndContacts();
                        renderThreadView();
                        if (t.threadId) void loadThreadMessages(t);
                        if (!t.phone) byId("pl-sms-phone")?.focus();
                        else byId("pl-sms-body")?.focus();
                    });
                    convWrap.append(item);
                }
            }
        }

        if (contactWrap) {
            contactWrap.replaceChildren();
            if (!contacts.length) {
                contactWrap.append(el("div", "mod-card-sub", "Save frequent recipients below for 1-click messaging."));
            } else {
                for (const c of contacts) {
                    const row = el("div", "pl-contact-row");
                    const btn = el("button", "pl-sms-conv-item", "");
                    btn.type = "button";
                    btn.style.flex = "1 1 auto";
                    const top = el("div", "pl-sms-conv-top");
                    top.append(
                        el("strong", "", c.name),
                        el("span", "mod-card-sub mod-mono", c.phone)
                    );
                    btn.append(top);
                    btn.addEventListener("click", () => {
                        const phoneInp = byId("pl-sms-phone");
                        if (phoneInp) phoneInp.value = c.phone;
                        const cKey = normalizePhoneKey(c.phone);
                        const match = threads.find((t) =>
                            normalizePhoneKey(t.phone) === cKey
                            || (Array.isArray(t.addresses) && t.addresses.some((a) => normalizePhoneKey(a) === cKey))
                        );
                        activeThreadKey = match ? match.key : "";
                        renderConversationsAndContacts();
                        renderThreadView();
                        if (match?.threadId) {
                            void loadThreadMessages(match);
                        } else if (!match) {
                            const titleEl = byId("pl-sms-thread-title");
                            if (titleEl) titleEl.textContent = `${c.name} · ${c.phone}`;
                        }
                        byId("pl-sms-body")?.focus();
                    });
                    row.append(btn);
                    if (c.source === "saved") {
                        const del = el("button", "console-clear-btn btn-danger", "✕");
                        del.type = "button";
                        del.title = `Remove ${c.name}`;
                        del.addEventListener("click", async () => {
                            const res = await runJsonAction({ kind: "delete_contact", phone: c.phone });
                            if (res && Array.isArray(res.contacts)) {
                                contacts = res.contacts;
                                renderConversationsAndContacts();
                            }
                        });
                        row.append(del);
                    }
                    contactWrap.append(row);
                }
            }
        }
    }

    async function loadSmsAndContacts(silent = false) {
        if (!selectedSerial) return !silent && toast("Connect an authorized Android device first.", "warn");
        if (!silent) show("pl-sms-status", "Syncing conversations & contacts from phone…");
        const [smsRes, contactsRes] = await Promise.all([
            runJsonAction({ kind: "fetch_sms", serial: selectedSerial, limit: 100 }),
            runJsonAction({ kind: "fetch_contacts", serial: selectedSerial })
        ]);
        smsLoadedFor = selectedSerial;
        if (contactsRes && Array.isArray(contactsRes.contacts)) {
            contacts = contactsRes.contacts;
            const hint = byId("pl-contacts-hint");
            if (hint) {
                hint.textContent = contactsRes.adbContactsBlocked ? "Saved locally" : `${contacts.length} loaded`;
            }
        }
        if (smsRes) {
            if (smsRes.fingerprint) lastSmsFingerprint = smsRes.fingerprint;
            threads = buildThreads(smsRes.threads, smsRes.messages, smsRes.notificationMessages);
            if (activeThreadKey && !threads.some((t) => t.key === activeThreadKey)) {
                activeThreadKey = "";
            }
            if (!activeThreadKey && threads.length) {
                activeThreadKey = threads[0].key;
            }
            show("pl-sms-status", smsRes.note || "");
        }
        renderConversationsAndContacts();
        renderThreadView();
        const active = threads.find((t) => t.key === activeThreadKey);
        if (active?.threadId && (!silent || !active.messages.length)) {
            void loadThreadMessages(active, silent);
        }
    }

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
            syncHubDevices();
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
                    void runAction({ kind: "mirror_screen", serial: dev.serial, ...mirrorOptions() });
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
        syncHubDevices();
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
    byId("pl-hub-device")?.addEventListener("change", (ev) => {
        selectedSerial = ev.target.value || "";
        notifsLoadedFor = "";
        smsLoadedFor = "";
        if (activeHubTab === "notifs") void loadNotifications();
        if (activeHubTab === "sms") void loadSmsAndContacts();
    });
    for (const btn of document.querySelectorAll("[data-pl-tab]")) {
        btn.addEventListener("click", () => setHubTab(btn.dataset.plTab || "notifs"));
    }
    byId("pl-notifs-load")?.addEventListener("click", () => void loadNotifications());
    byId("pl-notifs-ongoing")?.addEventListener("change", renderNotifications);
    byId("pl-notifs-auto")?.addEventListener("change", syncAutoRefresh);
    byId("pl-sms-load")?.addEventListener("click", () => void loadSmsAndContacts());
    byId("pl-sms-mirror-app")?.addEventListener("click", () => {
        if (!selectedSerial) return toast("Connect an authorized Android device first.", "warn");
        void runAction({ kind: "mirror_messages_app", serial: selectedSerial, ...mirrorOptions() });
    });
    byId("pl-sms-web")?.addEventListener("click", () => void runAction({ kind: "open_google_messages_web" }));
    byId("pl-sms-new")?.addEventListener("click", () => {
        activeThreadKey = "";
        const phoneInp = byId("pl-sms-phone");
        if (phoneInp) {
            phoneInp.value = "";
            phoneInp.focus();
        }
        renderConversationsAndContacts();
        renderThreadView();
    });
    byId("pl-contact-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        const name = byId("pl-contact-name")?.value.trim() || "";
        const phone = byId("pl-contact-phone")?.value.trim() || "";
        if (!name || !phone) return;
        const res = await runJsonAction({ kind: "save_contact", name, phone });
        if (res && Array.isArray(res.contacts)) {
            contacts = res.contacts;
            toast(res.message || `Saved ${name}.`, "ok");
            const ni = byId("pl-contact-name");
            const pi = byId("pl-contact-phone");
            if (ni) ni.value = "";
            if (pi) pi.value = "";
            renderConversationsAndContacts();
        }
    });
    byId("pl-sms-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!selectedSerial) return toast("Connect an authorized Android device first.", "warn");
        const phone = byId("pl-sms-phone")?.value.trim() || "";
        const bodyInp = byId("pl-sms-body");
        const body = bodyInp?.value.trim() || "";
        if (!phone || !body) return;
        const sendBtn = byId("pl-sms-send-btn");
        if (sendBtn) {
            sendBtn.disabled = true;
            sendBtn.textContent = "Sending…";
        }
        try {
            const res = await runJsonAction({ kind: "send_sms", serial: selectedSerial, phone, body });
            if (res?.sent) {
                if (bodyInp) bodyInp.value = "";
                justSentAt = Date.now();
                toast(res.message || "Sent message.", "ok");
                show("pl-sms-status", res.message || "Sent message.");
                await loadSmsAndContacts(true);
                const pKey = normalizePhoneKey(phone);
                const match = threads.find((t) =>
                    normalizePhoneKey(t.phone) === pKey
                    || (Array.isArray(t.addresses) && t.addresses.some((a) => normalizePhoneKey(a) === pKey))
                );
                if (match) {
                    activeThreadKey = match.key;
                    renderConversationsAndContacts();
                    await loadThreadMessages(match, true);
                }
            } else if (res) {
                toast(res.message || "Opened message draft on phone.", "warn", 4500);
                show("pl-sms-status", res.message || "Opened message draft on phone.");
            }
        } finally {
            if (sendBtn) {
                sendBtn.disabled = false;
                sendBtn.textContent = "➤ Send";
            }
        }
    });
    byId("pl-clip-push-pc")?.addEventListener("click", async () => {
        if (!selectedSerial) return toast("Connect an authorized Android device first.", "warn");
        const res = await runJsonAction({ kind: "push_clipboard", serial: selectedSerial, text: null });
        if (res) {
            toast(res.message || "Pushed clipboard to Android.", "ok");
            show("pl-status", res.message || "Pushed clipboard to Android.");
            show("pl-clip-preview", res.preview ? `Sent to Android:\n${res.preview}` : "");
        }
    });
    byId("pl-clip-pull-phone")?.addEventListener("click", async () => {
        if (!selectedSerial) return toast("Connect an authorized Android device first.", "warn");
        const res = await runJsonAction({ kind: "pull_clipboard", serial: selectedSerial });
        if (res) {
            toast(res.message || "Pulled Android clipboard to PC.", "ok");
            show("pl-status", res.message || "Pulled Android clipboard to PC.");
            show("pl-clip-preview", res.text ? `Copied to Windows clipboard:\n${res.text}` : "");
        }
    });
    byId("pl-clip-form")?.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!selectedSerial) return toast("Connect an authorized Android device first.", "warn");
        const txt = byId("pl-clip-input")?.value || "";
        if (!txt.trim()) return;
        const res = await runJsonAction({ kind: "push_clipboard", serial: selectedSerial, text: txt });
        if (res) {
            toast(res.message || "Pushed text to Android clipboard.", "ok");
            show("pl-clip-preview", res.preview ? `Sent to Android:\n${res.preview}` : "");
            const inp = byId("pl-clip-input");
            if (inp) inp.value = "";
        }
    });

    return {
        show() {
            syncAutoRefresh();
            if (activeHubTab === "sms" && selectedSerial) startSmsWatcher();
            return loadSnapshot();
        },
        leave() {
            stopAutoRefresh();
            stopSmsWatcher();
        }
    };
}
