(() => {
    "use strict";

    const MASK_USER = "$1•••";
    const MASK_IP = "•••.•••.•••.•••";
    const MASK_IPV6 = "••••::••••";
    const MASK_MAC = "••:••:••:••:••:••";
    const MASK_EMAIL = "•••@•••";
    const MASK_HOST = "DESKTOP-••••••";
    const MASK_RUSTDESK = "••• ••• •••";

    const SKIP_TAGS = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "TEXTAREA"]);
    const originalText = new WeakMap();
    const lastRedactedText = new WeakMap();
    const trackedNodes = new Set();

    let knownHost = "";
    let knownHostRe = null;
    let bodyObserver = null;
    let rafPending = false;
    let isApplying = false;

    function isStreamerMode() {
        return document.documentElement.dataset.streamerMode === "on";
    }

    function captureHostName() {
        if (isStreamerMode()) return;
        const el = document.getElementById("lblHostName");
        const val = el?.textContent?.trim();
        if (!val || val === "—" || val === "Unavailable" || val === MASK_HOST || val.length < 2) return;
        if (val !== knownHost) {
            knownHost = val;
            const escaped = val.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
            knownHostRe = new RegExp(`\\b${escaped}\\b`, "gi");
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

        // Local PC hostname
        if (knownHostRe) {
            out = out.replace(knownHostRe, MASK_HOST);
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
                captureHostName();
            }
        } finally {
            isApplying = false;
        }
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
            characterData: true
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

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", initObservers, { once: true });
    } else {
        initObservers();
    }
})();
