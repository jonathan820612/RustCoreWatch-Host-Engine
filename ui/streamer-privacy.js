(() => {
    "use strict";

    const MASK_USER = "$1•••";
    const MASK_IP = "•••.•••.•••.•••";
    const MASK_IPV6 = "••••::••••";
    const MASK_MAC = "••:••:••:••:••:••";
    const MASK_EMAIL = "•••@•••";
    const MASK_HOST = "DESKTOP-••••••";
    const MASK_RUSTDESK = "••• ••• •••";
    const MASK_DOMAIN = "••••.local";
    const MASK_PHONE = "(•••) •••-••••";
    const GENERIC_USERNAMES = new Set(["admin", "administrator", "user", "guest", "system", "default", "owner", "local", "public"]);

    const SKIP_TAGS = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "TEXTAREA"]);
    const originalText = new WeakMap();
    const lastRedactedText = new WeakMap();
    const trackedNodes = new Set();
    const originalTitle = new WeakMap();
    const lastRedactedTitle = new WeakMap();
    const trackedTitleEls = new Set();

    let knownHost = "";
    let knownHostRe = null;
    const knownUsers = new Set();
    let knownUserDomainRe = null;
    let knownUserBareRe = null;
    let bodyObserver = null;
    let rafPending = false;
    let isApplying = false;

    function isStreamerMode() {
        return document.documentElement.dataset.streamerMode === "on";
    }

    function escapeRegex(s) {
        return String(s).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    }

    function rebuildUserRegexes() {
        const all = [...knownUsers];
        if (!all.length) {
            knownUserDomainRe = null;
            knownUserBareRe = null;
            return;
        }
        const allPat = all.map(escapeRegex).join("|");
        knownUserDomainRe = new RegExp(`([A-Za-z0-9._-]+\\\\)(?:${allPat})\\b`, "gi");
        const bare = all.filter((u) => !GENERIC_USERNAMES.has(u.toLowerCase()));
        knownUserBareRe = bare.length ? new RegExp(`\\b(?:${bare.map(escapeRegex).join("|")})\\b`, "gi") : null;
    }

    function registerIdentity({ hostname, usernames } = {}) {
        let changed = false;
        if (typeof hostname === "string") {
            const val = hostname.trim();
            if (val && val !== "—" && val !== "Unavailable" && val !== MASK_HOST && val.length >= 2 && val !== knownHost) {
                knownHost = val;
                knownHostRe = new RegExp(`\\b${escapeRegex(val)}\\b`, "gi");
                changed = true;
            }
        }
        if (Array.isArray(usernames)) {
            let usersChanged = false;
            for (const raw of usernames) {
                const u = String(raw || "").trim();
                if (u.length >= 3 && u !== "—" && u !== "Unavailable" && !knownUsers.has(u)) {
                    knownUsers.add(u);
                    usersChanged = true;
                }
            }
            if (usersChanged) {
                rebuildUserRegexes();
                changed = true;
            }
        }
        if (changed && isStreamerMode()) scheduleRedaction();
    }

    function captureHostName() {
        if (isStreamerMode()) return;
        const el = document.getElementById("lblHostName");
        const val = el?.textContent?.trim();
        if (!val || val === "—" || val === "Unavailable" || val === MASK_HOST || val.length < 2) return;
        if (val !== knownHost) {
            knownHost = val;
            knownHostRe = new RegExp(`\\b${escapeRegex(val)}\\b`, "gi");
        }
    }

    function redactIpv4(text) {
        return text.replace(/\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b/g, (m, a, b, c, d, offset, full) => {
            const oa = Number(a), ob = Number(b), oc = Number(c), od = Number(d);
            if (oa > 255 || ob > 255 || oc > 255 || od > 255) return m;
            if (m === "127.0.0.1" || m === "0.0.0.0") return m;
            if (offset > 0) {
                const prevChar = full[offset - 1];
                if (prevChar === "v" || prevChar === "V" || prevChar === ".") return m;
            }
            const prefix = full.slice(Math.max(0, offset - 14), offset);
            if (/(?:build|windows|version|ver|os)\s*$/i.test(prefix)) return m;
            return MASK_IP;
        });
    }

    function redactPhones(text, kind) {
        let out = text;
        // Explicit international (+1 555-123-4567, +44 7700 900123) or parenthesized area code ((555) 123-4567)
        out = out.replace(/(?:\+\d{1,3}[\s.-]?)?\(\d{3}\)[\s.-]?\d{3}[\s.-]?\d{4}\b/g, MASK_PHONE);
        out = out.replace(/(?<!\w)\+\d{1,3}[\s.-]\d{2,4}[\s.-]\d{3,4}(?:[\s.-]\d{2,4})?\b/g, MASK_PHONE);
        // Plain NNN-NNN-NNNN (not preceded by digit/dash so UUIDs/dates stay intact)
        out = out.replace(/(?<![A-Za-z0-9-])\d{3}-\d{3}-\d{4}(?![A-Za-z0-9-])/g, MASK_PHONE);
        if (kind === "phone") {
            out = out.replace(/(?<!\w)\+?\d{10,15}(?!\w)/g, MASK_PHONE);
        }
        return out;
    }

    function cwCensor(text, kind = "auto") {
        if (typeof text !== "string" || !text) return text;
        captureHostName();
        let out = text;

        // Webhooks & Atlassian SaaS URLs
        out = out.replace(/https?:\/\/(?:canary\.|ptb\.)?discord(?:app)?\.com\/api\/webhooks\/[^\s"'<>]+/gi, "https://discord.com/api/webhooks/••••");
        out = out.replace(/https?:\/\/hooks\.slack\.com\/services\/[^\s"'<>]+/gi, "https://hooks.slack.com/services/••••");
        out = out.replace(/https?:\/\/[A-Za-z0-9.-]+\.atlassian\.net/gi, "https://••••.atlassian.net");

        // Local user profile paths (Windows & POSIX)
        out = out.replace(/((?:[A-Za-z]:)?[\\/]+Users[\\/]+)([^\\/\s"'<>|]+)/gi, MASK_USER);
        out = out.replace(/(\/(?:Users|home)\/)([^\\/\s"'<>|]+)/g, MASK_USER);

        // UNC network paths \\SERVER\Share
        out = out.replace(/(\\\\)([A-Za-z0-9._-]+)(\\[^\s"'<>|]+)/g, "$1•••••$3");

        // Emails
        out = out.replace(/\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b/g, MASK_EMAIL);

        // MAC addresses
        out = out.replace(/\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b/g, MASK_MAC);

        // Steam64 IDs
        out = out.replace(/\b7656119\d{10}\b/g, "7656119••••••••••");

        // Non-loopback IPv4 & link-local/global IPv6
        out = redactIpv4(out);
        out = out.replace(/\bfe80:[0-9a-fA-F:]+(?:%\d+)?\b/gi, MASK_IPV6);
        out = out.replace(/\b(?:[0-9a-fA-F]{1,4}:){3,7}[0-9a-fA-F]{1,4}\b/g, MASK_IPV6);

        // Private / local LAN domains (*.home, *.local, *.lan, *.internal, *.home.arpa, *.intranet, *.corp)
        out = out.replace(/\b(?:[A-Za-z0-9-]+\.)+(?:home\.arpa|home|local|lan|internal|intranet|corp)\b/gi, MASK_DOMAIN);

        // Phone numbers
        out = redactPhones(out, kind);

        // Local PC hostname
        if (knownHostRe) {
            out = out.replace(knownHostRe, MASK_HOST);
        }

        // Registered Windows usernames (DOMAIN\User always; bare names only for non-generic names)
        if (knownUserDomainRe) {
            out = out.replace(knownUserDomainRe, "$1•••");
        }
        if (knownUserBareRe) {
            out = out.replace(knownUserBareRe, "•••");
        }

        // RustDesk IDs when explicitly scoped
        if (kind === "rustdesk") {
            out = out.replace(/\b\d{1,3}(?: \d{3}){2,3}\b|\b\d{9,10}\b/g, MASK_RUSTDESK);
        }

        return out;
    }

    function shouldSkipElement(el) {
        if (!el) return true;
        if (SKIP_TAGS.has(el.tagName)) return true;
        if (el.closest("[data-no-censor='true'], [contenteditable='true']")) return true;
        return false;
    }

    function censorKindFor(el) {
        if (!el) return "auto";
        const scoped = el.closest("[data-censor-kind]");
        if (scoped) return scoped.dataset.censorKind || "auto";
        if (el.closest("#homelab-mesh-peers, #mesh-local-rustdesk-id")) return "rustdesk";
        if (el.closest("#viewPhoneLinkPanel")) return "phone";
        return "auto";
    }

    function walkTextNodes(root, fn) {
        if (!root) return;
        const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
            acceptNode(node) {
                const parent = node.parentElement;
                if (!parent || shouldSkipElement(parent)) return NodeFilter.FILTER_REJECT;
                if (!node.nodeValue || !node.nodeValue.trim()) return NodeFilter.FILTER_REJECT;
                return NodeFilter.FILTER_ACCEPT;
            }
        });
        let node;
        while ((node = walker.nextNode())) fn(node);
    }

    function scrubTitles(enabled) {
        if (enabled) {
            const els = document.body.querySelectorAll("[title]");
            for (const el of els) {
                if (shouldSkipElement(el)) continue;
                const current = el.getAttribute("title");
                if (!current) continue;
                const last = lastRedactedTitle.get(el);
                const raw = last !== undefined && current === last
                    ? (originalTitle.get(el) ?? current)
                    : current;
                let censored;
                if (el.closest('[data-sensitive="true"], .cw-sensitive')) {
                    censored = "Censored in Streamer Mode";
                } else {
                    const kind = /rustdesk/i.test(raw) ? "rustdesk" : censorKindFor(el);
                    censored = cwCensor(raw, kind);
                }
                if (censored !== raw) {
                    originalTitle.set(el, raw);
                    lastRedactedTitle.set(el, censored);
                    trackedTitleEls.add(el);
                    if (current !== censored) el.setAttribute("title", censored);
                } else if (last !== undefined && current === last) {
                    el.setAttribute("title", raw);
                    originalTitle.delete(el);
                    lastRedactedTitle.delete(el);
                    trackedTitleEls.delete(el);
                }
            }
        } else {
            for (const el of trackedTitleEls) {
                if (!el.isConnected) continue;
                const orig = originalTitle.get(el);
                const last = lastRedactedTitle.get(el);
                if (orig !== undefined && el.getAttribute("title") === last) {
                    el.setAttribute("title", orig);
                }
            }
            trackedTitleEls.clear();
        }
    }

    function applyRedaction(enabled) {
        if (!document.body) return;
        isApplying = true;
        try {
            if (enabled) {
                captureHostName();
                walkTextNodes(document.body, (node) => {
                    const current = node.nodeValue;
                    const last = lastRedactedText.get(node);
                    const raw = last !== undefined && current === last
                        ? (originalText.get(node) ?? current)
                        : current;
                    const censored = cwCensor(raw, censorKindFor(node.parentElement));
                    if (censored !== raw) {
                        originalText.set(node, raw);
                        lastRedactedText.set(node, censored);
                        trackedNodes.add(node);
                        if (current !== censored) node.nodeValue = censored;
                    } else if (last !== undefined && current === last) {
                        node.nodeValue = raw;
                        originalText.delete(node);
                        lastRedactedText.delete(node);
                        trackedNodes.delete(node);
                    }
                });
                scrubTitles(true);
            } else {
                for (const node of trackedNodes) {
                    if (!node.isConnected) continue;
                    const orig = originalText.get(node);
                    const last = lastRedactedText.get(node);
                    if (orig !== undefined && node.nodeValue === last) {
                        node.nodeValue = orig;
                    }
                }
                trackedNodes.clear();
                scrubTitles(false);
                captureHostName();
            }
        } finally {
            isApplying = false;
        }
        window.dispatchEvent(new CustomEvent("cw-streamer-mode-change", { detail: { enabled: Boolean(enabled) } }));
    }

    function scheduleRedaction() {
        if (rafPending || !isStreamerMode()) return;
        rafPending = true;
        requestAnimationFrame(() => {
            rafPending = false;
            if (isStreamerMode()) applyRedaction(true);
        });
    }

    function initObservers() {
        if (!document.body || bodyObserver) return;
        bodyObserver = new MutationObserver(() => {
            if (!isApplying && isStreamerMode()) scheduleRedaction();
        });
        bodyObserver.observe(document.body, {
            childList: true,
            subtree: true,
            characterData: true,
            attributes: true,
            attributeFilter: ["title"]
        });
        new MutationObserver(() => {
            applyRedaction(isStreamerMode());
        }).observe(document.documentElement, {
            attributes: true,
            attributeFilter: ["data-streamer-mode"]
        });
        if (isStreamerMode()) applyRedaction(true);
    }

    window.cwIsStreamerMode = isStreamerMode;
    window.cwCensor = cwCensor;
    window.cwApplyStreamerRedaction = applyRedaction;
    window.cwRegisterStreamerIdentity = registerIdentity;

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", initObservers, { once: true });
    } else {
        initObservers();
    }
})();
