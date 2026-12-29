"use strict";

function createNetworkView(invoke) {
    const view = byId("viewNetworkManagerPanel");
    const status = (message) => show("netManagerStatus", message);
    const panes = { adapters: "netSubAdapters", diagnostics: "netSubDiagnostics", wifiroutes: "netSubWifiRoutes", traffic: "netSubTraffic", hosts: "netSubHosts" };
    const subTabs = [...view.querySelectorAll("[data-netview]")];
    const probes = [...view.querySelectorAll("[data-diagnostic]")];
    const cards = byId("adapterInterfaceContainer");
    let selected = "adapters";
    let adaptersLoaded = false;
    let tablesLoaded = false;
    let busy = false;
    let gateway = "";
    let refreshSeq = 0;
    let inFlightRefresh = 0;
    let cachedTables = null;
    let routeFilter = "";
    let routeSort = { key: "metric", dir: 1 };
    let arpFilter = "";
    let arpSort = { key: "ip", dir: 1 };
    let dropoutTimer = 0;
    let netTabVisible = true;

    const viewMeta = {
        adapters: ["🔌 NETWORK ADAPTERS & IP", "Configure IPv4/DNS settings and inspect connected physical network adapters."],
        diagnostics: ["🧪 NETWORK DIAGNOSTICS", "Run ordered 4-stage connectivity checks, ping/trace/DNS probes, and dropout tracking."],
        wifiroutes: ["🌐 NETWORK ROUTES & ARP", "Inspect Wi-Fi interfaces, native IPv4 routing tables, and ARP neighbor entries."],
        traffic: ["📊 NETWORK TRAFFIC & FIREWALL", "Monitor per-application active connections and manage Windows Firewall rules."],
        hosts: ["📝 WINDOWS HOSTS FILE", "Edit Windows hosts entries safely with automatic backups and DNS cache flush."]
    };

    async function select(name) {
        netTabVisible = true;
        selected = name;
        const meta = viewMeta[name];
        if (meta) {
            const titleEl = byId("netManagerTitle");
            const introEl = byId("netManagerIntro");
            if (titleEl) titleEl.textContent = meta[0];
            if (introEl) introEl.textContent = meta[1];
        }
        for (const [key, id] of Object.entries(panes)) byId(id).hidden = key !== name;
        for (const button of subTabs) {
            const active = button.dataset.netview === name;
            button.classList.toggle("active", active);
            button.setAttribute("aria-pressed", String(active));
        }
        if (name === "adapters" && !adaptersLoaded || name === "wifiroutes" && !tablesLoaded) await refresh();
        if (name === "hosts") void loadHostsEditor();
        if (name === "diagnostics") void refreshDropoutStatus();
        if (name === "traffic") {
            void refreshTraffic();
            startTrafficPoll();
        } else {
            stopTrafficPoll();
        }
    }

    async function refresh() {
        const pane = selected;
        if (pane === "hosts") {
            await loadHostsEditor();
            return;
        }
        if (pane === "diagnostics") {
            status("Choose a host and run a diagnostic.");
            return;
        }
        const seq = ++refreshSeq;
        inFlightRefresh++;
        status(pane === "adapters" ? "Reading physical adapters…" : "Reading Wi-Fi, native IPv4 routes, and ARP neighbors…");
        const button = byId("refresh-network");
        button.disabled = true;
        try {
            if (pane === "adapters") {
                const data = await invoke("network_adapters");
                if (seq !== refreshSeq) return;
                cards.replaceChildren(...data.map(renderAdapter));
                if (!data.length) cards.append(element("div", "driver-text-node", "No physical network adapters were found."));
                adaptersLoaded = true;
                if (pane === selected) status(data.length + (data.length === 1 ? " physical adapter" : " physical adapters"));
            } else {
                const data = await invoke("network_tables");
                if (seq !== refreshSeq) return;
                cachedTables = data;
                renderWifiTelemetry(data.wifiParsed, data.wifi);
                renderRoutesView();
                renderArpView();
                show("lblNetWifiStamp", new Date().toLocaleTimeString());
                show("lblNetRoutesCount", `${data.routesParsed?.length ?? 0} routes`);
                show("lblNetArpCount", `${data.arpParsed?.length ?? 0} entries`);
                tablesLoaded = true;
                if (pane === selected) status("Network tables updated via native Win32 IP Helper APIs.");
            }
        } catch (error) {
            if (seq === refreshSeq && pane === selected) status(String(error));
        } finally {
            inFlightRefresh = Math.max(0, inFlightRefresh - 1);
            button.disabled = inFlightRefresh > 0;
        }
    }

    function renderRoutesView() {
        if (!cachedTables) return;
        const box = byId("netRoutesContainer");
        const rows = (cachedTables.routesParsed || []).filter((r) => {
            if (!routeFilter) return true;
            return `${r.destination} ${r.netmask} ${r.gateway} ${r.interface} ${r.metric}`.toLowerCase().includes(routeFilter);
        });
        const sorted = [...rows].sort((a, b) => {
            const { key, dir } = routeSort;
            if (key === "metric") return dir * ((Number(a.metric) || 0) - (Number(b.metric) || 0));
            return dir * String(a[key] || "").localeCompare(String(b[key] || ""));
        });
        const searchBar = element("input", "tab-search-input");
        searchBar.type = "search";
        searchBar.placeholder = "Filter routes by destination, gateway, or interface…";
        searchBar.value = routeFilter;
        searchBar.style.marginBottom = "6px";
        searchBar.addEventListener("input", () => {
            routeFilter = searchBar.value.trim().toLowerCase();
            renderRoutesTableOnly(tableWrap, sortedFilteredRoutes());
        });

        function sortedFilteredRoutes() {
            return (cachedTables.routesParsed || []).filter((r) =>
                !routeFilter || `${r.destination} ${r.netmask} ${r.gateway} ${r.interface} ${r.metric}`.toLowerCase().includes(routeFilter)
            ).sort((a, b) => {
                const { key, dir } = routeSort;
                if (key === "metric") return dir * ((Number(a.metric) || 0) - (Number(b.metric) || 0));
                return dir * String(a[key] || "").localeCompare(String(b[key] || ""));
            });
        }

        function renderRoutesTableOnly(container, list) {
            const table = element("table", "tp-data-table");
            const head = table.createTHead().insertRow();
            for (const [k, label] of [["destination", "Destination"], ["netmask", "Netmask"], ["gateway", "Gateway"], ["interface", "Interface"], ["metric", "Metric"]]) {
                const th = element("th", "tasks-sortable-th", label + (routeSort.key === k ? (routeSort.dir > 0 ? " ▲" : " ▼") : ""));
                th.addEventListener("click", () => {
                    if (routeSort.key === k) routeSort.dir = -routeSort.dir;
                    else { routeSort.key = k; routeSort.dir = 1; }
                    renderRoutesTableOnly(container, sortedFilteredRoutes());
                });
                head.append(th);
            }
            const body = table.createTBody();
            for (const r of list.slice(0, 80)) {
                const tr = body.insertRow();
                for (const v of [r.destination, r.netmask, r.gateway, r.interface, r.metric]) tr.append(element("td", "", v));
            }
            container.replaceChildren(table);
        }

        const tableWrap = document.createElement("div");
        renderRoutesTableOnly(tableWrap, sorted);
        const det = element("details", "net-raw-details");
        det.append(element("summary", "", "Raw routing table"), element("pre", "network-command-output", cachedTables.routes || ""));
        box.replaceChildren(searchBar, tableWrap, det);
    }

    function renderArpView() {
        if (!cachedTables) return;
        const box = byId("netArpContainer");
        const searchBar = element("input", "tab-search-input");
        searchBar.type = "search";
        searchBar.placeholder = "Filter neighbors by IP, MAC, vendor, state, or interface…";
        searchBar.value = arpFilter;
        searchBar.style.marginBottom = "6px";

        function sortedFilteredArp() {
            return (cachedTables.arpParsed || []).filter((r) =>
                !arpFilter || `${r.ip} ${r.mac} ${r.vendor || ""} ${r.kind} ${r.interface || ""}`.toLowerCase().includes(arpFilter)
            ).sort((a, b) => {
                const { key, dir } = arpSort;
                return dir * String(a[key] || "").localeCompare(String(b[key] || ""));
            });
        }

        function renderArpTableOnly(container, list) {
            const table = element("table", "tp-data-table");
            const head = table.createTHead().insertRow();
            for (const [k, label] of [["ip", "IP Address"], ["mac", "MAC Address"], ["vendor", "Vendor"], ["kind", "State"], ["interface", "Interface"], [null, "Probe"]]) {
                const th = element("th", k ? "tasks-sortable-th" : "", label + (k && arpSort.key === k ? (arpSort.dir > 0 ? " ▲" : " ▼") : ""));
                if (k) {
                    th.addEventListener("click", () => {
                        if (arpSort.key === k) arpSort.dir = -arpSort.dir;
                        else { arpSort.key = k; arpSort.dir = 1; }
                        renderArpTableOnly(container, sortedFilteredArp());
                    });
                }
                head.append(th);
            }
            const body = table.createTBody();
            if (!list.length) {
                const tr = body.insertRow();
                const td = element("td", "driver-text-node", "No matching unicast ARP neighbors cached.");
                td.colSpan = 6;
                tr.append(td);
            } else {
                for (const r of list.slice(0, 80)) {
                    const tr = body.insertRow();
                    const stateCell = document.createElement("td");
                    const stCls = r.kind === "Reachable" || r.kind === "Permanent" ? "diag-ok"
                        : r.kind === "Unreachable" || r.kind === "Incomplete" ? "diag-crit" : "diag-neutral";
                    stateCell.append(element("span", "diag-pill " + stCls, r.kind));
                    const probeCell = document.createElement("td");
                    const bar = element("div", "panel-actions tasks-row-actions");
                    bar.append(
                        actionButton("Ping", () => {
                            byId("netDiagTargetInput").value = r.ip;
                            void select("diagnostics").then(() => run("ping")).catch(() => {});
                        }),
                        actionButton("Trace", () => {
                            byId("netDiagTargetInput").value = r.ip;
                            void select("diagnostics").then(() => run("trace")).catch(() => {});
                        })
                    );
                    probeCell.append(bar);
                    tr.append(
                        element("td", "", r.ip),
                        element("td", "", r.mac),
                        element("td", "", r.vendor || "—"),
                        stateCell,
                        element("td", "", r.interface || "—"),
                        probeCell
                    );
                }
            }
            container.replaceChildren(table);
        }

        const tableWrap = document.createElement("div");
        renderArpTableOnly(tableWrap, sortedFilteredArp());
        searchBar.addEventListener("input", () => {
            arpFilter = searchBar.value.trim().toLowerCase();
            renderArpTableOnly(tableWrap, sortedFilteredArp());
        });
        const det = element("details", "net-raw-details");
        det.append(element("summary", "", "Raw ARP neighbor table"), element("pre", "network-command-output", cachedTables.arp || ""));
        box.replaceChildren(searchBar, tableWrap, det);
    }

    async function configure(adapter, action, description) {
        if (busy || description && !await confirmDashboardAction("Update network adapter", adapter.name + " · " + description)) return;
        busy = true;
        const buttons = [...cards.querySelectorAll("button")];
        const prevDisabled = new Map(buttons.map((b) => [b, b.disabled]));
        for (const button of buttons) button.disabled = true;
        let message;
        try {
            message = await invoke("configure_network_adapter", { index: adapter.index, alias: adapter.name, action });
            adaptersLoaded = false;
            if (selected === "adapters") await refresh();
            window.showToast?.(message, "ok");
        } catch (error) {
            adaptersLoaded = false;
            if (selected === "adapters") await refresh();
            message = String(error);
            window.showToast?.(message, "crit", 3600);
        } finally {
            busy = false;
            for (const button of buttons) {
                if (button.isConnected) button.disabled = prevDisabled.get(button) ?? false;
            }
            status(message);
            log(message);
        }
    }

    function renderAdapter({ info, config }) {
        const card = element("article", "sharing-card network-adapter-card");
        const headline = element("div", "network-adapter-head");
        headline.append(element("h3", "", info.name + (info.description ? " · " + info.description : "")));
        card.append(headline);
        const details = element("dl", "network-adapter-facts");
        const state = element("dd", "");
        state.append(adapterBadge(info, true));
        details.append(element("dt", "", "Physical status"), state);
        const prefixLength = ipv4Prefix(config?.mask);
        const subnet = prefixLength == null ? config?.mask : config.mask + " (/" + prefixLength + ")";
        for (const [key, value] of [
            ["MAC address", info.mac],
            ["Link speed", formatLink(info.link_bps) ?? (info.online ? null : "0 bps")],
            ["IPv4 address", config?.ipv4],
            ["Subnet mask", subnet],
            ["Gateway", config?.gateway],
            ["IPv4 DNS", config?.dns.filter((address) => !address.includes(":")).join(", ")],
            ["IPv6 DNS", config?.dns.filter((address) => address.includes(":")).join(", ")],
            ["Assignment", config ? config.dhcp ? "DHCP" : "Static" : null],
        ]) {
            details.append(element("dt", "", key), element("dd", "", value || unavailable));
        }
        card.append(details);

        const actions = element("div", "network-actions");
        actions.append(
            actionButton(info.enabled ? "Disable" : "Enable", () => configure(info,
                { kind: info.enabled ? "disable" : "enable" }, info.enabled ? "Disabling may disconnect this computer." : "Enable this adapter?")),
            actionButton("Restart", () => configure(info, { kind: "restart" }, "Restarting briefly disconnects this adapter.")),
            actionButton("Rename", async () => {
                const name = await askDashboard("Rename adapter", info.name, { label: "New name", value: info.name });
                if (typeof name === "string" && name.trim() && name.trim() !== info.name) {
                    await configure(info, { kind: "rename", name: name.trim() });
                }
            }),
            actionButton("Use DHCP", () => configure(info, { kind: "dhcp" }, "Switch IPv4 and DNS to automatic configuration?"))
        );
        actions.children[1].disabled = !info.enabled;
        const configuration = element("div", "network-adapter-config");
        configuration.append(element("h4", "", "IP allocation & DNS configuration"));
        const staticForm = element("form", "network-edit-form");
        staticForm.setAttribute("aria-label", "Static IPv4");
        const ip = field(staticForm, "IPv4 address", config?.ipv4 ?? "", "192.168.1.50");
        const prefix = field(staticForm, "Prefix", prefixLength ?? "24", "24", "number");
        prefix.min = 0;
        prefix.max = 32;
        const gatewayField = field(staticForm, "Gateway", config?.gateway ?? "", "Optional");
        ip.required = true;
        prefix.required = true;
        staticForm.append(actionButton("Apply static IP", null, true));
        staticForm.addEventListener("submit", (event) => {
            event.preventDefault();
            void configure(info, { kind: "static", address: ip.value.trim(), prefix: Number(prefix.value), gateway: gatewayField.value.trim() || null },
                "Change the IPv4 address and gateway? The connection may drop.");
        });
        configuration.append(staticForm);
        const dnsForm = element("form", "network-edit-form dns-edit-form");
        dnsForm.setAttribute("aria-label", "IPv4 DNS");
        const dns = field(dnsForm, "IPv4 DNS servers", config?.dns.filter((address) => !address.includes(":")).slice(0, 2).join(", ") ?? "", "1.1.1.1, 1.0.0.1");
        dnsForm.append(
            actionButton("Apply DNS", null, true),
            actionButton("Automatic DNS", () => configure(info, { kind: "dns", servers: [] }, "Reset IPv4 DNS to automatic configuration?"))
        );
        const quickPresets = element("div", "panel-actions");
        quickPresets.style.marginTop = "5px";
        for (const [label, servers] of [["Cloudflare 1.1.1.1", "1.1.1.1, 1.0.0.1"], ["Google 8.8.8.8", "8.8.8.8, 8.8.4.4"], ["Quad9 9.9.9.9", "9.9.9.9, 149.112.112.112"]]) {
            const chip = actionButton(label, () => { dns.value = servers; });
            chip.className = "diagx-code-btn";
            quickPresets.append(chip);
        }
        dnsForm.addEventListener("submit", (event) => {
            event.preventDefault();
            const servers = dns.value.split(",").map((item) => item.trim()).filter(Boolean);
            if (!servers.length || servers.length > 2) {
                status("Enter one or two IPv4 DNS addresses.");
                return;
            }
            void configure(info, { kind: "dns", servers }, "Set DNS to " + servers.join(", ") + "?");
        });
        configuration.append(dnsForm, quickPresets);
        card.append(configuration, actions);
        return card;
    }

    function field(parent, label, value, placeholder, type = "text") {
        const wrap = element("label", "network-field");
        const input = element("input", "tab-search-input");
        input.type = type;
        input.value = value;
        input.placeholder = placeholder;
        wrap.append(element("span", "", label), input);
        parent.append(wrap);
        return input;
    }

    async function run(kind) {
        const target = byId("netDiagTargetInput").value.trim();
        if (!target) {
            status("Enter a hostname or IP address.");
            return;
        }
        const request = { kind, target };
        if (kind === "port") {
            const rawPorts = byId("netDiagPortsInput").value.split(/[,\s]+/).map((p) => p.trim()).filter(Boolean);
            const ports = rawPorts.map(Number).filter((p) => Number.isInteger(p) && p >= 1 && p <= 65535);
            if (!ports.length || ports.length !== rawPorts.length) {
                status("Enter one or more comma-separated TCP ports (1–65535).");
                return;
            }
            request.ports = ports.slice(0, 16);
            request.port = ports[0];
        }
        if (kind === "dns") {
            request.record = byId("selNetDiagDnsType").value;
            request.server = byId("netDiagDnsServer").value.trim() || null;
        }
        for (const probe of probes) probe.disabled = true;
        const title = { ping: "ICMP ping", trace: "IPv4 traceroute", port: "TCP reachability", dns: "DNS lookup" }[kind];
        show("lblNetDiagResultTitle", title);
        show("lblNetDiagResultMeta", "Running…");
        status(title + " in progress");
        byId("netDiagVisualArea").replaceChildren(element("div", "driver-text-node", target));
        try {
            const result = await invoke("run_network_diagnostic", { request });
            renderDiagnostic(result);
            show("lblNetDiagResultMeta", new Date().toLocaleTimeString());
            status(title + " finished");
        } catch (error) {
            show("lblNetDiagResultMeta", "Failed");
            status(String(error));
            renderOutput("netDiagVisualArea", String(error));
        } finally {
            for (const probe of probes) probe.disabled = false;
        }
    }

    for (const button of subTabs) button.addEventListener("click", () => select(button.dataset.netview));
    for (const button of view.querySelectorAll("[data-net-target]")) button.addEventListener("click", () => {
        const target = button.dataset.netTarget === "gateway" ? gateway : button.dataset.netTarget;
        if (target) byId("netDiagTargetInput").value = target;
        else status("No IPv4 gateway is available.");
    });
    for (const button of probes) button.addEventListener("click", () => run(button.dataset.diagnostic));
    byId("refresh-network").addEventListener("click", refresh);
    byId("flush-dns").addEventListener("click", async (ev) => {
        const btn = ev.currentTarget;
        if (btn.disabled) return;
        btn.disabled = true;
        try {
            const msg = await invoke("flush_dns_cache");
            status(msg);
            window.showToast?.("DNS cache flushed", "ok");
        } catch (error) { status(String(error)); }
        finally { btn.disabled = false; }
    });

    const orderedBtn = byId("btnNetOrderedCheck");
    const orderedFlushBtn = byId("btnNetOrderedFlushDns");
    function renderOrderedCheck(res) {
        const grid = byId("netOrderedStages");
        const verdictBox = byId("netOrderedVerdict");
        if (!grid || !res) return;
        show("netOrderedStamp", `${res.adapterName || "Offline"} · Checked`);
        grid.replaceChildren(...(res.stages || []).map((st) => {
            const card = element("div", `net-stage-card is-${st.status}`);
            const top = element("span", "net-stage-name", st.name);
            const badge = element("span", "diag-pill " + (st.status === "pass" ? "diag-ok" : st.status === "warn" ? "diag-warn" : "diag-crit"),
                st.status.toUpperCase());
            top.append(badge);
            card.append(top, element("strong", "net-stage-head", st.headline), element("small", "", st.detail));
            return card;
        }));
        if (verdictBox) {
            verdictBox.hidden = false;
            verdictBox.className = "net-verdict-banner " + (res.verdict === "healthy" ? "is-pass" : res.verdict === "degraded" ? "is-warn" : "is-fail");
            show("netOrderedVerdictTitle", res.verdictTitle);
            show("netOrderedVerdictDetail", `${res.verdictDetail} — ${res.recommendation}`);
            if (orderedFlushBtn) orderedFlushBtn.hidden = res.verdict !== "dns_failure";
        }
    }
    async function runOrderedCheck() {
        if (!orderedBtn || orderedBtn.disabled) return;
        orderedBtn.disabled = true;
        orderedBtn.textContent = "Running 4 Stages…";
        show("netOrderedStamp", "Probing Adapter → Gateway → DNS → Internet…");
        try {
            const res = await invoke("network_ordered_check");
            renderOrderedCheck(res);
            status(res.verdictTitle);
        } catch (err) {
            status(String(err));
        } finally {
            orderedBtn.disabled = false;
            orderedBtn.textContent = "▶ Run 4-Stage Check";
        }
    }
    orderedBtn?.addEventListener("click", () => void runOrderedCheck());
    orderedFlushBtn?.addEventListener("click", () => byId("flush-dns")?.click());

    const dropoutToggleBtn = byId("btnNetDropoutToggle");
    const dropoutExportBtn = byId("btnNetDropoutExport");
    const dropoutStatePill = byId("netDropoutStatePill");
    const dropoutWindowSel = byId("selNetDropoutWindow");
    function stopDropoutPoll() {
        if (dropoutTimer) {
            clearInterval(dropoutTimer);
            dropoutTimer = 0;
        }
    }
    function startDropoutPoll() {
        stopDropoutPoll();
        dropoutTimer = setInterval(() => {
            if (netTabVisible && selected === "diagnostics" && !document.hidden) {
                void refreshDropoutStatus();
            }
        }, 2000);
    }
    function renderDropoutRecorder(snap) {
        if (!snap) return;
        if (dropoutToggleBtn) {
            dropoutToggleBtn.textContent = snap.armed ? "■ Stop Recorder" : "● Arm Recorder";
            dropoutToggleBtn.classList.toggle("btn-danger", snap.armed);
            dropoutToggleBtn.classList.toggle("btn-accent-action", !snap.armed);
        }
        if (dropoutStatePill) {
            dropoutStatePill.textContent = snap.armed
                ? `Recording ${snap.elapsedSecs}s / ${snap.windowMins * 60}s`
                : snap.totalSamples > 0
                    ? `Stopped · ${snap.totalSamples} probes logged`
                    : "Disarmed · 0 idle cost";
            dropoutStatePill.className = "diag-pill " + (snap.armed ? "diag-ok" : snap.droppedSamples > 0 ? "diag-warn" : "diag-neutral");
        }
        if (dropoutExportBtn) dropoutExportBtn.disabled = snap.totalSamples === 0;
        if (snap.armed) startDropoutPoll();
        else stopDropoutPoll();

        const metrics = byId("netDropoutMetrics");
        if (metrics) {
            const uptimeCls = snap.uptimePct >= 99 ? "diag-ok" : snap.uptimePct >= 95 ? "diag-warn" : "diag-crit";
            metrics.replaceChildren(
                element("span", "diag-pill " + uptimeCls, `Uptime: ${snap.uptimePct.toFixed(1)}%`),
                element("span", "diag-pill " + (snap.droppedSamples ? "diag-crit" : "diag-ok"), `Dropouts: ${snap.events?.length || 0} (${snap.droppedSamples} lost)`),
                element("span", "diag-pill diag-neutral", `Avg RTT: ${snap.avgLatencyMs != null ? snap.avgLatencyMs.toFixed(1) + " ms" : "—"}`),
                element("span", "diag-pill diag-neutral", `P95 RTT: ${snap.p95LatencyMs != null ? snap.p95LatencyMs.toFixed(1) + " ms" : "—"}`),
                element("span", "diag-pill diag-neutral", `Jitter: ${snap.avgJitterMs != null ? snap.avgJitterMs.toFixed(1) + " ms" : "—"}`)
            );
        }
        const strip = byId("netDropoutStrip");
        if (strip) {
            const samples = snap.recentSamples || [];
            if (!samples.length) {
                strip.replaceChildren(element("span", "dashboard-hint", "Arm the recorder to track brief Wi-Fi, router, DNS, or ISP drops."));
            } else {
                const maxMs = Math.max(20, ...samples.map((s) => s.targetMs || 0));
                strip.replaceChildren(...samples.map((s) => {
                    const bar = element("span", `net-dropout-bar is-${s.status}`);
                    const hPct = s.targetMs == null ? 100 : Math.max(18, Math.min(100, Math.round((s.targetMs / maxMs) * 100)));
                    bar.style.height = `${hPct}%`;
                    bar.title = s.targetMs == null ? `Timeout (${s.status})` : `${s.targetMs} ms (GW: ${s.gatewayMs ?? "—"} ms)`;
                    return bar;
                }));
            }
        }
        const evBox = byId("netDropoutEvents");
        if (evBox) {
            const evs = snap.events || [];
            if (!evs.length) {
                evBox.replaceChildren();
            } else {
                const table = element("table", "tp-data-table");
                const head = table.createTHead().insertRow();
                for (const c of ["Offset", "Duration", "Layer", "Detail", "Peak RTT"]) head.append(element("th", "", c));
                const body = table.createTBody();
                for (const ev of evs.slice().reverse().slice(0, 30)) {
                    const tr = body.insertRow();
                    tr.append(
                        element("td", "", `+${ev.startedOffsetS}s`),
                        element("td", "", `${ev.durationS}s`),
                        element("td", "", ev.layer),
                        element("td", "", ev.detail),
                        element("td", "", ev.peakLatencyMs != null ? `${ev.peakLatencyMs} ms` : "Timeout")
                    );
                }
                evBox.replaceChildren(table);
            }
        }
    }
    async function refreshDropoutStatus() {
        try {
            const snap = await invoke("network_dropout_status");
            renderDropoutRecorder(snap);
        } catch { /* ignore */ }
    }
    dropoutToggleBtn?.addEventListener("click", async () => {
        dropoutToggleBtn.disabled = true;
        try {
            const current = await invoke("network_dropout_status");
            const next = current.armed
                ? await invoke("network_dropout_stop")
                : await invoke("network_dropout_start", {
                    windowMins: Number(dropoutWindowSel?.value || 15),
                    intervalMs: 2000,
                    target: byId("netDiagTargetInput")?.value.trim() || null
                });
            renderDropoutRecorder(next);
            window.showToast?.(next.armed ? "Dropout Recorder armed" : "Dropout Recorder stopped", "info", 1800);
        } catch (err) {
            status(String(err));
            window.showToast?.(String(err), "warn", 3200);
        } finally {
            dropoutToggleBtn.disabled = false;
        }
    });
    dropoutExportBtn?.addEventListener("click", async () => {
        try {
            const report = await invoke("network_dropout_export", { redacted: true });
            await navigator.clipboard.writeText(report);
            window.showToast?.("Copied redacted ISP troubleshooting report", "ok", 2200);
        } catch (err) {
            status(String(err));
        }
    });

    // =========================================================================
    // SUB-VIEW D: APP TRAFFIC & CONNECTION MONITOR
    // =========================================================================
    let trafficSnap = null;
    let trafficTimer = 0;
    let trafficInFlight = false;
    let trafficFilter = "all";
    let trafficSearch = "";
    const expandedTrafficPids = new Set();

    const fmtNetBytes = (b) => {
        if (!Number.isFinite(b) || b <= 0) return "0 B";
        const u = ["B", "KiB", "MiB", "GiB", "TiB"];
        let i = 0, v = b;
        while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
        return `${v.toFixed(i === 0 ? 0 : 1)} ${u[i]}`;
    };
    const fmtNetRate = (bps) => {
        if (!Number.isFinite(bps) || bps <= 0) return "0 B/s";
        if (bps >= 1024 * 1024) return `${(bps / (1024 * 1024)).toFixed(2)} MiB/s`;
        if (bps >= 1024) return `${(bps / 1024).toFixed(1)} KiB/s`;
        return `${Math.round(bps)} B/s`;
    };
    const fmtClockMs = (ms) => ms ? new Date(ms).toLocaleTimeString([], { hour12: false }) : "—";

    function stopTrafficPoll() {
        if (trafficTimer) { clearInterval(trafficTimer); trafficTimer = 0; }
    }
    function startTrafficPoll() {
        if (trafficTimer) return;
        trafficTimer = setInterval(() => {
            if (netTabVisible && selected === "traffic" && !document.hidden) void refreshTraffic();
        }, 1500);
    }

    function renderTrafficSparkline(rxHist, txHist) {
        const rxLine = byId("netTrafficRxLine");
        const txLine = byId("netTrafficTxLine");
        if (!rxLine || !txLine) return;
        const maxV = Math.max(1024, ...(rxHist || []), ...(txHist || []));
        const mkPts = (arr) => {
            if (!arr || arr.length < 2) return "";
            const step = 360 / (arr.length - 1);
            return arr.map((v, i) => `${(i * step).toFixed(1)},${(34 - Math.min(1, v / maxV) * 30).toFixed(1)}`).join(" ");
        };
        rxLine.setAttribute("points", mkPts(rxHist));
        txLine.setAttribute("points", mkPts(txHist));
    }

    async function runTrafficAction(action, confirmTitle = null, confirmBody = null, confirmVerb = "Confirm") {
        if (confirmTitle) {
            const ok = await confirmDashboardAction(confirmTitle, confirmBody, confirmVerb);
            if (!ok) return;
        }
        try {
            const res = await invoke("network_traffic_action", { action });
            if (res.report) {
                await navigator.clipboard?.writeText(res.report);
                window.showToast?.("Copied redacted App Traffic report", "ok", 2200);
                return;
            }
            if (res.snapshot) {
                trafficSnap = res.snapshot;
                renderTraffic();
            }
            if (res.message) status(res.message);
        } catch (err) {
            status(String(err));
            window.showToast?.(String(err), "crit", 3200);
        }
    }

    function renderTraffic() {
        if (!trafficSnap) return;
        const s = trafficSnap;
        const pill = byId("netTrafficModePill");
        const togBtn = byId("netTrafficToggleBtn");
        const dnsCb = byId("netTrafficDnsToggle");
        if (pill) {
            pill.textContent = !s.running
                ? (s.elevated ? "Stopped · Admin ready" : "Stopped · Standard User")
                : s.etwActive
                    ? `ETW Live Bytes · ${s.sessionSecs}s`
                    : `Endpoints Mode · ${s.sessionSecs}s`;
            pill.className = "diag-pill " + (s.etwActive ? "diag-ok" : s.running ? "diag-warn" : "diag-neutral");
        }
        if (togBtn) {
            togBtn.textContent = s.running ? "■ Stop Monitor" : "● Start Monitor";
            togBtn.classList.toggle("btn-danger", s.running);
            togBtn.classList.toggle("btn-accent-action", !s.running);
        }
        if (dnsCb) dnsCb.checked = Boolean(s.resolveDns);
        show("netTrafficNote", s.note);

        const kpis = byId("netTrafficKpis");
        if (kpis) {
            kpis.replaceChildren(
                element("span", "diag-pill diag-ok", `↓ In: ${fmtNetRate(s.totalRxBps)}`),
                element("span", "diag-pill diag-info", `↑ Out: ${fmtNetRate(s.totalTxBps)}`),
                element("span", "diag-pill diag-neutral", `Session In: ${fmtNetBytes(s.totalRxBytes)}`),
                element("span", "diag-pill diag-neutral", `Session Out: ${fmtNetBytes(s.totalTxBytes)}`),
                element("span", "diag-pill diag-neutral", `Active Apps: ${s.apps.length}`),
                element("span", "diag-pill " + (s.blockedApps.length ? "diag-warn" : "diag-neutral"), `Blocked: ${s.blockedApps.length}`)
            );
        }
        renderTrafficSparkline(s.historyRxBps, s.historyTxBps);

        // Update Watch Process dropdown preserving selection
        const watchSel = byId("netTrafficWatchSelect");
        const clearWatchBtn = byId("netTrafficClearWatchBtn");
        if (watchSel) {
            const curVal = s.watchedPid ? String(s.watchedPid) : "";
            watchSel.replaceChildren(new Option("Watch Process…", ""));
            for (const app of s.apps) {
                watchSel.append(new Option(`${app.name} (${app.pid})`, String(app.pid), false, String(app.pid) === curVal));
            }
            watchSel.value = curVal;
        }
        if (clearWatchBtn) clearWatchBtn.hidden = !s.watchedPid;

        // Focused Process Watch card
        const watchCard = byId("netTrafficWatchCard");
        if (watchCard) {
            if (!s.watched) {
                watchCard.hidden = true;
            } else {
                const w = s.watched;
                watchCard.hidden = false;
                show("netTrafficWatchTitle", `🎯 Watching: ${w.name} (PID ${w.pid})${w.alive ? "" : " [Exited]"}`);
                const wBadge = byId("netTrafficWatchBadge");
                if (wBadge) {
                    wBadge.textContent = w.signed ? `✓ ${w.publisher || "Signed"}` : w.isOsFile ? "Windows OS" : "Unsigned";
                    wBadge.className = "diag-pill " + (w.signed || w.isOsFile ? "diag-ok" : "diag-warn");
                    wBadge.title = w.exePath || "";
                }
                const wKpis = byId("netTrafficWatchKpis");
                if (wKpis) {
                    wKpis.replaceChildren(
                        element("span", "diag-pill diag-ok", `↓ In: ${fmtNetRate(w.rxBps)}`),
                        element("span", "diag-pill diag-info", `↑ Out: ${fmtNetRate(w.txBps)}`),
                        element("span", "diag-pill diag-neutral", `Total In: ${fmtNetBytes(w.rxBytes)}`),
                        element("span", "diag-pill diag-neutral", `Total Out: ${fmtNetBytes(w.txBytes)}`),
                        element("span", "diag-pill diag-neutral", `Endpoints: ${w.endpoints.length}`)
                    );
                }
                const wEpRows = byId("netTrafficWatchEndpoints");
                if (wEpRows) {
                    if (!w.endpoints.length) {
                        const tr = document.createElement("tr");
                        const td = element("td", "driver-text-node", "No remote endpoints observed yet for this process.");
                        td.colSpan = 5; tr.append(td); wEpRows.replaceChildren(tr);
                    } else {
                        wEpRows.replaceChildren(...w.endpoints.slice(0, 40).map((ep) => {
                            const tr = document.createElement("tr");
                            const hostLabel = ep.hostname ? `${ep.hostname} (${ep.remoteIp})` : ep.remoteIp;
                            tr.append(
                                element("td", "", `${hostLabel}:${ep.remotePort}`),
                                element("td", "", `${ep.protocol} · ${ep.service}`),
                                element("td", "tasks-number", fmtNetBytes(ep.rxBytes)),
                                element("td", "tasks-number", fmtNetBytes(ep.txBytes)),
                                element("td", "", ep.state || "Active")
                            );
                            return tr;
                        }));
                    }
                }
                const wEvRows = byId("netTrafficWatchEvents");
                if (wEvRows) {
                    if (!w.events.length) {
                        const tr = document.createElement("tr");
                        const emptyMsg = !s.running
                            ? "Monitor is stopped — click 'Start Monitor' above to capture live connection & data events."
                            : s.etwActive
                                ? "Waiting for connection or ≥512 B data events…"
                                : !s.elevated
                                    ? "ETW connection log requires Administrator mode."
                                    : (s.note || "ETW session unavailable.");
                        const td = element("td", "driver-text-node", emptyMsg);
                        td.colSpan = 3; tr.append(td); wEvRows.replaceChildren(tr);
                    } else {
                        wEvRows.replaceChildren(...w.events.slice(0, 50).map((ev) => {
                            const tr = document.createElement("tr");
                            const dirLabel = ev.direction === "in" ? "↓ In" : ev.direction === "out" ? "↑ Out" : ev.direction === "conn" ? "🔗 Open" : "✖ Close";
                            tr.append(
                                element("td", "tasks-number", fmtClockMs(ev.timestampMs)),
                                element("td", "", dirLabel),
                                element("td", "", `${ev.detail} (${ev.protocol} · ${ev.service})`)
                            );
                            return tr;
                        }));
                    }
                }
            }
        }

        // Communicating Apps table
        const rowsHost = byId("netTrafficAppRows");
        const filtered = (s.apps || []).filter((a) => {
            if (trafficFilter === "active_io" && a.rxBps <= 0 && a.txBps <= 0) return false;
            if (trafficFilter === "unsigned" && (a.signed || a.isOsFile)) return false;
            if (trafficFilter === "blocked" && !a.blocked) return false;
            if (trafficSearch) {
                const hay = `${a.name} ${a.pid} ${a.exePath || ""} ${a.topRemote || ""} ${(a.endpoints || []).map((e) => `${e.remoteIp}:${e.remotePort} ${e.hostname || ""}`).join(" ")}`.toLowerCase();
                if (!hay.includes(trafficSearch)) return false;
            }
            return true;
        });
        show("netTrafficAppsCount", `${filtered.length} shown / ${s.apps.length} total`);
        if (rowsHost) {
            if (!filtered.length) {
                const tr = document.createElement("tr");
                const td = element("td", "driver-text-node", s.running ? "No matching communicating processes yet." : "Click 'Start Monitor' above to monitor live app traffic and connections.");
                td.colSpan = 7; tr.append(td); rowsHost.replaceChildren(tr);
            } else {
                const nodes = [];
                for (const a of filtered) {
                    const expanded = expandedTrafficPids.has(a.pid);
                    const tr = document.createElement("tr");
                    tr.style.cursor = "pointer";
                    if (s.watchedPid === a.pid) tr.classList.add("is-selected");

                    const nameTd = element("td", "tasks-main-cell");
                    const titleRow = element("div", "panel-actions");
                    titleRow.append(element("strong", "", `${expanded ? "▾" : "▸"} ${a.name} (${a.pid})`));
                    if (a.isNew) titleRow.append(element("span", "diag-pill diag-info", "New"));
                    if (a.blocked) titleRow.append(element("span", "diag-pill diag-crit", "Blocked"));
                    const sigLabel = a.signed ? `✓ ${a.publisher || "Signed"}` : a.isOsFile ? "Windows OS" : "Unsigned";
                    const sigCls = a.signed || a.isOsFile ? "diag-ok" : "diag-warn";
                    titleRow.append(element("span", `diag-pill ${sigCls}`, sigLabel));
                    nameTd.append(titleRow);
                    const sub = element("small", "", a.exePath || "Protected / system executable path");
                    sub.title = a.exePath || "";
                    nameTd.append(sub);

                    const connTxt = `${a.activeConns} conn${a.activeConns === 1 ? "" : "s"}${a.topRemote ? ` · ${a.topRemote}` : ""}`;
                    const actTd = document.createElement("td");
                    const bar = element("div", "panel-actions tasks-row-actions");
                    const watchBtn = actionButton(s.watchedPid === a.pid ? "🎯 Watching" : "🎯 Watch", () => {
                        void runTrafficAction({ kind: "watch_pid", pid: s.watchedPid === a.pid ? null : a.pid });
                    });
                    if (s.watchedPid === a.pid) watchBtn.classList.add("btn-accent-action");
                    bar.append(watchBtn);

                    if (a.exePath && !a.protected) {
                        const blkBtn = actionButton(a.blocked ? "✓ Unblock" : "🧱 Block", () => {
                            if (!s.elevated) {
                                window.showToast?.("Run RustCoreWatch as Administrator to add/remove Windows Firewall rules.", "warn", 3000);
                                return;
                            }
                            const title = a.blocked ? `Unblock '${a.name}' in Windows Firewall?` : `Block '${a.name}' in Windows Firewall?`;
                            const body = a.blocked
                                ? `Removes the CoreWatch Outbound & Inbound block rules for:\n${a.exePath}`
                                : `Creates reversible Windows Firewall Outbound & Inbound block rules strictly for:\n${a.exePath}`;
                            void runTrafficAction({ kind: "block_app", exe_path: a.exePath, block: !a.blocked }, title, body, a.blocked ? "Unblock App" : "Block App");
                        }, a.blocked ? "btn-accent-action" : "btn-danger");
                        if (!s.elevated) blkBtn.title = "Requires Administrator privileges to edit Windows Firewall rules";
                        bar.append(blkBtn);
                    }
                    if (a.exePath) {
                        bar.append(actionButton("Reveal", () => void runTrafficAction({ kind: "reveal_exe", path: a.exePath })));
                    }
                    if (!a.protected && a.pid > 4) {
                        bar.append(actionButton("End", () => {
                            void runTrafficAction({ kind: "end_process", pid: a.pid }, `End process ${a.name}?`, `PID ${a.pid}\n${a.exePath || ""}\n\nTerminating this process stops all active connections immediately.`, "End Process");
                        }, "btn-danger"));
                    }
                    actTd.append(bar);

                    tr.addEventListener("click", (ev) => {
                        if (ev.target.closest("button")) return;
                        if (expandedTrafficPids.has(a.pid)) expandedTrafficPids.delete(a.pid);
                        else expandedTrafficPids.add(a.pid);
                        renderTraffic();
                    });
                    tr.append(
                        nameTd,
                        element("td", "tasks-number", fmtNetRate(a.rxBps)),
                        element("td", "tasks-number", fmtNetRate(a.txBps)),
                        element("td", "tasks-number", fmtNetBytes(a.rxBytes)),
                        element("td", "tasks-number", fmtNetBytes(a.txBytes)),
                        element("td", "", connTxt),
                        actTd
                    );
                    nodes.push(tr);

                    if (expanded && a.endpoints?.length) {
                        const subTr = document.createElement("tr");
                        const subTd = document.createElement("td");
                        subTd.colSpan = 7;
                        subTd.style.padding = "6px 12px";
                        const list = element("div", "panel-actions");
                        list.style.flexWrap = "wrap";
                        for (const ep of a.endpoints.slice(0, 16)) {
                            const host = ep.hostname ? `${ep.hostname} (${ep.remoteIp})` : ep.remoteIp;
                            const tag = element("span", "diag-pill diag-neutral", `${ep.protocol} ${host}:${ep.remotePort} (${ep.service}) · ↓${fmtNetBytes(ep.rxBytes)} ↑${fmtNetBytes(ep.txBytes)} [${ep.state}]`);
                            list.append(tag);
                        }
                        subTd.append(list);
                        subTr.append(subTd);
                        nodes.push(subTr);
                    }
                }
                rowsHost.replaceChildren(...nodes);
            }
        }

        // Blocked apps strip
        const blkBox = byId("netTrafficBlockedBox");
        const blkList = byId("netTrafficBlockedList");
        if (blkBox && blkList) {
            blkBox.hidden = !s.blockedApps?.length;
            show("netTrafficBlockedCount", `${s.blockedApps?.length || 0} app(s) blocked`);
            blkList.replaceChildren(...(s.blockedApps || []).map((b) => {
                const chip = element("span", "diag-pill diag-crit", `🧱 ${b.appName}`);
                chip.title = b.exePath;
                const unblk = actionButton("Unblock", () => void runTrafficAction({ kind: "block_app", exe_path: b.exePath, block: false }));
                unblk.className = "card-ctrl-btn";
                chip.append(" ", unblk);
                return chip;
            }));
        }
    }

    async function refreshTraffic() {
        if (trafficInFlight) return;
        trafficInFlight = true;
        try {
            trafficSnap = await invoke("network_traffic_sample");
            renderTraffic();
        } catch (err) {
            status(String(err));
        } finally {
            trafficInFlight = false;
        }
    }

    byId("netTrafficToggleBtn")?.addEventListener("click", () => {
        const nextKind = trafficSnap?.running ? "stop" : "start";
        void runTrafficAction({ kind: nextKind });
    });
    byId("netTrafficResetBtn")?.addEventListener("click", () => void runTrafficAction({ kind: "reset" }));
    byId("netTrafficDnsToggle")?.addEventListener("change", (ev) => {
        void runTrafficAction({ kind: "set_resolve_dns", enabled: Boolean(ev.currentTarget.checked) });
    });
    byId("netTrafficExportBtn")?.addEventListener("click", () => void runTrafficAction({ kind: "export_report", redacted: true }));
    byId("netTrafficSearch")?.addEventListener("input", (ev) => {
        trafficSearch = ev.currentTarget.value.trim().toLowerCase();
        renderTraffic();
    });
    byId("netTrafficWatchSelect")?.addEventListener("change", (ev) => {
        const v = Number(ev.currentTarget.value || 0);
        void runTrafficAction({ kind: "watch_pid", pid: v > 0 ? v : null });
    });
    byId("netTrafficClearWatchBtn")?.addEventListener("click", () => void runTrafficAction({ kind: "watch_pid", pid: null }));
    byId("netTrafficWatchStopBtn")?.addEventListener("click", () => void runTrafficAction({ kind: "watch_pid", pid: null }));
    for (const pillBtn of view.querySelectorAll("[data-nt-filter]")) {
        pillBtn.addEventListener("click", () => {
            trafficFilter = pillBtn.dataset.ntFilter || "all";
            for (const b of view.querySelectorAll("[data-nt-filter]")) b.classList.toggle("active", b === pillBtn);
            renderTraffic();
        });
    }

    // ---- Hosts File Editor (Roadmap Section 6) ----
    let hostsEntries = [];
    let hostsIsAdmin = false;
    function renderHostsRows() {
        const tbody = byId("netHostsRows");
        if (!tbody) return;
        const q = (byId("netHostsFilter")?.value || "").trim().toLowerCase();
        tbody.replaceChildren();
        hostsEntries.forEach((entry, idx) => {
            if (q && !`${entry.ip} ${entry.hostnames} ${entry.comment}`.toLowerCase().includes(q)) return;
            const tr = document.createElement("tr");
            const onTd = document.createElement("td");
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.checked = Boolean(entry.enabled);
            cb.addEventListener("change", () => { entry.enabled = cb.checked; });
            onTd.append(cb);

            const mkInp = (val, key, cls = "tab-search-input") => {
                const inp = document.createElement("input");
                inp.className = cls;
                inp.value = val || "";
                inp.style.width = "100%";
                inp.addEventListener("input", () => { entry[key] = inp.value; });
                return inp;
            };
            const ipTd = document.createElement("td"); ipTd.append(mkInp(entry.ip, "ip", "tab-search-input mod-mono"));
            const hTd = document.createElement("td"); hTd.append(mkInp(entry.hostnames, "hostnames", "tab-search-input mod-mono"));
            const cTd = document.createElement("td"); cTd.append(mkInp(entry.comment, "comment"));

            const actTd = document.createElement("td");
            const del = document.createElement("button");
            del.type = "button";
            del.className = "console-clear-btn btn-danger";
            del.textContent = "🗑";
            del.title = "Remove entry";
            del.addEventListener("click", () => { hostsEntries.splice(idx, 1); renderHostsRows(); });
            actTd.append(del);

            tr.append(onTd, ipTd, hTd, cTd, actTd);
            tbody.append(tr);
        });
        if (!tbody.children.length) {
            const tr = document.createElement("tr");
            const td = element("td", "mod-card-sub", "No hosts entries match.");
            td.colSpan = 5;
            tr.append(td);
            tbody.append(tr);
        }
    }
    async function loadHostsEditor() {
        try {
            const data = await invoke("power_tools_action", { action: { kind: "read_hosts" } });
            hostsEntries = (data?.entries || []).map((e) => ({ ...e }));
            hostsIsAdmin = Boolean(data?.isAdmin);
            const pill = byId("netHostsAdminPill");
            if (pill) {
                pill.textContent = hostsIsAdmin ? "Admin (Writable)" : "Standard User (Read-Only)";
                pill.className = `diag-pill ${hostsIsAdmin ? "diag-ok" : "diag-warn"}`;
            }
            const pathLbl = byId("netHostsPathLbl");
            if (pathLbl && data?.path) pathLbl.textContent = `${data.path} · Automatic backup created before every save; flushes DNS cache.`;
            const bSel = byId("netHostsBackupSelect");
            if (bSel) {
                bSel.replaceChildren(new Option("Backups…", ""));
                for (const b of data?.backups || []) bSel.append(new Option(b, b));
            }
            renderHostsRows();
            if (selected === "hosts") status(`Loaded ${hostsEntries.length} hosts entry(s).`);
        } catch (err) {
            if (selected === "hosts") status(String(err));
        }
    }
    byId("netHostsFilter")?.addEventListener("input", renderHostsRows);
    byId("netHostsRefreshBtn")?.addEventListener("click", () => void loadHostsEditor());
    byId("netHostsAddForm")?.addEventListener("submit", (ev) => {
        ev.preventDefault();
        const f = ev.currentTarget;
        hostsEntries.push({
            enabled: true,
            ip: f.ip.value.trim(),
            hostnames: f.hostnames.value.trim(),
            comment: f.comment.value.trim()
        });
        f.reset();
        renderHostsRows();
    });
    byId("netHostsSaveBtn")?.addEventListener("click", async () => {
        if (!(await confirmDashboardAction("Save Hosts File?", `Backup current hosts file, write ${hostsEntries.length} entry(s), and flush DNS cache?`, "Save & Flush"))) return;
        try {
            const res = await invoke("power_tools_action", { action: { kind: "save_hosts", entries: hostsEntries } });
            window.showToast?.(res?.message || "Saved hosts file", "ok");
            status(res?.message || "Saved hosts file.");
            await loadHostsEditor();
        } catch (err) {
            window.showToast?.(String(err), "crit");
            status(String(err));
        }
    });
    byId("netHostsRestoreBtn")?.addEventListener("click", async () => {
        const fname = byId("netHostsBackupSelect")?.value || "";
        if (!fname) { window.showToast?.("Select a backup first.", "warn"); return; }
        if (!(await confirmDashboardAction("Restore Hosts Backup?", `Restore Windows hosts file from '${fname}' and flush DNS?`, "Restore"))) return;
        try {
            const res = await invoke("power_tools_action", { action: { kind: "restore_hosts_backup", filename: fname } });
            window.showToast?.(res?.message || "Restored hosts backup", "ok");
            await loadHostsEditor();
        } catch (err) {
            window.showToast?.(String(err), "crit");
        }
    });

    return {
        select,
        refresh,
        runOrderedCheck,
        setGateway: (value) => { gateway = value ?? ""; },
        leave: () => { netTabVisible = false; stopDropoutPoll(); stopTrafficPoll(); }
    };
}

function renderOutput(id, text) {
    byId(id).replaceChildren(element("pre", "network-command-output", text));
}

function renderWifiTelemetry(info, raw) {
    const box = byId("netWifiTelemetryBox");
    if (!info || (!info.connected && !info.note)) {
        const msg = element("div", "driver-text-node", info?.ssid || "Disconnected / Ethernet Only");
        const det = element("details", "net-raw-details");
        det.append(element("summary", "", "Raw netsh output"), element("pre", "network-command-output", raw || ""));
        box.replaceChildren(msg, det);
        return;
    }
    if (info.note) {
        box.replaceChildren(element("div", "driver-text-node", info.note));
        return;
    }
    const sigQuality = info.signalPct == null ? null
        : info.signalPct >= 75 ? ["Excellent", "diag-ok"]
        : info.signalPct >= 50 ? ["Good", "diag-warn"]
        : ["Weak", "diag-crit"];
    const items = [
        ["SSID", info.ssid || "—"],
        ["Interface", info.interfaceName || "—"],
        ["Signal", info.signalPct != null ? `${info.signalPct}% (${info.rssiDbm} dBm)` : "—", sigQuality],
        ["Band / Channel", [info.band, info.channel && `Ch ${info.channel}`].filter(Boolean).join(" · ") || "—"],
        ["Radio Type", info.radioType || "—"],
        ["Rx / Tx Rate", [info.rxRate, info.txRate].filter(Boolean).join(" / ") || "—"],
        ["Security", [info.authentication, info.cipher].filter(Boolean).join(" · ") || "—"],
        ["BSSID", info.bssid || "—"]
    ];
    const grid = element("div", "net-wifi-cards");
    for (const [label, value, badgeSpec] of items) {
        const tile = element("div", "net-wifi-tile");
        tile.append(element("span", "net-wifi-k", label));
        const valEl = element("strong", "net-wifi-v", value);
        if (badgeSpec) {
            valEl.append(document.createTextNode(" "), element("span", "diag-pill " + badgeSpec[1], badgeSpec[0]));
        }
        tile.append(valEl);
        grid.append(tile);
    }
    box.replaceChildren(grid);
}

function renderDiagnostic(result) {
    const box = byId("netDiagVisualArea");
    if (result.kind === "dns") {
        const strip = element("div", "net-stat-strip");
        strip.append(
            element("span", "diag-pill diag-ok", `${(result.records || []).length} record(s)`),
            element("span", "diag-pill diag-neutral", `Elapsed: ${result.elapsed_ms ?? 0} ms`)
        );
        const nodes = [strip];
        if (result.records?.length) {
            const table = element("table", "tp-data-table");
            const head = table.createTHead().insertRow();
            for (const col of ["Name", "Type / Field", "Value"]) head.append(element("th", "", col));
            const body = table.createTBody();
            for (const r of result.records) {
                const tr = body.insertRow();
                tr.append(element("td", "", r.name), element("td", "", r.rtype), element("td", "", r.value));
            }
            nodes.push(table);
        }
        const det = element("details", "net-raw-details");
        det.open = !result.records?.length;
        det.append(element("summary", "", "Raw nslookup output"), element("pre", "network-command-output", result.output || ""));
        nodes.push(det);
        box.replaceChildren(...nodes);
        return;
    }
    if (result.kind === "port") {
        const probes = result.probes?.length ? result.probes : [{
            port: Number(String(result.address).split(":").pop()) || 0,
            service: "TCP",
            address: result.address,
            connected: result.connected,
            elapsedMs: result.elapsed_ms,
            message: result.message
        }];
        const openCount = probes.filter((p) => p.connected).length;
        const hostLabel = String(probes[0].address).replace(/:\d+$/, "");
        const summary = element("p", "diagnostic-summary", `${hostLabel} · ${openCount}/${probes.length} port(s) open`);
        const table = element("table", "tp-data-table");
        const head = table.createTHead().insertRow();
        for (const text of ["Port", "Service", "Status", "RTT", "Detail"]) head.append(element("th", "", text));
        const body = table.createTBody();
        for (const p of probes) {
            const row = body.insertRow();
            const badgeCell = document.createElement("td");
            badgeCell.append(element("span", "diag-pill " + (p.connected ? "diag-ok" : "diag-crit"), p.connected ? "OPEN" : "CLOSED"));
            row.append(
                element("td", "", String(p.port)),
                element("td", "", p.service || "Custom"),
                badgeCell,
                element("td", "", `${p.elapsedMs} ms`),
                element("td", "", p.message)
            );
        }
        box.replaceChildren(summary, table);
        return;
    }
    const isPing = result.kind === "ping";
    const successful = result.replies.filter((reply) => reply.status === 0);
    if (isPing) {
        const rtts = successful.map((r) => r.ms);
        const min = rtts.length ? Math.min(...rtts) : null;
        const max = rtts.length ? Math.max(...rtts) : null;
        const avgNum = rtts.length ? (rtts.reduce((a, b) => a + b, 0) / rtts.length) : null;
        const avg = avgNum != null ? avgNum.toFixed(1) : null;
        const ttl = successful.find((r) => r.ttl != null)?.ttl ?? null;
        let jitter = 0;
        if (rtts.length > 1) {
            for (let i = 1; i < rtts.length; i++) jitter += Math.abs(rtts[i] - rtts[i - 1]);
            jitter = (jitter / (rtts.length - 1)).toFixed(1);
        }
        const loss = result.replies.length ? Math.round((1 - successful.length / result.replies.length) * 100) : 100;
        const avgCls = avgNum == null ? "diag-neutral" : avgNum >= 80 ? "diag-crit" : avgNum >= 35 ? "diag-warn" : "diag-ok";
        const strip = element("div", "net-stat-strip");
        strip.append(
            element("span", "diag-pill diag-neutral", `Target: ${result.address}`),
            element("span", "diag-pill " + (loss === 0 ? "diag-ok" : loss < 50 ? "diag-warn" : "diag-crit"), `Loss: ${loss}%`),
            element("span", "diag-pill diag-neutral", `Min: ${min != null ? min + " ms" : "—"}`),
            element("span", "diag-pill " + avgCls, `Avg: ${avg != null ? avg + " ms" : "—"}`),
            element("span", "diag-pill diag-neutral", `Max: ${max != null ? max + " ms" : "—"}`),
            element("span", "diag-pill diag-neutral", `Jitter: ${rtts.length > 1 ? jitter + " ms" : "—"}`),
            element("span", "diag-pill diag-neutral", `TTL: ${ttl ?? "—"}`)
        );
        const graph = element("div", "net-ping-sparkline");
        const scaleMax = Math.max(1, ...rtts);
        for (const reply of result.replies) {
            const label = reply.ms == null ? "Timeout" : reply.ms + " ms";
            const bar = element("span", "net-ping-bar " + (reply.ms == null ? "bar-bad" : reply.ms >= 80 ? "bar-bad" : reply.ms >= 35 ? "bar-warn" : "bar-good"));
            bar.style.height = reply.ms == null ? "9px" : (10 + reply.ms / scaleMax * 35) + "px";
            const wrap = element("div", "net-ping-bar-wrap");
            wrap.append(bar, element("span", "net-ping-bar-lbl", label));
            graph.append(wrap);
        }
        box.replaceChildren(strip, graph);
        return;
    }
    const reached = result.replies.some((r) => r.status === 0);
    const table = element("table", "tp-data-table");
    const head = table.createTHead().insertRow();
    for (const text of ["Hop", "Address", "Hostname", "RTT", "Status"]) head.append(element("th", "", text));
    const body = table.createTBody();
    for (const reply of result.replies) {
        const row = body.insertRow();
        const rttCell = element("td", reply.ms == null ? "" : reply.ms >= 80 ? "task-sev-crit" : reply.ms >= 35 ? "task-sev-warn" : "",
            reply.ms == null ? unavailable : reply.ms + " ms");
        const stCell = document.createElement("td");
        const [stLabel, stCls] = reply.status === 0 ? ["Destination", "diag-ok"]
            : reply.status === 11013 ? ["Transit", "diag-neutral"]
            : reply.status === 11010 ? ["Timed out", "diag-warn"]
            : ["Win " + reply.status, "diag-crit"];
        stCell.append(element("span", "diag-pill " + stCls, stLabel));
        row.append(
            element("td", "", String(reply.sequence)),
            element("td", "", reply.address ?? "*"),
            element("td", "", reply.hostname ?? unavailable),
            rttCell,
            stCell
        );
    }
    box.replaceChildren(
        element("p", "diagnostic-summary", `Tracing ${result.address} · ${result.replies.length} hop(s) · ${reached ? "Destination reached" : "Max hops reached"}`),
        table
    );
}
