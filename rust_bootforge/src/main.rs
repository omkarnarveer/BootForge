// main.rs — BootForge 1.0 Entry Point (Native Rust + C++ IMAPI2 + Win32 x64 with requireAdministrator)
mod app_log;
mod boot_compat;
mod crypto_hash;
mod ext2_builder;
mod hardware;
mod icons;
mod imapi_ffi;
mod iso_inspector;
mod models;
mod orchestrator;
mod partition_doctor;
mod udf_reader;
mod ui_dialogs;
mod ui_main;
mod win32;
mod win32_ui;
mod wue;

use crate::win32::{AttachConsole, CoInitializeEx};
use std::env;
use std::ptr::null_mut;

fn attach_parent_console() {
    unsafe { AttachConsole(0xFFFFFFFF); }
}

fn run_self_test() -> i32 {
    attach_parent_console();
    let mut ok = true;
    let mut check = |name: &str, pass: bool, detail: String| {
        println!("[{}] {} — {}", if pass { "PASS" } else { "FAIL" }, name, detail);
        if !pass { ok = false; }
    };

    // 1. Embedded icons
    let icon_ok = (0..27usize).all(|i| icons::get_embedded_ico_bytes(models::OS_CATALOG[i].id).map(|b| b.len() > 100).unwrap_or(false));
    check("Embedded 27 OS icons", icon_ok, "RCDATA 201..227".into());

    // 2. [AutoRun.Amd64] > [AutoRun]
    let inf = "[AutoRun]\nicon=sources\\SetupError.exe,0\n[AutoRun.Amd64]\nicon=setup.exe,0\n";
    let parsed = icons::parse_autorun_icon_ref(inf);
    check("AutoRun.Amd64 priority", parsed.as_deref() == Some("setup.exe"), format!("{:?}", parsed));

    // 3. Hardware CNG parallel hash
    let tmp = win32::portable_data_dir().join("st_hash.bin");
    let _ = std::fs::write(&tmp, b"BootForge-5.0-CNG-Test");
    let hb = crypto_hash::compute_hashes_parallel(&tmp.to_string_lossy(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), |_, _| {});
    let _ = std::fs::remove_file(&tmp);
    let h_ok = hb.as_ref().map(|h| h.sha256.len() == 64 && h.md5.len() == 32 && h.sha1.len() == 40 && h.sha512.len() == 128).unwrap_or(false);
    check("CNG parallel hashing", h_ok, hb.map(|h| h.sha256[..16].to_string()).unwrap_or_else(|e| e));

    // 4. ext2 builder
    let ext2_p = win32::portable_data_dir().join("st_persist.img");
    let ext2_res = ext2_builder::create_ext2_image(&ext2_p, 8, "persistence", true, &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let magic_ok = std::fs::read(&ext2_p).map(|b| b.len() == 8 * 1024 * 1024 && u16::from_le_bytes([b[1080], b[1081]]) == 0xEF53).unwrap_or(false);
    let _ = std::fs::remove_file(&ext2_p);
    check("Pure-Rust ext2 builder", ext2_res.is_ok() && magic_ok, "magic=0xEF53".into());

    // 5. WUE autounattend.xml
    let mut wo = models::WueOptions::default_rufus("Omkar".into());
    wo.bypass_nro = true; wo.create_local = true; wo.disable_telemetry = true; wo.disable_bitlocker = true;
    let xml = wue::generate_autounattend_xml(&wo);
    let w_ok = ["BypassTPMCheck", "BypassSecureBootCheck", "BypassRAMCheck", "BypassNRO", "AllowTelemetry", "PreventDeviceEncryption", "<Name>Omkar</Name>"]
        .iter().all(|k| xml.contains(k));
    check("WUE autounattend.xml", w_ok, format!("{} bytes", xml.len()));

    // 6. Safety interlock (OS disk blocked)
    let sys_blocked = hardware::verify_disk_safe(0, false).is_err();
    check("OS/internal disk block", sys_blocked, "Disk 0 blocked".into());

    // 7. IMAPI2 C++ COM bridge
    let imapi_ok = imapi_ffi::is_available();
    let drives = imapi_ffi::list_optical_drives();
    check("C++ IMAPI2 COM bridge", imapi_ok, format!("available={} recorders={}", imapi_ok, drives.len()));

    // 8. Admin status
    println!("[INFO] is_admin={} | usbs={}", win32::is_admin(), hardware::list_storage_devices(false, true).len());
    if ok { 0 } else { 1 }
}

fn run_inspect_cli(path: &str) -> i32 {
    attach_parent_console();
    match iso_inspector::inspect_image_file(path, true) {
        Ok(i) => {
            println!("OS_NAME={}", i.os_name);
            println!("OS_ID={}", i.os_id);
            println!("VOLUME_ID={}", i.volume_id);
            println!("SIZE={}", win32::format_bytes(i.size));
            println!("BOOTABLE={} BIOS={} UEFI={} EL_TORITO={}", i.is_bootable, i.boot_bios, i.boot_uefi, i.has_el_torito);
            println!("LARGE_WIM_OR_ESD={} EXISTING_AUTOUNATTEND={} SUPPORTS_WUE={}", i.has_large_wim_or_esd, i.has_existing_autounattend, i.supports_wue);
            println!("RECOMMENDED={} / {} / {} / {} / {}", i.recommended_scheme, i.recommended_target, i.recommended_fs, i.recommended_write_mode, i.recommended_label);
            println!("EMBEDDED_ICON_FOUND={} LABEL='{}' PATH='{}'", i.embedded_icon.found, i.embedded_icon.source_label, i.embedded_icon.ico_path);
            0
        }
        Err(e) => {
            eprintln!("INSPECT_ERROR={}", e);
            1
        }
    }
}

fn main() {
    unsafe { CoInitializeEx(null_mut(), 0x2); } // COINIT_APARTMENTTHREADED for IMAPI2 + Shell dialogs
    let args: Vec<String> = env::args().collect();
    if args.len() >= 2 && args[1] == "--self-test" {
        std::process::exit(run_self_test());
    }
    if args.len() >= 3 && args[1] == "--inspect-iso" {
        std::process::exit(run_inspect_cli(&args[2]));
    }
    let init_iso = args.get(1).filter(|s| !s.starts_with("--")).cloned();
    ui_main::run_app(init_iso);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn test_embedded_icons_all_27_present() {
        for entry in models::OS_CATALOG {
            let bytes = icons::get_embedded_ico_bytes(entry.id).expect(&format!("missing rcdata for {}", entry.id));
            assert!(bytes.len() > 100, "empty icon for {}", entry.id);
            assert_eq!(&bytes[0..4], &[0, 0, 1, 0], "invalid ICO header for {}", entry.id);
        }
    }

    #[test]
    fn test_autorun_amd64_priority() {
        let inf = "; comment\n[AutoRun]\nicon=sources\\SetupError.exe,0\n[AutoRun.Amd64]\nicon=setup.exe,0\n";
        assert_eq!(icons::parse_autorun_icon_ref(inf).as_deref(), Some("setup.exe"));
    }

    #[test]
    fn test_icns_png_parser() {
        let png = b"\x89PNG\r\n\x1a\nfake_png_payload_12345";
        let elem_len = (8 + png.len()) as u32;
        let total = 8 + elem_len;
        let mut buf = Vec::new();
        buf.extend_from_slice(b"icns");
        buf.extend_from_slice(&total.to_be_bytes());
        buf.extend_from_slice(b"ic08");
        buf.extend_from_slice(&elem_len.to_be_bytes());
        buf.extend_from_slice(png);
        assert_eq!(icons::parse_icns_png_payload(&buf).as_deref(), Some(&png[..]));
    }

    #[test]
    fn test_cng_parallel_hashing_known_sha256() {
        let p = win32::portable_data_dir().join("ut_abc.bin");
        fs::write(&p, b"abc").unwrap();
        let hb = crypto_hash::compute_hashes_parallel(&p.to_string_lossy(), Arc::new(AtomicBool::new(false)), |_, _| {}).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(hb.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hb.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hb.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hb.match_hex("BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"), Some("SHA-256"));
    }

    #[test]
    fn test_ext2_builder_magic_and_conf() {
        let p = win32::portable_data_dir().join("ut_ext2.img");
        ext2_builder::create_ext2_image(&p, 8, "persistence", true, &Arc::new(AtomicBool::new(false))).unwrap();
        let data = fs::read(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(data.len(), 8 * 1024 * 1024);
        assert_eq!(u16::from_le_bytes([data[1080], data[1081]]), 0xEF53);
        let text = String::from_utf8_lossy(&data);
        assert!(text.contains("persistence.conf"));
        assert!(text.contains("/ union\n"));
    }

    #[test]
    fn test_wue_xml_contains_all_bypasses() {
        let mut o = models::WueOptions::default_rufus("Omkar".into());
        o.bypass_nro = true;
        o.create_local = true;
        o.disable_telemetry = true;
        o.disable_bitlocker = true;
        let xml = wue::generate_autounattend_xml(&o);
        for k in ["BypassTPMCheck", "BypassSecureBootCheck", "BypassRAMCheck", "BypassNRO", "AllowTelemetry", "PreventDeviceEncryption", "<Name>Omkar</Name>"] {
            assert!(xml.contains(k), "missing {}", k);
        }
    }

    #[test]
    fn test_gpt_crc32_and_corrupt_primary_detection() {
        let sec = 512usize;
        let total_lbas = 200u64;
        let mut img = vec![0u8; total_lbas as usize * sec];
        // Protective MBR
        img[446 + 4] = 0xEE;
        img[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
        img[446 + 12..446 + 16].copy_from_slice(&((total_lbas - 1) as u32).to_le_bytes());
        img[510] = 0x55;
        img[511] = 0xAA;
        // Partition entries (128 entries * 128 bytes = 16384 = 32 LBAs)
        let mut arr = vec![0u8; 32 * sec];
        let esp_guid: [u8; 16] = [0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b];
        arr[0..16].copy_from_slice(&esp_guid);
        arr[32..40].copy_from_slice(&40u64.to_le_bytes());
        arr[40..48].copy_from_slice(&100u64.to_le_bytes());
        let ecrc = win32::crc32(&arr);
        let mk_hdr = |cur: u64, alt: u64, elba: u64| {
            let mut h = vec![0u8; sec];
            h[0..8].copy_from_slice(b"EFI PART");
            h[8..12].copy_from_slice(&0x00010000u32.to_le_bytes());
            h[12..16].copy_from_slice(&92u32.to_le_bytes());
            h[24..32].copy_from_slice(&cur.to_le_bytes());
            h[32..40].copy_from_slice(&alt.to_le_bytes());
            h[72..80].copy_from_slice(&elba.to_le_bytes());
            h[80..84].copy_from_slice(&128u32.to_le_bytes());
            h[84..88].copy_from_slice(&128u32.to_le_bytes());
            h[88..92].copy_from_slice(&ecrc.to_le_bytes());
            let hc = win32::crc32(&h[..92]);
            h[16..20].copy_from_slice(&hc.to_le_bytes());
            h
        };
        img[2 * sec..34 * sec].copy_from_slice(&arr);
        img[sec..2 * sec].copy_from_slice(&mk_hdr(1, total_lbas - 1, 2));
        let bak_elba = total_lbas as usize - 1 - 32;
        img[bak_elba * sec..(bak_elba + 32) * sec].copy_from_slice(&arr);
        img[(total_lbas as usize - 1) * sec..].copy_from_slice(&mk_hdr(total_lbas - 1, 1, bak_elba as u64));

        // Corrupt Primary GPT CRC byte
        img[sec + 18] ^= 0xFF;
        let p = win32::portable_data_dir().join("ut_gpt.img");
        fs::write(&p, &img).unwrap();
        let rep = partition_doctor::inspect_file(&p.to_string_lossy()).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(rep.scheme, "GPT");
        assert!(!rep.primary_gpt_ok);
        assert!(rep.backup_gpt_ok);
        assert!(rep.repair_actions.contains(&"primary-from-backup".to_string()));
        assert_eq!(rep.partitions.len(), 1);
    }

    #[test]
    fn test_imapi2_create_bootable_iso_with_unaligned_boot_img() {
        unsafe { CoInitializeEx(null_mut(), 0x2); }
        assert!(imapi_ffi::is_available(), "IMAPI2 should be available on Windows 11");
        let base = win32::portable_data_dir().join("ut_iso_src");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("HELLO.TXT"), b"BootForge 5.0 Rust+C++ Test").unwrap();
        let boot_file = base.join("boot_unaligned.bin");
        fs::write(&boot_file, vec![0x90u8; 2047]).unwrap(); // intentionally unaligned!
        let out_iso = win32::portable_data_dir().join("ut_out.iso");
        let _ = fs::remove_file(&out_iso);
        let sz = imapi_ffi::create_iso(
            &base.to_string_lossy(),
            &out_iso.to_string_lossy(),
            "BF_RUST_TEST",
            0,
            &boot_file.to_string_lossy(),
            "",
            &mut |_, _, _, _| {},
            &mut |_| {},
        ).expect("IMAPI2FS mastering failed");
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_file(&out_iso);
        assert!(sz > 32768);
    }

    #[test]
    fn test_real_tiny11_iso_inspect_and_icon_extract() {
        let iso = r"C:\Users\Omkar\Downloads\tiny11 26h2 beta 1.iso";
        if !std::path::Path::new(iso).is_file() { return; }
        let info = iso_inspector::inspect_image_file(iso, true).expect("tiny11 inspect failed");
        assert_eq!(info.os_id, "windows11");
        assert!(info.has_large_wim_or_esd);
        assert!(info.supports_wue);
        assert!(info.embedded_icon.found, "should extract autorun.inf [AutoRun.Amd64] icon");
        println!("TINY11_ICON={} | LABEL={}", info.embedded_icon.source_label, info.recommended_label);
    }

    #[test]
    fn test_diskpart_script_no_shrink_and_dual_uefi_math() {
        // Exact TOSHIBA TransMemory 7.27 GB size (7,803,174,912 bytes = 7441 MB)
        let script = hardware::build_diskpart_script(
            3, 7_803_174_912, "GPT", "NTFS", "Windows 11 Tiny 26H2",
            0, true, true, 0, 'J', Some('Z'), None,
        ).expect("dual UEFI diskpart script failed");
        assert!(!script.to_lowercase().contains("shrink"), "must never use shrink on RAW partition!");
        assert!(script.contains("create partition primary size=6409"), "expected exact 6409 MB main partition: {}", script);
        assert!(script.contains("format fs=ntfs label=\"Windows 11 Tiny 26H2\" quick"));
        assert!(script.contains("assign letter=J"));
        assert!(script.contains("format fs=fat32 label=\"EFI_BOOT\" quick"));
        assert!(script.contains("assign letter=Z"));
        assert!(script.contains("rescan\r\nexit"));
    }

    #[test]
    fn test_multires_logo_conversion_and_cache_busting_apply() {
        let dir = win32::portable_data_dir().join("ut_logo_dir");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Minimal 1x1 valid PNG (non-standard icon size) -> must become multi-res 5-frame ICO (16/32/48/64/256)
        let png_src = dir.join("test_logo.png");
        let png_bytes: &[u8] = &[
            0x89,0x50,0x4E,0x47,0x0D,0x0A,0x1A,0x0A,0x00,0x00,0x00,0x0D,0x49,0x48,0x44,0x52,
            0x00,0x00,0x00,0x01,0x00,0x00,0x00,0x01,0x08,0x06,0x00,0x00,0x00,0x1F,0x15,0xC4,
            0x89,0x00,0x00,0x00,0x0D,0x49,0x44,0x41,0x54,0x78,0x9C,0x63,0xF8,0xCF,0xC0,0xF0,
            0x1F,0x00,0x05,0x00,0x01,0xFF,0x89,0x99,0x3D,0x1D,0x00,0x00,0x00,0x00,0x49,0x45,
            0x4E,0x44,0xAE,0x42,0x60,0x82,
        ];
        fs::write(&png_src, png_bytes).unwrap();
        let ico_out = dir.join("out_multi.ico");
        assert!(icons::convert_any_to_ico(&png_src, &ico_out), "PNG->multi-res ICO failed");
        let ico_data = fs::read(&ico_out).unwrap();
        let count = u16::from_le_bytes([ico_data[4], ico_data[5]]);
        assert_eq!(count, 5, "expected 5 icon frames (16,32,48,64,256)");
        assert!(!icons::load_hicon_from_file(&ico_out.to_string_lossy(), 32).is_null());

        // Verify cache-busting apply deletes stale bootforge_os.ico & writes autorun.inf with ,0
        let target = dir.join("usb_sim");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("bootforge_os.ico"), b"stale").unwrap();
        let name = icons::apply_icon_to_directory(&target, "windows11", "TestOS", &ico_out.to_string_lossy(), false).unwrap();
        assert!(name.starts_with("bootforge_") && name.ends_with(".ico"));
        assert!(!target.join("bootforge_os.ico").exists(), "stale icon should be removed");
        let inf = fs::read_to_string(target.join("autorun.inf")).unwrap();
        assert!(inf.contains(&format!("icon={},0", name)), "autorun.inf missing cache-busted icon: {}", inf);
        assert!(inf.contains("label=TestOS"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_bios_id_mbr_sector_assembly_and_preservation() {
        let mut orig = [0u8; 512];
        orig[440..444].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]); // Disk signature
        orig[446] = 0x80; // Active flag on partition 1
        orig[446 + 4] = 0x07; // NTFS
        orig[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
        orig[510] = 0x55;
        orig[511] = 0xAA;
        let patched = hardware::build_bios_id_mbr_sector(&orig, 0x81).expect("MBR BIOS ID 0x81 failed");
        assert_eq!(&patched[0x1E..0x20], &[0xB2, 0x81], "mov dl, 0x81 missing at 0x061E");
        assert_eq!(&patched[0x53..0x55], &[0xB2, 0x81], "restore mov dl, 0x81 missing before VBR jump");
        assert_eq!(patched[0x60], 0x10, "DAP size byte invalid");
        assert_eq!(&patched[440..512], &orig[440..512], "disk sig/partition table/0x55AA must be preserved!");
        assert!(hardware::build_bios_id_mbr_sector(&orig, 0x00).is_err(), "invalid floppy BIOS ID must be rejected");
    }

    #[test]
    fn test_compat_matrix_universal_vs_ntfs_vs_gpt_bios() {
        let mut img = models::ImageInfo::default();
        img.os_id = "windows11".into();
        img.boot_bios = true;
        img.boot_uefi = true;
        img.has_large_wim_or_esd = true;
        img.efi_sig = boot_compat::EfiSigInfo {
            present: true,
            signed_valid: true,
            signer: "Microsoft Windows Production PCA 2011".into(),
            ca_hint: "MS PCA 2011".into(),
            has_x64: true,
            has_ia32: false,
            has_aa64: false,
            has_shim: false,
        };
        let u = boot_compat::evaluate_compat_matrix(Some(&img), "MBR", "BIOS_UEFI", "NTFS", 8 * 1024 * 1024 * 1024);
        assert!(u.bios_ok && u.uefi_ok && u.secure_boot_ok && u.level == 0, "expected green Universal Direct NTFS for >4GB ESD: {:?}", u);

        let f = boot_compat::evaluate_compat_matrix(Some(&img), "MBR", "BIOS_UEFI", "FAT32", 8 * 1024 * 1024 * 1024);
        assert!(f.bios_ok && f.uefi_ok && f.level == 1, "expected amber warning for slow FAT32 ESD split: {:?}", f);

        let g = boot_compat::evaluate_compat_matrix(Some(&img), "GPT", "BIOS", "NTFS", 8 * 1024 * 1024 * 1024);
        assert!(!g.bios_ok && !g.uefi_ok && g.level == 2, "GPT + BIOS-only must be red: {:?}", g);
    }

    #[test]
    fn test_real_tiny11_efi_signature_detected() {
        let iso = r"C:\Users\Omkar\Downloads\tiny11 26h2 beta 1.iso";
        if !std::path::Path::new(iso).is_file() { return; }
        let arch = udf_reader::IsoArchive::open(iso).expect("zero-mount UDF open failed");
        assert!(arch.is_udf, "tiny11 must parse directly as UDF 1.02 with zero virtual mount!");
        assert!(arch.entries.len() > 500, "expected >500 UDF entries, got {}", arch.entries.len());
        assert!(arch.find("autorun.inf").is_some());
        assert!(arch.find("sources/install.esd").is_some());
        let info = iso_inspector::inspect_image_file(iso, false).expect("tiny11 inspect failed");
        assert!(info.efi_sig.present && info.efi_sig.has_x64, "BOOTX64.EFI should be present in tiny11 ISO");
        println!("ZERO_MOUNT_UDF entries={} vol='{}' sig={} ca='{}'", arch.entries.len(), arch.volume_id, info.efi_sig.signed_valid, info.efi_sig.ca_hint);
    }

    #[test]
    fn test_native_win32_mbr_and_gpt_builders_pass_doctor() {
        let total_lbas: u64 = 16384;
        // 1. MBR
        let mbr = hardware::build_clean_mbr_sector(total_lbas, "FAT32", 0x1234ABCD);
        let mut mbr_disk = vec![0u8; total_lbas as usize * 512];
        mbr_disk[..512].copy_from_slice(&mbr);
        let rep_mbr = partition_doctor::parse_partition_report(
            &mut |off, len| Ok(mbr_disk[off as usize..off as usize + len].to_vec()),
            total_lbas * 512, 512,
        );
        assert_eq!(rep_mbr.scheme, "MBR");
        assert!(rep_mbr.mbr_sig_ok);
        assert_eq!(rep_mbr.partitions.len(), 1);
        assert!(rep_mbr.partitions[0].active);
        assert_eq!(rep_mbr.partitions[0].start_lba, 2048);
        assert!(rep_mbr.partitions[0].aligned_4k);

        // 2. GPT
        let (pmbr, phdr, arr, bhdr) = hardware::build_clean_gpt_layout(total_lbas, 512, 0xCAFEBABE_12345678);
        let mut disk = vec![0u8; total_lbas as usize * 512];
        disk[0..512].copy_from_slice(&pmbr);
        disk[512..1024].copy_from_slice(&phdr);
        disk[1024..1024 + arr.len()].copy_from_slice(&arr);
        let bak_elba = (total_lbas as usize - 1) - (arr.len() / 512);
        disk[bak_elba * 512..bak_elba * 512 + arr.len()].copy_from_slice(&arr);
        disk[(total_lbas as usize - 1) * 512..].copy_from_slice(&bhdr);
        let rep_gpt = partition_doctor::parse_partition_report(
            &mut |off, len| Ok(disk[off as usize..off as usize + len].to_vec()),
            total_lbas * 512, 512,
        );
        assert_eq!(rep_gpt.scheme, "GPT");
        assert!(rep_gpt.primary_gpt_ok && rep_gpt.backup_gpt_ok);
        assert_eq!(rep_gpt.partitions.len(), 1);
        assert_eq!(rep_gpt.partitions[0].start_lba, 2048);
        assert!(rep_gpt.partitions[0].aligned_4k);
    }
}
