// ext2_builder.rs — Pure-Rust valid ext2 filesystem builder for Linux live persistence
// Generates `casper-rw` (Ubuntu/Mint/Pop!_OS) and `persistence` (Debian/Kali with `/ union\n`) natively on Windows!

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const BS: usize = 4096;
const INO_SZ: usize = 128;
const BPG: u32 = 32768;

fn dir_entry(ino: u32, name: &str, ftype: u8, forced_len: usize) -> Vec<u8> {
    let nb = name.as_bytes();
    let rlen = if forced_len > 0 { forced_len } else { (8 + nb.len() + 3) & !3 };
    let mut eb = vec![0u8; rlen];
    eb[0..4].copy_from_slice(&ino.to_le_bytes());
    eb[4..6].copy_from_slice(&(rlen as u16).to_le_bytes());
    eb[6] = nb.len() as u8;
    eb[7] = ftype;
    eb[8..8 + nb.len()].copy_from_slice(nb);
    eb
}

fn make_inode(mode: u16, size: u32, links: u16, blk: u32, ts: u32) -> [u8; INO_SZ] {
    let mut b = [0u8; INO_SZ];
    b[0..2].copy_from_slice(&mode.to_le_bytes());
    b[4..8].copy_from_slice(&size.to_le_bytes());
    b[8..12].copy_from_slice(&ts.to_le_bytes());
    b[12..16].copy_from_slice(&ts.to_le_bytes());
    b[16..20].copy_from_slice(&ts.to_le_bytes());
    b[26..28].copy_from_slice(&links.to_le_bytes());
    b[28..32].copy_from_slice(&((BS / 512) as u32).to_le_bytes());
    b[40..44].copy_from_slice(&blk.to_le_bytes());
    b
}

pub fn create_ext2_image(out_path: &Path, size_mb: u32, label: &str, include_persistence_conf: bool, cancel: &Arc<AtomicBool>) -> Result<(), String> {
    if size_mb < 8 { return Err("ext2 persistence image must be >= 8 MB".into()); }
    if let Some(p) = out_path.parent() { let _ = std::fs::create_dir_all(p); }
    let total_bytes = (size_mb as u64) * 1024 * 1024;
    let total_blks = (total_bytes / BS as u64) as u32;
    let num_groups = (total_blks + BPG - 1) / BPG;
    let inos_per_grp = ((total_blks.min(BPG) / 4 + 255) & !255).clamp(256, 8192);
    let ino_tbl_blks = (inos_per_grp * INO_SZ as u32) / BS as u32;
    let total_inos = inos_per_grp * num_groups;
    let gdt_blks = ((num_groups * 32 + BS as u32 - 1) / BS as u32).max(1);
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as u32;
    let used_inos_g0: u32 = if include_persistence_conf { 12 } else { 11 };
    let g0_meta = 1 + gdt_blks + 2 + ino_tbl_blks;
    let g0_extra: u32 = if include_persistence_conf { 3 } else { 2 };

    let mut f = File::create(out_path).map_err(|e| e.to_string())?;
    let zero = vec![0u8; 4 * 1024 * 1024];
    let mut written: u64 = 0;
    while written < total_bytes {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled".into()); }
        let n = ((total_bytes - written) as usize).min(zero.len());
        f.write_all(&zero[..n]).map_err(|e| e.to_string())?;
        written += n as u64;
    }

    let mut free_blks: u32 = 0;
    for g in 0..num_groups {
        let g_blks = BPG.min(total_blks - g * BPG);
        let meta = if g == 0 { 1 + gdt_blks } else { 0 } + 2 + ino_tbl_blks;
        let extra = if g == 0 { g0_extra } else { 0 };
        free_blks += g_blks.saturating_sub(meta + extra);
    }

    let mut sb = [0u8; 1024];
    sb[0..4].copy_from_slice(&total_inos.to_le_bytes());
    sb[4..8].copy_from_slice(&total_blks.to_le_bytes());
    sb[12..16].copy_from_slice(&free_blks.to_le_bytes());
    sb[16..20].copy_from_slice(&(total_inos - used_inos_g0).to_le_bytes());
    sb[24..28].copy_from_slice(&2u32.to_le_bytes());
    sb[28..32].copy_from_slice(&2u32.to_le_bytes());
    sb[32..36].copy_from_slice(&BPG.to_le_bytes());
    sb[36..40].copy_from_slice(&BPG.to_le_bytes());
    sb[40..44].copy_from_slice(&inos_per_grp.to_le_bytes());
    sb[44..48].copy_from_slice(&ts.to_le_bytes());
    sb[48..52].copy_from_slice(&ts.to_le_bytes());
    sb[54..56].copy_from_slice(&65535u16.to_le_bytes());
    sb[56..58].copy_from_slice(&0xEF53u16.to_le_bytes());
    sb[58..60].copy_from_slice(&1u16.to_le_bytes());
    sb[60..62].copy_from_slice(&1u16.to_le_bytes());
    sb[76..80].copy_from_slice(&1u32.to_le_bytes());
    sb[84..88].copy_from_slice(&11u32.to_le_bytes());
    sb[88..90].copy_from_slice(&(INO_SZ as u16).to_le_bytes());
    sb[96..100].copy_from_slice(&2u32.to_le_bytes());
    sb[100..104].copy_from_slice(&1u32.to_le_bytes());
    let lb = label.as_bytes();
    let cl = lb.len().min(16);
    sb[120..120 + cl].copy_from_slice(&lb[..cl]);
    f.seek(SeekFrom::Start(1024)).map_err(|e| e.to_string())?;
    f.write_all(&sb).map_err(|e| e.to_string())?;

    let mut gdt = vec![0u8; gdt_blks as usize * BS];
    let g0_it = 1 + gdt_blks + 2;
    for g in 0..num_groups {
        let gs = g * BPG;
        let g_blks = BPG.min(total_blks - gs);
        let off = if g == 0 { 1 + gdt_blks } else { 0 };
        let bb = gs + off;
        let ib = bb + 1;
        let it = ib + 1;
        let used = off + 2 + ino_tbl_blks + if g == 0 { g0_extra } else { 0 };
        let base = (g * 32) as usize;
        gdt[base..base + 4].copy_from_slice(&bb.to_le_bytes());
        gdt[base + 4..base + 8].copy_from_slice(&ib.to_le_bytes());
        gdt[base + 8..base + 12].copy_from_slice(&it.to_le_bytes());
        gdt[base + 12..base + 14].copy_from_slice(&(g_blks.saturating_sub(used) as u16).to_le_bytes());
        let fin = if g == 0 { inos_per_grp - used_inos_g0 } else { inos_per_grp };
        gdt[base + 14..base + 16].copy_from_slice(&(fin as u16).to_le_bytes());
        gdt[base + 16..base + 18].copy_from_slice(&(if g == 0 { 2u16 } else { 0u16 }).to_le_bytes());

        let mut bbm = vec![0u8; BS];
        for i in 0..used { bbm[(i >> 3) as usize] |= 1 << (i & 7); }
        for i in g_blks..(BS as u32 * 8) { bbm[(i >> 3) as usize] |= 1 << (i & 7); }
        f.seek(SeekFrom::Start(bb as u64 * BS as u64)).map_err(|e| e.to_string())?;
        f.write_all(&bbm).map_err(|e| e.to_string())?;

        let mut ibm = vec![0u8; BS];
        if g == 0 { for i in 0..used_inos_g0 { ibm[(i >> 3) as usize] |= 1 << (i & 7); } }
        for i in inos_per_grp..(BS as u32 * 8) { ibm[(i >> 3) as usize] |= 1 << (i & 7); }
        f.seek(SeekFrom::Start(ib as u64 * BS as u64)).map_err(|e| e.to_string())?;
        f.write_all(&ibm).map_err(|e| e.to_string())?;
    }
    f.seek(SeekFrom::Start(BS as u64)).map_err(|e| e.to_string())?;
    f.write_all(&gdt).map_err(|e| e.to_string())?;

    let pconf = b"/ union\n";
    let it_base = g0_it as u64 * BS as u64;
    f.seek(SeekFrom::Start(it_base + INO_SZ as u64)).map_err(|e| e.to_string())?;
    f.write_all(&make_inode(0x41ED, BS as u32, 3, g0_meta, ts)).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(it_base + 10 * INO_SZ as u64)).map_err(|e| e.to_string())?;
    f.write_all(&make_inode(0x41C0, BS as u32, 2, g0_meta + 1, ts)).map_err(|e| e.to_string())?;
    if include_persistence_conf {
        f.seek(SeekFrom::Start(it_base + 11 * INO_SZ as u64)).map_err(|e| e.to_string())?;
        f.write_all(&make_inode(0x81A4, pconf.len() as u32, 1, g0_meta + 2, ts)).map_err(|e| e.to_string())?;
    }

    let mut root_blk = vec![0u8; BS];
    let e1 = dir_entry(2, ".", 2, 0);
    let e2 = dir_entry(2, "..", 2, 0);
    root_blk[0..e1.len()].copy_from_slice(&e1);
    root_blk[e1.len()..e1.len() + e2.len()].copy_from_slice(&e2);
    let pos = e1.len() + e2.len();
    if include_persistence_conf {
        let e3 = dir_entry(11, "lost+found", 2, 0);
        let e4 = dir_entry(12, "persistence.conf", 1, BS - pos - e3.len());
        root_blk[pos..pos + e3.len()].copy_from_slice(&e3);
        root_blk[pos + e3.len()..pos + e3.len() + e4.len()].copy_from_slice(&e4);
    } else {
        let e3 = dir_entry(11, "lost+found", 2, BS - pos);
        root_blk[pos..pos + e3.len()].copy_from_slice(&e3);
    }
    f.seek(SeekFrom::Start(g0_meta as u64 * BS as u64)).map_err(|e| e.to_string())?;
    f.write_all(&root_blk).map_err(|e| e.to_string())?;

    let mut lf_blk = vec![0u8; BS];
    let l1 = dir_entry(11, ".", 2, 0);
    let l2 = dir_entry(2, "..", 2, BS - l1.len());
    lf_blk[0..l1.len()].copy_from_slice(&l1);
    lf_blk[l1.len()..l1.len() + l2.len()].copy_from_slice(&l2);
    f.seek(SeekFrom::Start((g0_meta + 1) as u64 * BS as u64)).map_err(|e| e.to_string())?;
    f.write_all(&lf_blk).map_err(|e| e.to_string())?;

    if include_persistence_conf {
        let mut pb = vec![0u8; BS];
        pb[..pconf.len()].copy_from_slice(pconf);
        f.seek(SeekFrom::Start((g0_meta + 2) as u64 * BS as u64)).map_err(|e| e.to_string())?;
        f.write_all(&pb).map_err(|e| e.to_string())?;
    }
    f.flush().map_err(|e| e.to_string())?;
    Ok(())
}
