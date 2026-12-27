// iso_inspector.rs — Zero-mount pure-Rust ISO 9660 / El Torito / Hybrid MBR / GPT / Apple DMG / UDF Inspector
use crate::icons::{extract_official_icon_from_archive, extract_official_icon_from_folder};
use crate::models::ImageInfo;
use crate::udf_reader::IsoArchive;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const SECTOR: usize = 2048;

pub fn inspect_image_file(path: &str, extract_icon: bool) -> Result<ImageInfo, String> {
    let p = Path::new(path);
    if !p.is_file() { return Err(format!("Image file not found: {}", path)); }
    let meta = fs::metadata(p).map_err(|e| e.to_string())?;
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let is_comp = matches!(ext.as_str(), "gz" | "bz2" | "xz" | "zip");

    let mut info = ImageInfo {
        path: p.to_string_lossy().to_string(),
        name: name.clone(),
        size: meta.len(),
        is_compressed: is_comp,
        os_id: "bootforge".into(),
        os_name: "Custom Bootable Media".into(),
        recommended_label: "BOOTFORGE".into(),
        recommended_scheme: "GPT".into(),
        recommended_target: "UEFI".into(),
        recommended_fs: "NTFS".into(),
        recommended_write_mode: "ISO".into(),
        ..Default::default()
    };

    let mut files = Vec::<String>::new();
    let mut sizes = HashMap::<String, u64>::new();

    if !is_comp {
        let mut f = File::open(p).map_err(|e| e.to_string())?;
        let len = meta.len();
        if len >= 512 {
            let mut mbr = [0u8; 512];
            let _ = f.read_exact(&mut mbr);
            if mbr[510] == 0x55 && mbr[511] == 0xAA && mbr[..510].iter().any(|&b| b != 0) {
                info.has_mbr = true;
            }
        }
        if len >= 1024 {
            let mut gpt = [0u8; 8];
            let _ = f.seek(SeekFrom::Start(512));
            if f.read_exact(&mut gpt).is_ok() && &gpt == b"EFI PART" { info.has_gpt = true; }
        }
        if len >= 512 {
            let mut tail = [0u8; 4];
            let _ = f.seek(SeekFrom::Start(len - 512));
            if f.read_exact(&mut tail).is_ok() && &tail == b"koly" { info.is_dmg = true; }
        }

        let mut root_lba = 0u32;
        let mut root_size = 0u32;
        for sec in 16u64..64 {
            if (sec + 1) * SECTOR as u64 > len { break; }
            let mut vd = [0u8; SECTOR];
            if f.seek(SeekFrom::Start(sec * SECTOR as u64)).is_err() || f.read_exact(&mut vd).is_err() { break; }
            if &vd[1..6] != b"CD001" { break; }
            match vd[0] {
                255 => break,
                1 => {
                    info.is_iso9660 = true;
                    info.volume_id = String::from_utf8_lossy(&vd[40..72]).trim().to_string();
                    root_lba = u32::from_le_bytes([vd[158], vd[159], vd[160], vd[161]]);
                    root_size = u32::from_le_bytes([vd[166], vd[167], vd[168], vd[169]]);
                }
                0 => {
                    let bsys = String::from_utf8_lossy(&vd[7..39]).to_uppercase();
                    if bsys.contains("EL TORITO") {
                        info.has_el_torito = true;
                        let cat_lba = u32::from_le_bytes([vd[71], vd[72], vd[73], vd[74]]);
                        parse_el_torito(&mut f, cat_lba, len, &mut info);
                    }
                }
                _ => {}
            }
        }
        if info.is_iso9660 && root_lba > 0 && root_size > 0 {
            walk_iso_dir(&mut f, root_lba, root_size, "", 0, len, &mut files, &mut sizes);
        }
        drop(f);

        // Zero-mount pure-Rust UDF 1.02 / Joliet / ISO 9660 direct archive reader (NEVER mounts a virtual DVD drive!)
        if (ext == "iso" || info.is_iso9660) && !info.is_dmg {
            if let Ok(mut arch) = IsoArchive::open(path) {
                if !arch.volume_id.is_empty() { info.volume_id = arch.volume_id.clone(); }
                files.clear();
                sizes.clear();
                for e in &arch.entries {
                    if !e.is_dir {
                        files.push(e.path_lower.clone());
                        sizes.insert(e.path_lower.clone(), e.size);
                    }
                }
                if extract_icon {
                    info.embedded_icon = extract_official_icon_from_archive(&mut arch);
                }
                info.efi_sig = crate::boot_compat::inspect_efi_signature_from_archive(&mut arch);
                if info.efi_sig.has_x64 || info.efi_sig.has_shim || info.efi_sig.has_ia32 {
                    info.boot_uefi = true;
                }
            }
        }

        for fl in &files {
            if fl.starts_with("efi/boot/") && fl.ends_with(".efi") { info.boot_uefi = true; }
            if matches!(fl.as_str(), "boot/etfsboot.com" | "isolinux/isolinux.bin" | "boot/isolinux/isolinux.bin") { info.boot_bios = true; }
            if fl == "autounattend.xml" { info.has_existing_autounattend = true; }
        }
        for wkey in ["sources/install.wim", "sources/install.esd"] {
            if let Some(&sz) = sizes.get(wkey) {
                if sz >= 4 * 1024 * 1024 * 1024 - 1024 { info.has_large_wim_or_esd = true; }
            }
        }
    } else {
        info.warnings.push("Compressed image — BootForge will decompress automatically.".into());
    }

    let (os_id, os_name, rec_label) = detect_os(&info.volume_id, &name, &files, info.is_dmg);
    info.os_id = os_id.clone();
    info.os_name = os_name;
    info.recommended_label = rec_label;
    info.is_bootable = info.has_el_torito || info.boot_bios || info.boot_uefi || info.has_mbr || info.has_gpt || info.is_dmg;

    if os_id.starts_with("windows") {
        info.supports_wue = true;
        info.recommended_scheme = "GPT".into();
        info.recommended_target = "UEFI".into();
        info.recommended_fs = "NTFS".into();
        info.recommended_write_mode = "ISO".into();
        if info.has_large_wim_or_esd {
            info.warnings.push("install.wim/esd > 4 GB — NTFS (+ Dual UEFI:NTFS) recommended.".into());
        }
    } else if matches!(os_id.as_str(), "ubuntu" | "debian" | "linuxmint" | "kali" | "popos") {
        info.supports_persistence = true;
        info.recommended_scheme = if info.boot_bios && !info.boot_uefi { "MBR" } else { "GPT" }.into();
        info.recommended_target = "BIOS_UEFI".into();
        info.recommended_fs = "FAT32".into();
        info.recommended_write_mode = "ISO".into();
    } else if os_id.starts_with("macos") || info.is_dmg || matches!(ext.as_str(), "img" | "dd" | "raw" | "dmg") {
        info.recommended_scheme = "GPT".into();
        info.recommended_target = "UEFI".into();
        info.recommended_fs = "FAT32".into();
        info.recommended_write_mode = "DD".into();
    } else {
        info.recommended_scheme = "GPT".into();
        info.recommended_target = "BIOS_UEFI".into();
        info.recommended_fs = if info.size < 4 * 1024 * 1024 * 1024 { "FAT32" } else { "NTFS" }.into();
        info.recommended_write_mode = if info.is_iso9660 { "ISO" } else { "DD" }.into();
    }
    Ok(info)
}

pub fn inspect_folder(folder: &str) -> Result<ImageInfo, String> {
    let root = Path::new(folder);
    if !root.is_dir() { return Err(format!("Folder not found: {}", folder)); }
    let mut files = Vec::new();
    let mut sizes = HashMap::new();
    let mut bios = String::new();
    let mut uefi = String::new();
    walk_real_folder(root, root, 0, &mut files, &mut sizes, &mut bios, &mut uefi);
    let vol = root.file_name().unwrap_or_default().to_string_lossy().to_string();
    let (os_id, os_name, rec_label) = detect_os(&vol, &vol, &files, false);
    Ok(ImageInfo {
        path: folder.to_string(),
        name: vol,
        os_id, os_name, recommended_label: rec_label,
        detected_bios_boot: bios.clone(),
        detected_uefi_boot: uefi.clone(),
        is_bootable: !bios.is_empty() || !uefi.is_empty(),
        embedded_icon: extract_official_icon_from_folder(root),
        ..Default::default()
    })
}

fn walk_real_folder(base: &Path, dir: &Path, depth: u32, files: &mut Vec<String>, sizes: &mut HashMap<String, u64>, bios: &mut String, uefi: &mut String) {
    if depth > 5 || files.len() >= 1500 { return; }
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk_real_folder(base, &p, depth + 1, files, sizes, bios, uefi);
            } else if p.is_file() {
                if let Ok(rel) = p.strip_prefix(base) {
                    let rl = rel.to_string_lossy().replace('\\', "/").to_lowercase();
                    if matches!(rl.as_str(), "boot/etfsboot.com" | "isolinux/isolinux.bin" | "boot/isolinux/isolinux.bin") {
                        *bios = p.to_string_lossy().to_string();
                    }
                    if matches!(rl.as_str(), "efi/microsoft/boot/efisys.bin" | "efi/microsoft/boot/efisys_noprompt.bin" | "boot/grub/efi.img" | "efi/boot/efiboot.img") {
                        *uefi = p.to_string_lossy().to_string();
                    }
                    if matches!(rl.as_str(), "sources/install.wim" | "sources/install.esd" | "sources/boot.wim") {
                        if let Ok(m) = e.metadata() { sizes.insert(rl.clone(), m.len()); }
                    }
                    files.push(rl);
                }
            }
        }
    }
}

fn parse_el_torito(f: &mut File, cat_lba: u32, len: u64, info: &mut ImageInfo) {
    let off = cat_lba as u64 * SECTOR as u64;
    if off + 64 > len { return; }
    let mut cat = [0u8; SECTOR];
    if f.seek(SeekFrom::Start(off)).is_err() || f.read_exact(&mut cat).is_err() { return; }
    if cat[0] != 0x01 || cat[30] != 0x55 || cat[31] != 0xAA { return; }
    let mut plat = cat[1];
    if cat[32] == 0x88 { if plat == 0xEF { info.boot_uefi = true; } else { info.boot_bios = true; } }
    let mut pos = 64usize;
    while pos + 32 <= cat.len() {
        let h = cat[pos];
        if h == 0x90 || h == 0x91 { plat = cat[pos + 1]; }
        else if h == 0x88 { if plat == 0xEF { info.boot_uefi = true; } else { info.boot_bios = true; } }
        else if h == 0x00 { break; }
        pos += 32;
    }
}

fn walk_iso_dir(f: &mut File, lba: u32, size: u32, prefix: &str, depth: u32, len: u64, files: &mut Vec<String>, sizes: &mut HashMap<String, u64>) {
    if depth > 4 || files.len() >= 600 { return; }
    let off = lba as u64 * SECTOR as u64;
    if off >= len { return; }
    let rlen = (size.min(256 * 1024) as u64).min(len - off) as usize;
    let mut data = vec![0u8; rlen];
    if f.seek(SeekFrom::Start(off)).is_err() || f.read_exact(&mut data).is_err() { return; }
    let mut pos = 0usize;
    while pos < data.len() && files.len() < 600 {
        let rec_len = data[pos] as usize;
        if rec_len == 0 { pos = ((pos / SECTOR) + 1) * SECTOR; continue; }
        if pos + rec_len > data.len() || rec_len < 34 { break; }
        let e_lba = u32::from_le_bytes([data[pos + 2], data[pos + 3], data[pos + 4], data[pos + 5]]);
        let e_sz = u32::from_le_bytes([data[pos + 10], data[pos + 11], data[pos + 12], data[pos + 13]]);
        let flags = data[pos + 25];
        let nlen = data[pos + 32] as usize;
        if pos + 33 + nlen > data.len() { break; }
        let raw = &data[pos + 33..pos + 33 + nlen];
        pos += rec_len;
        if raw == [0] || raw == [1] { continue; }
        let nm = String::from_utf8_lossy(raw).split(';').next().unwrap_or("").trim_end_matches('.').to_string();
        let rel = if prefix.is_empty() { nm } else { format!("{}/{}", prefix, nm) }.to_lowercase();
        if (flags & 0x02) != 0 {
            walk_iso_dir(f, e_lba, e_sz, &rel, depth + 1, len, files, sizes);
        } else {
            sizes.insert(rel.clone(), e_sz as u64);
            files.push(rel);
        }
    }
}

fn detect_os(vol_id: &str, filename: &str, files: &[String], is_dmg: bool) -> (String, String, String) {
    let hay = format!("{} {}", vol_id, filename).to_lowercase();
    let fset: HashSet<&str> = files.iter().map(|s| s.as_str()).collect();
    let fjoin = files.join("\n");

    if is_dmg || hay.contains("macos") || hay.contains("osx") || hay.contains("sequoia") || hay.contains("sonoma") || hay.contains("ventura") || fjoin.contains("basesystem.dmg") {
        return if hay.contains("recov") { ("macos_sequoia".into(), "macOS Recovery".into(), "MAC_RECOV".into()) }
               else { ("macos".into(), "macOS Installer".into(), "MACOS_INST".into()) };
    }
    let is_win = fset.contains("sources/install.wim") || fset.contains("sources/install.esd") || fset.contains("sources/boot.wim")
        || hay.contains("win11") || hay.contains("tiny11") || hay.contains("win10") || hay.contains("windows") || hay.contains("winpe");
    if is_win {
        let pretty = {
            let t = vol_id.replace('_', " ").trim().to_string();
            if t.len() >= 4 { t.chars().take(32).collect::<String>() } else { "Windows 11".into() }
        };
        if hay.contains("win11") || hay.contains("tiny11") || hay.contains("windows11") || hay.contains("26h2") || hay.contains("25h2") || hay.contains("24h2") {
            return ("windows11".into(), "Windows 11".into(), pretty);
        }
        if hay.contains("server") { return ("windows_server".into(), "Windows Server".into(), pretty); }
        if hay.contains("winpe") || (fset.contains("sources/boot.wim") && !fset.contains("sources/install.wim") && !fset.contains("sources/install.esd")) {
            return ("windows_pe".into(), "Windows PE / Recovery".into(), pretty);
        }
        if hay.contains("win7") { return ("windows7".into(), "Windows 7".into(), pretty); }
        if hay.contains("win8") { return ("windows8".into(), "Windows 8 / 8.1".into(), pretty); }
        return ("windows10".into(), "Windows 10 / 11".into(), pretty);
    }
    if hay.contains("ubuntu") || fjoin.contains("casper/vmlinuz") {
        if hay.contains("pop") { return ("popos".into(), "Pop!_OS".into(), "POP_OS".into()); }
        if hay.contains("mint") { return ("linuxmint".into(), "Linux Mint".into(), "LINUX_MINT".into()); }
        return ("ubuntu".into(), "Ubuntu Linux".into(), "UBUNTU".into());
    }
    if hay.contains("kali") { return ("kali".into(), "Kali Linux".into(), "KALI_LINUX".into()); }
    if hay.contains("fedora") || fjoin.contains("fedora") { return ("fedora".into(), "Fedora Linux".into(), "FEDORA".into()); }
    if hay.contains("arch") || fjoin.contains("archiso") { return ("arch".into(), "Arch Linux".into(), "ARCH_LINUX".into()); }
    if hay.contains("linuxmint") || hay.contains("mint") { return ("linuxmint".into(), "Linux Mint".into(), "LINUX_MINT".into()); }
    if hay.contains("manjaro") { return ("manjaro".into(), "Manjaro Linux".into(), "MANJARO".into()); }
    if hay.contains("opensuse") || hay.contains("suse") { return ("opensuse".into(), "openSUSE".into(), "OPENSUSE".into()); }
    if hay.contains("debian") || fset.contains("live/filesystem.squashfs") { return ("debian".into(), "Debian GNU/Linux".into(), "DEBIAN".into()); }
    if hay.contains("proxmox") { return ("proxmox".into(), "Proxmox VE".into(), "PROXMOX_VE".into()); }
    if hay.contains("freebsd") || hay.contains("pfsense") { return ("freebsd".into(), "FreeBSD / pfSense".into(), "FREEBSD".into()); }
    if hay.contains("freedos") || fset.contains("kernel.sys") { return ("freedos".into(), "FreeDOS".into(), "FREEDOS".into()); }
    if hay.contains("chromeos") { return ("chromeos".into(), "ChromeOS Flex".into(), "CHROMEOS".into()); }
    if hay.contains("gparted") || hay.contains("clonezilla") || hay.contains("rescue") { return ("rescue".into(), "Rescue / Utility".into(), "RESCUE_DISK".into()); }
    if fjoin.contains("isolinux") || fjoin.contains("vmlinuz") { return ("linux".into(), "Linux Live OS".into(), "LINUX_LIVE".into()); }

    let fallback: String = (if !vol_id.is_empty() { vol_id } else { Path::new(filename).file_stem().and_then(|s| s.to_str()).unwrap_or("BOOTFORGE") })
        .to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(16).collect();
    ("bootforge".into(), "Custom Bootable Media".into(), if fallback.is_empty() { "BOOTFORGE".into() } else { fallback })
}
