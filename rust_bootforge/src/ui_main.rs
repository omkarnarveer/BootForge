// ui_main.rs — Authentic Rufus 4.2.2074-style Native Win32 GUI for BootForge 5.0 (Rust + C++ + Win32)
// Supports real OS drag-and-drop, WM_DEVICECHANGE hot-plug refresh, live OS icon preview,
// collapsible advanced drive/format panels, hardware CNG checksums, WUE modal on START,
// CD/DVD Burner, ISO Builder, Partition Doctor, and Administrator status badge.
#![allow(non_snake_case, dead_code)]

use crate::app_log;
use crate::boot_compat::evaluate_compat_matrix;
use crate::hardware::{dd_read, list_storage_devices, restore_normal_single_partition_usb};
use crate::icons::{convert_any_to_ico, load_hicon_from_embedded, load_hicon_from_file};
use crate::iso_inspector::inspect_image_file;
use crate::models::{ImageInfo, StorageDevice, WueOptions};
use crate::orchestrator::{create_bootable_usb, UsbJobConfig};
use crate::ui_dialogs::{
    show_burner_dialog, show_checksum_dialog, show_downloads_dialog, show_icon_studio_dialog,
    show_iso_builder_dialog, show_log_dialog, show_restore_usb_dialog, show_wue_dialog,
};
use crate::win32::{
    format_bytes, is_admin, pick_open_file, pick_save_file, portable_data_dir, relaunch_as_admin,
    to_wide, GetModuleHandleW, HICON, HINSTANCE, HWND, UINT,
};
use crate::win32_ui::*;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

// Control IDs
const ID_CMB_DEVICE: i32 = 101;
const ID_BTN_SAVE_IMG: i32 = 102;
const ID_CMB_BOOT: i32 = 103;
const ID_BTN_HASH: i32 = 104;
const ID_BTN_SELECT: i32 = 105;
const ID_BTN_SELECT_DD: i32 = 106;
const ID_CMB_IMG_OPT: i32 = 107;
const ID_CMB_SCHEME: i32 = 108;
const ID_CMB_TARGET: i32 = 109;
const ID_TOG_ADV_DRV: i32 = 110;
const ID_CB_USB_HDD: i32 = 111;
const ID_CB_OLD_BIOS: i32 = 112;
const ID_ED_LABEL: i32 = 114;
const ID_CMB_FS: i32 = 115;
const ID_CMB_CLUSTER: i32 = 116;
const ID_TOG_ADV_FMT: i32 = 117;
const ID_CB_QUICK: i32 = 118;
const ID_CB_ICON: i32 = 119;
const ID_BTN_ICON_EDIT: i32 = 120;
const ID_CB_BADBLK: i32 = 121;
const ID_CMB_PASSES: i32 = 122;
const ID_TB_DL: i32 = 123;
const ID_TB_ABOUT: i32 = 124;
const ID_TB_TOOLS: i32 = 125;
const ID_TB_LOG: i32 = 126;
const ID_BTN_START: i32 = 127;
const ID_BTN_CLOSE: i32 = 128;
const ID_SLD_PERSIST: i32 = 129;
const ID_CB_BIOS_ID: i32 = 130;
const ID_CMB_BIOS_ID: i32 = 131;
const ID_BTN_UNIVERSAL: i32 = 132;
const ID_CB_CLEAN_PARTS: i32 = 133;
const ID_BTN_RESTORE_USB: i32 = 134;

const WM_JOB_PROG: UINT = WM_APP + 10;
const WM_JOB_DONE: UINT = WM_APP + 11;
const WM_ISO_INFO: UINT = WM_APP + 12;

struct AppState {
    hwnd: HWND,
    hi: HINSTANCE,
    f_norm: HFONT,
    f_bold: HFONT,
    f_small: HFONT,
    f_link: HFONT,
    bg_white: HBRUSH,

    devices: Vec<StorageDevice>,
    cur_iso: Option<ImageInfo>,
    os_id: String,
    custom_ico: String,
    reg_icons: bool,
    wue: WueOptions,
    adv_drv_open: bool,
    adv_fmt_open: bool,
    busy: bool,
    cancel: Arc<AtomicBool>,
    persist_mb: u32,

    // Controls
    cmb_dev: HWND, btn_save: HWND,
    cmb_boot: HWND, btn_hash: HWND, btn_select: HWND, btn_select_dd: HWND,
    lbl_img_opt: HWND, cmb_img_opt: HWND,
    lbl_persist: HWND, sld_persist: HWND,
    lbl_scheme: HWND, cmb_scheme: HWND,
    lbl_target: HWND, cmb_target: HWND, btn_universal: HWND, lbl_compat: HWND, compat_level: u8,
    tog_adv_drv: HWND,
    cb_usb_hdd: HWND, cb_old_bios: HWND, cb_bios_id: HWND, cmb_bios_id: HWND,
    lbl_fmt_hdr: HWND, div_fmt: HWND,
    lbl_vol: HWND, ed_label: HWND,
    lbl_fs: HWND, cmb_fs: HWND,
    lbl_clu: HWND, cmb_cluster: HWND,
    tog_adv_fmt: HWND,
    cb_quick: HWND, cb_clean_parts: HWND, cb_icon: HWND, pic_icon: HWND, btn_icon_edit: HWND,
    cb_badblk: HWND, cmb_passes: HWND, btn_restore_usb: HWND,
    lbl_stat_hdr: HWND, div_stat: HWND,
    prog: HWND, lbl_status: HWND,
    tb_dl: HWND, tb_about: HWND, tb_tools: HWND, tb_log: HWND,
    btn_start: HWND, btn_close: HWND,
    div_foot: HWND, lbl_found: HWND, lbl_admin: HWND,
}

impl AppState {
    fn refresh_devices(&mut self) {
        let show_hdd = is_checked(self.cb_usb_hdd);
        let prev_idx = combo_get_idx(self.cmb_dev);
        let prev_disk = if prev_idx >= 0 && (prev_idx as usize) < self.devices.len() {
            Some(self.devices[prev_idx as usize].index)
        } else {
            None
        };
        self.devices = list_storage_devices(false, show_hdd);
        combo_clear(self.cmb_dev);
        let mut sel = 0i32;
        for (i, d) in self.devices.iter().enumerate() {
            combo_add(self.cmb_dev, &d.display_name());
            if prev_disk == Some(d.index) { sel = i as i32; }
        }
        if !self.devices.is_empty() {
            combo_set_idx(self.cmb_dev, sel);
            enable(self.btn_save, !self.busy);
        } else {
            combo_add(self.cmb_dev, "No removable USB drive detected (plug in USB)");
            combo_set_idx(self.cmb_dev, 0);
            enable(self.btn_save, false);
        }
        let n = self.devices.len();
        set_text(self.lbl_found, &format!("{} device{} found", n, if n == 1 { "" } else { "s" }));
        app_log::log(format!("Device scan complete: {} USB drive(s) found.", n));
    }

    fn selected_device(&self) -> Option<&StorageDevice> {
        let i = combo_get_idx(self.cmb_dev);
        if i >= 0 && (i as usize) < self.devices.len() {
            Some(&self.devices[i as usize])
        } else {
            None
        }
    }

    fn update_icon_preview(&self) {
        let ic: HICON = if !self.custom_ico.is_empty() && Path::new(&self.custom_ico).is_file() {
            load_hicon_from_file(&self.custom_ico, 22)
        } else {
            load_hicon_from_embedded(&self.os_id, 22)
        };
        if !ic.is_null() {
            unsafe { SendMessageW(self.pic_icon, STM_SETICON, ic as usize, 0); }
        }
    }

    fn relayout(&self) {
        // Consistent right margin = 442 px (left margin = 16 px -> content width = 426 px)
        let mut y = 298;
        show(self.cb_usb_hdd, self.adv_drv_open);
        show(self.cb_old_bios, self.adv_drv_open);
        show(self.cb_bios_id, self.adv_drv_open);
        show(self.cmb_bios_id, self.adv_drv_open);
        set_text(self.tog_adv_drv, if self.adv_drv_open { "^  Hide advanced drive properties" } else { "v  Show advanced drive properties" });
        if self.adv_drv_open {
            unsafe {
                MoveWindow(self.cb_usb_hdd, 16, y, 426, 22, 1); y += 24;
                MoveWindow(self.cb_old_bios, 16, y, 426, 22, 1); y += 24;
                MoveWindow(self.cb_bios_id, 16, y, 226, 22, 1);
                MoveWindow(self.cmb_bios_id, 248, y - 1, 194, 220, 1); y += 30;
            }
        } else {
            y += 8;
        }

        // Format Options section
        unsafe {
            MoveWindow(self.lbl_fmt_hdr, 16, y, 120, 20, 1);
            MoveWindow(self.div_fmt, 124, y + 10, 318, 2, 1);
        }
        y += 24;
        unsafe {
            MoveWindow(self.lbl_vol, 16, y, 120, 18, 1); y += 19;
            MoveWindow(self.ed_label, 16, y, 426, 24, 1); y += 30;
            MoveWindow(self.lbl_fs, 16, y, 140, 18, 1);
            MoveWindow(self.lbl_clu, 214, y, 140, 18, 1); y += 19;
            MoveWindow(self.cmb_fs, 16, y, 186, 180, 1);
            MoveWindow(self.cmb_cluster, 214, y, 228, 180, 1); y += 32;
            MoveWindow(self.tog_adv_fmt, 16, y, 300, 19, 1); y += 24;
        }

        show(self.cb_quick, self.adv_fmt_open);
        show(self.cb_clean_parts, self.adv_fmt_open);
        show(self.cb_icon, self.adv_fmt_open);
        show(self.pic_icon, self.adv_fmt_open);
        show(self.btn_icon_edit, self.adv_fmt_open);
        show(self.cb_badblk, self.adv_fmt_open);
        show(self.cmb_passes, self.adv_fmt_open);
        show(self.btn_restore_usb, self.adv_fmt_open);
        set_text(self.tog_adv_fmt, if self.adv_fmt_open { "^  Hide advanced format options" } else { "v  Show advanced format options" });

        if self.adv_fmt_open {
            unsafe {
                MoveWindow(self.cb_quick, 16, y, 220, 22, 1); y += 24;
                MoveWindow(self.cb_clean_parts, 16, y, 426, 22, 1); y += 24;
                MoveWindow(self.cb_icon, 16, y, 260, 22, 1);
                MoveWindow(self.pic_icon, 286, y - 1, 24, 24, 1);
                MoveWindow(self.btn_icon_edit, 318, y - 1, 124, 23, 1); y += 26;
                MoveWindow(self.cb_badblk, 16, y, 205, 22, 1);
                MoveWindow(self.cmb_passes, 226, y - 1, 216, 140, 1); y += 30;
                MoveWindow(self.btn_restore_usb, 16, y, 426, 26, 1); y += 34;
            }
        } else {
            y += 8;
        }

        // Status section (single-line SS_ENDELLIPSIS label so DISM output never clips!)
        unsafe {
            MoveWindow(self.lbl_stat_hdr, 16, y, 60, 20, 1);
            MoveWindow(self.div_stat, 68, y + 10, 374, 2, 1); y += 24;
            MoveWindow(self.prog, 16, y, 426, 22, 1); y += 27;
            MoveWindow(self.lbl_status, 16, y, 426, 20, 1); y += 28;
            MoveWindow(self.tb_dl, 16, y, 30, 28, 1);
            MoveWindow(self.tb_about, 50, y, 30, 28, 1);
            MoveWindow(self.tb_tools, 84, y, 30, 28, 1);
            MoveWindow(self.tb_log, 118, y, 30, 28, 1);
            MoveWindow(self.btn_start, 250, y, 92, 28, 1);
            MoveWindow(self.btn_close, 350, y, 92, 28, 1); y += 36;
            MoveWindow(self.div_foot, 0, y, 470, 2, 1); y += 6;
            MoveWindow(self.lbl_found, 14, y, 260, 18, 1);
            MoveWindow(self.lbl_admin, 310, y, 132, 18, 1);
        }
        // Compute exact outer window height from desired client height (y + 26)
        let desired_client_h = y + 26;
        unsafe {
            let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut cr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(self.hwnd, &mut wr);
            GetClientRect(self.hwnd, &mut cr);
            let frame_h = (wr.bottom - wr.top) - (cr.bottom - cr.top);
            let frame_w = (wr.right - wr.left) - (cr.right - cr.left);
            MoveWindow(self.hwnd, wr.left, wr.top, 458 + frame_w, desired_client_h + frame_h, 1);
            InvalidateRect(self.hwnd, null(), 1);
        }
    }

    fn load_image(&mut self, path: &str) {
        if !Path::new(path).is_file() { return; }
        let fname = Path::new(path).file_name().unwrap_or_default().to_string_lossy().to_string();
        combo_clear(self.cmb_boot);
        combo_add(self.cmb_boot, &fname);
        combo_add(self.cmb_boot, "Disk or ISO image (Please select)");
        combo_add(self.cmb_boot, "Non bootable");
        combo_add(self.cmb_boot, "FreeDOS");
        combo_set_idx(self.cmb_boot, 0);
        set_text(self.lbl_status, &format!("Inspecting {}...", fname));
        enable(self.btn_hash, true);

        let hw = self.hwnd as usize;
        let p = path.to_string();
        thread::spawn(move || {
            let res = inspect_image_file(&p, true);
            let b = Box::into_raw(Box::new(res));
            unsafe { PostMessageW(hw as HWND, WM_ISO_INFO, 0, b as isize); }
        });
    }

    fn sync_mbr_bios_controls(&self) {
        let is_mbr = combo_get_idx(self.cmb_scheme) == 1;
        enable(self.cb_old_bios, is_mbr);
        enable(self.cb_bios_id, is_mbr);
        enable(self.cmb_bios_id, is_mbr && is_checked(self.cb_bios_id));
    }

    fn update_compat_badge(&mut self) {
        let scheme = if combo_get_idx(self.cmb_scheme) == 1 { "MBR" } else { "GPT" };
        let target = match combo_get_idx(self.cmb_target) { 1 => "BIOS", 2 => "BIOS_UEFI", _ => "UEFI" };
        let fs_type = match combo_get_idx(self.cmb_fs) { 1 => "FAT32", 2 => "exFAT", 3 => "UDF", 4 => "ReFS", _ => "NTFS" };
        let usb_sz = self.selected_device().map(|d| d.size).unwrap_or(0);
        let m = evaluate_compat_matrix(self.cur_iso.as_ref(), scheme, target, fs_type, usb_sz);
        self.compat_level = m.level;
        set_text(self.lbl_compat, &m.summary);
        unsafe { InvalidateRect(self.lbl_compat, null(), 1); }
    }

    fn apply_universal_preset(&mut self) {
        let usb_sz = self.selected_device().map(|d| d.size).unwrap_or(0);
        let has_big_esd = self.cur_iso.as_ref().map(|i| i.has_large_wim_or_esd).unwrap_or(false);
        if has_big_esd || usb_sz > 32 * 1024 * 1024 * 1024 {
            // Direct NTFS extract avoids slow DISM ESD->WIM conversion (which balloons 4.47 GB ESD to 6.63 GB WIM!)
            combo_set_idx(self.cmb_fs, 0); // NTFS
            app_log::log("Applied Universal preset: MBR + BIOS or UEFI + NTFS (direct extract, no slow ESD->WIM conversion).");
        } else {
            combo_set_idx(self.cmb_fs, 1); // FAT32 (native for <=4 GB images)
            app_log::log("Applied Universal preset: MBR + BIOS or UEFI + FAT32 (Secure Boot native).");
        }
        combo_set_idx(self.cmb_scheme, 1); // MBR
        combo_set_idx(self.cmb_target, 2); // BIOS or UEFI
        set_checked(self.cb_bios_id, false);
        self.sync_mbr_bios_controls();
        self.update_compat_badge();
    }

    fn apply_image_info(&mut self, info: ImageInfo) {
        app_log::log(format!(
            "Loaded '{}': OS={} | {} | Bootable={} (BIOS={}, UEFI={}) | LargeWIM/ESD={} | Icon={}",
            info.name, info.os_name, format_bytes(info.size), info.is_bootable,
            info.boot_bios, info.boot_uefi, info.has_large_wim_or_esd, info.embedded_icon.source_label
        ));
        self.os_id = info.os_id.clone();
        if info.embedded_icon.found {
            self.custom_ico = info.embedded_icon.ico_path.clone();
        } else {
            self.custom_ico.clear();
        }
        self.update_icon_preview();

        set_text(self.ed_label, &info.recommended_label);
        combo_set_idx(self.cmb_scheme, if info.recommended_scheme == "MBR" { 1 } else { 0 });
        self.sync_mbr_bios_controls();
        combo_set_idx(self.cmb_target, match info.recommended_target.as_str() {
            "BIOS" => 1,
            "BIOS_UEFI" => 2,
            _ => 0,
        });
        combo_set_idx(self.cmb_fs, match info.recommended_fs.as_str() {
            "FAT32" => 1,
            "exFAT" => 2,
            "UDF" => 3,
            "ReFS" => 4,
            _ => 0,
        });
        enable(self.cmb_img_opt, info.supports_wue);
        enable(self.sld_persist, info.supports_persistence);
        if !info.supports_persistence {
            self.persist_mb = 0;
            unsafe { SendMessageW(self.sld_persist, TBM_SETPOS, 1, 0); }
            set_text(self.lbl_persist, "Persistent partition size: 0 MB");
        }
        let icon_note = if info.embedded_icon.found {
            format!(" • Icon: {}", info.embedded_icon.source_label)
        } else {
            String::new()
        };
        set_text(self.lbl_status, &format!("READY — {} ({}){}", info.os_name, format_bytes(info.size), icon_note));
        self.cur_iso = Some(info);
        self.update_compat_badge();
    }

    fn start_job(&mut self) {
        if self.busy {
            self.cancel.store(true, Ordering::Relaxed);
            set_text(self.lbl_status, "Cancelling...");
            return;
        }
        let Some(dev) = self.selected_device().cloned() else {
            msg_box(self.hwnd, "BootForge", "No removable USB device selected.", MB_ICONWARNING);
            return;
        };
        let boot_sel = combo_get_idx(self.cmb_boot);
        let (boot_mode, img_path) = if let Some(ref iso) = self.cur_iso {
            if boot_sel == 0 {
                (iso.recommended_write_mode.clone(), iso.path.clone())
            } else if boot_sel == 2 {
                ("NON_BOOTABLE".into(), String::new())
            } else if boot_sel == 3 {
                ("FREEDOS".into(), String::new())
            } else {
                msg_box(self.hwnd, "BootForge", "Select an ISO or IMG file first.", MB_ICONWARNING);
                return;
            }
        } else {
            match boot_sel {
                1 => ("NON_BOOTABLE".into(), String::new()),
                2 => ("FREEDOS".into(), String::new()),
                _ => {
                    msg_box(self.hwnd, "BootForge", "Select a bootable ISO/IMG file first (click SELECT or drag & drop).", MB_ICONWARNING);
                    return;
                }
            }
        };

        // Exact Rufus Windows User Experience modal on START for Windows ISOs!
        if boot_mode == "ISO" && self.cur_iso.as_ref().map(|i| i.supports_wue).unwrap_or(false) {
            let has_ex = self.cur_iso.as_ref().map(|i| i.has_existing_autounattend).unwrap_or(false);
            if !show_wue_dialog(self.hwnd, &mut self.wue, has_ex) {
                return; // User cancelled WUE modal
            }
        }

        let warn_msg = format!(
            "WARNING: ALL DATA ON DEVICE '{}' ({}) WILL BE DESTROYED!\n\nSize: {}\nAction: {} ({})\n\nAre you sure you want to continue?",
            dev.model,
            dev.drive_letters.join(", "),
            format_bytes(dev.size),
            boot_mode,
            get_text(self.ed_label)
        );
        if msg_box(self.hwnd, "BootForge — Confirm Format & Write", &warn_msg, MB_YESNO | MB_ICONWARNING) != IDYES {
            return;
        }

        let fs_type = match combo_get_idx(self.cmb_fs) {
            1 => "FAT32", 2 => "exFAT", 3 => "UDF", 4 => "ReFS", _ => "NTFS",
        }.to_string();
        let cluster_size = match combo_get_idx(self.cmb_cluster) {
            1 => 4096, 2 => 8192, 3 => 16384, 4 => 32768, 5 => 65536, _ => 0,
        };
        let cfg = UsbJobConfig {
            device: dev,
            boot_mode,
            image_path: img_path,
            image_option: if combo_get_idx(self.cmb_img_opt) == 1 { "WTG".into() } else { "STD".into() },
            scheme: if combo_get_idx(self.cmb_scheme) == 1 { "MBR".into() } else { "GPT".into() },
            target: match combo_get_idx(self.cmb_target) { 1 => "BIOS", 2 => "BIOS_UEFI", _ => "UEFI" }.into(),
            fs_type,
            label: get_text(self.ed_label),
            cluster_size,
            quick_format: is_checked(self.cb_quick),
            clean_all_partitions: is_checked(self.cb_clean_parts),
            dual_uefi_ntfs: false,
            persistence_mb: self.persist_mb,
            bad_blocks: is_checked(self.cb_badblk),
            bad_block_passes: (combo_get_idx(self.cmb_passes).max(0) + 1) as u32,
            verify_dd: true,
            add_old_bios_fix: is_checked(self.cb_old_bios),
            use_mbr_bios_id: is_checked(self.cb_bios_id),
            mbr_bios_id: 0x80u8.saturating_add(combo_get_idx(self.cmb_bios_id).clamp(0, 15) as u8),
            enable_icon: is_checked(self.cb_icon),
            os_id: self.os_id.clone(),
            custom_icon_path: self.custom_ico.clone(),
            register_drive_icons: self.reg_icons,
            wue: self.wue.clone(),
        };

        self.busy = true;
        self.cancel.store(false, Ordering::Relaxed);
        set_text(self.btn_start, "CANCEL");
        enable(self.btn_select, false);
        enable(self.cmb_dev, false);
        enable(self.btn_restore_usb, false);
        unsafe { SendMessageW(self.prog, PBM_SETPOS, 2, 0); }

        let hw = self.hwnd as usize;
        let cancel = self.cancel.clone();
        thread::spawn(move || {
            let res = create_bootable_usb(
                &cfg, cancel,
                |pct, status| {
                    let b = Box::into_raw(Box::new(status));
                    unsafe { PostMessageW(hw as HWND, WM_JOB_PROG, pct as usize, b as isize); }
                },
                |ln| app_log::log(ln),
            );
            let b = Box::into_raw(Box::new(res));
            unsafe { PostMessageW(hw as HWND, WM_JOB_DONE, 0, b as isize); }
        });
    }

    fn restore_normal_usb(&mut self) {
        if self.busy { return; }
        let Some(dev) = self.selected_device().cloned() else {
            msg_box(self.hwnd, "BootForge", "No removable USB device selected.", MB_ICONWARNING);
            return;
        };
        let is_large = dev.size > 32 * 1024 * 1024 * 1024;
        let def_scheme = if combo_get_idx(self.cmb_scheme) == 1 { "MBR" } else if is_large { "GPT" } else { "MBR" };
        let def_fs = match combo_get_idx(self.cmb_fs) {
            1 if !is_large => "FAT32",
            2 => "exFAT",
            3 => "UDF",
            4 => "ReFS",
            0 => "NTFS",
            _ => if is_large { "exFAT" } else { "FAT32" },
        };
        let desc = format!("{} ({}) [{}]", dev.model, dev.drive_letters.join(", "), format_bytes(dev.size));
        let Some((scheme, fs_type, lbl)) = show_restore_usb_dialog(self.hwnd, &desc, def_scheme, def_fs, "USB DRIVE") else {
            return;
        };
        if fs_type.eq_ignore_ascii_case("FAT32") && is_large {
            msg_box(self.hwnd, "Restore Normal USB", "Windows cannot format FAT32 partitions larger than 32 GB.\nPlease choose exFAT or NTFS.", MB_ICONWARNING);
            return;
        }
        let warn = format!(
            "ALL DATA ON '{}' ({}) WILL BE ERASED!\n\nNew Partition: {} / {} • Label: {}\n\nProceed?",
            dev.model,
            dev.drive_letters.join(", "),
            scheme, fs_type, lbl
        );
        if msg_box(self.hwnd, "Confirm Wipe & Format", &warn, MB_YESNO | MB_ICONWARNING) != IDYES {
            return;
        }
        self.busy = true;
        self.cancel.store(false, Ordering::Relaxed);
        set_text(self.btn_start, "CANCEL");
        enable(self.btn_select, false);
        enable(self.cmb_dev, false);
        enable(self.btn_restore_usb, false);
        unsafe { SendMessageW(self.prog, PBM_SETPOS, 5, 0); }
        let hw = self.hwnd as usize;
        let cancel = self.cancel.clone();
        thread::spawn(move || {
            let res = restore_normal_single_partition_usb(
                dev.index, &dev.drive_letters, &lbl, Some(&scheme), Some(&fs_type), &cancel,
                |pct, status| {
                    let b = Box::into_raw(Box::new(status));
                    unsafe { PostMessageW(hw as HWND, WM_JOB_PROG, pct as usize, b as isize); }
                },
                |ln| app_log::log(ln),
            );
            let b = Box::into_raw(Box::new(res));
            unsafe { PostMessageW(hw as HWND, WM_JOB_DONE, 0, b as isize); }
        });
    }

    fn show_tools_menu(&mut self, anchor_hwnd: HWND) {
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, 901, to_wide("Official OS Icon Studio (Change Icon Later)...").as_ptr());
            AppendMenuW(menu, MF_STRING, 902, to_wide("CD / DVD / Blu-ray Burner (IMAPI2)...").as_ptr());
            AppendMenuW(menu, MF_STRING, 903, to_wide("Folder / USB -> Bootable ISO Builder...").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, 905, to_wide("Windows User Experience Settings...").as_ptr());
            AppendMenuW(menu, MF_STRING, 906, to_wide("Checksums (MD5 / SHA-1 / SHA-256 / SHA-512)...").as_ptr());
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(anchor_hwnd, &mut rc);
            let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, rc.left, rc.bottom, 0, self.hwnd, null());
            DestroyMenu(menu);
            let iso_p = self.cur_iso.as_ref().map(|i| i.path.clone()).unwrap_or_default();
            let usb_r = self.selected_device().map(|d| d.primary_letter()).unwrap_or_default();
            let usb_root = if !usb_r.is_empty() { format!("{}\\", usb_r) } else { String::new() };
            match cmd {
                901 => {
                    let mut lbl = get_text(self.ed_label);
                    if show_icon_studio_dialog(self.hwnd, &mut self.os_id, &mut self.custom_ico, &mut lbl, &iso_p, &usb_root, &mut self.reg_icons) {
                        set_text(self.ed_label, &lbl);
                        self.update_icon_preview();
                    }
                }
                902 => show_burner_dialog(self.hwnd, &iso_p),
                903 => show_iso_builder_dialog(self.hwnd, &usb_root, &self.os_id, &self.custom_ico),
                905 => {
                    let has_ex = self.cur_iso.as_ref().map(|i| i.has_existing_autounattend).unwrap_or(false);
                    show_wue_dialog(self.hwnd, &mut self.wue, has_ex);
                }
                906 => show_checksum_dialog(self.hwnd, &iso_p),
                _ => {}
            }
        }
    }
}

extern "system" fn main_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            unsafe {
                let hdc = wp as HDC;
                let ctrl = lp as HWND;
                SetBkMode(hdc, TRANSPARENT);
                let color = if !ptr.is_null() && (ctrl == (*ptr).tog_adv_drv || ctrl == (*ptr).tog_adv_fmt) {
                    rgb(35, 95, 175)
                } else if !ptr.is_null() && ctrl == (*ptr).lbl_admin {
                    rgb(95, 99, 108)
                } else if !ptr.is_null() && ctrl == (*ptr).lbl_compat {
                    match (*ptr).compat_level {
                        0 => rgb(18, 128, 70),
                        2 => rgb(190, 40, 40),
                        _ => rgb(175, 105, 12),
                    }
                } else {
                    rgb(24, 24, 28)
                };
                SetTextColor(hdc, color);
                SetBkColor(hdc, rgb(255, 255, 255));
                if !ptr.is_null() { return (*ptr).bg_white as LRESULT; }
            }
        }
        WM_DROPFILES if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            for p in dropped_files(wp as HDROP) {
                let path = Path::new(&p);
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if path.is_dir() {
                    show_iso_builder_dialog(hwnd, &p, &st.os_id, &st.custom_ico);
                } else if matches!(ext.as_str(), "iso" | "img" | "dd" | "raw" | "dmg" | "gz" | "zip" | "xz" | "bz2") {
                    st.load_image(&p);
                } else if matches!(ext.as_str(), "ico" | "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "icns") {
                    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
                    let out = portable_data_dir().join(format!("dropped_logo_{}.ico", ts));
                    if convert_any_to_ico(path, &out) {
                        st.custom_ico = out.to_string_lossy().to_string();
                        st.update_icon_preview();
                        set_text(st.lbl_status, &format!("Custom OS logo loaded: {}", path.file_name().unwrap_or_default().to_string_lossy()));
                    } else {
                        msg_box(hwnd, "Icon Studio", "Could not convert dropped logo to Windows .ico format.", MB_ICONERROR);
                    }
                }
            }
            return 0;
        }
        WM_DEVICECHANGE if !ptr.is_null() => {
            // Only rescan on actual USB arrival (0x8000) or removal (0x8004) — avoid noisy DBT_DEVNODES_CHANGED loops
            if wp == 0x8000 || wp == 0x8004 {
                let st = unsafe { &mut *ptr };
                if !st.busy { st.refresh_devices(); }
            }
            return 0;
        }
        WM_HSCROLL if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            if lp as HWND == st.sld_persist {
                let mb = unsafe { SendMessageW(st.sld_persist, TBM_GETPOS, 0, 0) } as u32 * 256;
                st.persist_mb = mb;
                set_text(st.lbl_persist, &format!("Persistent partition size: {} MB{}", mb, if mb == 0 { " (Disabled)" } else { "" }));
            }
            return 0;
        }
        WM_ISO_INFO if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let b = unsafe { Box::from_raw(lp as *mut Result<ImageInfo, String>) };
            match *b {
                Ok(info) => st.apply_image_info(info),
                Err(e) => {
                    set_text(st.lbl_status, &format!("Inspect error: {}", e));
                    msg_box(hwnd, "Image Inspection", &e, MB_ICONERROR);
                }
            }
            return 0;
        }
        WM_JOB_PROG if !ptr.is_null() => {
            let st = unsafe { &*ptr };
            let m = unsafe { Box::from_raw(lp as *mut String) };
            unsafe { SendMessageW(st.prog, PBM_SETPOS, wp.min(100), 0); }
            set_text(st.lbl_status, &m);
            return 0;
        }
        WM_JOB_DONE if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let res = unsafe { Box::from_raw(lp as *mut Result<String, String>) };
            st.busy = false;
            set_text(st.btn_start, "START");
            enable(st.btn_select, true);
            enable(st.cmb_dev, true);
            enable(st.btn_restore_usb, true);
            st.refresh_devices();
            match *res {
                Ok(msg) => {
                    unsafe { SendMessageW(st.prog, PBM_SETPOS, 100, 0); }
                    set_text(st.lbl_status, "READY");
                    app_log::log(msg.replace('\n', " | "));
                    msg_box(hwnd, "BootForge — Complete", &msg, MB_ICONINFORMATION);
                }
                Err(e) => {
                    set_text(st.lbl_status, "READY — Job stopped");
                    app_log::log(format!("ERROR: {}", e));
                    msg_box(hwnd, "BootForge — Error", &e, MB_ICONERROR);
                }
            }
            return 0;
        }
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let id = (wp & 0xFFFF) as i32;
            let code = ((wp >> 16) & 0xFFFF) as u16;
            match id {
                ID_BTN_SELECT if code == BN_CLICKED => {
                    if let Some(p) = pick_open_file(
                        hwnd,
                        "Select Bootable ISO / IMG Image",
                        &[("Disk & ISO Images", "*.iso;*.img;*.dd;*.raw;*.dmg;*.gz;*.zip;*.xz;*.bz2"), ("All Files", "*.*")],
                    ) {
                        st.load_image(&p);
                    }
                }
                ID_BTN_SELECT_DD if code == BN_CLICKED => st.show_tools_menu(st.btn_select_dd),
                ID_BTN_HASH if code == BN_CLICKED => {
                    let iso = st.cur_iso.as_ref().map(|i| i.path.clone()).unwrap_or_default();
                    show_checksum_dialog(hwnd, &iso);
                }
                ID_BTN_SAVE_IMG if code == BN_CLICKED => {
                    let Some(dev) = st.selected_device().cloned() else { return 0; };
                    if let Some(out) = pick_save_file(hwnd, "Save USB Drive as Raw Image", "usb_backup.img", &[("Raw Disk Image", "*.img"), ("DD Image", "*.dd")]) {
                        let hw = hwnd as usize;
                        let cancel = st.cancel.clone();
                        cancel.store(false, Ordering::Relaxed);
                        st.busy = true;
                        set_text(st.btn_start, "CANCEL");
                        thread::spawn(move || {
                            let r = dd_read(dev.index, &out, cancel, |p, s| {
                                let b = Box::into_raw(Box::new(s));
                                unsafe { PostMessageW(hw as HWND, WM_JOB_PROG, p as usize, b as isize); }
                            }).map(|sz| format!("Saved raw USB image ({}) to {}", format_bytes(sz), out));
                            let b = Box::into_raw(Box::new(r));
                            unsafe { PostMessageW(hw as HWND, WM_JOB_DONE, 0, b as isize); }
                        });
                    }
                }
                ID_TOG_ADV_DRV if code == BN_CLICKED => { st.adv_drv_open = !st.adv_drv_open; st.relayout(); }
                ID_TOG_ADV_FMT if code == BN_CLICKED => { st.adv_fmt_open = !st.adv_fmt_open; st.relayout(); }
                ID_CB_USB_HDD if code == BN_CLICKED => { st.refresh_devices(); st.update_compat_badge(); }
                ID_CMB_DEVICE if code == CBN_SELCHANGE => st.update_compat_badge(),
                ID_CMB_SCHEME if code == CBN_SELCHANGE => { st.sync_mbr_bios_controls(); st.update_compat_badge(); }
                ID_CMB_TARGET if code == CBN_SELCHANGE => st.update_compat_badge(),
                ID_CMB_FS if code == CBN_SELCHANGE => st.update_compat_badge(),
                ID_BTN_UNIVERSAL if code == BN_CLICKED => st.apply_universal_preset(),
                ID_CB_BIOS_ID if code == BN_CLICKED => st.sync_mbr_bios_controls(),
                ID_CB_BADBLK if code == BN_CLICKED => enable(st.cmb_passes, is_checked(st.cb_badblk)),
                ID_BTN_RESTORE_USB if code == BN_CLICKED => st.restore_normal_usb(),
                ID_BTN_ICON_EDIT if code == BN_CLICKED => {
                    let iso_p = st.cur_iso.as_ref().map(|i| i.path.clone()).unwrap_or_default();
                    let usb_r = st.selected_device().map(|d| d.primary_letter()).unwrap_or_default();
                    let usb_root = if !usb_r.is_empty() { format!("{}\\", usb_r) } else { String::new() };
                    let mut lbl = get_text(st.ed_label);
                    if show_icon_studio_dialog(hwnd, &mut st.os_id, &mut st.custom_ico, &mut lbl, &iso_p, &usb_root, &mut st.reg_icons) {
                        set_text(st.ed_label, &lbl);
                        st.update_icon_preview();
                    }
                }
                ID_TB_DL if code == BN_CLICKED => show_downloads_dialog(hwnd),
                ID_TB_ABOUT if code == BN_CLICKED => {
                    let info = format!(
                        "BootForge 1.0 (Native Rust + C++ IMAPI2 + Win32 x64)\n\n\
                         Data dir: {}\n\n\
                         Features:\n\
                         • Universal Mode (MBR + BIOS/UEFI + FAT32 + Secure Boot)\n\
                         • Clean multi-partition & Restore to Normal Single-Partition USB\n\
                         • Multi-index WIM/ESD -> .swm auto-split & Win7 EFI fix\n\
                         • Windows User Experience (autounattend.xml)\n\
                         • Official OS Icons (extracted from ISO + 27 embedded)\n\
                         • CD / DVD / Blu-ray Burner (C++ IMAPI2)\n\
                         • Folder / USB -> Bootable ISO Builder (C++ IMAPI2FS)\n\
                         • Post-flash Boot Integrity & Signature Verifier\n\
                         • Hardware CNG Parallel Checksums (MD5/SHA-1/256/512)\n\
                         • Shortcuts: Ctrl+Alt+F (USB HDDs), Ctrl+L (Log), Alt+H (Hash)",
                        portable_data_dir().display()
                    );
                    if !is_admin() {
                        if msg_box(hwnd, "About BootForge", &(info + "\n\nRelaunch with elevated privileges now?"), MB_YESNO | MB_ICONINFORMATION) == IDYES {
                            let arg = st.cur_iso.as_ref().map(|i| i.path.as_str());
                            if relaunch_as_admin(arg) { unsafe { DestroyWindow(hwnd); } }
                        }
                    } else {
                        msg_box(hwnd, "About BootForge", &info, MB_ICONINFORMATION);
                    }
                }
                ID_TB_TOOLS if code == BN_CLICKED => st.show_tools_menu(st.tb_tools),
                ID_TB_LOG if code == BN_CLICKED => show_log_dialog(hwnd),
                ID_BTN_START if code == BN_CLICKED => st.start_job(),
                ID_BTN_CLOSE if code == BN_CLICKED => {
                    if st.busy { st.cancel.store(true, Ordering::Relaxed); }
                    unsafe { DestroyWindow(hwnd); }
                }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE => {
            if !ptr.is_null() { unsafe { (*ptr).cancel.store(true, Ordering::Relaxed); } }
            unsafe { DestroyWindow(hwnd); }
            return 0;
        }
        WM_DESTROY => { unsafe { PostQuitMessage(0); } return 0; }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn run_app(initial_iso: Option<String>) {
    init_common_controls();
    let hi = unsafe { GetModuleHandleW(null()) };
    let bg = unsafe { CreateSolidBrush(rgb(255, 255, 255)) };
    register_class("BootForgeMainWnd", main_proc, hi, bg);

    let (x, y) = center_rect(468, 690);
    let wc = to_wide("BootForgeMainWnd");
    let wt = to_wide("BootForge 1.0");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_ACCEPTFILES,
            wc.as_ptr(), wt.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            x, y, 468, 690, null_mut(), null_mut(), hi, null_mut(),
        )
    };
    unsafe { DragAcceptFiles(hwnd, 1); }

    let f_norm = make_font("Segoe UI", 12, false);
    let f_bold = make_font("Segoe UI", 14, true);
    let f_small = make_font("Segoe UI", 11, false);
    let f_link = make_font("Segoe UI", 12, false);
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "Admin".into());

    let mut st = Box::new(AppState {
        hwnd, hi, f_norm, f_bold, f_small, f_link, bg_white: bg,
        devices: Vec::new(), cur_iso: None, os_id: "windows11".into(), custom_ico: String::new(),
        reg_icons: true, wue: WueOptions::default_rufus(user),
        adv_drv_open: true, adv_fmt_open: true, busy: false,
        cancel: Arc::new(AtomicBool::new(false)), persist_mb: 0,
        cmb_dev: null_mut(), btn_save: null_mut(),
        cmb_boot: null_mut(), btn_hash: null_mut(), btn_select: null_mut(), btn_select_dd: null_mut(),
        lbl_img_opt: null_mut(), cmb_img_opt: null_mut(),
        lbl_persist: null_mut(), sld_persist: null_mut(),
        lbl_scheme: null_mut(), cmb_scheme: null_mut(),
        lbl_target: null_mut(), cmb_target: null_mut(), btn_universal: null_mut(), lbl_compat: null_mut(), compat_level: 1,
        tog_adv_drv: null_mut(), cb_usb_hdd: null_mut(), cb_old_bios: null_mut(), cb_bios_id: null_mut(), cmb_bios_id: null_mut(),
        lbl_fmt_hdr: null_mut(), div_fmt: null_mut(),
        lbl_vol: null_mut(), ed_label: null_mut(), lbl_fs: null_mut(), cmb_fs: null_mut(),
        lbl_clu: null_mut(), cmb_cluster: null_mut(), tog_adv_fmt: null_mut(),
        cb_quick: null_mut(), cb_clean_parts: null_mut(), cb_icon: null_mut(), pic_icon: null_mut(), btn_icon_edit: null_mut(),
        cb_badblk: null_mut(), cmb_passes: null_mut(), btn_restore_usb: null_mut(),
        lbl_stat_hdr: null_mut(), div_stat: null_mut(),
        prog: null_mut(), lbl_status: null_mut(),
        tb_dl: null_mut(), tb_about: null_mut(), tb_tools: null_mut(), tb_log: null_mut(),
        btn_start: null_mut(), btn_close: null_mut(),
        div_foot: null_mut(), lbl_found: null_mut(), lbl_admin: null_mut(),
    });

    // Drive Properties Header
    create_ctrl(hwnd, hi, "STATIC", "Drive Properties", SS_LEFT, 0, 16, 10, 130, 20, 0, f_bold);
    create_ctrl(hwnd, hi, "STATIC", "", SS_ETCHEDHORZ, 0, 134, 20, 308, 2, 0, f_norm);

    create_ctrl(hwnd, hi, "STATIC", "Device", SS_LEFT, 0, 16, 34, 100, 18, 0, f_norm);
    st.cmb_dev = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 16, 53, 390, 200, ID_CMB_DEVICE, f_norm);
    st.btn_save = create_ctrl(hwnd, hi, "BUTTON", "💾", BS_PUSHBUTTON | WS_TABSTOP, 0, 412, 52, 30, 25, ID_BTN_SAVE_IMG, f_norm);

    create_ctrl(hwnd, hi, "STATIC", "Boot selection", SS_LEFT, 0, 16, 84, 120, 18, 0, f_norm);
    st.cmb_boot = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 16, 103, 286, 160, ID_CMB_BOOT, f_norm);
    combo_add(st.cmb_boot, "Disk or ISO image (Please select)");
    combo_add(st.cmb_boot, "Non bootable");
    combo_add(st.cmb_boot, "FreeDOS");
    combo_set_idx(st.cmb_boot, 0);
    st.btn_hash = create_ctrl(hwnd, hi, "BUTTON", "✓", BS_PUSHBUTTON | WS_TABSTOP, 0, 308, 102, 28, 25, ID_BTN_HASH, f_norm);
    enable(st.btn_hash, false);
    st.btn_select = create_ctrl(hwnd, hi, "BUTTON", "SELECT", BS_PUSHBUTTON | WS_TABSTOP, 0, 342, 102, 76, 25, ID_BTN_SELECT, f_norm);
    st.btn_select_dd = create_ctrl(hwnd, hi, "BUTTON", "▾", BS_PUSHBUTTON | WS_TABSTOP, 0, 418, 102, 24, 25, ID_BTN_SELECT_DD, f_norm);

    st.lbl_img_opt = create_ctrl(hwnd, hi, "STATIC", "Image option", SS_LEFT, 0, 16, 134, 120, 18, 0, f_norm);
    st.cmb_img_opt = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 16, 153, 426, 120, ID_CMB_IMG_OPT, f_norm);
    combo_add(st.cmb_img_opt, "Standard Windows installation");
    combo_add(st.cmb_img_opt, "Windows To Go");
    combo_set_idx(st.cmb_img_opt, 0);
    enable(st.cmb_img_opt, false);

    st.lbl_persist = create_ctrl(hwnd, hi, "STATIC", "Persistent partition size: 0 MB", SS_LEFT, 0, 16, 183, 220, 18, 0, f_small);
    st.sld_persist = create_ctrl(hwnd, hi, "msctls_trackbar32", "", TBS_HORZ | TBS_AUTOTICKS, 0, 232, 180, 210, 22, ID_SLD_PERSIST, f_norm);
    unsafe {
        SendMessageW(st.sld_persist, TBM_SETRANGE, 1, ((32i32 << 16) | 0i32) as isize); // 0..8192 MB in 256 MB steps
        SendMessageW(st.sld_persist, TBM_SETTICFREQ, 4, 0);
    }
    enable(st.sld_persist, false);

    st.lbl_scheme = create_ctrl(hwnd, hi, "STATIC", "Partition scheme", SS_LEFT, 0, 16, 208, 130, 18, 0, f_norm);
    st.lbl_target = create_ctrl(hwnd, hi, "STATIC", "Target system", SS_LEFT, 0, 158, 208, 140, 18, 0, f_norm);
    st.cmb_scheme = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 16, 227, 134, 120, ID_CMB_SCHEME, f_norm);
    combo_add(st.cmb_scheme, "GPT");
    combo_add(st.cmb_scheme, "MBR");
    combo_set_idx(st.cmb_scheme, 0);
    st.cmb_target = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 158, 227, 190, 120, ID_CMB_TARGET, f_norm);
    combo_add(st.cmb_target, "UEFI (non CSM)");
    combo_add(st.cmb_target, "BIOS (or UEFI-CSM)");
    combo_add(st.cmb_target, "BIOS or UEFI");
    combo_set_idx(st.cmb_target, 0);
    st.btn_universal = create_ctrl(hwnd, hi, "BUTTON", "Universal", BS_PUSHBUTTON | WS_TABSTOP, 0, 356, 226, 86, 24, ID_BTN_UNIVERSAL, f_norm);
    st.lbl_compat = create_ctrl(hwnd, hi, "STATIC", "BIOS: –  UEFI: –  Secure Boot: –", SS_LEFT | SS_ENDELLIPSIS, 0, 16, 255, 426, 18, 0, f_small);

    st.tog_adv_drv = create_ctrl(hwnd, hi, "STATIC", "^  Hide advanced drive properties", SS_LEFT | SS_NOTIFY, 0, 16, 277, 280, 18, ID_TOG_ADV_DRV, f_link);
    st.cb_usb_hdd = create_ctrl(hwnd, hi, "BUTTON", "List USB Hard Drives", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 276, 300, 22, ID_CB_USB_HDD, f_norm);
    st.cb_old_bios = create_ctrl(hwnd, hi, "BUTTON", "Add fixes for old BIOSes (extra partition, align, etc.)", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 300, 410, 22, ID_CB_OLD_BIOS, f_norm);
    st.cb_bios_id = create_ctrl(hwnd, hi, "BUTTON", "Use BootForge MBR with BIOS ID", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 324, 226, 22, ID_CB_BIOS_ID, f_norm);
    st.cmb_bios_id = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 0, 248, 323, 194, 220, ID_CMB_BIOS_ID, f_norm);
    combo_add(st.cmb_bios_id, "0x80 (Default)");
    for id_hex in 0x81u8..=0x8F {
        combo_add(st.cmb_bios_id, &format!("0x{:02X} (Drive {})", id_hex, id_hex - 0x80));
    }
    combo_set_idx(st.cmb_bios_id, 0);

    // Format Options section
    st.lbl_fmt_hdr = create_ctrl(hwnd, hi, "STATIC", "Format Options", SS_LEFT, 0, 16, 352, 120, 20, 0, f_bold);
    st.div_fmt = create_ctrl(hwnd, hi, "STATIC", "", SS_ETCHEDHORZ, 0, 124, 362, 318, 2, 0, f_norm);
    st.lbl_vol = create_ctrl(hwnd, hi, "STATIC", "Volume label", SS_LEFT, 0, 16, 376, 120, 18, 0, f_norm);
    st.ed_label = create_ctrl(hwnd, hi, "EDIT", "BOOTFORGE", ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 16, 395, 426, 24, ID_ED_LABEL, f_norm);
    st.lbl_fs = create_ctrl(hwnd, hi, "STATIC", "File system", SS_LEFT, 0, 16, 425, 140, 18, 0, f_norm);
    st.lbl_clu = create_ctrl(hwnd, hi, "STATIC", "Cluster size", SS_LEFT, 0, 214, 425, 140, 18, 0, f_norm);
    st.cmb_fs = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 16, 444, 186, 180, ID_CMB_FS, f_norm);
    for fs_n in ["NTFS", "FAT32", "exFAT", "UDF", "ReFS"] { combo_add(st.cmb_fs, fs_n); }
    combo_set_idx(st.cmb_fs, 0);
    st.cmb_cluster = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 214, 444, 228, 180, ID_CMB_CLUSTER, f_norm);
    for cl in ["4096 bytes (Default)", "4096 bytes", "8192 bytes", "16 KB", "32 KB", "64 KB"] { combo_add(st.cmb_cluster, cl); }
    combo_set_idx(st.cmb_cluster, 0);

    st.tog_adv_fmt = create_ctrl(hwnd, hi, "STATIC", "^  Hide advanced format options", SS_LEFT | SS_NOTIFY, 0, 16, 474, 280, 19, ID_TOG_ADV_FMT, f_link);
    st.cb_quick = create_ctrl(hwnd, hi, "BUTTON", "Quick format", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 496, 200, 22, ID_CB_QUICK, f_norm);
    set_checked(st.cb_quick, true);
    st.cb_clean_parts = create_ctrl(hwnd, hi, "BUTTON", "Clean all partitions && create new single partition (multi-part USB)", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 520, 426, 22, ID_CB_CLEAN_PARTS, f_norm);
    set_checked(st.cb_clean_parts, true);
    st.cb_icon = create_ctrl(hwnd, hi, "BUTTON", "Create extended label and icon files", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 544, 250, 22, ID_CB_ICON, f_norm);
    set_checked(st.cb_icon, true);
    st.pic_icon = create_ctrl(hwnd, hi, "STATIC", "", SS_ICON | SS_CENTERIMAGE, 0, 286, 543, 24, 24, 0, f_norm);
    st.btn_icon_edit = create_ctrl(hwnd, hi, "BUTTON", "Change Icon...", BS_PUSHBUTTON | WS_TABSTOP, 0, 318, 543, 124, 23, ID_BTN_ICON_EDIT, f_norm);
    st.cb_badblk = create_ctrl(hwnd, hi, "BUTTON", "Check device for bad blocks", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 16, 570, 200, 22, ID_CB_BADBLK, f_norm);
    st.cmb_passes = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 226, 569, 216, 120, ID_CMB_PASSES, f_norm);
    for ps in ["1 pass", "2 passes", "3 passes", "4 passes"] { combo_add(st.cmb_passes, ps); }
    combo_set_idx(st.cmb_passes, 0);
    enable(st.cmb_passes, false);
    st.btn_restore_usb = create_ctrl(hwnd, hi, "BUTTON", "Restore to Normal Single-Partition USB (for normal use)", BS_PUSHBUTTON | WS_TABSTOP, 0, 16, 598, 426, 26, ID_BTN_RESTORE_USB, f_norm);

    // Status & Buttons
    st.lbl_stat_hdr = create_ctrl(hwnd, hi, "STATIC", "Status", SS_LEFT, 0, 16, 632, 60, 20, 0, f_bold);
    st.div_stat = create_ctrl(hwnd, hi, "STATIC", "", SS_ETCHEDHORZ, 0, 68, 642, 374, 2, 0, f_norm);
    st.prog = create_ctrl(hwnd, hi, "msctls_progress32", "", 0, 0, 16, 656, 426, 22, 0, f_norm);
    unsafe { SendMessageW(st.prog, PBM_SETRANGE32, 0, 100); }
    st.lbl_status = create_ctrl(hwnd, hi, "STATIC", "READY — Drop an ISO/IMG here or click SELECT", SS_CENTER | SS_ENDELLIPSIS, 0, 16, 683, 426, 20, 0, f_small);

    st.tb_dl = create_ctrl(hwnd, hi, "BUTTON", "🌐", BS_PUSHBUTTON | WS_TABSTOP, 0, 16, 654, 30, 28, ID_TB_DL, f_norm);
    st.tb_about = create_ctrl(hwnd, hi, "BUTTON", "ℹ", BS_PUSHBUTTON | WS_TABSTOP, 0, 50, 654, 30, 28, ID_TB_ABOUT, f_norm);
    st.tb_tools = create_ctrl(hwnd, hi, "BUTTON", "⚙", BS_PUSHBUTTON | WS_TABSTOP, 0, 84, 654, 30, 28, ID_TB_TOOLS, f_norm);
    st.tb_log = create_ctrl(hwnd, hi, "BUTTON", "📋", BS_PUSHBUTTON | WS_TABSTOP, 0, 118, 654, 30, 28, ID_TB_LOG, f_norm);
    st.btn_start = create_ctrl(hwnd, hi, "BUTTON", "START", BS_DEFPUSHBUTTON | WS_TABSTOP, 0, 250, 654, 92, 28, ID_BTN_START, f_norm);
    st.btn_close = create_ctrl(hwnd, hi, "BUTTON", "CLOSE", BS_PUSHBUTTON | WS_TABSTOP, 0, 350, 654, 92, 28, ID_BTN_CLOSE, f_norm);

    st.div_foot = create_ctrl(hwnd, hi, "STATIC", "", SS_ETCHEDHORZ, 0, 0, 690, 468, 2, 0, f_norm);
    st.lbl_found = create_ctrl(hwnd, hi, "STATIC", "0 devices found", SS_LEFT, 0, 10, 694, 240, 18, 0, f_small);
    st.lbl_admin = create_ctrl(hwnd, hi, "STATIC", "v1.0", SS_RIGHT, 0, 310, 694, 132, 18, 0, f_small);

    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, st.as_mut() as *mut _ as isize); }

    app_log::log(format!("BootForge 1.0 started (Rust + C++ IMAPI2 + Win32 x64, admin={}).", is_admin()));
    st.update_icon_preview();
    st.sync_mbr_bios_controls();
    st.update_compat_badge();
    st.refresh_devices();
    st.relayout();

    if let Some(iso) = initial_iso {
        if Path::new(&iso).is_file() { st.load_image(&iso); }
    }

    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // Global Rufus-compatible keyboard shortcuts
            if msg.message == WM_KEYDOWN {
                let ctrl = (GetKeyState(0x11) & (0x8000u16 as i16)) != 0;
                let alt = (GetKeyState(0x12) & (0x8000u16 as i16)) != 0;
                if ctrl && alt && msg.wParam == b'F' as usize {
                    set_checked(st.cb_usb_hdd, !is_checked(st.cb_usb_hdd));
                    st.refresh_devices();
                    continue;
                }
                if ctrl && msg.wParam == b'L' as usize {
                    show_log_dialog(hwnd);
                    continue;
                }
                if alt && msg.wParam == b'H' as usize {
                    let iso = st.cur_iso.as_ref().map(|i| i.path.clone()).unwrap_or_default();
                    show_checksum_dialog(hwnd, &iso);
                    continue;
                }
            }
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        DeleteObject(f_norm);
        DeleteObject(f_bold);
        DeleteObject(f_small);
        DeleteObject(f_link);
        DeleteObject(bg);
    }
}

#[link(name = "user32")]
extern "system" {
    fn GetKeyState(nVirtKey: i32) -> i16;
}
