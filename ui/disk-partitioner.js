"use strict";

function createDiskPartitioner(invoke) {
    const modal = byId("diskPartitionerModal");
    const openBtn = byId("btnOpenDiskPartitioner");
    const pausedHint = byId("lblStorageTelemetryPaused");
    const bodyEl = byId("dpDiskList");
    const inspectorEl = byId("dpInspector");
    const statusEl = byId("dpStatusText");
    const adminBanner = byId("dpAdminBanner");
    const queueBar = byId("dpQueueBar");
    const extraBar = byId("dpExtraBar");
    const queueModeBtn = byId("dpQueueModeBtn");
    let state = null;
    let selectedDisk = null;
    let selectedSegmentKey = null;
    const collapsedDisks = new Set();
    let queueMode = localStorage.getItem("cw.dp.queueMode") === "true";
    const pendingQueue = [];
    let busy = false;
    let scanning = false;
    let opening = false;

    const segKey = (seg) => `${seg.diskNumber}|${seg.kind}|${seg.partitionNumber}|${seg.offsetBytes}`;
    function resolveSelectedSegment() {
        if (!state || !selectedSegmentKey) return null;
        for (const d of state.disks) {
            for (const s of d.segments) {
                if (segKey(s) === selectedSegmentKey) return s;
            }
        }
        return null;
    }

    function setBusy(next, message) {
        busy = next;
        for (const btn of modal.querySelectorAll("button")) {
            btn.disabled = next;
        }
        if (message) statusEl.textContent = message;
        if (!next) {
            for (const id of ["dpCloseBtn", "dpRescanBtn", "dpDiskMgmtBtn", "dpQueueModeBtn", "dpVhdBtn", "dpBackupBtn", "dpCompareBtn"]) {
                const btn = byId(id);
                if (btn) btn.disabled = false;
            }
            if (state) renderInspector();
            renderQueueBar();
        }
    }

    function setPausedUi(paused) {
        if (pausedHint) pausedHint.hidden = !paused;
        show("status", paused ? "Paused (Partitioner)" : "Live telemetry");
    }

    function stampText() {
        if (!state?.scannedAtMs) return "";
        return ` · Scanned ${new Date(state.scannedAtMs).toLocaleTimeString()}`;
    }

    async function loadDisks(rescan = false) {
        if (busy || scanning) return;
        scanning = true;
        setBusy(true, rescan ? "Rescanning Windows storage buses…" : "Loading physical disks…");
        try {
            state = await invoke("dp_list_disks", { rescan });
            render();
            statusEl.textContent = (state.notice || `${state.disks.length} physical disk(s) detected.`) + stampText();
        } catch (err) {
            statusEl.textContent = String(err);
            log("Disk Partitioner: " + String(err));
        } finally {
            scanning = false;
            setBusy(false);
        }
    }

    function describeAction(action) {
        switch (action.kind) {
            case "initialize": return `Initialize Disk ${action.disk} as ${action.style}`;
            case "create_partition": return `Create ${action.file_system} partition on Disk ${action.disk}${action.size_mb ? ` (${action.size_mb} MB)` : " (Max)"}`;
            case "format_partition": return `Format Disk ${action.disk} Part ${action.partition} (${action.file_system})`;
            case "resize_partition": return `Resize Disk ${action.disk} Part ${action.partition} → ${action.size_mb} MB`;
            case "split_partition": return `Split ${action.new_size_mb} MB (${action.file_system}) off Disk ${action.disk} Part ${action.partition}`;
            case "set_letter": return `${action.drive_letter ? `Assign ${action.drive_letter}:` : "Remove letter"} on Disk ${action.disk} Part ${action.partition}`;
            case "set_label": return `Set label '${action.label}' on Disk ${action.disk} Part ${action.partition}`;
            case "delete_partition": return `Delete Disk ${action.disk} Part ${action.partition}`;
            case "clear_disk": return `Clear all partitions on Disk ${action.disk}`;
            case "set_online": return `Set Disk ${action.disk} ${action.online ? "Online" : "Offline"}`;
            default: return action.kind;
        }
    }

    const READ_ONLY_KINDS = new Set(["open_disk_mgmt", "validate_mbr2_gpt", "repair_volume", "mount_vhd", "detach_vhd", "create_vhd", "convert_mbr2_gpt"]);

    function renderQueueBar() {
        if (queueModeBtn) {
            queueModeBtn.classList.toggle("active", queueMode);
            queueModeBtn.setAttribute("aria-pressed", String(queueMode));
            queueModeBtn.textContent = queueMode
                ? `📋 Queue: ON${pendingQueue.length ? ` (${pendingQueue.length})` : ""}`
                : "📋 Queue: OFF";
        }
        if (!queueBar) return;
        if (!pendingQueue.length && !queueMode) {
            queueBar.hidden = true;
            queueBar.replaceChildren();
            return;
        }
        queueBar.hidden = false;
        queueBar.replaceChildren();
        const head = element("div", "dp-action-title");
        head.textContent = pendingQueue.length
            ? `Pending Operations Queue (${pendingQueue.length})`
            : "Queue Mode Active — operations you perform will be staged here before applying.";
        queueBar.append(head);
        if (pendingQueue.length) {
            const list = document.createElement("div");
            list.style.display = "flex";
            list.style.flexDirection = "column";
            list.style.gap = "3px";
            list.style.margin = "4px 0 6px";
            pendingQueue.forEach((item, idx) => {
                const row = element("div", "dashboard-hint");
                row.textContent = `${idx + 1}. ${item.label}`;
                list.append(row);
            });
            const acts = element("div", "panel-actions");
            const undoBtn = actionButton("↩ Undo", () => {
                pendingQueue.pop();
                renderQueueBar();
            });
            const discardBtn = actionButton("✕ Discard All", () => {
                pendingQueue.length = 0;
                renderQueueBar();
            });
            const applyBtn = actionButton(`▶ Apply All (${pendingQueue.length})`, async () => {
                if (busy || !pendingQueue.length) return;
                const summary = pendingQueue.map((x, i) => `${i + 1}. ${x.label}`).join("\n");
                if (!(await confirmDashboardAction(
                    `Apply ${pendingQueue.length} Queued Operation(s)?`,
                    `Execute the following storage changes in order:\n\n${summary}`,
                    `Apply ${pendingQueue.length} Change(s)`
                ))) return;
                setBusy(true, `Applying ${pendingQueue.length} queued operation(s)…`);
                let applied = 0;
                try {
                    while (pendingQueue.length) {
                        const next = pendingQueue[0];
                        statusEl.textContent = `Executing (${applied + 1}): ${next.label}…`;
                        state = await invoke("dp_action", { action: next.action });
                        pendingQueue.shift();
                        applied++;
                    }
                    render();
                    statusEl.textContent = `Applied ${applied} queued operation(s).` + stampText();
                    window.showToast?.(`Applied ${applied} storage operation(s)`, "ok");
                } catch (err) {
                    render();
                    statusEl.textContent = `Queue stopped after ${applied} operation(s): ${String(err)}`;
                    window.showToast?.(String(err), "crit", 4500);
                } finally {
                    setBusy(false);
                }
            });
            applyBtn.className = "console-clear-btn btn-accent-action";
            applyBtn.disabled = !state?.isAdmin;
            acts.append(undoBtn, discardBtn, applyBtn);
            queueBar.append(list, acts);
        }
    }

    async function runAction(action, confirmTitle, confirmBody) {
        if (busy) return;
        if (queueMode && !READ_ONLY_KINDS.has(action.kind)) {
            const label = describeAction(action);
            pendingQueue.push({ label, action });
            renderQueueBar();
            statusEl.textContent = `Queued: ${label} (${pendingQueue.length} pending). Click 'Apply All' to commit.`;
            window.showToast?.(`Queued: ${label}`, "info", 1800);
            return;
        }
        if (confirmTitle && !(await confirmDashboardAction(confirmTitle, confirmBody, "Confirm"))) return;
        setBusy(true, "Executing Windows storage operation…");
        try {
            state = await invoke("dp_action", { action });
            render();
            statusEl.textContent = (state.notice || "Operation completed.") + stampText();
            log("Disk Partitioner: " + (state.notice || action.kind));
            window.showToast?.(state.notice || "Storage operation completed", "ok");
        } catch (err) {
            statusEl.textContent = String(err);
            log("Disk Partitioner error: " + String(err));
            window.showToast?.(String(err), "crit", 4000);
        } finally {
            setBusy(false);
        }
    }

    function render() {
        if (!state) return;
        adminBanner.hidden = state.isAdmin;
        bodyEl.replaceChildren();
        if (!state.disks.length) {
            bodyEl.append(element("div", "driver-text-node", "No physical disks reported by Windows Storage."));
            inspectorEl.replaceChildren(element("p", "dashboard-hint", "Select a disk or partition to inspect actions."));
            return;
        }
        if (selectedDisk == null || !state.disks.some((d) => d.number === selectedDisk)) {
            selectedDisk = state.disks[0].number;
        }
        const selectedSegment = resolveSelectedSegment();
        if (!selectedSegment) selectedSegmentKey = null;

        for (const disk of state.disks) {
            const isCollapsed = collapsedDisks.has(disk.number);
            const card = element("div", "dp-disk-card" + (disk.number === selectedDisk && !selectedSegment ? " is-selected" : ""));
            const head = element("div", "dp-disk-head");
            head.addEventListener("click", () => {
                selectedDisk = disk.number;
                selectedSegmentKey = null;
                render();
            });
            const title = element("div", "dp-disk-title");
            const collapseBtn = actionButton(isCollapsed ? "▸" : "▾", (ev) => {
                ev.stopPropagation();
                if (collapsedDisks.has(disk.number)) collapsedDisks.delete(disk.number);
                else collapsedDisks.add(disk.number);
                render();
            });
            collapseBtn.className = "card-ctrl-btn";
            collapseBtn.title = isCollapsed ? "Expand disk bar" : "Collapse disk bar";
            title.append(
                collapseBtn,
                document.createTextNode(`Disk ${disk.number}: ${disk.friendlyName}`),
                element("span", "diag-pill " + (disk.isSystemDisk ? "diag-warn" : "diag-neutral"), disk.isSystemDisk ? "System/Boot" : disk.busType),
                element("span", "diag-pill " + (disk.isOffline ? "diag-crit" : "diag-ok"), disk.operationalStatus)
            );
            if (disk.temperatureC != null) {
                title.append(element("span", "diag-pill " + (disk.temperatureC >= 60 ? "diag-crit" : disk.temperatureC >= 50 ? "diag-warn" : "diag-neutral"), `🌡️ ${disk.temperatureC}°C`));
            }
            if (disk.isVirtual) {
                title.append(element("span", "diag-pill diag-ok", "VHDX"));
            }
            const meta = element("div", "dp-disk-meta",
                `${disk.partitionStyle} · ${disk.sizeGb} GB (${disk.unallocatedGb} GB unallocated) · ${disk.healthStatus}`);
            head.append(title, meta);
            card.append(head);

            if (!isCollapsed) {
                const track = element("div", "dp-bar-track");
                for (const seg of disk.segments) {
                    const isSelected = selectedSegment && segKey(selectedSegment) === segKey(seg);
                    const segBtn = document.createElement("button");
                    segBtn.type = "button";
                    segBtn.className = "dp-bar-seg"
                        + (seg.kind === "unallocated" ? " seg-unalloc" : "")
                        + (seg.isProtected ? " seg-protected" : "")
                        + (isSelected ? " is-selected" : "");
                    segBtn.style.flexGrow = String(Math.max(4, Math.round(seg.pctOfDisk)));
                    segBtn.style.flexBasis = "0";
                    if (seg.usedPct != null && seg.kind === "partition") {
                        const usedFill = element("span", "dp-seg-used-fill" + (seg.usedPct >= 90 ? " is-crit" : seg.usedPct >= 80 ? " is-warn" : ""));
                        usedFill.style.width = `${Math.min(100, Math.max(0, seg.usedPct))}%`;
                        segBtn.append(usedFill);
                    }
                    const topText = seg.kind === "unallocated"
                        ? seg.label
                        : `${seg.driveLetter ? seg.driveLetter + ": " : ""}${seg.label || seg.partType}`;
                    const subText = seg.kind === "unallocated"
                        ? `${seg.sizeGb} GB`
                        : `${seg.sizeGb} GB${seg.fileSystem ? " · " + seg.fileSystem : ""}${seg.usedPct != null ? ` (${Math.round(seg.usedPct)}%)` : ""}${seg.bitlockerStatus ? " 🔒BL" : ""}${!seg.aligned4k ? " ⚠4K" : ""}${seg.isProtected ? " 🔒" : ""}`;
                    segBtn.append(element("span", "dp-seg-top", topText), element("span", "dp-seg-sub", subText));
                    segBtn.title = `${topText} (${subText})${seg.freeGb != null ? ` · ${seg.freeGb} GB free` : ""}${seg.bitlockerStatus ? ` · BitLocker: ${seg.bitlockerStatus}` : ""}`;
                    segBtn.addEventListener("click", (ev) => {
                        ev.stopPropagation();
                        selectedDisk = disk.number;
                        selectedSegmentKey = segKey(seg);
                        render();
                    });
                    track.append(segBtn);
                }
                card.append(track);
            }
            bodyEl.append(card);
        }
        renderInspector();
    }

    function clusterSelect() {
        const sel = document.createElement("select");
        sel.className = "tab-sort-select";
        for (const [val, label] of [["", "Cluster: Default"], ["4096", "4 KB"], ["16384", "16 KB"], ["65536", "64 KB"]]) {
            sel.append(new Option(label, val));
        }
        return sel;
    }

    function renderInspector() {
        inspectorEl.replaceChildren();
        const disk = state.disks.find((d) => d.number === selectedDisk);
        if (!disk) return;
        const selectedSegment = resolveSelectedSegment();
        const card = element("div", "dp-inspector-card");

        if (!selectedSegment) {
            card.append(
                element("div", "dp-action-title", `Disk ${disk.number} — ${disk.friendlyName}`),
                element("p", "dashboard-hint", `Style: ${disk.partitionStyle} · Bus: ${disk.busType} · Size: ${disk.sizeGb} GB · Unallocated: ${disk.unallocatedGb} GB`)
            );
            if (disk.partitionStyle === "RAW" && !disk.isSystemDisk) {
                const blk = element("div", "dp-action-block");
                blk.append(element("div", "dp-action-title", "Initialize Disk"));
                const row = element("div", "panel-actions");
                row.append(
                    actionButton("Initialize as GPT (Modern)", () => runAction({ kind: "initialize", disk: disk.number, style: "GPT" }, `Initialize Disk ${disk.number} as GPT?`, "Writes a GUID Partition Table (auto-brings disk online if offline).")),
                    actionButton("Initialize as MBR (Legacy)", () => runAction({ kind: "initialize", disk: disk.number, style: "MBR" }, `Initialize Disk ${disk.number} as MBR?`, "Writes a Master Boot Record table to the disk."))
                );
                blk.append(row);
                card.append(blk);
            }
            if (!disk.isSystemDisk || disk.vhdPath) {
                const stateBlk = element("div", "dp-action-block");
                stateBlk.append(element("div", "dp-action-title", "Disk Controls"));
                const sRow = element("div", "panel-actions");
                if (!disk.isSystemDisk) {
                    const onlineBtn = actionButton(disk.isOffline ? "Bring Online" : "Set Offline", () =>
                        runAction({ kind: "set_online", disk: disk.number, online: disk.isOffline }, `${disk.isOffline ? "Bring Disk Online" : "Take Disk Offline"}?`, `Change operational state of Disk ${disk.number}?`));
                    onlineBtn.disabled = !state.isAdmin;
                    sRow.append(onlineBtn);
                }
                if (disk.vhdPath) {
                    const detachBtn = actionButton("⏏ Detach VHDX", () =>
                        runAction({ kind: "detach_vhd", path: disk.vhdPath }, `Detach Virtual Disk?`, `Detach '${disk.vhdPath}' from Windows?`));
                    detachBtn.disabled = !state.isAdmin;
                    sRow.append(detachBtn);
                }
                stateBlk.append(sRow);
                card.append(stateBlk);
            }
            if (disk.partitionStyle === "MBR") {
                const mbrBlk = element("div", "dp-action-block");
                mbrBlk.append(
                    element("div", "dp-action-title", "Lossless MBR → GPT Conversion (UEFI / Secure Boot)"),
                    element("p", "dashboard-hint", "Uses Windows mbr2gpt.exe without data loss. Run Validate first to verify partition count and EFI room.")
                );
                const mRow = element("div", "panel-actions");
                const valBtn = actionButton("🔍 Validate (mbr2gpt)", () =>
                    runAction({ kind: "validate_mbr2_gpt", disk: disk.number }));
                valBtn.disabled = !state.isAdmin;
                const convBtn = actionButton("🔄 Convert to GPT", async () => {
                    const expected = `CONVERT DISK ${disk.number}`;
                    const typed = await askDashboard(
                        `Convert Disk ${disk.number} from MBR to GPT?`,
                        `This converts Disk ${disk.number} (${disk.friendlyName}) to GPT for UEFI. If it is your OS disk, switch BIOS/UEFI to UEFI mode on next boot. Type "${expected}" to confirm:`,
                        { label: `Type ${expected}`, value: "" },
                        0,
                        "Convert to GPT"
                    );
                    if (typeof typed !== "string") return;
                    await runAction({ kind: "convert_mbr2_gpt", disk: disk.number, confirm_token: typed.trim() });
                });
                convBtn.className = "console-clear-btn btn-danger";
                convBtn.disabled = !state.isAdmin;
                mRow.append(valBtn, convBtn);
                mbrBlk.append(mRow);
                card.append(mbrBlk);
            }
            if (!disk.isSystemDisk && disk.partitionStyle !== "RAW") {
                const danger = element("div", "dp-action-block dp-danger-block");
                danger.append(element("div", "dp-action-title", "Danger Zone — Wipe Disk"));
                const clearBtn = actionButton(`Clear All Partitions on Disk ${disk.number}`, async () => {
                    const expected = `DISK ${disk.number}`;
                    const typed = await askDashboard(
                        `WIPE ALL DATA ON DISK ${disk.number}?`,
                        `This permanently deletes EVERY partition on Disk ${disk.number} (${disk.friendlyName}). Type "${expected}" to confirm:`,
                        { label: `Type ${expected}`, value: "" },
                        0,
                        "Wipe Disk"
                    );
                    if (typeof typed !== "string") return;
                    if (typed.trim().toUpperCase() !== expected) {
                        statusEl.textContent = `Wipe cancelled: confirmation did not match '${expected}'.`;
                        window.showToast?.(`Confirmation did not match '${expected}'`, "warn");
                        return;
                    }
                    await runAction({ kind: "clear_disk", disk: disk.number, confirm_token: typed.trim() });
                });
                clearBtn.className = "console-clear-btn btn-danger";
                clearBtn.disabled = !state.isAdmin;
                danger.append(clearBtn);
                card.append(danger);
            }
            if (!state.isAdmin) {
                for (const b of card.querySelectorAll("button")) b.disabled = true;
            }
            inspectorEl.append(card);
            return;
        }

        const seg = selectedSegment;
        if (seg.kind === "unallocated") {
            card.append(
                element("div", "dp-action-title", `Unallocated Space — Disk ${disk.number} (${seg.sizeGb} GB)`),
                element("p", "dashboard-hint", disk.partitionStyle === "RAW" ? "Initialize this disk first (click Disk header above) before creating partitions." : "Create and format a new partition in this unallocated space.")
            );
            if (disk.partitionStyle !== "RAW") {
                const blk = element("div", "dp-action-block");
                const sizeInput = document.createElement("input");
                sizeInput.type = "number";
                sizeInput.className = "tab-search-input";
                sizeInput.placeholder = `Blank for Max (${Math.floor(seg.sizeBytes / (1024 * 1024))} MB)`;
                const labelInput = document.createElement("input");
                labelInput.className = "tab-search-input";
                labelInput.placeholder = "Volume Label (e.g. Data)";
                labelInput.maxLength = 32;
                const fsSel = document.createElement("select");
                fsSel.className = "tab-sort-select";
                for (const fs of ["NTFS", "exFAT", "FAT32", "ReFS"]) fsSel.append(new Option(fs, fs));
                const clSel = clusterSelect();
                const ltrSel = document.createElement("select");
                ltrSel.className = "tab-sort-select";
                ltrSel.append(new Option("Auto Drive Letter", ""), new Option("No Drive Letter", "__none__"));
                for (const l of state.availableLetters) ltrSel.append(new Option(l + ":", l));
                const fullCheck = document.createElement("input");
                fullCheck.type = "checkbox";
                const fullLbl = element("label", "settings-check");
                fullLbl.append(fullCheck, element("span", "", "Full Format (slow, zero-fill)"));
                const createBtn = actionButton("Create & Format Partition", () => {
                    const sizeMb = sizeInput.value.trim() ? Number(sizeInput.value) : null;
                    const noLetter = ltrSel.value === "__none__";
                    return runAction({
                        kind: "create_partition",
                        disk: disk.number,
                        size_mb: Number.isFinite(sizeMb) && sizeMb > 0 ? Math.floor(sizeMb) : null,
                        drive_letter: noLetter ? null : (ltrSel.value || null),
                        no_letter: noLetter,
                        file_system: fsSel.value,
                        label: labelInput.value,
                        cluster_size: clSel.value ? Number(clSel.value) : null,
                        full_format: fullCheck.checked
                    }, `Create Partition on Disk ${disk.number}?`, `Create and ${fullCheck.checked ? "full-" : "quick-"}format a new ${fsSel.value} volume?`);
                });
                createBtn.className = "console-clear-btn btn-accent-action";
                createBtn.disabled = !state.isAdmin;
                blk.append(sizeInput, labelInput, fsSel, clSel, ltrSel, fullLbl, createBtn);
                card.append(blk);
            }
            inspectorEl.append(card);
            return;
        }

        // Existing partition inspector
        card.append(
            element("div", "dp-action-title", `Disk ${disk.number} · Partition ${seg.partitionNumber} ${seg.driveLetter ? "(" + seg.driveLetter + ":)" : ""}`),
            element("p", "dashboard-hint", `${seg.partType} · ${seg.sizeGb} GB${seg.fileSystem ? " · " + seg.fileSystem : ""}${seg.freeGb != null ? ` · ${seg.freeGb} GB free` : ""}${seg.aligned4k ? " · ✓ 4K Aligned" : " · ⚠ Misaligned (non-4K)"}${seg.bitlockerStatus ? ` · 🔒 BitLocker: ${seg.bitlockerStatus}` : ""}${seg.isProtected ? " · 🔒 Protected OS Partition" : ""}`)
        );

        // Label + Letter block (native Win32 SetVolumeLabelW!)
        const metaBlk = element("div", "dp-action-block");
        metaBlk.append(element("div", "dp-action-title", "Label & Drive Letter"));
        const labelInput = document.createElement("input");
        labelInput.className = "tab-search-input";
        labelInput.value = seg.label || "";
        labelInput.placeholder = "New Volume Label";
        labelInput.maxLength = 32;
        const lblBtn = actionButton("Apply Label", () => runAction({ kind: "set_label", disk: disk.number, partition: seg.partitionNumber, label: labelInput.value }));
        lblBtn.disabled = !seg.driveLetter;
        const row1 = element("div", "panel-actions");
        row1.append(labelInput, lblBtn);
        metaBlk.append(row1);

        if (!seg.isProtected) {
            const ltrSel = document.createElement("select");
            ltrSel.className = "tab-sort-select";
            ltrSel.append(new Option("-- Select Letter --", "__none__"));
            for (const l of state.availableLetters) ltrSel.append(new Option(l + ":", l));
            ltrSel.append(new Option("Remove Drive Letter", ""));
            const ltrBtn = actionButton("Set Letter", async () => {
                if (ltrSel.value === "__none__") {
                    statusEl.textContent = "Choose a new drive letter or 'Remove Drive Letter' first.";
                    window.showToast?.("Select a drive letter option first", "info");
                    return;
                }
                if (ltrSel.value === "") {
                    await runAction(
                        { kind: "set_letter", disk: disk.number, partition: seg.partitionNumber, drive_letter: null },
                        `Remove Drive Letter ${seg.driveLetter ? seg.driveLetter + ":" : ""}?`,
                        "Apps or shortcuts pointing to this drive letter will stop working until a letter is reassigned."
                    );
                    return;
                }
                await runAction({ kind: "set_letter", disk: disk.number, partition: seg.partitionNumber, drive_letter: ltrSel.value });
            });
            ltrBtn.disabled = !state.isAdmin;
            const row2 = element("div", "panel-actions");
            row2.append(ltrSel, ltrBtn);
            metaBlk.append(row2);
        }
        card.append(metaBlk);

        // Resize block (hidden on protected EFI / Reserved / Recovery)
        const nonResizable = ["System", "Reserved", "Recovery", "EFI System Partition"].includes(seg.partType);
        if (!nonResizable) {
            const resizeBlk = element("div", "dp-action-block");
            const curMb = Math.round(seg.sizeBytes / (1024 * 1024));
            const minMb = seg.minSizeGb != null ? Math.max(64, Math.ceil(seg.minSizeGb * 1024)) : 64;
            const maxMb = seg.maxSizeGb != null ? Math.max(curMb, Math.floor(seg.maxSizeGb * 1024)) : curMb;
            resizeBlk.append(element("div", "dp-action-title", `Resize Partition${seg.minSizeGb != null ? ` (${seg.minSizeGb}–${seg.maxSizeGb} GB)` : " (MB)"}`));
            const slider = document.createElement("input");
            slider.type = "range";
            slider.min = String(minMb);
            slider.max = String(Math.max(minMb, maxMb));
            slider.value = String(curMb);
            slider.disabled = !state.isAdmin || maxMb <= minMb;
            const resizeInput = document.createElement("input");
            resizeInput.type = "number";
            resizeInput.className = "tab-search-input";
            resizeInput.value = String(curMb);
            const resizeReadout = element("div", "dashboard-hint", `Current: ${(curMb / 1024).toFixed(2)} GB`);
            const updateReadout = (valMb) => {
                const deltaMb = valMb - curMb;
                const sign = deltaMb >= 0 ? "+" : "";
                resizeReadout.textContent = `New: ${(valMb / 1024).toFixed(2)} GB (${sign}${(deltaMb / 1024).toFixed(2)} GB)`;
            };
            slider.addEventListener("input", () => {
                resizeInput.value = slider.value;
                updateReadout(Number(slider.value));
            });
            resizeInput.addEventListener("input", () => {
                const v = Number(resizeInput.value);
                if (Number.isFinite(v)) {
                    slider.value = String(Math.min(maxMb, Math.max(minMb, v)));
                    updateReadout(v);
                }
            });
            const presets = element("div", "panel-actions");
            for (const [lbl, val] of [["Min", minMb], ["Half", Math.round((minMb + maxMb) / 2)], ["Max", maxMb]]) {
                const b = actionButton(lbl, () => {
                    resizeInput.value = String(val);
                    slider.value = String(val);
                    updateReadout(val);
                });
                b.className = "diagx-code-btn";
                b.disabled = !state.isAdmin || maxMb <= minMb;
                presets.append(b);
            }
            const resizeBtn = actionButton("Resize", () => runAction({
                kind: "resize_partition",
                disk: disk.number,
                partition: seg.partitionNumber,
                size_mb: Math.floor(Number(resizeInput.value) || 0)
            }, `Resize Partition ${seg.partitionNumber}?`, `Resize partition to ${resizeInput.value} MB (${(Number(resizeInput.value) / 1024).toFixed(2)} GB)?`));
            resizeBtn.disabled = !state.isAdmin;
            const rRow = element("div", "panel-actions");
            rRow.append(resizeInput, resizeBtn);
            resizeBlk.append(slider, resizeReadout, presets, rRow);
            card.append(resizeBlk);

            // 1-Click Split Partition Wizard
            const maxSplitMb = curMb - minMb;
            if (!seg.isProtected && maxSplitMb >= 256) {
                const splitBlk = element("div", "dp-action-block");
                splitBlk.append(element("div", "dp-action-title", `✂️ Split Partition (Up to ${maxSplitMb} MB)`));
                const spSize = document.createElement("input");
                spSize.type = "number";
                spSize.className = "tab-search-input";
                spSize.min = "64";
                spSize.max = String(maxSplitMb);
                spSize.value = String(Math.min(maxSplitMb, Math.max(256, Math.floor(maxSplitMb / 2))));
                spSize.placeholder = "New Partition MB";
                const spLabel = document.createElement("input");
                spLabel.className = "tab-search-input";
                spLabel.placeholder = "New Label (e.g. Games)";
                spLabel.maxLength = 32;
                const spFs = document.createElement("select");
                spFs.className = "tab-sort-select";
                for (const fs of ["NTFS", "exFAT", "FAT32"]) spFs.append(new Option(fs, fs));
                const spLtr = document.createElement("select");
                spLtr.className = "tab-sort-select";
                spLtr.append(new Option("Auto Letter", ""), new Option("No Letter", "__none__"));
                for (const l of state.availableLetters) spLtr.append(new Option(l + ":", l));
                const spBtn = actionButton("✂️ Split Partition", () => {
                    const mb = Math.floor(Number(spSize.value) || 0);
                    const noLetter = spLtr.value === "__none__";
                    return runAction({
                        kind: "split_partition",
                        disk: disk.number,
                        partition: seg.partitionNumber,
                        new_size_mb: mb,
                        file_system: spFs.value,
                        label: spLabel.value,
                        drive_letter: noLetter ? null : (spLtr.value || null),
                        no_letter: noLetter,
                        cluster_size: null
                    }, `Split Partition ${seg.partitionNumber}?`, `Shrink Partition ${seg.partitionNumber} by ${mb} MB and create a new ${spFs.value} volume?`);
                });
                spBtn.disabled = !state.isAdmin;
                const spRow = element("div", "panel-actions");
                spRow.append(spSize, spLabel, spFs, spLtr, spBtn);
                splitBlk.append(spRow);
                card.append(splitBlk);
            }
        }

        if (seg.driveLetter) {
            const healthBlk = element("div", "dp-action-block");
            healthBlk.append(element("div", "dp-action-title", "Volume Health & Space Analysis"));
            const hRow = element("div", "panel-actions");
            const scanBtn = actionButton("🩺 Scan Volume", () =>
                runAction({ kind: "repair_volume", drive_letter: seg.driveLetter, spot_fix: false }));
            scanBtn.disabled = !state.isAdmin;
            const fixBtn = actionButton("🔧 Spot-Fix Errors", () =>
                runAction({ kind: "repair_volume", drive_letter: seg.driveLetter, spot_fix: true }, `Spot-Fix ${seg.driveLetter}:?`, `Run Repair-Volume -SpotFix on ${seg.driveLetter}:?`));
            fixBtn.disabled = !state.isAdmin;
            const mapBtn = actionButton("🗺️ Analyze in Disk Map", async () => {
                await close();
                byId("tabDiskMap")?.click();
            });
            hRow.append(scanBtn, fixBtn, mapBtn);
            healthBlk.append(hRow);
            card.append(healthBlk);
        }

        if (!seg.isProtected) {
            const danger = element("div", "dp-action-block dp-danger-block");
            danger.append(element("div", "dp-action-title", "Format / Delete Partition"));
            const fsSel = document.createElement("select");
            fsSel.className = "tab-sort-select";
            for (const fs of ["NTFS", "exFAT", "FAT32", "ReFS"]) fsSel.append(new Option(fs, fs));
            const clSel = clusterSelect();
            const fullCheck = document.createElement("input");
            fullCheck.type = "checkbox";
            const fullLbl = element("label", "settings-check");
            fullLbl.append(fullCheck, element("span", "", "Full Format"));
            const fmtBtn = actionButton("Format", async () => {
                const expected = seg.driveLetter ? `FORMAT ${seg.driveLetter.toUpperCase()}:` : `FORMAT DISK ${disk.number} PART ${seg.partitionNumber}`;
                const typed = await askDashboard(
                    `FORMAT PARTITION ${seg.partitionNumber}?`,
                    `${fullCheck.checked ? "Full" : "Quick"}-format ${seg.driveLetter ? seg.driveLetter + ":" : "Partition " + seg.partitionNumber} as ${fsSel.value}? All data will be erased. Type "${expected}" to confirm:`,
                    { label: `Type ${expected}`, value: "" },
                    0,
                    "Format"
                );
                if (typeof typed !== "string") return;
                await runAction({
                    kind: "format_partition",
                    disk: disk.number,
                    partition: seg.partitionNumber,
                    file_system: fsSel.value,
                    label: labelInput.value,
                    cluster_size: clSel.value ? Number(clSel.value) : null,
                    full_format: fullCheck.checked,
                    confirm_token: typed.trim()
                });
            });
            fmtBtn.className = "console-clear-btn btn-danger";
            fmtBtn.disabled = !state.isAdmin;
            const delBtn = actionButton("Delete Partition", async () => {
                const expected = seg.driveLetter ? `DELETE ${seg.driveLetter.toUpperCase()}:` : `DELETE DISK ${disk.number} PART ${seg.partitionNumber}`;
                const typed = await askDashboard(
                    `DELETE PARTITION ${seg.partitionNumber}?`,
                    `Permanently delete this partition and all data on it? Type "${expected}" to confirm:`,
                    { label: `Type ${expected}`, value: "" },
                    0,
                    "Delete Partition"
                );
                if (typeof typed !== "string") return;
                await runAction({
                    kind: "delete_partition",
                    disk: disk.number,
                    partition: seg.partitionNumber,
                    confirm_token: typed.trim()
                });
            });
            delBtn.className = "console-clear-btn btn-danger";
            delBtn.disabled = !state.isAdmin;
            const dRow = element("div", "panel-actions");
            dRow.append(fsSel, clSel, fullLbl, fmtBtn, delBtn);
            danger.append(dRow);
            card.append(danger);
        }
        inspectorEl.append(card);
    }

    const DP_SIZE_KEY = "cw.dp.size.v1";
    const maxBtn = byId("dpMaximizeBtn");

    function headerBottom() {
        const hdr = document.querySelector("header.header-deck, header");
        const h = hdr?.getBoundingClientRect().height || 55;
        return Math.max(40, Math.round(h) + 6);
    }

    function clampModalToViewport() {
        if (!modal || modal.classList.contains("is-maximized")) return;
        const topMin = headerBottom();
        const maxW = Math.max(320, window.innerWidth - 16);
        const maxH = Math.max(240, window.innerHeight - topMin - 10);
        const minW = Math.min(440, maxW);
        const minH = Math.min(340, maxH);

        let w = parseFloat(modal.style.width) || 0;
        let h = parseFloat(modal.style.height) || 0;
        if (!w || !h) {
            try {
                const saved = JSON.parse(localStorage.getItem(DP_SIZE_KEY) || "null");
                if (saved && Number(saved.w) > 0 && Number(saved.h) > 0) {
                    w = Number(saved.w);
                    h = Number(saved.h);
                }
            } catch { /* ignore */ }
        }
        if (w > 0) {
            w = Math.max(minW, Math.min(maxW, Math.round(w)));
            modal.style.width = `${w}px`;
        }
        if (h > 0) {
            h = Math.max(minH, Math.min(maxH, Math.round(h)));
            modal.style.height = `${h}px`;
        }

        modal.style.margin = "0";
        modal.style.transform = "none";
        modal.style.right = "auto";
        modal.style.bottom = "auto";
        const rect = modal.getBoundingClientRect();
        const curW = rect.width || w || Math.min(1020, maxW);
        const curH = rect.height || h || Math.min(680, maxH);
        const rawLeft = modal.style.left
            ? parseFloat(modal.style.left)
            : Math.max(8, Math.round((window.innerWidth - curW) / 2));
        const rawTop = modal.style.top ? parseFloat(modal.style.top) : topMin;
        const left = Math.max(8, Math.min(window.innerWidth - curW - 8, Number.isFinite(rawLeft) ? rawLeft : 8));
        const top = Math.max(topMin, Math.min(window.innerHeight - curH - 8, Number.isFinite(rawTop) ? rawTop : topMin));
        modal.style.left = `${Math.round(left)}px`;
        modal.style.top = `${Math.round(top)}px`;
    }

    function setMaximized(on) {
        const active = Boolean(on);
        modal.classList.toggle("is-maximized", active);
        if (maxBtn) {
            maxBtn.setAttribute("aria-pressed", String(active));
            maxBtn.textContent = active ? "🗗 Restore" : "⛶ Expand";
        }
        if (!active) clampModalToViewport();
    }

    function bindResizeHandles() {
        for (const handle of modal.querySelectorAll("[data-dp-resize]")) {
            handle.addEventListener("pointerdown", (ev) => {
                if (ev.button !== 0 || modal.classList.contains("is-maximized")) return;
                ev.preventDefault();
                ev.stopPropagation();
                const dir = handle.dataset.dpResize || "se";
                const rect = modal.getBoundingClientRect();
                const startX = ev.clientX;
                const startY = ev.clientY;
                const startW = rect.width;
                const startH = rect.height;
                const startL = rect.left;
                const startT = rect.top;
                const topMin = headerBottom();
                const maxW = Math.max(320, window.innerWidth - 16);
                const maxH = Math.max(240, window.innerHeight - topMin - 10);
                const minW = Math.min(440, maxW);
                const minH = Math.min(340, maxH);

                // Pin explicit left/top and clear UA popover margin/transform before resizing
                modal.style.margin = "0";
                modal.style.transform = "none";
                modal.style.left = `${Math.round(startL)}px`;
                modal.style.top = `${Math.round(startT)}px`;
                modal.style.right = "auto";
                modal.style.bottom = "auto";
                modal.style.width = `${Math.round(startW)}px`;
                modal.style.height = `${Math.round(startH)}px`;

                handle.setPointerCapture?.(ev.pointerId);
                const onMove = (m) => {
                    const dx = m.clientX - startX;
                    const dy = m.clientY - startY;
                    let nextW = startW;
                    let nextH = startH;
                    let nextL = startL;

                    if (dir.includes("e")) {
                        nextW = Math.max(minW, Math.min(window.innerWidth - startL - 8, startW + dx));
                    }
                    if (dir.includes("w")) {
                        const clampedW = Math.max(minW, Math.min(startL + startW - 8, startW - dx));
                        nextL = startL + (startW - clampedW);
                        nextW = clampedW;
                    }
                    if (dir.includes("s")) {
                        nextH = Math.max(minH, Math.min(window.innerHeight - startT - 8, startH + dy));
                    }
                    modal.style.left = `${Math.round(nextL)}px`;
                    modal.style.width = `${Math.round(nextW)}px`;
                    modal.style.height = `${Math.round(nextH)}px`;
                };
                const onUp = () => {
                    window.removeEventListener("pointermove", onMove);
                    window.removeEventListener("pointerup", onUp);
                    window.removeEventListener("pointercancel", onUp);
                    handle.removeEventListener("lostpointercapture", onUp);
                    const r = modal.getBoundingClientRect();
                    try {
                        localStorage.setItem(DP_SIZE_KEY, JSON.stringify({ w: Math.round(r.width), h: Math.round(r.height) }));
                    } catch { /* ignore */ }
                };
                handle.addEventListener("lostpointercapture", onUp);
                window.addEventListener("pointermove", onMove);
                window.addEventListener("pointerup", onUp);
                window.addEventListener("pointercancel", onUp);
            });
        }
    }

    async function open() {
        if (opening || modal.matches(":popover-open")) return;
        opening = true;
        try {
            window.dispatchEvent(new CustomEvent("cw-close-overlays", { detail: { except: "diskPartitionerModal" } }));
            await invoke("set_telemetry_paused", { paused: true }).catch(() => {});
            setPausedUi(true);
            modal.showPopover();
            clampModalToViewport();
            await loadDisks(false);
        } finally {
            opening = false;
        }
    }

    async function close() {
        if (!modal.matches(":popover-open")) return;
        if (busy && !scanning) {
            statusEl.textContent = "Please wait for the active storage operation to finish before closing.";
            return;
        }
        modal.hidePopover();
        await invoke("set_telemetry_paused", { paused: false }).catch(() => {});
        setPausedUi(false);
    }

    byId("dpCloseBtn")?.addEventListener("click", close);
    byId("dpRescanBtn")?.addEventListener("click", () => loadDisks(true));
    byId("dpDiskMgmtBtn")?.addEventListener("click", () => runAction({ kind: "open_disk_mgmt" }));
    queueModeBtn?.addEventListener("click", () => {
        queueMode = !queueMode;
        localStorage.setItem("cw.dp.queueMode", String(queueMode));
        renderQueueBar();
    });
    byId("dpVhdBtn")?.addEventListener("click", () => {
        if (!extraBar) return;
        if (!extraBar.hidden && extraBar.dataset.mode === "vhd") {
            extraBar.hidden = true;
            extraBar.replaceChildren();
            return;
        }
        extraBar.hidden = false;
        extraBar.dataset.mode = "vhd";
        extraBar.replaceChildren();
        const head = element("div", "dp-action-title", "💿 Virtual Disk (.vhdx) — Create or Mount");
        const pathIn = document.createElement("input");
        pathIn.className = "tab-search-input";
        pathIn.style.minWidth = "260px";
        pathIn.placeholder = "Full path (e.g. D:\\VMs\\Scratch.vhdx)";
        const sizeIn = document.createElement("input");
        sizeIn.type = "number";
        sizeIn.className = "tab-search-input";
        sizeIn.style.width = "100px";
        sizeIn.value = "4096";
        sizeIn.placeholder = "MB";
        const row = element("div", "panel-actions");
        const mountBtn = actionButton("Mount .vhdx", () => runAction({ kind: "mount_vhd", path: pathIn.value }));
        mountBtn.disabled = !state?.isAdmin;
        const createBtn = actionButton("Create & Mount .vhdx", () =>
            runAction({ kind: "create_vhd", path: pathIn.value, size_mb: Math.floor(Number(sizeIn.value) || 0) }));
        createBtn.className = "console-clear-btn btn-accent-action";
        createBtn.disabled = !state?.isAdmin;
        const closeExtra = actionButton("✕", () => { extraBar.hidden = true; extraBar.replaceChildren(); });
        row.append(pathIn, sizeIn, mountBtn, createBtn, closeExtra);
        extraBar.append(head, row);
    });
    byId("dpBackupBtn")?.addEventListener("click", () => {
        if (!state?.disks?.length) return;
        const snap = {
            schema: "corewatch-disk-layout-v1",
            exportedAt: new Date().toISOString(),
            disks: state.disks.map((d) => ({
                number: d.number,
                friendlyName: d.friendlyName,
                partitionStyle: d.partitionStyle,
                sizeBytes: d.sizeBytes,
                segments: d.segments.filter((s) => s.kind === "partition").map((s) => ({
                    partitionNumber: s.partitionNumber,
                    offsetBytes: s.offsetBytes,
                    sizeBytes: s.sizeBytes,
                    driveLetter: s.driveLetter,
                    label: s.label,
                    fileSystem: s.fileSystem,
                    partType: s.partType
                }))
            }))
        };
        const blob = new Blob([JSON.stringify(snap, null, 2)], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = `corewatch-disk-layout-${new Date().toISOString().slice(0, 10)}.json`;
        document.body.append(a);
        a.click();
        a.remove();
        URL.revokeObjectURL(url);
        statusEl.textContent = `Exported partition layout snapshot (${a.download}).`;
        window.showToast?.("Saved partition layout snapshot", "ok");
    });
    byId("dpCompareBtn")?.addEventListener("click", () => byId("dpCompareFile")?.click());
    byId("dpCompareFile")?.addEventListener("change", async (ev) => {
        const file = ev.target.files?.[0];
        ev.target.value = "";
        if (!file || !state?.disks || !extraBar) return;
        try {
            const saved = JSON.parse(await file.text());
            const oldDisks = Array.isArray(saved?.disks) ? saved.disks : [];
            const diffs = [];
            for (const od of oldDisks) {
                const cur = state.disks.find((d) => d.number === od.number);
                if (!cur) { diffs.push(`- Disk ${od.number} (${od.friendlyName}) missing now`); continue; }
                if (cur.partitionStyle !== od.partitionStyle) diffs.push(`~ Disk ${od.number} style: ${od.partitionStyle} → ${cur.partitionStyle}`);
                const curParts = cur.segments.filter((s) => s.kind === "partition");
                for (const op of (od.segments || [])) {
                    const cp = curParts.find((p) => p.partitionNumber === op.partitionNumber);
                    if (!cp) diffs.push(`- Disk ${od.number} Part ${op.partitionNumber} (${op.driveLetter || op.label || op.partType}) removed`);
                    else if (cp.sizeBytes !== op.sizeBytes || cp.driveLetter !== op.driveLetter || cp.label !== op.label) {
                        diffs.push(`~ Disk ${od.number} Part ${op.partitionNumber}: ${(op.sizeBytes / 1073741824).toFixed(2)} GB (${op.driveLetter || "—"}) → ${(cp.sizeBytes / 1073741824).toFixed(2)} GB (${cp.driveLetter || "—"})`);
                    }
                }
                for (const cp of curParts) {
                    if (!(od.segments || []).some((op) => op.partitionNumber === cp.partitionNumber)) {
                        diffs.push(`+ Disk ${od.number} Part ${cp.partitionNumber} (${cp.driveLetter || cp.label || cp.partType}) added`);
                    }
                }
            }
            extraBar.hidden = false;
            extraBar.dataset.mode = "compare";
            extraBar.replaceChildren();
            const head = element("div", "dp-action-title", `🔍 Layout Comparison vs ${file.name}`);
            const body = element("pre", "dashboard-hint", diffs.length ? diffs.join("\n") : "No partition layout differences detected.");
            const closeExtra = actionButton("✕ Close", () => { extraBar.hidden = true; extraBar.replaceChildren(); });
            extraBar.append(head, body, closeExtra);
        } catch (err) {
            window.showToast?.(`Invalid layout JSON: ${String(err)}`, "crit");
        }
    });
    maxBtn?.addEventListener("click", () => setMaximized(!modal.classList.contains("is-maximized")));
    modal.querySelector(".dashboard-panel-header")?.addEventListener("dblclick", (ev) => {
        if (ev.target.closest("button")) return;
        setMaximized(!modal.classList.contains("is-maximized"));
    });
    window.addEventListener("resize", () => {
        if (modal.matches(":popover-open")) clampModalToViewport();
    });
    document.addEventListener("keydown", (event) => {
        if (event.key === "Escape" && modal.matches(":popover-open") && !document.querySelector("dialog[open]")) {
            event.preventDefault();
            void close();
        }
    });
    window.addEventListener("cw-close-overlays", (ev) => {
        if (ev.detail?.except !== "diskPartitionerModal" && modal.matches(":popover-open") && !busy) {
            void close();
        }
    });
    enablePanelDrag(modal, { minTop: headerBottom });
    bindResizeHandles();

    return { open, close, isOpen: () => modal.matches(":popover-open"), isBusy: () => busy || scanning };
}
