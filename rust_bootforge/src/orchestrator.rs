// orchestrator.rs — Full end-to-end Bootable USB & Bootable ISO creator orchestration
// Handles ISO Mode, DD Mode, Non-Bootable, FreeDOS, Dual UEFI:NTFS (w/ boot.wim), ESD->WIM split,
// Windows To Go (DISM /Apply-Image + bcdboot), WUE autounattend.xml preservation, Linux ext2 persistence,
// and Official OS Icons (extracted from ISO, embedded 27-OS catalog, or custom image).
#![allow(dead_code)]

use crate::boot_compat::verify_bootable_usb;
use crate::ext2_builder::create_ext2_image;
use crate::hardware::{
    dd_write, decompress_if_needed, fast_copy_tree, format_and_partition,
    run_tool_streaming, scan_bad_blocks, secure_wipe, write_mbr_bios_id,
};
use crate::icons::{apply_icon_to_directory, apply_registry_drive_icon};
use crate::imapi_ffi;
use crate::iso_inspector::inspect_folder;
use crate::models::{StorageDevice, WueOptions};
use crate::udf_reader::IsoArchive;
use crate::win32::{format_bytes, pick_temp_work_dir, portable_data_dir, sanitize_label, set_volume_label};
use crate::wue::generate_autounattend_xml;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct UsbJobConfig {
    pub device: StorageDevice,
    pub boot_mode: String,        // "ISO", "DD", "FREEDOS", "NON_BOOTABLE"
    pub image_path: String,
    pub image_option: String,     // "STD", "WTG"
    pub scheme: String,           // "GPT", "MBR"
    pub target: String,           // "UEFI", "BIOS", "BIOS_UEFI"
    pub fs_type: String,          // "NTFS", "FAT32", "exFAT", "UDF", "ReFS"
    pub label: String,
    pub cluster_size: u32,
    pub quick_format: bool,
    pub clean_all_partitions: bool,
    pub dual_uefi_ntfs: bool,
    pub persistence_mb: u32,
    pub bad_blocks: bool,
    pub bad_block_passes: u32,
    pub verify_dd: bool,
    pub add_old_bios_fix: bool,
    pub use_mbr_bios_id: bool,
    pub mbr_bios_id: u8,
    pub enable_icon: bool,
    pub os_id: String,
    pub custom_icon_path: String,
    pub register_drive_icons: bool,
    pub wue: WueOptions,
}

pub fn create_bootable_usb<F, L>(
    cfg: &UsbJobConfig,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
    mut on_log: L,
) -> Result<String, String>
where
    F: FnMut(f64, String),
    L: FnMut(String),
{
    let idx = cfg.device.index;
    on_log(format!("=== BootForge 1.0 Job Started: Disk {} ({}) ===", idx, cfg.device.model));

    // Optional bad-block check BEFORE flashing
    if cfg.bad_blocks {
        on_log(format!("Running destructive bad-block test ({} pass(es))...", cfg.bad_block_passes));
        let (checked, bad) = scan_bad_blocks(
            idx, &cfg.device.drive_letters, cfg.bad_block_passes, true, cancel.clone(),
            |p, m| on_progress(p * 0.25, m),
        )?;
        on_log(format!("Bad-block check complete: {} scanned, {} bad block(s).", format_bytes(checked), bad));
        if bad > 0 {
            return Err(format!("Detected {} bad block(s) on target USB! Aborting for safety.", bad));
        }
    }

    // Mode 1: Raw DD image write
    if cfg.boot_mode == "DD" {
        let (img_file, cleanup) = decompress_if_needed(&cfg.image_path, |p, m| on_progress(p, m))?;
        on_log(format!("DD writing {} to PhysicalDrive{}...", img_file, idx));
        let sha = dd_write(
            &img_file, idx, &cfg.device.drive_letters, cfg.verify_dd, cancel,
            |p, m| on_progress(p, m),
        );
        if let Some(cp) = cleanup {
            if cp.is_dir() { let _ = fs::remove_dir_all(&cp); } else { let _ = fs::remove_file(&cp); }
        }
        let hash = sha?;
        on_log(format!("DD flash complete! SHA-256: {}", hash));
        return Ok(format!("DD image flashed successfully!\nSHA-256: {}", hash));
    }

    // Optional wipe before clean partitioning for old BIOS compatibility
    if cfg.add_old_bios_fix {
        on_log("Applying old-BIOS compatibility metadata wipe...".into());
        secure_wipe(idx, &cfg.device.drive_letters, false, cancel.clone(), |_, m| on_progress(4.0, m))?;
    }

    // Format & partition target USB (always cleans all partitions when clean_all_partitions is checked or multiple partitions exist!)
    let multi_part = cfg.device.drive_letters.len() > 1;
    if multi_part && !cfg.clean_all_partitions {
        on_log(format!("Detected {} partitions on Disk {} ({}) — cleaning all to create single clean partition.", cfg.device.drive_letters.len(), idx, cfg.device.drive_letters.join(", ")));
    } else if cfg.clean_all_partitions {
        on_log(format!("Clean-all enabled: removing existing partitions on Disk {} and creating new partition...", idx));
    }
    on_progress(5.0, format!("Partitioning Disk {} ({} / {})...", idx, cfg.scheme, cfg.fs_type));
    let (main_root, efi_root, persist_root) = format_and_partition(
        idx, &cfg.device.drive_letters, &cfg.scheme, &cfg.fs_type, &cfg.label,
        cfg.cluster_size, cfg.quick_format, cfg.dual_uefi_ntfs, cfg.persistence_mb,
        &cancel, |ln| on_log(ln),
    )?;
    on_log(format!("Formatted: main={} efi={} persist={}", main_root, efi_root, persist_root));

    let clean_lbl = sanitize_label(&cfg.label, &cfg.fs_type);
    set_volume_label(&main_root, &clean_lbl);

    // Mode 2: Non-bootable formatted drive
    if cfg.boot_mode == "NON_BOOTABLE" {
        if cfg.enable_icon {
            apply_icon_safe(&main_root, &cfg.os_id, &cfg.label, &cfg.custom_icon_path, cfg.register_drive_icons, &mut on_log);
        }
        on_progress(100.0, "READY — Formatted successfully.".into());
        return Ok(format!("Drive {} formatted ({} / {}).", main_root, cfg.scheme, cfg.fs_type));
    }

    // Mode 3: FreeDOS label / icon stub
    if cfg.boot_mode == "FREEDOS" {
        let note = "BootForge FreeDOS Formatted Volume\r\nNote: Supply FreeDOS kernel.sys/command.com or a FreeDOS ISO for legacy DOS boot.\r\n";
        let _ = fs::write(Path::new(&main_root).join("README_FREEDOS.txt"), note.as_bytes());
        if cfg.enable_icon {
            apply_icon_safe(&main_root, "freedos", &cfg.label, &cfg.custom_icon_path, cfg.register_drive_icons, &mut on_log);
        }
        on_progress(100.0, "READY — FreeDOS volume prepared.".into());
        return Ok(format!("FreeDOS volume prepared on {}.", main_root));
    }

    // Mode 4: ISO Image Mode — ZERO virtual DVD drive mounting! Reads UDF 1.02 / ISO 9660 directly in pure Rust!
    if cfg.image_path.trim().is_empty() || !Path::new(&cfg.image_path).is_file() {
        return Err("No valid ISO image selected.".into());
    }
    on_progress(10.0, "Opening ISO directly (no virtual drive mount)...".into());
    let mut arch = IsoArchive::open(&cfg.image_path)?;
    on_log(format!(
        "Opened '{}' directly ({}, {} entries, label='{}') — no virtual DVD drive mounted.",
        cfg.image_path,
        if arch.is_udf { "UDF 1.02" } else { "ISO 9660" },
        arch.entries.len(),
        arch.volume_id
    ));
    run_iso_pipeline(cfg, &mut arch, &main_root, &efi_root, &persist_root, cancel, &mut on_progress, &mut on_log)
}

fn run_iso_pipeline<F, L>(
    cfg: &UsbJobConfig,
    arch: &mut IsoArchive,
    main_root: &str,
    efi_root: &str,
    _persist_root: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &mut F,
    on_log: &mut L,
) -> Result<String, String>
where
    F: FnMut(f64, String),
    L: FnMut(String),
{
    let dst = Path::new(main_root);

    // Windows To Go (extract WIM/ESD to temp on largest fixed drive -> DISM /Apply-Image -> delete temp!)
    if cfg.image_option == "WTG" {
        let wim_entry = arch.find("sources/install.wim").or_else(|| arch.find("sources/install.esd")).cloned()
            .ok_or_else(|| "Windows To Go requires sources\\install.wim or sources\\install.esd.".to_string())?;
        let work = pick_temp_work_dir(wim_entry.size.saturating_add(512 * 1024 * 1024));
        let tmp_img = work.join(if wim_entry.path_lower.ends_with(".esd") { "tmp_wtg.esd" } else { "tmp_wtg.wim" });
        on_log(format!("Extracting {} directly from ISO to temp {}...", wim_entry.rel_path, tmp_img.display()));
        let mut done: u64 = 0;
        let tot = wim_entry.size.max(1);
        arch.extract_file_to_path(&wim_entry.path_lower, &tmp_img, &cancel, |n| {
            done += n;
            on_progress(12.0 + 30.0 * (done as f64 / tot as f64), format!("Extracting image ({}/{})", format_bytes(done), format_bytes(tot)));
        })?;
        on_log(format!("Applying Windows To Go to {}...", main_root));
        let img_arg = format!("/ImageFile:{}", tmp_img.display());
        let dir_arg = format!("/ApplyDir:{}", main_root.trim_end_matches('\\'));
        let rc = run_tool_streaming(
            "dism.exe",
            &["/Apply-Image", &img_arg, "/Index:1", &dir_arg],
            &cancel,
            |ln| {
                if let Some(pct) = parse_dism_pct(&ln) {
                    on_progress(42.0 + pct * 0.48, format!("Applying Windows To Go — {:.1}%", pct));
                } else { on_log(ln); }
            },
        );
        let _ = fs::remove_file(&tmp_img);
        let rc = rc?;
        if rc != 0 { return Err(format!("DISM /Apply-Image failed (exit code {}).", rc)); }
        let boot_target = if !efi_root.is_empty() { efi_root } else { main_root };
        let win_dir = format!("{}Windows", main_root);
        let s_arg = boot_target.trim_end_matches('\\');
        let f_mode = if cfg.target == "BIOS" { "BIOS" } else if cfg.target == "BIOS_UEFI" { "ALL" } else { "UEFI" };
        on_log(format!("Installing bootloader: bcdboot {} /s {} /f {}", win_dir, s_arg, f_mode));
        let brc = run_tool_streaming("bcdboot.exe", &[&win_dir, "/s", s_arg, "/f", f_mode], &cancel, |ln| on_log(ln))?;
        if brc != 0 { on_log(format!("Warning: bcdboot returned {}.", brc)); }
        if cfg.enable_icon {
            apply_icon_safe(main_root, &cfg.os_id, &cfg.label, &cfg.custom_icon_path, cfg.register_drive_icons, on_log);
        }
        on_progress(100.0, "READY — Windows To Go created!".into());
        return Ok(format!("Windows To Go installed on {}!", main_root));
    }

    // Check if install.wim / install.esd > 4 GB on FAT32
    let fat32 = cfg.fs_type.eq_ignore_ascii_case("FAT32");
    let src_wim_sz = arch.find("sources/install.wim").map(|e| e.size).unwrap_or(0);
    let src_esd_sz = arch.find("sources/install.esd").map(|e| e.size).unwrap_or(0);
    let split_wim = fat32 && src_wim_sz >= 4u64 * 1024 * 1024 * 1024 - 1024;
    let convert_split_esd = fat32 && src_esd_sz >= 4u64 * 1024 * 1024 * 1024 - 1024;

    let mut skip_list = Vec::<&str>::new();
    if split_wim { skip_list.push("sources/install.wim"); }
    if convert_split_esd { skip_list.push("sources/install.esd"); }
    let existing_unattend = arch.find("autounattend.xml").is_some();
    if existing_unattend && cfg.wue.any_enabled() && cfg.wue.replace_existing_unattend {
        skip_list.push("autounattend.xml");
    }

    on_log(format!("Extracting OS tree directly from ISO to {} (zero virtual mount)...", main_root));
    let copy_span = if split_wim || convert_split_esd { 36.0 } else { 78.0 };
    let copied = arch.extract_all_to_dir(dst, &skip_list, &cancel, |p, m| {
        on_progress(12.0 + p * (copy_span / 100.0), m);
    })?;
    on_log(format!("Extracted {} of OS files.", format_bytes(copied)));

    // Split oversized WIM / ESD for FAT32 ONLY when user explicitly chose FAT32!
    // Uses /Compress:max (prevents 4.47 GB ESD ballooning to 6.63 GB!) + splits on fast local disk first,
    // then copies .swm chunks to USB with a live MB/s progress bar so UI never appears stuck!
    let did_split_swm = split_wim || convert_split_esd;
    if split_wim || convert_split_esd {
        let src_rel = if split_wim { "sources/install.wim" } else { "sources/install.esd" };
        let src_sz = if split_wim { src_wim_sz } else { src_esd_sz };
        let need = src_sz.saturating_mul(3).saturating_add(1024 * 1024 * 1024);
        let work = pick_temp_work_dir(need);
        let swm_dir = work.join("swm_out");
        let _ = fs::remove_dir_all(&swm_dir);
        let _ = fs::create_dir_all(&swm_dir);
        let local_swm = swm_dir.join("install.swm");
        let tmp_src = work.join(if split_wim { "tmp_src_install.wim" } else { "tmp_src_install.esd" });
        let tmp_wim = work.join("tmp_install.wim");
        let _ = fs::remove_file(&tmp_src);
        let _ = fs::remove_file(&tmp_wim);

        on_log(format!("Staging {} locally at {} (zero virtual mount)...", src_rel, tmp_src.display()));
        let mut ex_done: u64 = 0;
        arch.extract_file_to_path(src_rel, &tmp_src, &cancel, |n| {
            ex_done += n;
            on_progress(48.0 + 10.0 * (ex_done as f64 / src_sz.max(1) as f64), format!("Staging image ({}/{})", format_bytes(ex_done), format_bytes(src_sz)));
        })?;

        let split_input = if convert_split_esd {
            let indexes = query_wim_indexes(&tmp_src);
            on_log(format!("Converting install.esd ({} index(es)) with /Compress:max (keeps size compact)...", indexes.len()));
            let s1 = format!("/SourceImageFile:{}", tmp_src.display());
            let d1 = format!("/DestinationImageFile:{}", tmp_wim.display());
            for (pos, widx) in indexes.iter().enumerate() {
                let idx_arg = format!("/SourceIndex:{}", widx);
                let rc1 = run_tool_streaming(
                    "dism.exe",
                    &["/Export-Image", &s1, &idx_arg, &d1, "/Compress:max", "/CheckIntegrity"],
                    &cancel, |ln| {
                        if let Some(pct) = parse_dism_pct(&ln) {
                            let overall = 58.0 + ((pos as f64 + pct / 100.0) / indexes.len().max(1) as f64) * 14.0;
                            on_progress(overall, format!("Compressing ESD->WIM ({}/{}) — {:.1}%", widx, indexes.len(), pct));
                        } else { on_log(ln); }
                    },
                );
                if rc1.is_err() || rc1.as_ref().copied().unwrap_or(-1) != 0 {
                    let _ = fs::remove_file(&tmp_src);
                    let _ = fs::remove_file(&tmp_wim);
                    let _ = fs::remove_dir_all(&swm_dir);
                    return Err(format!("DISM /Export-Image failed for index {} (tip: select NTFS to extract install.esd directly!).", widx));
                }
            }
            let _ = fs::remove_file(&tmp_src);
            tmp_wim.clone()
        } else {
            tmp_src.clone()
        };

        // Split locally on fast SSD/HDD (seconds, never blocks slow USB I/O!)
        on_log(format!("Splitting WIM locally into {} (3800 MB chunks)...", swm_dir.display()));
        on_progress(73.0, "Splitting WIM locally on disk (fast)...".into());
        let a1 = format!("/ImageFile:{}", split_input.display());
        let a2 = format!("/SWMFile:{}", local_swm.display());
        let rc2 = run_tool_streaming("dism.exe", &["/Split-Image", &a1, &a2, "/FileSize:3800"], &cancel, |ln| {
            if let Some(pct) = parse_dism_pct(&ln) {
                on_progress(73.0 + pct * 0.05, format!("Splitting WIM locally — {:.1}%", pct));
            } else { on_log(ln); }
        });
        let _ = fs::remove_file(&split_input);
        if rc2.is_err() || rc2.as_ref().copied().unwrap_or(-1) != 0 {
            let _ = fs::remove_dir_all(&swm_dir);
            return Err("DISM /Split-Image failed (tip: use NTFS to copy install.esd directly!).".into());
        }

        // Stream resulting install*.swm files to USB with live MB/s progress!
        let _ = fs::create_dir_all(dst.join("sources"));
        on_log("Copying split install*.swm chunks to USB...".into());
        let c_res = fast_copy_tree(&swm_dir, &dst.join("sources"), cancel.clone(), &[], |p, m| {
            on_progress(78.0 + p * 0.14, m);
        });
        let _ = fs::remove_dir_all(&swm_dir);
        c_res?;
    }

    // Windows 7 x64 EFI fix: if target includes UEFI and EFI\BOOT\BOOTX64.EFI is missing, extract bootmgfw.efi from install.wim
    if cfg.os_id.starts_with("windows") && cfg.target != "BIOS" && !dst.join("EFI\\BOOT\\BOOTX64.EFI").is_file() {
        let usb_wim = dst.join("sources\\install.wim");
        if usb_wim.is_file() {
            ensure_uefi_bootx64_from_wim(&usb_wim, dst, &cancel, on_log);
        }
    }

    // Dual UEFI:NTFS helper FAT32 partition population (optional backend path)
    if cfg.dual_uefi_ntfs && !efi_root.is_empty() {
        on_progress(92.0, "Populating FAT32 UEFI:NTFS boot partition...".into());
        let ep = Path::new(efi_root);
        let efi_items: Vec<String> = arch.entries.iter()
            .filter(|e| !e.is_dir && (e.path_lower.starts_with("efi/") || e.path_lower.starts_with("boot/") || e.path_lower == "bootmgr" || e.path_lower == "bootmgr.efi" || e.path_lower == "sources/boot.wim"))
            .map(|e| e.rel_path.clone())
            .collect();
        for rel in efi_items {
            let target = ep.join(rel.replace('/', "\\"));
            let _ = arch.extract_file_to_path(&rel, &target, &cancel, |_| {});
        }
    }

    // Windows User Experience autounattend.xml injection (preserving tiny11/custom XML unless overridden!)
    if cfg.os_id.starts_with("windows") && cfg.wue.any_enabled() {
        if existing_unattend && !cfg.wue.replace_existing_unattend {
            on_log("Preserved existing autounattend.xml from source ISO (e.g., Tiny11 preset).".into());
        } else {
            let xml = generate_autounattend_xml(&cfg.wue);
            fs::write(dst.join("autounattend.xml"), xml.as_bytes()).map_err(|e| e.to_string())?;
            on_log("Generated Rufus-compatible Windows User Experience autounattend.xml.".into());
        }
    }

    // Linux Live Persistence (ext2 file casper-rw or persistence + boot menu parameter)
    if cfg.persistence_mb >= 64 {
        let is_deb_kali = matches!(cfg.os_id.as_str(), "debian" | "kali");
        let p_name = if is_deb_kali { "persistence" } else { "casper-rw" };
        let p_out = dst.join(p_name);
        on_progress(92.0, format!("Building {} MB ext2 persistence ({})...", cfg.persistence_mb, p_name));
        create_ext2_image(&p_out, cfg.persistence_mb, p_name, is_deb_kali, &cancel)?;
        on_log(format!("Created ext2 persistence file: {}", p_out.display()));
    }

    // BIOS boot sector (Windows MBR / BIOS_UEFI)
    if cfg.os_id.starts_with("windows") && (cfg.scheme.eq_ignore_ascii_case("MBR") || cfg.target != "UEFI") {
        let bs_exe = {
            let c1 = dst.join("boot\\bootsect.exe");
            if c1.is_file() { c1 } else { PathBuf::from("bootsect.exe") }
        };
        let drive_arg = format!("{}:", main_root.chars().next().unwrap_or('J'));
        on_log(format!("Writing NTFS/FAT boot sector: {} /nt60 {} /mbr", bs_exe.display(), drive_arg));
        let _ = run_tool_streaming(&bs_exe.to_string_lossy(), &["/nt60", &drive_arg, "/mbr"], &cancel, |ln| on_log(ln));
    }

    // BootForge custom MBR bootstrap with patched BIOS Drive ID (applied AFTER bootsect so it isn't overwritten!)
    if cfg.scheme.eq_ignore_ascii_case("MBR") && cfg.use_mbr_bios_id {
        let active_letters = if efi_root.is_empty() {
            vec![main_root.trim_end_matches('\\').to_string()]
        } else {
            vec![main_root.trim_end_matches('\\').to_string(), efi_root.trim_end_matches('\\').to_string()]
        };
        on_log(format!("Writing BootForge MBR bootstrap with BIOS ID 0x{:02X} to Disk {}...", cfg.mbr_bios_id, cfg.device.index));
        write_mbr_bios_id(cfg.device.index, &active_letters, cfg.mbr_bios_id)?;
        on_log(format!("Custom MBR with BIOS ID 0x{:02X} installed.", cfg.mbr_bios_id));
    }

    // Official OS icon & volume label
    if cfg.enable_icon {
        on_progress(96.0, "Applying official OS icon & autorun.inf...".into());
        apply_icon_safe(main_root, &cfg.os_id, &cfg.label, &cfg.custom_icon_path, cfg.register_drive_icons, on_log);
    }

    // Post-flash Boot Integrity Verifier (MBR/GPT + Legacy + UEFI + Secure Boot signature + BCD + .swm + Icon)
    on_progress(98.0, "Verifying boot integrity & Secure Boot signatures...".into());
    let verify = verify_bootable_usb(cfg.device.index, main_root, &cfg.scheme, &cfg.target, &cfg.os_id, did_split_swm);
    let report_txt = verify.format_lines();
    for line in report_txt.lines() { on_log(line.to_string()); }

    on_progress(100.0, format!("READY — Bootable {} USB ({}/{})!", cfg.os_id, verify.passed, verify.total));
    Ok(format!(
        "Bootable USB created on {}!\nLabel: {}\nScheme: {} / {} ({})\n\n{}",
        main_root, clean_label_display(&cfg.label), cfg.scheme, cfg.fs_type, cfg.target, report_txt
    ))
}

fn parse_dism_pct(line: &str) -> Option<f64> {
    if !line.contains('%') { return None; }
    let trimmed = line.trim();
    let pct_pos = trimmed.find('%')?;
    let before = &trimmed[..pct_pos];
    let num_str: String = before.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().chars().rev().collect();
    if num_str.is_empty() { return None; }
    num_str.parse::<f64>().ok().filter(|&v| (0.0..=100.0).contains(&v))
}

fn query_wim_indexes(wim_or_esd: &Path) -> Vec<u32> {
    let arg = format!("/WimFile:{}", wim_or_esd.display());
    let Ok((0, out)) = crate::win32::run_hidden("dism.exe", &["/Get-WimInfo", &arg]) else {
        return vec![1];
    };
    let mut idxs = Vec::new();
    for line in out.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Index :") {
            if let Ok(n) = rest.trim().parse::<u32>() {
                if n > 0 && !idxs.contains(&n) { idxs.push(n); }
            }
        }
    }
    if idxs.is_empty() { vec![1] } else { idxs }
}

fn ensure_uefi_bootx64_from_wim(wim_path: &Path, dst_root: &Path, cancel: &Arc<AtomicBool>, on_log: &mut dyn FnMut(String)) {
    let mnt = portable_data_dir().join("tmp_wim_efi");
    let _ = fs::remove_dir_all(&mnt);
    if fs::create_dir_all(&mnt).is_err() { return; }
    on_log("EFI\\BOOT\\BOOTX64.EFI missing — extracting bootmgfw.efi from install.wim...".into());
    let wf = format!("/WimFile:{}", wim_path.display());
    let md = format!("/MountDir:{}", mnt.display());
    let rc = run_tool_streaming("dism.exe", &["/Mount-Wim", &wf, "/Index:1", &md, "/ReadOnly"], cancel, |_| {});
    if rc == Ok(0) {
        let src_efi = mnt.join("Windows\\Boot\\EFI\\bootmgfw.efi");
        if src_efi.is_file() {
            let out_dir = dst_root.join("EFI\\BOOT");
            let _ = fs::create_dir_all(&out_dir);
            if fs::copy(&src_efi, out_dir.join("BOOTX64.EFI")).is_ok() {
                on_log("Extracted bootmgfw.efi -> EFI\\BOOT\\BOOTX64.EFI (Windows 7 UEFI x64 fix).".into());
            }
        }
        let _ = run_tool_streaming("dism.exe", &["/Unmount-Wim", &md, "/Discard"], cancel, |_| {});
    }
    let _ = fs::remove_dir_all(&mnt);
}

fn clean_label_display(s: &str) -> String {
    if s.trim().is_empty() { "BOOTFORGE".into() } else { s.trim().to_string() }
}

fn apply_icon_safe(root: &str, os_id: &str, label: &str, custom_ico: &str, reg_icons: bool, on_log: &mut dyn FnMut(String)) {
    match apply_icon_to_directory(Path::new(root), os_id, label, custom_ico, true) {
        Ok(ico_name) => {
            on_log(format!("Applied official OS icon ({} + autorun.inf) to {}.", ico_name, root));
            if reg_icons {
                let ico_path = Path::new(root).join(&ico_name).to_string_lossy().to_string();
                match apply_registry_drive_icon(root, &ico_path, label) {
                    Ok(()) => on_log(format!("Registered local Explorer DriveIcons entry for {} -> {}.", root, ico_name)),
                    Err(e) => on_log(format!("Warning: DriveIcons registry update skipped: {}", e)),
                }
            }
        }
        Err(e) => on_log(format!("Warning: Could not apply drive icon: {}", e)),
    }
}

pub fn folder_to_bootable_iso<F, L>(
    src_folder: &str,
    out_iso: &str,
    label: &str,
    fs_mode: i32,
    os_id: &str,
    custom_icon_path: &str,
    embed_icon: bool,
    boot_bios_override: &str,
    boot_uefi_override: &str,
    wue: Option<&WueOptions>,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
    mut on_log: L,
) -> Result<u64, String>
where
    F: FnMut(f64, String),
    L: FnMut(String),
{
    let src = Path::new(src_folder);
    if !src.is_dir() { return Err(format!("Source folder not found: {}", src_folder)); }
    let info = inspect_folder(src_folder)?;
    let bios = if !boot_bios_override.is_empty() { boot_bios_override.to_string() } else { info.detected_bios_boot };
    let uefi = if !boot_uefi_override.is_empty() { boot_uefi_override.to_string() } else { info.detected_uefi_boot };

    let need_stage = embed_icon || wue.map(|w| w.any_enabled()).unwrap_or(false);
    let (stage_dir, is_tmp) = if need_stage {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let tmp = portable_data_dir().join(format!("iso_stage_{}", ts));
        on_log(format!("Staging source folder to {}...", tmp.display()));
        fast_copy_tree(src, &tmp, cancel.clone(), &[], |p, m| on_progress(p * 0.4, m))?;
        if embed_icon {
            let eff_os = if !os_id.is_empty() { os_id } else { &info.os_id };
            apply_icon_safe(&tmp.to_string_lossy(), eff_os, label, custom_icon_path, false, &mut on_log);
        }
        if let Some(w) = wue {
            if w.any_enabled() {
                let xml = generate_autounattend_xml(w);
                let _ = fs::write(tmp.join("autounattend.xml"), xml.as_bytes());
                on_log("Injected autounattend.xml into staged ISO tree.".into());
            }
        }
        (tmp, true)
    } else {
        (src.to_path_buf(), false)
    };

    on_log(format!("Mastering ISO via C++ IMAPI2FS (BIOS='{}', UEFI='{}')...", bios, uefi));
    let res = imapi_ffi::create_iso(
        &stage_dir.to_string_lossy(),
        out_iso,
        label,
        fs_mode,
        &bios,
        &uefi,
        &mut |p, s, _, _| {
            let mapped = if is_tmp { 40.0 + p * 0.6 } else { p };
            on_progress(mapped, s);
        },
        &mut |ln| on_log(ln),
    );
    if is_tmp { let _ = fs::remove_dir_all(&stage_dir); }
    res
}
