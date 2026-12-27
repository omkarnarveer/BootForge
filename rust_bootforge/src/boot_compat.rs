// boot_compat.rs — Pre-flash Secure Boot / Authenticode signature inspector,
// live Universal BIOS+UEFI+Secure Boot Compatibility Matrix, and post-flash Boot Integrity Verifier.
#![allow(dead_code)]

use crate::models::ImageInfo;
use crate::partition_doctor::inspect_disk;
use crate::win32::run_powershell;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct EfiSigInfo {
    pub present: bool,
    pub signed_valid: bool,
    pub signer: String,
    pub ca_hint: String,
    pub has_x64: bool,
    pub has_ia32: bool,
    pub has_aa64: bool,
    pub has_shim: bool,
}

#[derive(Clone, Debug, Default)]
pub struct CompatMatrix {
    pub bios_ok: bool,
    pub uefi_ok: bool,
    pub secure_boot_ok: bool,
    pub ia32_ok: bool,
    pub level: u8, // 0 = green (universal), 1 = amber (partial/caveat), 2 = red (broken)
    pub summary: String,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct BootVerifyReport {
    pub passed: usize,
    pub total: usize,
    pub checks: Vec<(bool, String, String)>, // (ok, title, detail)
}

impl BootVerifyReport {
    pub fn format_lines(&self) -> String {
        let mut s = format!("Boot Integrity Verify: {}/{} checks passed\n", self.passed, self.total);
        for (ok, name, detail) in &self.checks {
            s.push_str(&format!("  [{}] {} — {}\n", if *ok { "OK" } else { "WARN" }, name, detail));
        }
        s
    }
}

fn find_file_case_insensitive(dir: &Path, target_lower: &str) -> Option<std::path::PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let nm = e.file_name().to_string_lossy().to_lowercase();
        if nm == target_lower && e.path().is_file() {
            return Some(e.path());
        }
    }
    None
}

fn find_dir_case_insensitive(dir: &Path, target_lower: &str) -> Option<std::path::PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let nm = e.file_name().to_string_lossy().to_lowercase();
        if nm == target_lower && e.path().is_dir() {
            return Some(e.path());
        }
    }
    None
}

pub fn locate_efi_boot_dir(root: &Path) -> Option<std::path::PathBuf> {
    let efi = find_dir_case_insensitive(root, "efi")?;
    find_dir_case_insensitive(&efi, "boot")
}

pub fn check_authenticode_file(efi_path: &Path) -> (bool, String, String) {
    let esc = efi_path.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         $s = Get-AuthenticodeSignature -FilePath '{esc}'; \
         if (-not $s) {{ Write-Output 'ERR||'; exit 0 }}; \
         $st = [string]$s.Status; \
         $subj = if ($s.SignerCertificate) {{ [string]$s.SignerCertificate.Subject }} else {{ '' }}; \
         $iss  = if ($s.SignerCertificate) {{ [string]$s.SignerCertificate.Issuer }} else {{ '' }}; \
         $exp  = if ($s.SignerCertificate) {{ $s.SignerCertificate.NotAfter.ToString('yyyy-MM-dd') }} else {{ '' }}; \
         Write-Output \"$st|$subj|$iss|$exp\""
    );
    let Ok((_, out)) = run_powershell(&ps) else {
        return (false, "Unknown".into(), "Could not run signature check".into());
    };
    let line = out.lines().rev().find(|l| l.contains('|')).unwrap_or("");
    let cols: Vec<&str> = line.split('|').collect();
    if cols.len() < 4 {
        return (false, "Unknown".into(), "Signature unreadable".into());
    }
    let status = cols[0].trim();
    let subj = cols[1].trim();
    let iss = cols[2].trim();
    let combined = format!("{} {}", subj, iss).to_lowercase();

    let ca_hint = if status.eq_ignore_ascii_case("Valid") {
        if combined.contains("2023") {
            "MS UEFI CA 2023".to_string()
        } else if combined.contains("microsoft") && combined.contains("2011") {
            "MS PCA 2011".to_string()
        } else if combined.contains("microsoft") {
            "Microsoft Signed".to_string()
        } else if combined.contains("canonical") || combined.contains("redhat") || combined.contains("fedora") || combined.contains("debian") || combined.contains("suse") {
            "Linux Signed Shim".to_string()
        } else {
            "Signed".to_string()
        }
    } else if status.eq_ignore_ascii_case("NotSigned") {
        "Unsigned".to_string()
    } else {
        status.to_string()
    };

    let short_signer = subj
        .split(',')
        .find(|part| part.trim_start().starts_with("CN="))
        .map(|s| s.trim_start().trim_start_matches("CN=").trim().to_string())
        .unwrap_or_else(|| if subj.is_empty() { "None".into() } else { subj.chars().take(48).collect() });

    (status.eq_ignore_ascii_case("Valid"), short_signer, ca_hint)
}

pub fn inspect_efi_signature_from_archive(arch: &mut crate::udf_reader::IsoArchive) -> EfiSigInfo {
    let mut info = EfiSigInfo::default();
    let x64 = arch.find("efi/boot/bootx64.efi").map(|e| e.path_lower.clone());
    let shim = arch.find("efi/boot/shimx64.efi").map(|e| e.path_lower.clone());
    let ia32 = arch.find("efi/boot/bootia32.efi").map(|e| e.path_lower.clone());
    let aa64 = arch.find("efi/boot/bootaa64.efi").map(|e| e.path_lower.clone());

    info.has_x64 = x64.is_some();
    info.has_shim = shim.is_some();
    info.has_ia32 = ia32.is_some();
    info.has_aa64 = aa64.is_some();

    if let Some(rel) = x64.or(shim).or(ia32) {
        info.present = true;
        let tmp = crate::win32::portable_data_dir().join(format!("tmp_sig_{}.efi", std::process::id()));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if arch.extract_file_to_path(&rel, &tmp, &cancel, |_| {}).is_ok() {
            let (valid, signer, ca_hint) = check_authenticode_file(&tmp);
            info.signed_valid = valid;
            info.signer = signer;
            info.ca_hint = ca_hint;
        }
        let _ = fs::remove_file(&tmp);
    }
    info
}

pub fn inspect_efi_signature(root_dir: &Path) -> EfiSigInfo {
    let mut info = EfiSigInfo::default();
    let Some(boot_dir) = locate_efi_boot_dir(root_dir) else {
        return info;
    };
    let x64 = find_file_case_insensitive(&boot_dir, "bootx64.efi");
    let shim = find_file_case_insensitive(&boot_dir, "shimx64.efi");
    let ia32 = find_file_case_insensitive(&boot_dir, "bootia32.efi");
    let aa64 = find_file_case_insensitive(&boot_dir, "bootaa64.efi");

    info.has_x64 = x64.is_some();
    info.has_shim = shim.is_some();
    info.has_ia32 = ia32.is_some();
    info.has_aa64 = aa64.is_some();

    let target = x64.or(shim).or(ia32);
    if let Some(p) = target {
        info.present = true;
        let (valid, signer, ca_hint) = check_authenticode_file(&p);
        info.signed_valid = valid;
        info.signer = signer;
        info.ca_hint = ca_hint;
    }
    info
}

pub fn evaluate_compat_matrix(
    iso: Option<&ImageInfo>,
    scheme: &str,
    target: &str,
    fs_type: &str,
    usb_size: u64,
) -> CompatMatrix {
    let mut notes = Vec::new();
    let is_mbr = scheme.eq_ignore_ascii_case("MBR");
    let is_gpt = !is_mbr;
    let is_fat32 = fs_type.eq_ignore_ascii_case("FAT32");
    let is_ntfs = fs_type.eq_ignore_ascii_case("NTFS");
    let want_bios = target != "UEFI";
    let want_uefi = target != "BIOS";

    let Some(img) = iso else {
        let bios_ok = is_mbr && want_bios;
        let uefi_ok = want_uefi && is_fat32;
        return CompatMatrix {
            bios_ok,
            uefi_ok,
            secure_boot_ok: uefi_ok,
            ia32_ok: false,
            level: 1,
            summary: format!(
                "BIOS: {}  UEFI: {}  Secure Boot: {}  (Select ISO)",
                if bios_ok { "✓" } else { "–" },
                if uefi_ok { "✓" } else { "⚠" },
                if uefi_ok { "✓" } else { "–" }
            ),
            notes,
        };
    };

    // Legacy BIOS support requires MBR + target != UEFI + legacy boot loader in ISO
    let bios_ok = is_mbr && want_bios && (img.boot_bios || img.os_id.starts_with("windows") || img.os_id == "freedos");
    if is_gpt && want_bios {
        notes.push("GPT does not boot legacy BIOS natively; switch to MBR for BIOS+UEFI.".into());
    }

    // UEFI Class 3 natively boots FAT32; for >4GB ESD/WIM ISOs, NTFS extracts directly without slow ESD->WIM conversion!
    let uefi_loader_present = img.boot_uefi || img.efi_sig.present || img.os_id.starts_with("windows");
    let direct_ntfs_big = is_ntfs && img.has_large_wim_or_esd;
    let uefi_ok = want_uefi && uefi_loader_present && (is_fat32 || direct_ntfs_big);
    if want_uefi && is_ntfs && !img.has_large_wim_or_esd {
        notes.push("ISO fits in FAT32 — use FAT32 for widest UEFI Class 3 compatibility.".into());
    }
    if is_fat32 && usb_size > 32 * 1024 * 1024 * 1024 {
        notes.push("USB > 32 GB exceeds Windows diskpart FAT32 format limit.".into());
    }
    if is_fat32 && img.has_large_wim_or_esd {
        notes.push("install.wim/esd > 4 GB requires slow DISM conversion/split on FAT32 — NTFS is much faster and smaller!".into());
    }

    let sig_ok = if img.efi_sig.present {
        img.efi_sig.signed_valid
    } else {
        // Fallback if ISO wasn't mounted for signature inspection yet
        img.os_id.starts_with("windows")
    };
    let secure_boot_ok = uefi_ok && sig_ok;
    if uefi_ok && img.efi_sig.present && !img.efi_sig.signed_valid {
        notes.push(format!("BOOTX64.EFI is {} — Secure Boot may block it.", img.efi_sig.ca_hint));
    }
    if img.efi_sig.ca_hint == "MS PCA 2011" {
        notes.push("Signed with MS PCA 2011 (some 2024-2026 PCs require Windows UEFI CA 2023 updates).".into());
    }

    let level = if bios_ok && uefi_ok && secure_boot_ok && !(is_fat32 && img.has_large_wim_or_esd) {
        0 // Green: True Universal!
    } else if !bios_ok && !uefi_ok {
        2 // Red: Incompatible combination!
    } else {
        1 // Amber: Partial or caveat
    };

    let ca_tag = if direct_ntfs_big && uefi_ok {
        if !img.efi_sig.ca_hint.is_empty() { format!(" [{} • Direct NTFS]", img.efi_sig.ca_hint) } else { " [Direct NTFS]".into() }
    } else if !img.efi_sig.ca_hint.is_empty() && uefi_ok {
        format!(" [{}]", img.efi_sig.ca_hint)
    } else if is_fat32 && img.has_large_wim_or_esd {
        " [Slow split — NTFS rec.]".into()
    } else if want_uefi && is_ntfs {
        " [Use FAT32]".into()
    } else {
        String::new()
    };

    let ia32_tag = if img.efi_sig.has_ia32 { "  IA32: ✓" } else { "" };
    let summary = format!(
        "BIOS: {}  UEFI: {}  Secure Boot: {}{}{}",
        if bios_ok { "✓" } else { "–" },
        if uefi_ok { "✓" } else if want_uefi && is_ntfs { "⚠" } else { "–" },
        if secure_boot_ok { "✓" } else if uefi_ok && !sig_ok { "⚠" } else { "–" },
        ia32_tag,
        ca_tag
    );

    CompatMatrix {
        bios_ok,
        uefi_ok,
        secure_boot_ok,
        ia32_ok: img.efi_sig.has_ia32,
        level,
        summary,
        notes,
    }
}

pub fn verify_bootable_usb(
    disk_index: i32,
    usb_root: &str,
    scheme: &str,
    target: &str,
    os_id: &str,
    expected_split_swm: bool,
) -> BootVerifyReport {
    let root = Path::new(usb_root);
    let mut checks = Vec::<(bool, String, String)>::new();

    // 1. Partition table health (MBR 0x55AA + active flag, or GPT CRC32)
    match inspect_disk(disk_index) {
        Ok(rep) => {
            if scheme.eq_ignore_ascii_case("MBR") {
                let has_active = rep.partitions.iter().any(|p| p.active);
                checks.push((
                    rep.mbr_sig_ok && has_active,
                    "Partition Table (MBR)".into(),
                    format!("0x55AA={} active_flag={}", rep.mbr_sig_ok, has_active),
                ));
            } else {
                checks.push((
                    rep.primary_gpt_ok && rep.backup_gpt_ok,
                    "Partition Table (GPT)".into(),
                    format!("PrimaryCRC={} BackupCRC={}", rep.primary_gpt_ok, rep.backup_gpt_ok),
                ));
            }
        }
        Err(e) => checks.push((false, "Partition Table".into(), e)),
    }

    // 2. Legacy BIOS loader check
    if target != "UEFI" {
        let win_bios = find_file_case_insensitive(root, "bootmgr").is_some()
            && find_dir_case_insensitive(root, "boot")
                .and_then(|b| find_file_case_insensitive(&b, "bcd"))
                .is_some();
        let lin_bios = find_dir_case_insensitive(root, "isolinux").is_some()
            || find_dir_case_insensitive(root, "syslinux").is_some()
            || find_file_case_insensitive(root, "ldlinux.sys").is_some();
        let ok = win_bios || lin_bios;
        checks.push((
            ok,
            "Legacy BIOS Loader".into(),
            if win_bios { "bootmgr + boot\\bcd present".into() }
            else if lin_bios { "isolinux/syslinux present".into() }
            else { "Missing legacy BIOS loader".into() },
        ));
    }

    // 3. UEFI boot loader + Secure Boot Authenticode signature
    if target != "BIOS" {
        let efi_sig = inspect_efi_signature(root);
        let efi_ok = efi_sig.has_x64 || efi_sig.has_shim || efi_sig.has_ia32;
        checks.push((
            efi_ok,
            "UEFI Bootloader".into(),
            format!(
                "x64={} ia32={} aa64={} shim={}",
                efi_sig.has_x64, efi_sig.has_ia32, efi_sig.has_aa64, efi_sig.has_shim
            ),
        ));
        if efi_sig.present {
            checks.push((
                efi_sig.signed_valid,
                "Secure Boot Signature".into(),
                format!("{} ({})", efi_sig.ca_hint, efi_sig.signer),
            ));
        }
    }

    // 4. OS boot config check (Windows BCD or Linux cfg)
    if os_id.starts_with("windows") {
        let bcd_ok = find_dir_case_insensitive(root, "efi")
            .and_then(|e| find_dir_case_insensitive(&e, "microsoft"))
            .and_then(|m| find_dir_case_insensitive(&m, "boot"))
            .and_then(|b| find_file_case_insensitive(&b, "bcd"))
            .is_some();
        checks.push((
            bcd_ok,
            "Windows EFI BCD".into(),
            if bcd_ok { "EFI\\Microsoft\\Boot\\BCD present".into() } else { "Missing EFI BCD".into() },
        ));
    }

    // 5. Split .swm check (if FAT32 auto-split ran)
    if expected_split_swm {
        let swm_ok = find_dir_case_insensitive(root, "sources")
            .and_then(|s| find_file_case_insensitive(&s, "install.swm"))
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len() > 1024 * 1024)
            .unwrap_or(false);
        checks.push((
            swm_ok,
            "FAT32 Split Image (.swm)".into(),
            if swm_ok { "sources\\install.swm verified".into() } else { "Missing/invalid install.swm".into() },
        ));
    }

    // 6. OS Icon & autorun.inf check
    let inf_ok = find_file_case_insensitive(root, "autorun.inf").is_some();
    checks.push((
        inf_ok,
        "OS Icon & Label".into(),
        if inf_ok { "autorun.inf verified".into() } else { "autorun.inf missing".into() },
    ));

    let passed = checks.iter().filter(|c| c.0).count();
    let total = checks.len();
    BootVerifyReport { passed, total, checks }
}
