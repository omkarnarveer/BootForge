/* BootForge v2 Frontend Controller — Compact Frame-Fit UI, ISO Embedded Icons & Partition Doctor */

const state = {
  api: null,
  sys: { is_admin: false, is_portable: false, imapi_ok: false, engine: "x64", version: "2.0.0" },
  devices: { usb: [], optical: [], optical_cim: [] },
  allDisks: [],
  catalog: [],
  iconMap: {},
  selectedOsId: "windows11",
  iconSource: "library", // "iso" | "library" | "custom"
  isoIcon: { found: false, ico_path: "", preview_data_url: "", source_label: "" },
  customIconPath: "",
  customIconUrl: "",
  inspectedImage: null,
  pdCurrentInfo: null,
  logCursor: 0,
  allLogsText: "",
  pollTimer: null,
  pendingConfirmAction: null,
  lastJobStatus: "idle",
};

const $ = (id) => document.getElementById(id);

function toast(msg, kind = "info") {
  const el = document.createElement("div");
  el.className = `toast ${kind === "ok" ? "toast-ok" : kind === "err" ? "toast-err" : kind === "warn" ? "toast-warn" : ""}`;
  el.textContent = msg;
  $("toastContainer").appendChild(el);
  setTimeout(() => el.remove(), 4000);
}

function fmtBytes(n) {
  let v = Number(n || 0);
  for (const u of ["B", "KB", "MB", "GB", "TB"]) {
    if (v < 1024 || u === "TB") return u === "B" ? `${v.toFixed(0)} B` : `${v.toFixed(2)} ${u}`;
    v /= 1024;
  }
  return `${v.toFixed(2)} TB`;
}

function openModal(id) { $(id).classList.remove("hidden"); }
function closeModal(id) { $(id).classList.add("hidden"); }

// ── Navigation ───────────────────────────────────────────────────────────────
const VIEW_TITLES = {
  usb: "Bootable USB Creator",
  optical: "Optical CD / DVD / Blu-ray Burner",
  builder: "ISO Builder, USB Capture & Disc Clone",
  partition: "Disk & Partition Table Doctor",
  icons: "Official OS Icon Studio",
  toolbox: "Toolbox & Official OS Downloads",
};

function switchView(name) {
  document.querySelectorAll(".nav-item").forEach((b) => b.classList.toggle("active", b.dataset.view === name));
  document.querySelectorAll(".view").forEach((v) => v.classList.toggle("active", v.id === `view-${name}`));
  $("viewTitle").textContent = VIEW_TITLES[name] || "BootForge";
  if (name === "partition") refreshAllDisks();
}

function toggleTheme() {
  const h = document.documentElement;
  h.setAttribute("data-theme", h.getAttribute("data-theme") === "light" ? "dark" : "light");
}

function toggleLogDrawer(force) {
  const d = $("logDrawer");
  if (typeof force === "boolean") d.classList.toggle("hidden", !force);
  else d.classList.toggle("hidden");
}

// ── Segmented Controls ───────────────────────────────────────────────────────
function setSegValue(targetInputId, val) {
  $(targetInputId).value = val;
  const seg = document.querySelector(`.seg[data-target="${targetInputId}"]`);
  if (seg) seg.querySelectorAll(".seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.val === val));
}

function wireSegmentedControls() {
  document.querySelectorAll(".seg[data-target]").forEach((seg) => {
    const tid = seg.dataset.target;
    seg.querySelectorAll(".seg-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        setSegValue(tid, btn.dataset.val);
        syncPreviews();
        updatePartitionPreview();
      });
    });
  });

  // Icon Source 3-way switcher
  document.querySelectorAll("#iconSourceSeg .seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (btn.disabled) return;
      setIconSource(btn.dataset.src);
    });
  });
}

function setIconSource(src) {
  state.iconSource = src;
  document.querySelectorAll("#iconSourceSeg .seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.src === src));
  syncPreviews();
}

// ── Icon Helpers ─────────────────────────────────────────────────────────────
function activeUsbIconSpec() {
  if (state.iconSource === "iso" && state.isoIcon.found) {
    return { os_id: state.selectedOsId || "bootforge", custom_icon_path: state.isoIcon.ico_path, url: state.isoIcon.preview_data_url, desc: `ISO: ${state.isoIcon.source_label}` };
  }
  if (state.iconSource === "custom" && state.customIconPath) {
    return { os_id: "bootforge", custom_icon_path: state.customIconPath, url: state.customIconUrl, desc: "Custom Icon" };
  }
  const oid = $("usbOsIconSelect").value || state.selectedOsId || "bootforge";
  return { os_id: oid, custom_icon_path: "", url: state.iconMap[oid]?.preview_data_url || "", desc: state.iconMap[oid]?.name || "OS Icon" };
}

function getPreviewUrl(osId) {
  if (osId === "__iso__" && state.isoIcon.preview_data_url) return state.isoIcon.preview_data_url;
  if (osId === "__custom__" && state.customIconUrl) return state.customIconUrl;
  return state.iconMap[osId]?.preview_data_url || state.iconMap["bootforge"]?.preview_data_url || "";
}

function populateIconSelects() {
  for (const sid of ["usbOsIconSelect", "optOsIconSelect", "bldOsIconSelect", "u2iOsIconSelect"]) {
    const sel = $(sid);
    const prev = sel.value || state.selectedOsId;
    sel.innerHTML = "";
    if (state.isoIcon.found) {
      const o = document.createElement("option");
      o.value = "__iso__";
      o.textContent = `★ Official ISO Icon (${state.isoIcon.source_label})`;
      sel.appendChild(o);
    }
    if (state.customIconPath) {
      const o = document.createElement("option");
      o.value = "__custom__";
      o.textContent = "★ Custom Imported Icon";
      sel.appendChild(o);
    }
    for (const item of state.catalog) {
      const o = document.createElement("option");
      o.value = item.id;
      o.textContent = `${item.name} (${item.family})`;
      sel.appendChild(o);
    }
    if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
  }
}

function syncPreviews() {
  const spec = activeUsbIconSpec();
  $("usbPreviewIcon").src = spec.url;
  $("usbPreviewLabel").textContent = $("usbLabel").value || "BOOTFORGE";
  const dev = state.devices.usb.find((d) => String(d.index) === String($("usbDeviceSelect").value));
  $("usbPreviewLetter").textContent = dev?.primary_letter || "E:";
  $("usbPreviewSub").textContent = `${spec.desc} • ${$("usbFs").value} • ${$("usbCreateIcon").checked ? "autorun.inf" : "no icon"}`;

  $("optPreviewIcon").src = getPreviewUrl($("optOsIconSelect").value || state.selectedOsId);
  $("optPreviewLabel").textContent = $("optLabel").value || "BOOTFORGE";

  $("studioPreviewIcon").src = getPreviewUrl(state.selectedOsId);
  $("studioPreviewLabel").textContent = $("studioLabel").value || "BOOTFORGE";
  $("autorunPreview").textContent = `[autorun]\nicon=bootforge_os.ico\nlabel=${($("studioLabel").value || "BOOTFORGE").trim()}`;
}

function renderIconGallery() {
  const fam = $("studioFilterFamily").value;
  const g = $("iconGallery");
  g.innerHTML = "";
  if (state.isoIcon.found && fam === "ALL") {
    const t = document.createElement("div");
    t.className = `icon-tile ${state.selectedOsId === "__iso__" ? "selected" : ""}`;
    t.innerHTML = `<img src="${state.isoIcon.preview_data_url}" alt="ISO Icon"/><span>ISO Official</span>`;
    t.onclick = () => selectStudioIcon("__iso__", $("usbLabel").value || "Official ISO");
    g.appendChild(t);
  }
  if (state.customIconPath && fam === "ALL") {
    const t = document.createElement("div");
    t.className = `icon-tile ${state.selectedOsId === "__custom__" ? "selected" : ""}`;
    t.innerHTML = `<img src="${state.customIconUrl}" alt="Custom"/><span>Custom Icon</span>`;
    t.onclick = () => selectStudioIcon("__custom__", "Custom Media");
    g.appendChild(t);
  }
  for (const item of state.catalog.filter((i) => fam === "ALL" || i.family === fam)) {
    const t = document.createElement("div");
    t.className = `icon-tile ${state.selectedOsId === item.id ? "selected" : ""}`;
    t.innerHTML = `<img src="${item.preview_data_url}" alt="${item.name}"/><span>${item.name}</span>`;
    t.onclick = () => selectStudioIcon(item.id, item.name);
    g.appendChild(t);
  }
}

function selectStudioIcon(osId, labelName) {
  state.selectedOsId = osId;
  $("studioLabel").value = labelName;
  if (osId === "__iso__") setIconSource("iso");
  else if (osId === "__custom__") setIconSource("custom");
  else {
    setIconSource("library");
    $("usbOsIconSelect").value = osId;
  }
  $("optOsIconSelect").value = osId;
  $("bldOsIconSelect").value = osId;
  $("u2iOsIconSelect").value = osId;
  renderIconGallery();
  syncPreviews();
}

function renderOsLinks() {
  const list = $("osLinksList");
  list.innerHTML = "";
  for (const item of state.catalog) {
    if (!item.download_url) continue;
    const c = document.createElement("div");
    c.className = "os-link-card";
    c.innerHTML = `<img src="${item.preview_data_url}" alt="${item.name}"/><div><div class="os-link-name">${item.name}</div><div class="os-link-fam">${item.family} &nearr;</div></div>`;
    c.onclick = () => state.api.open_url(item.download_url);
    list.appendChild(c);
  }
}

// ── Partition Map Preview (USB Creator) ──────────────────────────────────────
function updatePartitionPreview() {
  const bar = $("usbPartBar");
  const leg = $("usbPartLegend");
  const writeMode = $("usbWriteMode").value;
  const fs = $("usbFs").value;
  const scheme = $("usbScheme").value;
  const dual = $("usbDualEfi").checked && fs === "NTFS";
  const persistMb = Number($("usbPersistSlider").value || 0);
  const label = $("usbLabel").value || "BOOTFORGE";
  bar.innerHTML = "";
  leg.innerHTML = "";

  if ($("usbBootSelection").value === "iso" && writeMode === "DD") {
    bar.innerHTML = `<div class="part-seg" style="width:100%;background:#6366f1;">RAW DD SECTOR CLONE (VERBATIM)</div>`;
    leg.textContent = "Original partition table from ISO/IMG/DMG written via 8 MB native DMA buffer.";
    return;
  }
  const segs = dual
    ? [{ w: 80, c: "#2563eb", t: `${label} (${fs})` }, { w: 20, c: "#0ea5e9", t: "EFI_BOOT (FAT32)" }]
    : persistMb >= 64
      ? (() => { const p = Math.min(55, Math.max(18, Math.round(persistMb / 256))); return [{ w: 100 - p, c: "#2563eb", t: `${label} (${fs})` }, { w: p, c: "#10b981", t: `ext2 ${(persistMb / 1024).toFixed(1)}G` }]; })()
      : [{ w: 100, c: "#2563eb", t: `${label} (${scheme} • ${fs})` }];

  for (const s of segs) {
    bar.innerHTML += `<div class="part-seg" style="width:${s.w}%;background:${s.c};">${s.t}</div>`;
    leg.innerHTML += `<span><i style="display:inline-block;width:8px;height:8px;border-radius:2px;background:${s.c};margin-right:4px;"></i>${s.t}</span>`;
  }
}

// ── USB & Optical Enumeration ────────────────────────────────────────────────
async function refreshDevices() {
  const res = await state.api.list_devices($("showUsbHdd").checked);
  state.devices = res || { usb: [], optical: [], optical_cim: [] };

  for (const sid of ["usbDeviceSelect", "u2iDriveSelect", "toolUsbSelect"]) {
    const sel = $(sid);
    const prev = sel.value;
    sel.innerHTML = state.devices.usb.length
      ? state.devices.usb.map((d) => `<option value="${d.index}">${d.display_name}</option>`).join("")
      : `<option value="">No removable USB detected (plug in USB)</option>`;
    if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
  }

  const optSel = $("optDriveSelect");
  if (!state.devices.optical.length) {
    optSel.innerHTML = `<option value="">No optical recorder detected</option>`;
    $("optMediaStatus").textContent = "No optical recorder found. You can still master bootable ISOs under ISO & Clone.";
  } else {
    optSel.innerHTML = state.devices.optical.map((d) => `<option value="${d.id}">${d.name} [${(d.paths || []).join(", ")}] — ${d.media_type}</option>`).join("");
    updateOpticalMediaMeta();
  }

  const cim = state.devices.optical_cim || [];
  $("d2xDriveSelect").innerHTML = cim.length
    ? cim.map((d) => `<option value="${d.drive}">${d.name} [${d.drive}] ${d.media_loaded ? "(" + (d.volume_name || "Disc") + ")" : "(Empty)"}</option>`).join("")
    : `<option value="">No optical drive detected</option>`;
  syncPreviews();
}

function updateOpticalMediaMeta() {
  const drv = state.devices.optical.find((d) => d.id === $("optDriveSelect").value);
  if (!drv) return;
  $("optMediaStatus").textContent = drv.has_media
    ? `${drv.media_type} • ${drv.is_blank ? "Blank" : "Used"} • Free ${fmtBytes(drv.free_bytes)} / ${fmtBytes(drv.total_bytes)}`
    : "No disc inserted.";
  $("optSpeed").innerHTML = `<option value="0">Auto / Optimal</option>` + (drv.supported_speeds || []).map((k) => `<option value="${k}">${(k / 1385).toFixed(1)}x DVD / ${(k / 176.4).toFixed(0)}x CD</option>`).join("");
}

// ── Inspect ISO & Extract Official Embedded Icon ─────────────────────────────
async function loadAndInspectImage(path) {
  if (!path) return;
  $("usbImagePath").value = path;
  $("hashFilePath").value = path;
  toast("Inspecting image & scanning for embedded official icon...", "info");
  const res = await state.api.inspect_image(path);
  if (!res.ok) return toast(res.error || "Inspection failed", "err");
  const info = res.info;
  state.inspectedImage = info;

  const badges = $("usbImageBadges");
  badges.innerHTML = "";
  const add = (t, c = "") => { badges.innerHTML += `<span class="badge ${c}">${t}</span>`; };
  add(info.os_name, "badge-ok");
  add(fmtBytes(info.size));
  if (info.is_bootable) add("Bootable", "badge-ok");
  if (info.has_el_torito) add("El Torito");
  if (info.boot_bios) add("BIOS");
  if (info.boot_uefi) add("UEFI");
  if (info.is_dmg) add("Apple DMG");
  if (info.has_large_wim) add("WIM > 4GB", "badge-warn");

  // Handle Official Icon extracted directly from inside the ISO!
  if (info.embedded_icon?.found) {
    state.isoIcon = info.embedded_icon;
    $("srcBtnIso").disabled = false;
    $("isoIconFoundBadge").classList.remove("hidden");
    add(`ISO Icon: ${info.embedded_icon.source_label}`, "badge-ok");
    populateIconSelects();
    setIconSource("iso");
    $("usbOsIconSelect").value = "__iso__";
    renderIconGallery();
    toast(`Found official icon inside ISO: ${info.embedded_icon.source_label}`, "ok");
  } else {
    state.isoIcon = { found: false, ico_path: "", preview_data_url: "", source_label: "" };
    $("srcBtnIso").disabled = true;
    $("isoIconFoundBadge").classList.add("hidden");
    populateIconSelects();
    setIconSource("library");
  }

  applyAutoPreset();
  $("usbWueBtn").classList.toggle("hidden", !info.supports_wue);
  $("usbWinOptsRow").classList.toggle("hidden", !info.supports_wue);
}

function applyAutoPreset() {
  const info = state.inspectedImage;
  if (!info) return;
  setSegValue("usbScheme", info.recommended_partition_scheme || "GPT");
  setSegValue("usbTargetSys", info.recommended_target_system || "UEFI");
  setSegValue("usbWriteMode", info.recommended_write_mode || "ISO");
  $("usbFs").value = info.recommended_fs || "NTFS";
  $("usbLabel").value = info.recommended_label || "BOOTFORGE";
  if (!state.isoIcon.found) {
    $("usbOsIconSelect").value = info.os_id || "bootforge";
    state.selectedOsId = info.os_id || "bootforge";
  }
  if (info.has_large_wim && info.recommended_fs === "NTFS") $("usbDualEfi").checked = true;
  syncPreviews();
  updatePartitionPreview();
}

// ── Partition Doctor View ────────────────────────────────────────────────────
async function refreshAllDisks() {
  const r = await state.api.list_all_disks_health();
  if (!r.ok) return toast(r.error || "Failed listing drives", "err");
  state.allDisks = r.disks || [];
  const sel = $("pdDiskSelect");
  const prev = sel.value;
  sel.innerHTML = state.allDisks.map((d) => `<option value="${d.index}">${d.display_name}</option>`).join("") || `<option value="">No disks found</option>`;
  if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
  updatePdSmartStrip();
}

function updatePdSmartStrip() {
  const d = state.allDisks.find((x) => String(x.index) === String($("pdDiskSelect").value));
  const strip = $("pdSmartStrip");
  if (!d) { strip.innerHTML = `<span class="pill pill-muted">No disk</span>`; return; }
  const hCls = d.health === "Healthy" ? "pill-ok" : "pill-warn";
  strip.innerHTML = `
    <span class="pill ${hCls}">${d.health || "OK"}</span>
    <span class="pill pill-muted">${d.temperature != null ? d.temperature + "°C" : "Temp --"}</span>
    <span class="pill pill-muted">${d.wear != null ? "Wear " + d.wear + "%" : d.media_kind}</span>
    <span class="pill pill-muted">${d.power_hours != null ? d.power_hours + "h" : (d.is_system ? "System" : "Data")}</span>`;
}

async function runInspectPartitionTable() {
  const idx = $("pdDiskSelect").value;
  if (idx === "") return;
  const r = await state.api.inspect_partition_table(Number(idx));
  if (!r.ok) {
    $("pdIssuesBox").innerHTML = `<strong style="color:#fca5a5;">&#9888; ${r.error}</strong><br/>Tip: Click <strong>Admin</strong> in the top bar for raw MBR/GPT sector reads.`;
    return;
  }
  const info = r.info;
  state.pdCurrentInfo = info;
  $("pdScheme").textContent = info.scheme;
  $("pdMbrSig").textContent = info.mbr.signature_ok ? "OK (0x55AA)" : "CORRUPT";
  $("pdMbrSig").style.color = info.mbr.signature_ok ? "#4ade80" : "#f87171";
  $("pdPriGpt").textContent = info.gpt_primary.present ? (info.gpt_primary.header_crc_ok && info.gpt_primary.entries_crc_ok ? "CRC32 OK" : "CRC BAD") : "N/A";
  $("pdBakGpt").textContent = info.gpt_backup.present ? (info.gpt_backup.header_crc_ok && info.gpt_backup.entries_crc_ok ? "CRC32 OK" : "CRC BAD") : "N/A";
  $("pdSecSize").textContent = `${info.sector_size} B`;

  // Issues + contextual 1-click repair buttons
  const repairs = new Set(info.repair_actions || []);
  $("pdFixPrimaryGptBtn").classList.toggle("hidden", !repairs.has("primary-from-backup"));
  $("pdFixBackupGptBtn").classList.toggle("hidden", !repairs.has("backup-from-primary"));
  $("pdFixMbrSigBtn").classList.toggle("hidden", !repairs.has("fix-mbr-sig"));
  $("pdIssuesBox").innerHTML = (info.issues || []).map((i) => {
    const ic = i.severity === "ok" ? "&#10004;" : i.severity === "warn" ? "&#9888;" : "&#10008;";
    const col = i.severity === "ok" ? "#4ade80" : i.severity === "warn" ? "#fbbf24" : "#f87171";
    return `<div style="color:${col};">${ic} <strong>${i.code}:</strong> ${i.message}</div>`;
  }).join("");

  // Visual proportional bar & table
  const parts = info.partitions || [];
  const bar = $("pdPartBar");
  const tbody = $("pdTableBody");
  bar.innerHTML = "";
  tbody.innerHTML = "";
  const colors = ["#2563eb", "#0ea5e9", "#10b981", "#6366f1", "#f59e0b", "#ec4899"];
  const totalBytes = Math.max(1, Number(info.total_bytes || 1));

  if (!parts.length) {
    bar.innerHTML = `<div class="part-seg" style="width:100%;background:#334155;">No valid partitions — Run Scan Lost Partitions</div>`;
    tbody.innerHTML = `<tr><td colspan="7" class="muted-cell">No partition entries found.</td></tr>`;
    return;
  }
  parts.forEach((p, idxP) => {
    const pct = Math.max(6, Math.round(100 * (Number(p.size_bytes || 0) / totalBytes)));
    const col = colors[idxP % colors.length];
    bar.innerHTML += `<div class="part-seg" style="width:${pct}%;background:${col};" title="${p.name} (${p.size_text})">${p.name} • ${p.size_text}</div>`;
    tbody.innerHTML += `<tr>
      <td>${p.index}</td>
      <td><strong>${p.name}</strong>${p.active ? " <span class='badge badge-ok'>Active</span>" : ""}</td>
      <td>${p.scheme}</td>
      <td>${p.type_name || p.type_hex || ""}</td>
      <td class="mono-num">${p.start_lba}–${p.end_lba}</td>
      <td class="mono-num">${p.size_text}</td>
      <td>${p.aligned_4k ? "<span style='color:#4ade80'>✓ 4K</span>" : "<span style='color:#fbbf24'>Misaligned</span>"}</td>
    </tr>`;
  });
}

// ── Config Payloads, Plan & Launch ───────────────────────────────────────────
function getWueOptions() {
  if (!state.inspectedImage?.supports_wue) return {};
  return {
    bypass_tpm_ram_sb: $("wueBypassHw").checked,
    bypass_online_account: $("wueBypassNro").checked,
    create_local_account: $("wueCreateLocal").checked,
    local_username: $("wueLocalUser").value || "Admin",
    regional_from_host: $("wueRegional").checked,
    disable_telemetry: $("wueTelemetry").checked,
    disable_bitlocker: $("wueBitlocker").checked,
    skip_eula: $("wueEula").checked,
  };
}

function getUsbJobConfig() {
  const iconSpec = activeUsbIconSpec();
  return {
    disk_index: Number($("usbDeviceSelect").value),
    allow_usb_hdd: $("showUsbHdd").checked,
    boot_selection: $("usbBootSelection").value,
    image_path: $("usbImagePath").value.trim(),
    write_mode: $("usbWriteMode").value,
    partition_scheme: $("usbScheme").value,
    target_system: $("usbTargetSys").value,
    filesystem: $("usbFs").value,
    volume_label: $("usbLabel").value.trim() || "BOOTFORGE",
    cluster_size: Number($("usbCluster").value || 0),
    quick_format: $("usbQuickFormat").checked,
    create_icon: $("usbCreateIcon").checked,
    apply_registry_icon: $("usbRegIcon").checked,
    dual_uefi_ntfs: $("usbDualEfi").checked,
    verify_after: $("usbVerifyAfter").checked,
    check_bad_blocks: $("usbBadBlocks").checked,
    bad_block_passes: Number($("usbBadPasses").value || 1),
    persistence_mb: Number($("usbPersistSlider").value || 0),
    windows_to_go: $("usbImageOption").value === "wtg",
    wim_index: Number($("usbWimEdition").value || 1),
    wue: getWueOptions(),
    os_id: iconSpec.os_id,
    custom_icon_path: iconSpec.custom_icon_path,
  };
}

async function showPlanAndConfirm(jobType, cfg, requireAck = true) {
  const res = await state.api.preview_plan(jobType, cfg);
  if (!res.ok) return toast(res.error || "Plan error", "err");
  const plan = res.plan;
  $("confirmTitle").textContent = requireAck ? "Confirm Operation & Safety Check" : "Dry-Run Execution Plan";
  const warnBox = $("confirmWarnings");
  if (plan.warnings?.length) {
    warnBox.innerHTML = plan.warnings.map((w) => `&#9888; ${w}`).join("<br/>");
    if (plan.needs_admin && !plan.is_admin_now) warnBox.innerHTML += `<br/>&#9888; Requires Administrator privileges — click <strong>Admin</strong> in top bar.`;
    warnBox.classList.remove("hidden");
  } else warnBox.classList.add("hidden");
  $("confirmSteps").innerHTML = plan.steps.map((s) => `<li>${s}</li>`).join("");
  $("confirmAckCheck").checked = false;
  $("confirmCheckWrap").classList.toggle("hidden", !requireAck);
  $("confirmProceedBtn").classList.toggle("hidden", !requireAck);
  $("confirmProceedBtn").disabled = requireAck;
  state.pendingConfirmAction = requireAck ? () => launchJob(jobType, cfg) : null;
  openModal("confirmModal");
}

async function launchJob(jobType, cfg) {
  toggleLogDrawer(true);
  const res = await state.api.start_job(jobType, cfg);
  if (!res.ok) return toast(res.error || "Failed to start job", "err");
  $("globalCancelBtn").classList.remove("hidden");
  $("usbStartBtn").disabled = true;
  state.lastJobStatus = "running";
}

// ── Polling Status & Logs ────────────────────────────────────────────────────
async function pollStatus() {
  if (!state.api) return;
  try {
    const data = await state.api.get_job_status(state.logCursor);
    state.logCursor = data.log_cursor;
    if (data.logs?.length) {
      const lines = data.logs.map((l) => `[${l.ts}] [${l.level.toUpperCase()}] ${l.message}`).join("\n") + "\n";
      state.allLogsText += lines;
      const body = $("logBody");
      body.textContent += lines;
      body.scrollTop = body.scrollHeight;
    }
    const st = data.state;
    $("jobStageText").textContent = st.stage || "Ready";
    $("jobPercentText").textContent = `${Math.round(st.percent || 0)}%`;
    $("jobProgressFill").style.width = `${Math.max(0, Math.min(100, st.percent || 0))}%`;
    $("jobSpeedText").textContent = st.speed_text || "x64 native pipeline";
    $("jobTimerText").textContent = `${st.elapsed_text || "00:00"} • ETA ${st.eta_text || "--:--"}`;
    $("globalCancelBtn").classList.toggle("hidden", !st.running);
    $("usbStartBtn").disabled = !!st.running;

    if (state.lastJobStatus === "running" && !st.running) {
      if (st.status === "done") {
        toast("Completed successfully!", "ok");
        if (st.job_type === "hash" && st.result) renderHashResult(st.result);
        if (st.job_type === "partition_scan" && st.result) renderLostPartitions(st.result);
        if (st.job_type === "chkdsk" && st.result) toast(st.result.summary, st.result.healthy ? "ok" : "warn");
        refreshDevices();
      } else if (st.status === "error") toast(st.error || "Job failed — see log.", "err");
      else if (st.status === "cancelled") toast("Cancelled.", "warn");
    }
    state.lastJobStatus = st.status;
  } catch (_) {}
}

function renderHashResult(res) {
  const box = $("hashResults");
  box.classList.remove("hidden");
  const v = res.verification || {};
  const badge = v.matched === true
    ? `<span class="badge badge-ok">✔ MATCH (${v.algorithm})</span> `
    : v.matched === false ? `<span class="badge badge-warn">✘ MISMATCH</span> ` : "";
  box.innerHTML = `${badge}<strong>${fmtBytes(res.size)}</strong> in ${res.elapsed_seconds}s (${res.engine || "x64"})<br/>`
    + `MD5: ${res.hashes.md5}<br/>SHA1: ${res.hashes.sha1}<br/>SHA256: ${res.hashes.sha256}<br/>SHA512: ${res.hashes.sha512}`;
}

function renderLostPartitions(res) {
  const box = $("pdLostResults");
  box.classList.remove("hidden");
  const found = res.found || [];
  if (!found.length) { box.textContent = "No lost filesystem signatures detected in scanned range."; return; }
  box.innerHTML = `<strong>Found ${found.length} signature(s):</strong><br/>` + found.map((f) => `• ${f.filesystem} @ LBA ${f.lba} (${fmtBytes(f.offset)}) — Est. ${f.size_text} ${f.label ? "[" + f.label + "]" : ""}`).join("<br/>");
}

// ── Wire Events ──────────────────────────────────────────────────────────────
function wireEvents() {
  document.querySelectorAll(".nav-item").forEach((b) => b.addEventListener("click", () => switchView(b.dataset.view)));
  document.querySelectorAll("[data-close-modal]").forEach((b) => b.addEventListener("click", () => closeModal(b.dataset.closeModal)));
  wireSegmentedControls();

  $("themeBtn").onclick = toggleTheme;
  $("toggleLogBtn").onclick = () => toggleLogDrawer();
  $("closeLogBtn").onclick = () => toggleLogDrawer(false);
  $("refreshDevicesBtn").onclick = () => { refreshDevices(); if ($("view-partition").classList.contains("active")) refreshAllDisks(); };
  $("usbScanBtn").onclick = refreshDevices;
  $("showUsbHdd").onchange = refreshDevices;
  $("elevateBtn").onclick = () => state.api.relaunch_admin();

  $("copyLogBtn").onclick = async () => { await navigator.clipboard.writeText(state.allLogsText); toast("Log copied.", "ok"); };
  $("clearLogBtn").onclick = async () => { await state.api.clear_logs(); state.allLogsText = ""; state.logCursor = 0; $("logBody").textContent = ""; };
  $("saveLogBtn").onclick = async () => { const r = await state.api.save_logs(); if (r.ok) toast(`Saved: ${r.path}`, "ok"); };
  $("globalCancelBtn").onclick = () => state.api.cancel_job();

  // USB Creator
  $("usbBrowseIsoBtn").onclick = async () => { const p = await state.api.browse_image_file(); if (p) await loadAndInspectImage(p); };
  $("usbExtractIconBtn").onclick = async () => {
    const p = $("usbImagePath").value.trim() || await state.api.browse_image_file();
    if (!p) return;
    const r = await state.api.extract_icon_from_source(p);
    if (r.found) {
      state.isoIcon = r;
      $("srcBtnIso").disabled = false;
      $("isoIconFoundBadge").classList.remove("hidden");
      populateIconSelects();
      setIconSource("iso");
      $("usbOsIconSelect").value = "__iso__";
      renderIconGallery();
      toast(`Extracted official icon: ${r.source_label}`, "ok");
    } else toast("No embedded icon found inside that ISO.", "warn");
  };
  $("usbAutoPresetBtn").onclick = applyAutoPreset;
  $("usbHashBtn").onclick = () => { $("hashFilePath").value = $("usbImagePath").value; switchView("toolbox"); };
  $("usbWueBtn").onclick = () => openModal("wueModal");
  $("wuePreviewXmlBtn").onclick = async () => { const r = await state.api.preview_wue_xml(getWueOptions()); if (r.ok) { $("wueXmlPreview").textContent = r.xml; $("wueXmlPreview").classList.remove("hidden"); } };
  $("usbImageOption").onchange = () => $("usbWimEditionWrap").classList.toggle("hidden", $("usbImageOption").value !== "wtg");
  $("loadEditionsBtn").onclick = async () => {
    const r = await state.api.list_windows_editions($("usbImagePath").value.trim());
    if (!r.ok) return toast(r.error, "err");
    $("usbWimEdition").innerHTML = (r.editions || []).map((e) => `<option value="${e.index}">${e.index}: ${e.name}</option>`).join("") || `<option value="1">Index 1</option>`;
  };
  $("usbPersistSlider").oninput = () => {
    const mb = Number($("usbPersistSlider").value);
    $("persistValLabel").textContent = mb === 0 ? "Off (0 MB)" : `${mb} MB (${(mb / 1024).toFixed(2)} GB)`;
    updatePartitionPreview();
  };
  ["usbLabel", "usbFs", "usbBootSelection", "usbDualEfi", "usbCreateIcon", "usbOsIconSelect", "usbDeviceSelect"].forEach((id) => {
    $(id).addEventListener("change", () => { if (id === "usbOsIconSelect") setIconSource($("usbOsIconSelect").value === "__iso__" ? "iso" : ($("usbOsIconSelect").value === "__custom__" ? "custom" : "library")); syncPreviews(); updatePartitionPreview(); });
    $(id).addEventListener("input", () => { syncPreviews(); updatePartitionPreview(); });
  });
  $("quickChangeIconBtn").onclick = () => switchView("icons");
  $("usbCustomIconBtn").onclick = importCustomIconFlow;
  $("usbPlanBtn").onclick = () => showPlanAndConfirm("create_bootable_usb", getUsbJobConfig(), false);
  $("usbStartBtn").onclick = () => {
    if (!$("usbDeviceSelect").value) return toast("Plug in and select a USB drive first.", "warn");
    if ($("usbBootSelection").value === "iso" && !$("usbImagePath").value.trim()) return toast("Select an ISO / image first.", "warn");
    showPlanAndConfirm("create_bootable_usb", getUsbJobConfig(), true);
  };
  $("confirmAckCheck").onchange = () => { $("confirmProceedBtn").disabled = !$("confirmAckCheck").checked; };
  $("confirmProceedBtn").onclick = () => { closeModal("confirmModal"); if (state.pendingConfirmAction) state.pendingConfirmAction(); };

  // Optical Burner
  $("optDriveSelect").onchange = updateOpticalMediaMeta;
  $("optSourceKind").onchange = () => {
    const k = $("optSourceKind").value;
    $("optSrcIsoWrap").classList.toggle("hidden", k !== "iso");
    $("optSrcFolderWrap").classList.toggle("hidden", k === "iso");
  };
  $("optBrowseIsoBtn").onclick = async () => { const p = await state.api.browse_image_file(); if (p) $("optIsoPath").value = p; };
  $("optBrowseFolderBtn").onclick = async () => { const p = await state.api.browse_folder(); if (p) $("optFolderPath").value = p; };
  $("optOsIconSelect").onchange = syncPreviews;
  $("optLabel").oninput = syncPreviews;
  $("optEjectBtn").onclick = async () => { const d = $("optDriveSelect").value; if (d) toast((await state.api.eject_optical(d)).ok ? "Ejected." : "Eject failed.", "info"); };
  $("optBurnBtn").onclick = () => {
    const drv = $("optDriveSelect").value; if (!drv) return toast("No optical recorder detected.", "warn");
    const k = $("optSourceKind").value;
    const osVal = $("optOsIconSelect").value;
    showPlanAndConfirm("burn_optical_disc", {
      optical_drive: drv, source_kind: k === "usb" ? "folder" : k,
      image_path: $("optIsoPath").value.trim(), source_folder: $("optFolderPath").value.trim(),
      volume_label: $("optLabel").value.trim() || "BOOTFORGE", speed_kbps: Number($("optSpeed").value || 0),
      verify_after: $("optVerify").checked, finalize: $("optFinalize").checked, eject_after: $("optEjectAfter").checked,
      create_icon: $("optCreateIcon").checked,
      os_id: osVal.startsWith("__") ? "bootforge" : osVal,
      custom_icon_path: osVal === "__iso__" ? state.isoIcon.ico_path : (osVal === "__custom__" ? state.customIconPath : ""),
    }, true);
  };
  $("optEraseQuickBtn").onclick = () => { const d = $("optDriveSelect").value; if (d) launchJob("erase_optical_disc", { optical_drive: d, full_erase: false }); };
  $("optEraseFullBtn").onclick = () => { const d = $("optDriveSelect").value; if (d) launchJob("erase_optical_disc", { optical_drive: d, full_erase: true }); };

  // ISO Builder & Clone
  $("bldBrowseFolderBtn").onclick = async () => {
    const p = await state.api.browse_folder(); if (!p) return;
    $("bldSrcFolder").value = p;
    const insp = await state.api.inspect_source_folder(p);
    if (insp.ok) {
      $("bldLabel").value = insp.info.recommended_label || "BOOTFORGE";
      if (insp.info.embedded_icon?.found) {
        state.isoIcon = insp.info.embedded_icon;
        populateIconSelects();
        $("bldOsIconSelect").value = "__iso__";
      } else $("bldOsIconSelect").value = insp.info.os_id || "bootforge";
      if (insp.info.boot_bios) $("bldBootBios").value = insp.info.boot_bios;
      if (insp.info.boot_uefi) $("bldBootUefi").value = insp.info.boot_uefi;
      toast(`Detected ${insp.info.os_name}`, "ok");
    }
  };
  $("bldBrowseOutBtn").onclick = async () => { const p = await state.api.browse_save_iso(($("bldLabel").value || "bootforge") + ".iso"); if (p) $("bldOutIso").value = p; };
  $("bldCreateIsoBtn").onclick = () => {
    const ov = $("bldOsIconSelect").value;
    launchJob("folder_to_iso", {
      source_folder: $("bldSrcFolder").value.trim(), out_iso: $("bldOutIso").value.trim(),
      volume_label: $("bldLabel").value.trim() || "BOOTFORGE", fs_mode: $("bldFsMode").value,
      boot_bios: $("bldBootBios").value.trim(), boot_uefi: $("bldBootUefi").value.trim(),
      create_icon: $("bldCreateIcon").checked,
      os_id: ov.startsWith("__") ? "bootforge" : ov,
      custom_icon_path: ov === "__iso__" ? state.isoIcon.ico_path : (ov === "__custom__" ? state.customIconPath : ""),
    });
  };
  $("u2iBrowseOutBtn").onclick = async () => { const ext = $("u2iMode").value === "DD" ? ($("u2iCompress").checked ? ".img.gz" : ".img") : ".iso"; const p = await state.api.browse_save_iso("usb_backup" + ext); if (p) $("u2iOutPath").value = p; };
  $("u2iStartBtn").onclick = () => {
    const idx = $("u2iDriveSelect").value; const out = $("u2iOutPath").value.trim();
    if (!idx || !out) return toast("Select USB and output path.", "warn");
    const dev = state.devices.usb.find((d) => String(d.index) === String(idx));
    const ov = $("u2iOsIconSelect").value;
    launchJob("usb_to_iso", {
      disk_index: Number(idx), source_root: (dev?.primary_letter || "") + "\\", mode: $("u2iMode").value,
      out_path: out, compress_gzip: $("u2iCompress").checked, create_icon: true, allow_usb_hdd: $("showUsbHdd").checked,
      os_id: ov.startsWith("__") ? "bootforge" : ov,
      custom_icon_path: ov === "__iso__" ? state.isoIcon.ico_path : (ov === "__custom__" ? state.customIconPath : ""),
    });
  };
  $("d2iBrowseOutBtn").onclick = async () => { const p = await state.api.browse_save_iso("disc_image.iso"); if (p) $("d2iOutPath").value = p; };
  $("d2iStartBtn").onclick = () => {
    const d = $("d2xDriveSelect").value; const out = $("d2iOutPath").value.trim();
    if (!d || !out) return toast("Select optical drive & output path.", "warn");
    launchJob("disc_to_iso", { optical_drive: d, out_path: out, remaster_with_icon: $("d2iRemaster").checked });
  };
  $("d2uStartBtn").onclick = () => { const d = $("d2xDriveSelect").value; if (d) { const cfg = getUsbJobConfig(); cfg.optical_drive = d; showPlanAndConfirm("disc_to_usb", cfg, true); } };

  // Partition Doctor
  $("pdRefreshBtn").onclick = refreshAllDisks;
  $("pdDiskSelect").onchange = () => { updatePdSmartStrip(); runInspectPartitionTable(); };
  $("pdInspectBtn").onclick = runInspectPartitionTable;
  $("pdScanLostBtn").onclick = async () => {
    const idx = $("pdDiskSelect").value; if (idx === "") return;
    toggleLogDrawer(true);
    const r = await state.api.start_partition_scan(Number(idx), 1);
    if (!r.ok) return toast(r.error, "err");
    state.lastJobStatus = "running";
  };
  $("pdBackupBtn").onclick = async () => {
    const idx = $("pdDiskSelect").value; if (idx === "") return;
    const r = await state.api.backup_partition_table(Number(idx));
    if (r.ok) toast(`Backed up partition table -> ${r.res.out}`, "ok"); else toast(r.error, "err");
  };
  $("pdRestoreBtn").onclick = async () => {
    const idx = $("pdDiskSelect").value; if (idx === "") return;
    const f = await state.api.browse_backup_file(); if (!f) return;
    const r = await state.api.restore_partition_table(Number(idx), f);
    if (r.ok) { toast("Partition table restored!", "ok"); runInspectPartitionTable(); } else toast(r.error, "err");
  };
  $("pdChkdskScanBtn").onclick = async () => {
    const d = state.allDisks.find((x) => String(x.index) === String($("pdDiskSelect").value));
    const lt = d?.drive_letters?.[0]; if (!lt) return toast("Selected disk has no mounted drive letter.", "warn");
    toggleLogDrawer(true);
    const r = await state.api.start_chkdsk(lt, false, false);
    if (r.ok) state.lastJobStatus = "running"; else toast(r.error, "err");
  };
  $("pdChkdskFixBtn").onclick = async () => {
    const d = state.allDisks.find((x) => String(x.index) === String($("pdDiskSelect").value));
    const lt = d?.drive_letters?.[0]; if (!lt) return toast("Selected disk has no mounted drive letter.", "warn");
    toggleLogDrawer(true);
    const r = await state.api.start_chkdsk(lt, true, false);
    if (r.ok) state.lastJobStatus = "running"; else toast(r.error, "err");
  };
  for (const [btnId, mode] of [["pdFixPrimaryGptBtn", "primary-from-backup"], ["pdFixBackupGptBtn", "backup-from-primary"], ["pdFixMbrSigBtn", "fix-mbr-sig"]]) {
    $(btnId).onclick = async () => {
      const idx = Number($("pdDiskSelect").value);
      const r = await state.api.repair_partition_table(idx, mode);
      if (r.ok) { toast(`Repaired (${mode}). Backup saved.`, "ok"); runInspectPartitionTable(); } else toast(r.error, "err");
    };
  }

  // OS Icon Studio
  $("studioFilterFamily").onchange = renderIconGallery;
  $("studioLabel").oninput = syncPreviews;
  $("studioImportBtn").onclick = importCustomIconFlow;
  $("studioExtractIsoBtn").onclick = async () => {
    const p = await state.api.browse_image_file();
    if (!p) return;
    const r = await state.api.extract_icon_from_source(p);
    if (r.found) {
      state.isoIcon = r; state.selectedOsId = "__iso__";
      $("srcBtnIso").disabled = false; $("isoIconFoundBadge").classList.remove("hidden");
      populateIconSelects(); setIconSource("iso"); renderIconGallery(); syncPreviews();
      toast(`Extracted: ${r.source_label}`, "ok");
    } else toast("No embedded icon found.", "warn");
  };
  $("studioBrowseTargetBtn").onclick = async () => { const p = await state.api.browse_folder(); if (p) $("studioTargetPath").value = p; };
  $("studioApplyBtn").onclick = () => {
    const t = $("studioTargetPath").value.trim(); if (!t) return toast("Choose a USB drive or folder.", "warn");
    const oid = state.selectedOsId;
    launchJob("apply_icon_only", {
      target_root: t,
      os_id: oid.startsWith("__") ? "bootforge" : oid,
      custom_icon_path: oid === "__iso__" ? state.isoIcon.ico_path : (oid === "__custom__" ? state.customIconPath : ""),
      volume_label: $("studioLabel").value.trim(),
      hide_files: $("studioHideFiles").checked,
      apply_registry_icon: $("studioRegIcon").checked,
    });
  };

  // Toolbox
  $("hashBrowseBtn").onclick = async () => { const p = await state.api.browse_image_file(); if (p) $("hashFilePath").value = p; };
  $("hashRunBtn").onclick = async () => {
    const p = $("hashFilePath").value.trim(); if (!p) return toast("Pick a file first.", "warn");
    toggleLogDrawer(true);
    const r = await state.api.start_hash(p, $("hashExpected").value.trim());
    if (r.ok) state.lastJobStatus = "running"; else toast(r.error, "err");
  };
  $("toolBadScanBtn").onclick = () => {
    const idx = $("toolUsbSelect").value; if (!idx) return toast("Select USB first.", "warn");
    const cfg = { disk_index: Number(idx), passes: Number($("toolBadPasses").value || 1), destructive: $("toolDestructiveScan").checked, allow_usb_hdd: $("showUsbHdd").checked };
    showPlanAndConfirm("scan_bad_blocks", cfg, cfg.destructive);
  };
  $("toolWipeBtn").onclick = () => {
    const idx = $("toolUsbSelect").value; if (!idx) return toast("Select USB first.", "warn");
    showPlanAndConfirm("secure_wipe_usb", { disk_index: Number(idx), full_zero: $("toolFullZero").checked, rebuild_fs: $("toolWipeFs").value, rebuild_label: "USB_DRIVE", allow_usb_hdd: $("showUsbHdd").checked }, true);
  };

  // Keyboard shortcuts
  document.addEventListener("keydown", (e) => {
    if (e.ctrlKey && e.altKey && e.key.toLowerCase() === "f") { e.preventDefault(); $("showUsbHdd").checked = !$("showUsbHdd").checked; refreshDevices(); }
    else if (e.ctrlKey && e.key.toLowerCase() === "l") { e.preventDefault(); toggleLogDrawer(); }
    else if (e.altKey && e.key.toLowerCase() === "h") { e.preventDefault(); switchView("toolbox"); }
  });
}

async function importCustomIconFlow() {
  const p = await state.api.browse_icon_or_exe(); if (!p) return;
  const r = await state.api.import_custom_icon(p);
  if (!r.ok) return toast(r.error, "err");
  state.customIconPath = r.ico_path;
  state.customIconUrl = r.preview_data_url;
  state.selectedOsId = "__custom__";
  populateIconSelects();
  setIconSource("custom");
  $("usbOsIconSelect").value = "__custom__";
  renderIconGallery(); syncPreviews();
  toast(`Imported ${r.name}`, "ok");
}

async function initApp() {
  state.api = window.pywebview.api;
  wireEvents();

  const sys = await state.api.get_system_info();
  state.sys = sys;
  $("appVersionText").textContent = `v${sys.version} • ${sys.is64bit ? "x64" : "x86"}${sys.cores ? " " + sys.cores + "T" : ""}`;
  $("portableBadge").classList.toggle("hidden", !sys.is_portable);
  $("brandSub").textContent = sys.is_portable ? "Portable Studio" : "Media Studio";
  $("engineBadge").textContent = sys.is64bit ? `Native x64 (${sys.cores}C)` : "Native Engine";
  $("imapiBadge").textContent = sys.imapi_ok ? "IMAPI2: OK" : "IMAPI2: Off";
  $("imapiBadge").className = `pill ${sys.imapi_ok ? "pill-ok" : "pill-warn"}`;
  $("adminBadge").classList.toggle("hidden", !sys.is_admin);
  $("elevateBtn").classList.toggle("hidden", !!sys.is_admin);

  state.catalog = await state.api.get_os_catalog();
  for (const item of state.catalog) state.iconMap[item.id] = item;
  populateIconSelects();
  $("usbOsIconSelect").value = "windows11";
  $("optOsIconSelect").value = "windows11";
  $("bldOsIconSelect").value = "windows11";
  $("u2iOsIconSelect").value = "windows11";
  renderIconGallery();
  renderOsLinks();
  syncPreviews();
  updatePartitionPreview();

  await refreshDevices();
  state.pollTimer = setInterval(pollStatus, 200);
}

window.addEventListener("pywebviewready", initApp);
