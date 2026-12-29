// Lazy-loaded In-App Module Hub (Option A):
// Shared between the Header Module Hub modal and Setup Wizard Step 4.
// Features: ★ Recommended hardware/system badges, clickable Module Detail Popups,
// 1-Click Role Bundles, Safe Ephemeral Quick Run, Hide/Show/Uninstall/Install, and Stack Codes (RCW1-...).

function createModuleHubView({
    container,
    invoke,
    getModuleState,
    setModuleState,
    quickRunModule = null,
    confirmAction = null,
    showToast = () => {},
    onCloseHost = null,
    toggleAttrName = "mhubToggle"
}) {
    const CATALOG = [
        { id: "netmanager", view: "network", icon: "📡", name: "Network Manager", cat: "Top", desc: "Adapters, 4-stage check, dropout recorder & routes.", tips: "Use the 4-stage pipeline (Adapter → Gateway → DNS → Internet) or arm the Dropout Recorder to log flaky ISP drops.", recommendedWhen: "Recommended for every PC — especially if you troubleshoot Wi-Fi drops, DNS issues, or LAN speeds." },
        { id: "tasksports", view: "tasks", icon: "🧭", name: "Tasks & Ports", cat: "Top", desc: "Processes, Windows services & listening TCP/UDP ports.", tips: "Spot crashed Automatic Windows services in red and map any listening port straight to its owning PID.", recommendedWhen: "Recommended for every PC — essential for diagnosing CPU/RAM hogs, services, and open ports." },
        { id: "diagx", view: "diagx", icon: "🩺", name: "Crash & Event Logs", cat: "Top", desc: "10-channel Event Log & BSOD crash analyzer.", tips: "Click colored bars on the timeline to jump straight to errors in that time slice, or use 'Why did my PC restart?' after a crash.", recommendedWhen: "Recommended for every PC — invaluable when troubleshooting freezes, driver crashes, or unexpected reboots." },
        { id: "creatorstudio", view: "creatorstudio", icon: "🎙️", name: "Creator Studio", cat: "Gaming", desc: "OBS WebSocket v5, WASAPI audio guard, USB controller map, Key Lights, Control Deck & NLE cache cleaner (FilmCraft, Resolve, Premiere).", tips: "Run Go-Live Check before streaming to catch muted mics, 44.1/48 kHz desync, USB Suspend, or low recording drive space; pair OBS live state with quiet fans & Key Lights.", recommendedWhen: "Recommended if you stream on Twitch/YouTube, record gameplay/tutorials in OBS, or edit videos in FilmCraft, DaVinci Resolve, or Premiere Pro." },
        { id: "steamprofile", view: "steamprofile", icon: "🎲", name: "Gaming Library", cat: "Gaming", desc: "Steam, Epic, GOG, EA, Ubisoft libraries & Game Roulette.", tips: "Add an optional DPAPI-encrypted Steam Web API key to see your entire unplayed backlog and spin Game Roulette.", recommendedWhen: "Recommended if you play PC games across Steam, Epic, GOG, EA, or Ubisoft." },
        { id: "gameprofiles", view: "gameprofiles", icon: "🎮", name: "Game Profiles", cat: "Gaming", desc: "Hybrid/X3D CPU routing, EcoQoS & Anti-Cheat Safe Mode.", tips: "Automatically engages Anti-Cheat Safe Mode when Vanguard, EAC, BattlEye, Javelin, FACEIT, or ACE is detected.", recommendedWhen: "Recommended if you play PC games on Hybrid Intel (P/E-Core) or dual-CCD AMD X3D CPUs." },
        { id: "gameblackbox", view: "gameblackbox", icon: "📈", name: "Game Capture & Compare", cat: "Gaming", desc: "90s rolling frametime capture & A/B compare.", tips: "Press Ctrl+Shift+F9 right after a stutter to save the last 90 seconds of ETW frametimes, temps, and background spikes.", recommendedWhen: "Recommended if you tune PC games and want Before/After proof of whether a tweak improved 1% lows." },
        { id: "gamepad", view: "gamepad", icon: "🕹️", name: "Input & HID Lab", cat: "Gaming", desc: "PS1-PS5, Xbox, Switch, ANSI keyboard, mouse & latency.", tips: "Tests PS4/PS5 touchpads, Xbox + PlayStation simultaneously, mouse polling up to 8000 Hz, and keyboard NKRO/chatter.", recommendedWhen: "Recommended if you use PlayStation/Xbox/Switch controllers, HOTAS, or want to test mouse/keyboard chatter." },
        { id: "gamingdevices", view: "gamingdevices", icon: "🎧", name: "Bluetooth Devices", cat: "Gaming", desc: "WinRT Classic/BLE Connect/Disconnect & nearby pairing.", tips: "Connect/disconnect paired headphones or controllers directly and switch your Windows default audio output in 1 click.", recommendedWhen: "Recommended if your PC has Bluetooth and you use wireless headsets, earbuds, or controllers." },
        { id: "rgbstudio", view: "rgbstudio", icon: "🌈", name: "RGB Lighting Studio", cat: "Gaming", desc: "Native USB HID, GPU NVAPI & PawnIO SMBus RGB.", hardwareBus: true, tips: "Controls motherboard, RAM, GPU, and USB HID lighting natively without heavy vendor bloatware suites.", recommendedWhen: "Recommended if your PC has RGB RAM, motherboard headers, GPU lighting, or RGB peripherals." },
        { id: "phonelink", view: "phonelink", icon: "📱", name: "Phone Link (Android Hub)", cat: "Ops & Guard", desc: "USB/Wi-Fi ADB telemetry, scrcpy mirror & file push.", tips: "Click red ADB/scrcpy pills to install official portable tools in 1 click, then mirror your Android screen over USB or Wi-Fi.", recommendedWhen: "Recommended if you use an Android phone and want high-FPS screen mirroring or wireless file transfers." },
        { id: "alerts", view: "alerts", icon: "🔔", name: "Smart Alerts", cat: "Ops & Guard", desc: "Thermal, RAM, storage & network watchdog rules.", tips: "Stays silent by default — add opt-in rules for high CPU/GPU temps, low free disk space, or network drops.", recommendedWhen: "Recommended if you want automated warnings when temperatures spike or a drive fills up." },
        { id: "snapshots", view: "snapshots", icon: "📸", name: "System Snapshots", cat: "Ops & Guard", desc: "System snapshots, What Changed timeline & restore points.", tips: "Use the 'What Changed?' timeline to correlate Windows Updates, driver updates, and app installs with crashes.", recommendedWhen: "Recommended if you tweak drivers/software often and want a clear before/after diff." },
        { id: "backupsync", view: "backupsync", icon: "💾", name: "Backup & Sync", cat: "Ops & Guard", desc: "Robocopy incremental & versioned mirror jobs.", tips: "Supports Dry-Run previews and an opt-in _CoreWatch_Previous versioning vault so mirror jobs never silently lose files.", recommendedWhen: "Recommended if you back up project folders, saves, or media to a secondary drive or NAS." },
        { id: "battery", view: "battery", icon: "🔋", name: "Battery & Peripherals", cat: "Ops & Guard", desc: "Laptop battery health, wear & wireless power.", tips: "Tracks battery design vs. full-charge capacity wear % and wireless mouse/headset battery levels.", recommendedWhen: "Recommended for laptops, handhelds (ROG Ally/Legion Go), or systems with UPS/wireless battery peripherals." },
        { id: "security", view: "security", icon: "🛡️", name: "Security & Repair", cat: "Ops & Guard", desc: "Defender, Secure Boot, Anti-Cheat readiness & SFC/DISM.", tips: "Checks Secure Boot, TPM 2.0, HVCI, and Vulnerable Driver Blocklist required by Riot Vanguard and modern anti-cheats.", recommendedWhen: "Recommended for every PC — quick verification of Windows security posture, Anti-Cheat readiness, and SFC/DISM repair." },
        { id: "thermal", view: "thermal", icon: "🌡️", name: "Thermal & Cooling Lab", cat: "System", desc: "CPU/GPU/AIO temps, fan curves & health checks.", hardwareBus: true, tips: "Enforces hard minimum safety floors on AIO pumps & fans and restores BIOS Auto cooling cleanly on exit.", recommendedWhen: "Recommended for every PC — essential for monitoring CPU/GPU/NVMe temperatures and tuning quiet fan curves." },
        { id: "boardmap", view: "boardmap", icon: "🗺️", name: "Motherboard Blueprint", cat: "System", desc: "Interactive editable PCB map with live fans, temps & RGB.", tips: "Drag & resize headers on a 10px grid, right-click to rotate text, bind SuperIO fans/AIO pump & live sensors, and save JSON layouts.", recommendedWhen: "Recommended for desktop PCs if you want a visual PCB diagram of fan headers, AIO pump, M.2 slots, and live temps." },
        { id: "apps", view: "apps", icon: "📦", name: "App & Install Center", cat: "System", desc: "Installed apps, updates, WinGet/Choco/Scoop & catalog.", tips: "Click red OFF manager pills to install WinGet/Choco/Scoop, or browse the Curated Catalog with 1-click install/uninstall.", recommendedWhen: "Recommended for every PC — keeps apps updated cleanly with false-positive track-mismatch protection." },
        { id: "diskmap", view: "diskmap", icon: "🗺️", name: "Disk Map & Cleaner", cat: "System", desc: "Visual treemap, partitioner & safe cache cleaner.", tips: "Distinguishes OneDrive online-only stubs (0 B local) from real disk hogs and provides a safe Recycle preview.", recommendedWhen: "Recommended for every PC — fastest way to reclaim SSD space safely." },
        { id: "writewatch", view: "writewatch", icon: "✍️", name: "SSD Write Monitor", cat: "System", desc: "Live per-app SSD writes, burn rate & hot-file watcher.", tips: "Spots runaway background apps burning SSD TBW and lets you throttle I/O priority (with anti-cheat processes protected).", recommendedWhen: "Recommended if you want to monitor SSD wear/TBW or catch apps writing excessively in the background." },
        { id: "profiles", view: "profiles", icon: "⚡", name: "Profiles & Scenes", cat: "System", desc: "Power plans, Focus Assist & automation scenes.", tips: "Orchestrate Power Plan + Cooling Preset + RGB + Micro-HUD in one click from the header mode pill.", recommendedWhen: "Recommended if you switch between Work, Gaming, Streaming, or Quiet Night modes." },
        { id: "startup", view: "startup", icon: "🚀", name: "Startup Apps", cat: "System", desc: "Boot registry & Startup folder entries.", tips: "Inspects HKCU/HKLM Run keys and Startup folders so you can trim slow boot items cleanly.", recommendedWhen: "Recommended if you want faster Windows boot times and fewer background tray apps." },
        { id: "sharing", view: "sharing", icon: "📂", name: "SMB Sharing Center", cat: "System", desc: "Windows SMB shares & permissions.", tips: "Create, audit, or remove Windows network folder shares without digging through Computer Management.", recommendedWhen: "Recommended if you share folders across your home LAN or NAS." },
        { id: "devices", view: "devices", icon: "🔧", name: "Devices & Drivers", cat: "System", desc: "Signed drivers, driver age & error inspector.", tips: "Surfaces PnP devices with error codes and inspects signed driver versions & ages.", recommendedWhen: "Recommended when troubleshooting unknown USB/PCI devices or outdated drivers." },
        { id: "organizer", view: "organizer", icon: "🗂️", name: "File Organizer", cat: "System", desc: "Rule-based file sorting with dry-run & undo.", tips: "Always preview with Dry Run first; supports atomic moves and full undo.", recommendedWhen: "Recommended if you like automating Downloads or desktop folder cleanup." },
        { id: "plugins", view: "plugins", icon: "🧩", name: "Plugins & SDK", cat: "System", desc: "Community PowerShell, Python, Node & .rs plugins.", tips: "Generate starter PowerShell or native Rust (.rs) plugins with live telemetry piped over stdin.", recommendedWhen: "Recommended for developers and modders building custom CoreWatch telemetry plugins." },
        { id: "winsystem", view: "winsystem", icon: "🪟", name: "Windows System", cat: "System", desc: "Reversible post-install OS tweaks, privacy, lockout policy & Explorer UX.", tips: "Captures pre-change backups automatically before applying so you can revert any tweak or undo a full batch anytime.", recommendedWhen: "Recommended for every PC — configure privacy, classic Win11 context menu, raw mouse input, and account lockout safety." },
        { id: "homelab", view: "homelab", icon: "🌐", name: "Multi-PC / Homelab", cat: "Dev & Work", desc: "Proxmox VE clusters, Fleet Agents, SSH & HTTP probes.", tips: "Add Proxmox VE hosts on port 8006 with a DPAPI-encrypted API Token for live VM/LXC Start, Reboot, Shutdown, and Stop.", recommendedWhen: "Recommended if you run a Proxmox server, NAS, homelab, or secondary PCs on your network." },
        { id: "docker", view: "docker", icon: "🐳", name: "Docker & Dev Services", cat: "Dev & Work", desc: "Containers, compose stacks & local dev services.", tips: "Start, stop, restart, or inspect logs for Docker containers and compose stacks directly.", recommendedWhen: "Recommended if you run Docker Desktop or local containers." },
        { id: "wsl", view: "wsl", icon: "🐧", name: "WSL Manager", cat: "Dev & Work", desc: "Distros, VHDX disk usage & .wslconfig editor.", tips: "Monitor VHDX sizes and safely tune .wslconfig memory, CPU, and mirrored networking without losing comments.", recommendedWhen: "Recommended if you use Windows Subsystem for Linux (WSL2)." },
        { id: "sshcerts", view: "sshcerts", icon: "🔐", name: "SSH & Certificates", cat: "Dev & Work", desc: "~/.ssh/config launcher & Windows certificate store.", tips: "1-click launch SSH hosts in Windows Terminal and watch for expiring local certificates.", recommendedWhen: "Recommended if you connect to Linux servers over SSH or manage local TLS certificates." },
        { id: "github", view: "github", icon: "🐙", name: "GitHub Manager", cat: "Dev & Work", desc: "Local Git repos, cloning & GitHub Releases.", tips: "Launch local repos straight into VS Code or Terminal and inspect GitHub Releases.", recommendedWhen: "Recommended if you actively maintain Git/GitHub repositories on this PC." },
        { id: "jira", view: "jira", icon: "📋", name: "Jira Manager", cat: "Dev & Work", desc: "Assigned Jira issues, transitions & worklogs.", tips: "Credentials are stored encrypted with Windows DPAPI (CryptProtectData).", recommendedWhen: "Recommended if you track sprint tickets in Jira Cloud or Data Center." }
    ];

    const ALL_IDS = CATALOG.map((m) => m.id);
    const BUNDLES = [
        { id: "minimal", label: "Core Only (Minimal)", enable: [] },
        { id: "essentials", label: "Home & Essentials", enable: ["netmanager", "tasksports", "diagx", "alerts", "snapshots", "backupsync", "battery", "security", "profiles", "startup", "apps", "diskmap", "organizer", "rgbstudio", "winsystem"] },
        { id: "gamer", label: "Gamer & RGB", enable: ["netmanager", "tasksports", "diagx", "steamprofile", "gameprofiles", "gameblackbox", "gamepad", "gamingdevices", "rgbstudio", "thermal", "boardmap", "alerts", "profiles", "apps", "winsystem"] },
        { id: "creator", label: "🎬 Creator & Streamer", enable: ["creatorstudio", "netmanager", "tasksports", "diagx", "thermal", "rgbstudio", "profiles", "diskmap", "writewatch", "organizer", "backupsync", "alerts", "homelab", "apps", "winsystem"] },
        { id: "developer", label: "Developer", enable: ["netmanager", "tasksports", "diagx", "github", "jira", "wsl", "docker", "sshcerts", "homelab", "alerts", "backupsync", "profiles", "startup", "apps", "diskmap", "winsystem"] },
        { id: "itpro", label: "IT / Homelab", enable: ["netmanager", "tasksports", "diagx", "homelab", "sshcerts", "alerts", "snapshots", "backupsync", "security", "profiles", "startup", "sharing", "apps", "diskmap", "writewatch", "devices", "thermal", "boardmap", "winsystem"] },
        { id: "full", label: "Full Suite (All)", enable: ALL_IDS }
    ];

    let activeCat = "All";
    let searchQuery = "";
    let recReasons = {};
    let detailModal = null;

    const disabledFromEnabled = (enabledIds) => {
        const set = new Set(enabledIds);
        return ALL_IDS.filter((id) => !set.has(id));
    };

    const applyEnabledList = async (enabledIds) => {
        const enabledSet = new Set(enabledIds);
        const { uninstalled } = getModuleState();
        await setModuleState(disabledFromEnabled(enabledIds), uninstalled.filter((id) => !enabledSet.has(id)));
    };

    const encodeStackCode = () => {
        const { disabled, uninstalled } = getModuleState();
        const combined = [...new Set([...disabled, ...uninstalled])].filter((id) => ALL_IDS.includes(id));
        const payload = JSON.stringify({ v: 1, disabled: combined });
        const bytes = new TextEncoder().encode(payload);
        let bin = "";
        for (const b of bytes) bin += String.fromCharCode(b);
        return "RCW1-" + btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
    };

    const decodeStackCode = (code) => {
        const trimmed = String(code || "").trim();
        if (!trimmed.startsWith("RCW1-")) throw new Error("Invalid Stack Code (must start with RCW1-).");
        const b64 = trimmed.slice(5).replace(/-/g, "+").replace(/_/g, "/");
        const bin = atob(b64);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        const parsed = JSON.parse(new TextDecoder().decode(bytes));
        if (!parsed || parsed.v !== 1 || !Array.isArray(parsed.disabled)) {
            throw new Error("Unsupported Stack Code payload.");
        }
        const allow = new Set(ALL_IDS);
        return parsed.disabled.filter((id) => typeof id === "string" && allow.has(id));
    };

    const toggleModule = async (m) => {
        const cur = getModuleState();
        const isUninstalled = cur.uninstalled.includes(m.id);
        const isHidden = !isUninstalled && cur.disabled.includes(m.id);
        if (isUninstalled) {
            await setModuleState(
                cur.disabled.filter((id) => id !== m.id),
                cur.uninstalled.filter((id) => id !== m.id)
            );
            showToast(`${m.name} installed.`, "ok", 1800);
        } else if (isHidden) {
            await setModuleState(cur.disabled.filter((id) => id !== m.id), cur.uninstalled);
            showToast(`${m.name} shown in navigation.`, "ok", 1800);
        } else {
            await setModuleState([...cur.disabled, m.id], cur.uninstalled);
            showToast(`${m.name} hidden from navigation.`, "ok", 1800);
        }
        render();
    };

    const uninstallModule = async (m) => {
        const ok = confirmAction
            ? await confirmAction(`Uninstall ${m.name}?`, `Disable ${m.name} and block its background/IPC commands until reinstalled?`, "Uninstall")
            : true;
        if (!ok) return false;
        const cur = getModuleState();
        await setModuleState(
            cur.disabled.filter((id) => id !== m.id),
            [...cur.uninstalled, m.id]
        );
        render();
        showToast(`${m.name} uninstalled.`, "info", 2000);
        return true;
    };

    const openDetailModal = (m) => {
        if (!detailModal) {
            detailModal = document.createElement("dialog");
            detailModal.id = "mhubDetailModal";
            detailModal.className = "mhub-detail-dialog";
            detailModal.addEventListener("click", (ev) => {
                if (ev.target === detailModal) detailModal.close();
            });
            document.body.append(detailModal);
        }
        const cur = getModuleState();
        const isUninstalled = cur.uninstalled.includes(m.id);
        const isHidden = !isUninstalled && cur.disabled.includes(m.id);
        const reason = recReasons[m.id];

        const shell = document.createElement("div");
        shell.className = "mhub-detail-shell";

        const head = document.createElement("div");
        head.className = "mhub-detail-head";
        const titleWrap = document.createElement("div");
        const h3 = document.createElement("h3");
        h3.textContent = `${m.icon} ${m.name}`;
        const sub = document.createElement("div");
        sub.className = "mhub-sub";
        sub.textContent = `${m.cat} · ${isUninstalled ? "Uninstalled" : isHidden ? "Hidden (0 KB UI idle)" : "Enabled"}`;
        titleWrap.append(h3, sub);
        const closeBtn = document.createElement("button");
        closeBtn.type = "button";
        closeBtn.className = "console-clear-btn";
        closeBtn.textContent = "✕";
        closeBtn.addEventListener("click", () => detailModal.close());
        head.append(titleWrap, closeBtn);
        shell.append(head);

        if (reason) {
            const recNote = document.createElement("div");
            recNote.className = "mhub-detail-rec";
            recNote.textContent = `★ Recommended for your system: ${reason}`;
            shell.append(recNote);
        }

        const addSection = (label, text) => {
            const sec = document.createElement("div");
            sec.className = "mhub-detail-sec";
            const strong = document.createElement("strong");
            strong.textContent = label;
            const p = document.createElement("p");
            p.textContent = text;
            sec.append(strong, p);
            shell.append(sec);
        };
        addSection("What it does", `${m.desc} ${m.tips}`);
        addSection("Who / When it's recommended", m.recommendedWhen);

        const foot = document.createElement("div");
        foot.className = "mhub-detail-actions";
        const togBtn = document.createElement("button");
        togBtn.type = "button";
        togBtn.className = isUninstalled || isHidden ? "console-clear-btn btn-accent-action" : "console-clear-btn";
        togBtn.textContent = isUninstalled ? "⬇ Install Module" : isHidden ? "＋ Show in Navigation" : "Hide from Navigation";
        togBtn.addEventListener("click", async () => {
            await toggleModule(m);
            detailModal.close();
        });
        foot.append(togBtn);

        if (quickRunModule && !m.hardwareBus) {
            const qrBtn = document.createElement("button");
            qrBtn.type = "button";
            qrBtn.className = "console-clear-btn";
            qrBtn.textContent = "⚡ Quick Run";
            qrBtn.addEventListener("click", () => {
                detailModal.close();
                onCloseHost?.();
                quickRunModule(m.view);
            });
            foot.append(qrBtn);
        }

        if (!isUninstalled) {
            const unBtn = document.createElement("button");
            unBtn.type = "button";
            unBtn.className = "console-clear-btn";
            unBtn.textContent = "Uninstall";
            unBtn.addEventListener("click", async () => {
                if (await uninstallModule(m)) detailModal.close();
            });
            foot.append(unBtn);
        }

        shell.append(foot);
        detailModal.replaceChildren(shell);
        if (!detailModal.open) detailModal.showModal();
    };

    container.innerHTML = `
        <div class="mhub-bundles" data-mhub-bundles></div>
        <div class="mhub-stack-row">
            <button type="button" data-mhub-copy class="console-clear-btn">🔗 Copy Stack Code</button>
            <input type="text" data-mhub-import-input class="tab-search-input" placeholder="Paste Stack Code (RCW1-...) to apply…">
            <button type="button" data-mhub-import-btn class="console-clear-btn btn-accent-action">Import Code</button>
        </div>
        <div class="mhub-filter-row">
            <input type="search" data-mhub-search class="tab-search-input" placeholder="Filter modules or click any card for details…">
            <div data-mhub-cats class="mhub-cats"></div>
        </div>
        <div data-mhub-grid class="mhub-grid"></div>
    `;

    const bundlesRow = container.querySelector("[data-mhub-bundles]");
    for (const b of BUNDLES) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "console-clear-btn";
        btn.textContent = b.label;
        btn.addEventListener("click", async () => {
            await applyEnabledList(b.enable);
            render();
            showToast(`Applied '${b.label}' module bundle.`, "ok");
        });
        bundlesRow.append(btn);
    }

    const catsRow = container.querySelector("[data-mhub-cats]");
    for (const cat of ["All", "★ Recommended", "Top", "Gaming", "Ops & Guard", "System", "Dev & Work"]) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "console-clear-btn" + (cat === activeCat ? " btn-accent-action" : "");
        btn.textContent = cat;
        btn.addEventListener("click", () => {
            activeCat = cat;
            for (const c of catsRow.querySelectorAll("button")) {
                c.classList.toggle("btn-accent-action", c.textContent === cat);
            }
            render();
        });
        catsRow.append(btn);
    }

    container.querySelector("[data-mhub-search]").addEventListener("input", (ev) => {
        searchQuery = ev.currentTarget.value || "";
        render();
    });

    container.querySelector("[data-mhub-copy]").addEventListener("click", async () => {
        const code = encodeStackCode();
        try {
            await navigator.clipboard.writeText(code);
            showToast("Copied Stack Code to clipboard!", "ok");
        } catch {
            const inp = container.querySelector("[data-mhub-import-input]");
            if (inp) inp.value = code;
            showToast("Stack Code placed in input box.", "info");
        }
    });

    container.querySelector("[data-mhub-import-btn]").addEventListener("click", async () => {
        const inp = container.querySelector("[data-mhub-import-input]");
        try {
            const nextDisabled = decodeStackCode(inp?.value);
            const disabledSet = new Set(nextDisabled);
            const { uninstalled } = getModuleState();
            await setModuleState(nextDisabled, uninstalled.filter((id) => disabledSet.has(id)));
            render();
            showToast("Imported Stack Code successfully.", "ok");
        } catch (err) {
            showToast(String(err.message || err), "crit");
        }
    });

    const render = () => {
        const { disabled, uninstalled } = getModuleState();
        const disabledSet = new Set(disabled);
        const uninstalledSet = new Set(uninstalled);
        const grid = container.querySelector("[data-mhub-grid]");
        if (!grid) return;
        grid.replaceChildren();
        const q = searchQuery.trim().toLowerCase();
        const items = CATALOG.filter((m) => {
            if (activeCat === "★ Recommended" && !recReasons[m.id]) return false;
            else if (activeCat !== "All" && activeCat !== "★ Recommended" && m.cat !== activeCat) return false;
            if (q && !(`${m.name} ${m.cat} ${m.desc} ${m.recommendedWhen}`.toLowerCase().includes(q))) return false;
            return true;
        });

        for (const m of items) {
            const isUninstalled = uninstalledSet.has(m.id);
            const isHidden = !isUninstalled && disabledSet.has(m.id);
            const recWhy = recReasons[m.id];

            const card = document.createElement("div");
            card.className = "mhub-card" + (isUninstalled || isHidden ? " is-hidden" : "");
            card.title = "Click for module overview, tips & when it is recommended";
            card.addEventListener("click", (ev) => {
                if (ev.target.closest("button")) return;
                openDetailModal(m);
            });

            const head = document.createElement("div");
            head.className = "mhub-card-head";
            const title = document.createElement("strong");
            title.textContent = `${m.icon} ${m.name}`;
            const pills = document.createElement("div");
            pills.className = "mhub-card-pills";
            if (recWhy) {
                const recPill = document.createElement("span");
                recPill.className = "mhub-pill is-rec";
                recPill.textContent = "★ Recommended";
                recPill.title = recWhy;
                pills.append(recPill);
            }
            const badge = document.createElement("span");
            badge.className = "mhub-pill " + (isUninstalled || isHidden ? "is-off" : "is-on");
            badge.textContent = isUninstalled ? "Uninstalled" : isHidden ? "Hidden" : "Enabled";
            pills.append(badge);
            head.append(title, pills);

            const meta = document.createElement("div");
            meta.className = "mhub-card-meta";
            meta.textContent = `${m.cat} · Click card for details`;

            const desc = document.createElement("div");
            desc.className = "mhub-card-desc";
            desc.textContent = m.desc;

            const acts = document.createElement("div");
            acts.className = "mhub-card-actions";

            const togBtn = document.createElement("button");
            togBtn.type = "button";
            togBtn.dataset[toggleAttrName] = m.id;
            togBtn.className = isUninstalled || isHidden ? "console-clear-btn btn-accent-action" : "console-clear-btn";
            togBtn.textContent = isUninstalled ? "⬇ Install" : isHidden ? "＋ Show" : "Hide";
            togBtn.addEventListener("click", () => void toggleModule(m));
            acts.append(togBtn);

            if (quickRunModule && !m.hardwareBus) {
                const qrBtn = document.createElement("button");
                qrBtn.type = "button";
                qrBtn.className = "console-clear-btn";
                qrBtn.title = "Open temporarily without adding to your top bar";
                qrBtn.textContent = "⚡ Quick Run";
                qrBtn.addEventListener("click", () => {
                    onCloseHost?.();
                    quickRunModule(m.view);
                });
                acts.append(qrBtn);
            }

            if (!isUninstalled) {
                const unBtn = document.createElement("button");
                unBtn.type = "button";
                unBtn.dataset.mhubUninstall = m.id;
                unBtn.className = "console-clear-btn";
                unBtn.textContent = "Uninstall";
                unBtn.addEventListener("click", () => void uninstallModule(m));
                acts.append(unBtn);
            }

            card.append(head, meta, desc, acts);
            grid.append(card);
        }
    };

    const loadRecommendations = async () => {
        try {
            const res = await invoke("detect_recommended_modules");
            recReasons = res?.reasons && typeof res.reasons === "object" ? res.reasons : {};
            render();
        } catch {
            recReasons = {};
        }
    };

    return { render, loadRecommendations, totalCount: CATALOG.length };
}

function createModuleHub({ invoke, getModuleState, setModuleState, quickRunModule, confirmAction, showToast }) {
    let dialog = null;
    let viewCtrl = null;

    const syncCount = () => {
        if (!dialog || !viewCtrl) return;
        const { disabled, uninstalled } = getModuleState();
        const hiddenUnion = new Set([...disabled, ...uninstalled]);
        const countEl = dialog.querySelector("#mhub-count");
        if (countEl) countEl.textContent = `${viewCtrl.totalCount - hiddenUnion.size} / ${viewCtrl.totalCount} active`;
    };

    const ensureDialog = () => {
        if (dialog) return dialog;
        dialog = document.createElement("dialog");
        dialog.id = "moduleHubModal";
        dialog.className = "mod-hub-dialog";
        dialog.innerHTML = `
            <div class="mhub-shell">
                <div class="mhub-header">
                    <div>
                        <h2>🧩 Module Hub <span id="mhub-count" class="mhub-count"></span></h2>
                        <div class="mhub-sub">Click any module card for details &amp; tips. Badges mark tools recommended for your hardware.</div>
                    </div>
                    <button type="button" id="mhub-close" class="console-clear-btn">✕ Close</button>
                </div>
                <div id="mhub-host" class="mhub-host"></div>
            </div>
        `;
        document.body.append(dialog);
        dialog.querySelector("#mhub-close").addEventListener("click", () => dialog.close());
        dialog.addEventListener("click", (ev) => {
            if (ev.target === dialog) dialog.close();
        });

        viewCtrl = createModuleHubView({
            container: dialog.querySelector("#mhub-host"),
            invoke,
            getModuleState,
            setModuleState: async (d, u) => {
                await setModuleState(d, u);
                syncCount();
            },
            quickRunModule,
            confirmAction,
            showToast,
            onCloseHost: () => dialog.close()
        });
        return dialog;
    };

    const open = async () => {
        const dlg = ensureDialog();
        viewCtrl.render();
        syncCount();
        if (!dlg.open) dlg.showModal();
        await viewCtrl.loadRecommendations();
    };

    return { open };
}
