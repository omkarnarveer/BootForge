// partition_doctor.rs — Deep raw MBR/GPT inspection (exact CRC32 validation), lost partition scanner,
// .bfpt binary backup/restore, 1-click GPT/MBR repair (with auto-backup & OS disk block), and CHKDSK.
#![allow(dead_code)]

use crate::hardware::{list_storage_devices, run_tool_streaming, verify_disk_safe};
use crate::models::{LostPartitionHit, PartitionEntryInfo, PartitionReport, StorageDevice};
use crate::win32::{
    crc32, get_disk_size_and_sector, lock_and_dismount_volumes, open_physical_disk, read_raw_at,
    refresh_disk_properties, unlock_volumes, write_raw_exact,
};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const BFPT_MAGIC: &[u8; 8] = b"BFPT0001";

pub fn list_all_disks_with_smart() -> Vec<StorageDevice> {
    list_storage_devices(true, true)
}

fn u16_le(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
fn u32_le(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
fn u64_le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]])
}

fn guid_str(g: &[u8]) -> String {
    if g.len() < 16 { return String::new(); }
    let d1 = u32_le(g, 0);
    let d2 = u16_le(g, 4);
    let d3 = u16_le(g, 6);
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        d1, d2, d3, g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}

fn gpt_type_label(g: &str) -> &'static str {
    match g {
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" => "EFI System (ESP)",
        "e3c9e316-0b5c-4db8-817d-f92df00215ae" => "Microsoft Reserved",
        "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7" => "Basic Data",
        "de94bba4-06d1-4d40-a16a-bfd50179d6ac" => "Windows Recovery",
        "0fc63daf-8483-4772-8e79-3d69d8477de4" => "Linux Filesystem",
        "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f" => "Linux Swap",
        "48465300-0000-11aa-aa11-00306543ecac" => "Apple HFS+",
        "7c3457ef-0000-11aa-aa11-00306543ecac" => "Apple APFS",
        "21686148-6449-6e6f-744e-656564454649" => "BIOS Boot",
        _ => "GPT Partition",
    }
}

fn mbr_type_label(t: u8) -> &'static str {
    match t {
        0x07 => "NTFS / exFAT",
        0x0B | 0x0C => "FAT32",
        0x0E | 0x06 => "FAT16",
        0x82 => "Linux Swap",
        0x83 => "Linux",
        0xEF => "EFI System",
        0xEE => "GPT Protective",
        0x27 => "Windows Recovery",
        _ => "Partition",
    }
}

pub fn inspect_disk(disk_index: i32) -> Result<PartitionReport, String> {
    let sh = open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), false)?;
    let (total, sec) = get_disk_size_and_sector(sh.0);
    let mut reader = |off: u64, len: usize| read_raw_at(sh.0, off, len, sec);
    Ok(parse_partition_report(&mut reader, total, sec))
}

pub fn inspect_file(path: &str) -> Result<PartitionReport, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let total = f.metadata().map_err(|e| e.to_string())?.len();
    let mut reader = |off: u64, len: usize| {
        f.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; len];
        f.read_exact(&mut buf).map_err(|e| e.to_string())?;
        Ok(buf)
    };
    Ok(parse_partition_report(&mut reader, total, 512))
}

fn verify_gpt_header(
    reader: &mut dyn FnMut(u64, usize) -> Result<Vec<u8>, String>,
    hdr_lba: u64,
    sec: u32,
    total_lbas: u64,
) -> (bool, bool, Vec<u8>, Vec<u8>) {
    let sec_u = sec as u64;
    let hdr = match reader(hdr_lba * sec_u, sec as usize) {
        Ok(h) if h.len() >= 92 && &h[0..8] == b"EFI PART" => h,
        _ => return (false, false, Vec::new(), Vec::new()),
    };
    let hsz = (u32_le(&hdr, 12) as usize).clamp(92, hdr.len());
    let stored_hcrc = u32_le(&hdr, 16);
    let mut zeroed = hdr[..hsz].to_vec();
    zeroed[16..20].copy_from_slice(&[0, 0, 0, 0]);
    let calc_hcrc = crc32(&zeroed);

    let entry_lba = u64_le(&hdr, 72);
    let num_entries = u32_le(&hdr, 80) as usize;
    let entry_sz = u32_le(&hdr, 84) as usize;
    let stored_ecrc = u32_le(&hdr, 88);

    if entry_sz < 128 || num_entries == 0 || num_entries > 1024 {
        return (true, false, hdr, Vec::new());
    }
    let arr_bytes = num_entries * entry_sz;
    if entry_lba + ((arr_bytes as u64 + sec_u - 1) / sec_u) > total_lbas {
        return (true, false, hdr, Vec::new());
    }
    let arr = match reader(entry_lba * sec_u, arr_bytes) {
        Ok(a) if a.len() == arr_bytes => a,
        _ => return (true, false, hdr, Vec::new()),
    };
    let calc_ecrc = crc32(&arr);
    let ok = stored_hcrc == calc_hcrc && stored_ecrc == calc_ecrc;
    (true, ok, hdr, arr)
}

pub fn parse_partition_report(
    reader: &mut dyn FnMut(u64, usize) -> Result<Vec<u8>, String>,
    total_bytes: u64,
    sector_size: u32,
) -> PartitionReport {
    let sec = sector_size.max(512);
    let total_lbas = total_bytes / sec as u64;
    let mut r = PartitionReport {
        scheme: "RAW / Uninitialized".into(),
        total_bytes,
        sector_size: sec,
        total_lbas,
        ..Default::default()
    };

    let Ok(mbr) = reader(0, sec as usize) else {
        r.issues.push(("CRITICAL".into(), "READ_ERR".into(), "Cannot read Sector 0 (MBR).".into()));
        return r;
    };
    if mbr.len() >= 512 {
        r.mbr_sig_ok = mbr[510] == 0x55 && mbr[511] == 0xAA;
    }

    let mut is_protective = false;
    let mut mbr_parts = Vec::new();
    if mbr.len() >= 512 {
        for i in 0..4 {
            let o = 446 + i * 16;
            let ptype = mbr[o + 4];
            if ptype == 0 { continue; }
            if ptype == 0xEE { is_protective = true; }
            let start = u32_le(&mbr, o + 8) as u64;
            let count = u32_le(&mbr, o + 12) as u64;
            if count == 0 { continue; }
            let aligned = (start * sec as u64) % (1024 * 1024) == 0 || (start * sec as u64) % 4096 == 0;
            mbr_parts.push(PartitionEntryInfo {
                index: (i + 1) as u32,
                scheme: "MBR".into(),
                active: mbr[o] == 0x80,
                name: format!("MBR #{}", i + 1),
                type_label: mbr_type_label(ptype).into(),
                start_lba: start,
                end_lba: start + count - 1,
                size_bytes: count * sec as u64,
                aligned_4k: aligned,
            });
        }
    }

    let (p_pres, p_ok, p_hdr, p_arr) = if total_lbas > 34 {
        verify_gpt_header(reader, 1, sec, total_lbas)
    } else {
        (false, false, Vec::new(), Vec::new())
    };
    let (b_pres, b_ok, b_hdr, b_arr) = if total_lbas > 34 {
        verify_gpt_header(reader, total_lbas - 1, sec, total_lbas)
    } else {
        (false, false, Vec::new(), Vec::new())
    };

    r.primary_gpt_present = p_pres;
    r.primary_gpt_ok = p_ok;
    r.backup_gpt_present = b_pres;
    r.backup_gpt_ok = b_ok;

    if p_pres || b_pres || is_protective {
        r.scheme = "GPT".into();
        let (use_hdr, use_arr) = if p_ok { (&p_hdr, &p_arr) } else if b_ok { (&b_hdr, &b_arr) } else if p_pres { (&p_hdr, &p_arr) } else { (&b_hdr, &b_arr) };
        if !use_hdr.is_empty() && !use_arr.is_empty() {
            let num = u32_le(use_hdr, 80) as usize;
            let esz = u32_le(use_hdr, 84) as usize;
            let mut idx = 1u32;
            for i in 0..num {
                let off = i * esz;
                if off + 128 > use_arr.len() { break; }
                let e = &use_arr[off..off + 128];
                if e[0..16].iter().all(|&b| b == 0) { continue; }
                let sl = u64_le(e, 32);
                let el = u64_le(e, 40);
                if el < sl { continue; }
                let name_u16: Vec<u16> = e[56..128].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let nm = String::from_utf16_lossy(&name_u16).trim_end_matches('\0').trim().to_string();
                let g = guid_str(&e[0..16]);
                let aligned = (sl * sec as u64) % 4096 == 0;
                r.partitions.push(PartitionEntryInfo {
                    index: idx,
                    scheme: "GPT".into(),
                    active: false,
                    name: if nm.is_empty() { format!("Partition {}", idx) } else { nm },
                    type_label: gpt_type_label(&g).into(),
                    start_lba: sl,
                    end_lba: el,
                    size_bytes: (el - sl + 1) * sec as u64,
                    aligned_4k: aligned,
                });
                idx += 1;
            }
        }
        if !r.mbr_sig_ok {
            r.issues.push(("CRITICAL".into(), "MBR_SIG".into(), "Protective MBR signature 0x55AA is missing or corrupt.".into()));
            r.repair_actions.push("fix-mbr-sig".into());
        }
        if !p_ok && b_ok {
            r.issues.push(("CRITICAL".into(), "GPT_PRI".into(), "Primary GPT header/entries CRC32 corrupt — Backup GPT is healthy and can restore it!".into()));
            r.repair_actions.push("primary-from-backup".into());
        } else if p_ok && !b_ok {
            r.issues.push(("WARN".into(), "GPT_BAK".into(), "Backup GPT header/entries missing or corrupt — Primary GPT is healthy and can rebuild it.".into()));
            r.repair_actions.push("backup-from-primary".into());
        } else if !p_ok && !b_ok {
            r.issues.push(("CRITICAL".into(), "GPT_BOTH".into(), "Both Primary and Backup GPT headers failed CRC32 verification.".into()));
        }
    } else if !mbr_parts.is_empty() {
        r.scheme = "MBR".into();
        r.partitions = mbr_parts;
        if !r.mbr_sig_ok {
            r.issues.push(("CRITICAL".into(), "MBR_SIG".into(), "MBR boot signature 0x55AA missing.".into()));
            r.repair_actions.push("fix-mbr-sig".into());
        }
    } else if !r.mbr_sig_ok {
        r.issues.push(("WARN".into(), "NO_SIG".into(), "No valid MBR (0x55AA) or GPT table detected — try Lost Partition Scan.".into()));
        r.repair_actions.push("fix-mbr-sig".into());
    }

    // Check overlap, bounds, and 4K alignment
    let mut sorted = r.partitions.clone();
    sorted.sort_by_key(|p| p.start_lba);
    for w in sorted.windows(2) {
        if w[0].end_lba >= w[1].start_lba && w[0].scheme == w[1].scheme {
            r.issues.push(("CRITICAL".into(), "OVERLAP".into(), format!("Partitions '{}' and '{}' overlap!", w[0].name, w[1].name)));
        }
    }
    for p in &r.partitions {
        if p.end_lba >= total_lbas && total_lbas > 0 {
            r.issues.push(("CRITICAL".into(), "BOUNDS".into(), format!("Partition '{}' exceeds physical disk bounds.", p.name)));
        }
        if !p.aligned_4k && p.type_label != "GPT Partition" {
            r.issues.push(("INFO".into(), "ALIGN".into(), format!("Partition '{}' is not 4K-aligned (minor SSD speed impact).", p.name)));
        }
    }
    if r.issues.is_empty() {
        r.issues.push(("OK".into(), "HEALTHY".into(), format!("{} partition table is healthy — all CRC32 & boundary checks passed.", r.scheme)));
    }
    r
}

pub fn scan_lost_partitions<F>(
    disk_index: i32,
    max_scan_gb: u64,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<Vec<LostPartitionHit>, String>
where
    F: FnMut(f64, String),
{
    let sh = open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), false)?;
    let (total, sec) = get_disk_size_and_sector(sh.0);
    let limit = total.min(max_scan_gb.max(1) * 1024 * 1024 * 1024);
    let mut hits = Vec::new();
    let step: u64 = 1024 * 1024; // 1 MB boundary scan
    let mut off: u64 = 0;

    while off + 2048 <= limit {
        if cancel.load(Ordering::Relaxed) { return Err("Scan cancelled.".into()); }
        if let Ok(blk) = read_raw_at(sh.0, off, 2048, sec) {
            if blk.len() >= 1100 {
                if &blk[3..11] == b"NTFS    " {
                    let secs = u64_le(&blk, 40);
                    hits.push(LostPartitionHit { offset: off, lba: off / sec as u64, filesystem: "NTFS".into(), estimated_bytes: secs * sec as u64, label: String::new() });
                } else if &blk[3..11] == b"EXFAT   " {
                    let secs = u64_le(&blk, 72);
                    hits.push(LostPartitionHit { offset: off, lba: off / sec as u64, filesystem: "exFAT".into(), estimated_bytes: secs * sec as u64, label: String::new() });
                } else if &blk[82..90] == b"FAT32   " {
                    let secs = u32_le(&blk, 32) as u64;
                    let lbl = String::from_utf8_lossy(&blk[71..82]).trim().to_string();
                    hits.push(LostPartitionHit { offset: off, lba: off / sec as u64, filesystem: "FAT32".into(), estimated_bytes: secs * sec as u64, label: lbl });
                } else if u16_le(&blk, 1080) == 0xEF53 {
                    let blks = u32_le(&blk, 1028) as u64;
                    let bsz = 1024u64 << u32_le(&blk, 1048).min(4);
                    let lbl = String::from_utf8_lossy(&blk[1144..1160]).trim_end_matches('\0').trim().to_string();
                    hits.push(LostPartitionHit { offset: off, lba: off / sec as u64, filesystem: "ext2/3/4".into(), estimated_bytes: blks * bsz, label: lbl });
                }
            }
        }
        off += step;
        if (off & (64 * 1024 * 1024 - 1)) == 0 || off >= limit {
            on_progress(100.0 * off as f64 / limit.max(1) as f64, format!("Scanning for lost partitions ({} hits)...", hits.len()));
        }
    }
    Ok(hits)
}

pub fn backup_table(disk_index: i32, out_path: &str) -> Result<(), String> {
    let sh = open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), false)?;
    let (total, sec) = get_disk_size_and_sector(sh.0);
    let pri_len = (34 * sec) as usize;
    let bak_len = (33 * sec) as usize;
    let pri = read_raw_at(sh.0, 0, pri_len, sec)?;
    let bak_off = total.saturating_sub(bak_len as u64);
    let bak = if total > (pri_len + bak_len) as u64 { read_raw_at(sh.0, bak_off, bak_len, sec)? } else { vec![0u8; bak_len] };

    if let Some(p) = Path::new(out_path).parent() { let _ = fs::create_dir_all(p); }
    let mut f = File::create(out_path).map_err(|e| e.to_string())?;
    f.write_all(BFPT_MAGIC).map_err(|e| e.to_string())?;
    f.write_all(&total.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&sec.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&(pri.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&(bak.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&pri).map_err(|e| e.to_string())?;
    f.write_all(&bak).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn restore_table(disk_index: i32, backup_path: &str) -> Result<(), String> {
    let dev = verify_disk_safe(disk_index, true)?; // blocks OS/system disk!
    let data = fs::read(backup_path).map_err(|e| e.to_string())?;
    if data.len() < 28 || &data[0..8] != BFPT_MAGIC {
        return Err("Invalid .bfpt partition table backup file.".into());
    }
    let _orig_sz = u64_le(&data, 8);
    let sec = u32_le(&data, 16);
    let pri_len = u32_le(&data, 20) as usize;
    let bak_len = u32_le(&data, 24) as usize;
    if data.len() < 28 + pri_len + bak_len { return Err("Truncated .bfpt backup file.".into()); }
    let pri = &data[28..28 + pri_len];
    let bak = &data[28 + pri_len..28 + pri_len + bak_len];

    let locked = lock_and_dismount_volumes(&dev.drive_letters);
    let sh = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), true) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (total, cur_sec) = get_disk_size_and_sector(sh.0);
    let s = cur_sec.max(sec).max(512);
    let r1 = write_raw_exact(sh.0, 0, pri, s);
    let bak_off = total.saturating_sub(bak.len() as u64);
    let r2 = if total > (pri.len() + bak.len()) as u64 { write_raw_exact(sh.0, bak_off, bak, s) } else { Ok(()) };
    refresh_disk_properties(sh.0);
    drop(sh);
    unlock_volumes(locked);
    r1?; r2?;
    Ok(())
}

pub fn repair_table(disk_index: i32, action: &str, backup_dir: &Path) -> Result<String, String> {
    let dev = verify_disk_safe(disk_index, true)?; // blocks OS/system disk!
    let _ = fs::create_dir_all(backup_dir);
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let auto_bak = backup_dir.join(format!("disk{}_auto_{}.bfpt", disk_index, ts));
    backup_table(disk_index, &auto_bak.to_string_lossy())?;

    let locked = lock_and_dismount_volumes(&dev.drive_letters);
    let sh = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), true) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (total, sec) = get_disk_size_and_sector(sh.0);
    let sec_u = sec as u64;
    let total_lbas = total / sec_u;

    let msg = match action {
        "fix-mbr-sig" => {
            let mut mbr = read_raw_at(sh.0, 0, sec as usize, sec)?;
            mbr[510] = 0x55; mbr[511] = 0xAA;
            write_raw_exact(sh.0, 0, &mbr, sec)?;
            "Restored MBR boot signature 0x55AA.".to_string()
        }
        "primary-from-backup" => {
            let (bp, bok, bhdr, barr) = verify_gpt_header(&mut |o, l| read_raw_at(sh.0, o, l, sec), total_lbas - 1, sec, total_lbas);
            if !bp || !bok { drop(sh); unlock_volumes(locked); return Err("Backup GPT is not valid — cannot restore Primary GPT.".into()); }
            let mut new_hdr = bhdr.clone();
            new_hdr[24..32].copy_from_slice(&1u64.to_le_bytes());              // currentLBA = 1
            new_hdr[32..40].copy_from_slice(&(total_lbas - 1).to_le_bytes()); // alternateLBA
            new_hdr[72..80].copy_from_slice(&2u64.to_le_bytes());              // entries start at LBA 2
            new_hdr[16..20].copy_from_slice(&[0, 0, 0, 0]);
            let hsz = (u32_le(&new_hdr, 12) as usize).clamp(92, new_hdr.len());
            let hc = crc32(&new_hdr[..hsz]);
            new_hdr[16..20].copy_from_slice(&hc.to_le_bytes());
            write_raw_exact(sh.0, 2 * sec_u, &barr, sec)?;
            write_raw_exact(sh.0, sec_u, &new_hdr, sec)?;
            "Rebuilt Primary GPT (LBA 1..33) from healthy Backup GPT!".to_string()
        }
        "backup-from-primary" => {
            let (pp, pok, phdr, parr) = verify_gpt_header(&mut |o, l| read_raw_at(sh.0, o, l, sec), 1, sec, total_lbas);
            if !pp || !pok { drop(sh); unlock_volumes(locked); return Err("Primary GPT is not valid — cannot rebuild Backup GPT.".into()); }
            let arr_lbas = (parr.len() as u64 + sec_u - 1) / sec_u;
            let bak_entry_lba = total_lbas - 1 - arr_lbas;
            let mut new_hdr = phdr.clone();
            new_hdr[24..32].copy_from_slice(&(total_lbas - 1).to_le_bytes());
            new_hdr[32..40].copy_from_slice(&1u64.to_le_bytes());
            new_hdr[72..80].copy_from_slice(&bak_entry_lba.to_le_bytes());
            new_hdr[16..20].copy_from_slice(&[0, 0, 0, 0]);
            let hsz = (u32_le(&new_hdr, 12) as usize).clamp(92, new_hdr.len());
            let hc = crc32(&new_hdr[..hsz]);
            new_hdr[16..20].copy_from_slice(&hc.to_le_bytes());
            write_raw_exact(sh.0, bak_entry_lba * sec_u, &parr, sec)?;
            write_raw_exact(sh.0, (total_lbas - 1) * sec_u, &new_hdr, sec)?;
            "Rebuilt Backup GPT from healthy Primary GPT!".to_string()
        }
        other => { drop(sh); unlock_volumes(locked); return Err(format!("Unknown repair action: {}", other)); }
    };
    refresh_disk_properties(sh.0);
    drop(sh);
    unlock_volumes(locked);
    Ok(format!("{} (Auto-backup saved: {})", msg, auto_bak.display()))
}

pub fn run_chkdsk<F>(drive_letter: &str, fix: bool, on_line: F) -> Result<i32, String>
where
    F: FnMut(String),
{
    let lt: String = drive_letter.trim().trim_end_matches(|c| c == '\\' || c == ':').to_uppercase().chars().take(1).collect();
    if lt.is_empty() { return Err("Invalid drive letter.".into()); }
    let vol = format!("{}:", lt);
    let cancel = Arc::new(AtomicBool::new(false));
    let _ = cancel.load(Ordering::Relaxed);
    let args: Vec<&str> = if fix { vec![&vol, "/f"] } else { vec![&vol, "/scan"] };
    run_tool_streaming("chkdsk.exe", &args, &cancel, on_line)
}
