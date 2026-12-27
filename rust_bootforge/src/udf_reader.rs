// udf_reader.rs — Zero-mount pure-Rust ECMA-167 / OSTA UDF 1.02 + ISO 9660 direct image reader
// Reads Windows 10/11/tiny11 UDF ISOs and Linux ISO 9660 images directly from disk
// without EVER calling Windows Mount-DiskImage or creating virtual DVD drive letters!
#![allow(dead_code)]

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

const SEC: u64 = 2048;

#[derive(Clone, Debug)]
pub struct ArchiveEntry {
    pub path_lower: String, // forward-slash lowercase relative path, e.g. "efi/boot/bootx64.efi"
    pub rel_path: String,   // original casing with '/', e.g. "EFI/BOOT/BOOTX64.EFI"
    pub size: u64,
    pub is_dir: bool,
    // UDF metadata
    udf_icb_lbn: u32,
    udf_part_start: u32,
    udf_block_size: u32,
    // ISO 9660 metadata
    iso_lba: u32,
    is_udf: bool,
}

pub struct IsoArchive {
    file: File,
    file_len: u64,
    pub is_udf: bool,
    pub volume_id: String,
    pub entries: Vec<ArchiveEntry>,
    by_lower: HashMap<String, usize>,
}

fn u16_le(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
fn u32_le(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
fn u64_le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]])
}

// Decode OSTA UDF CS0 compressed unicode string (used for volume IDs and file identifiers)
fn decode_osta_chars(raw: &[u8]) -> String {
    if raw.is_empty() { return String::new(); }
    match raw[0] {
        8 => raw[1..].iter().map(|&c| c as char).collect(),
        16 => {
            let mut u16s = Vec::with_capacity((raw.len() - 1) / 2);
            let mut i = 1;
            while i + 1 < raw.len() {
                u16s.push(u16::from_be_bytes([raw[i], raw[i + 1]]));
                i += 2;
            }
            String::from_utf16_lossy(&u16s).to_string()
        }
        _ => String::from_utf8_lossy(raw).to_string(),
    }
}

fn decode_dstring(raw: &[u8]) -> String {
    if raw.is_empty() { return String::new(); }
    let len = *raw.last().unwrap() as usize;
    let end = len.min(raw.len() - 1);
    decode_osta_chars(&raw[..end]).trim().to_string()
}

fn read_at(f: &mut File, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; len];
    let mut got = 0usize;
    while got < len {
        match f.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) => return Err(e.to_string()),
        }
    }
    buf.truncate(got);
    Ok(buf)
}

#[derive(Clone)]
enum Extent {
    Recorded { offset: u64, len: u64 },
    Zero { len: u64 },
}

fn parse_udf_fe_extents(
    f: &mut File,
    icb_lbn: u32,
    part_start: u32,
    block_size: u32,
) -> Result<(bool, u64, Vec<Extent>, Option<Vec<u8>>), String> {
    let bs = block_size.max(512) as u64;
    let fe_off = (part_start as u64 + icb_lbn as u64) * bs;
    let fe = read_at(f, fe_off, bs as usize)?;
    if fe.len() < 176 { return Err("Truncated UDF File Entry".into()); }
    let tag = u16_le(&fe, 0);
    let (ea_len, ad_len, ad_off) = if tag == 261 {
        (u32_le(&fe, 168) as usize, u32_le(&fe, 172) as usize, 176usize)
    } else if tag == 266 {
        if fe.len() < 216 { return Err("Truncated UDF Extended File Entry".into()); }
        (u32_le(&fe, 208) as usize, u32_le(&fe, 212) as usize, 216usize)
    } else {
        return Err(format!("Unexpected UDF FE tag {}", tag));
    };

    let file_type = fe[27];
    let is_dir = file_type == 4;
    let info_len = u64_le(&fe, 56);
    let icb_flags = u16_le(&fe, 34);
    let ad_type = icb_flags & 0x0007;

    let start = ad_off.saturating_add(ea_len);
    let end = start.saturating_add(ad_len).min(fe.len());
    let ad_bytes = if start <= fe.len() { fe[start..end].to_vec() } else { Vec::new() };

    if ad_type == 3 {
        // Inline data embedded right inside File Entry
        let take = (info_len as usize).min(ad_bytes.len());
        return Ok((is_dir, info_len, Vec::new(), Some(ad_bytes[..take].to_vec())));
    }

    let mut extents = Vec::<Extent>::new();
    let mut cur_ad = ad_bytes;
    let mut depth = 0u32;

    while !cur_ad.is_empty() && depth < 16 {
        depth += 1;
        let mut next_ad: Option<Vec<u8>> = None;
        if ad_type == 0 {
            // Short AD: 8 bytes (len: u32, pos: u32)
            let mut p = 0usize;
            while p + 8 <= cur_ad.len() {
                let raw_len = u32_le(&cur_ad, p);
                let pos = u32_le(&cur_ad, p + 4);
                p += 8;
                let etype = raw_len >> 30;
                let elen = (raw_len & 0x3FFF_FFFF) as u64;
                if elen == 0 { continue; }
                match etype {
                    0 => extents.push(Extent::Recorded { offset: (part_start as u64 + pos as u64) * bs, len: elen }),
                    1 | 2 => extents.push(Extent::Zero { len: elen }),
                    3 => {
                        next_ad = Some(read_at(f, (part_start as u64 + pos as u64) * bs, elen as usize)?);
                        break;
                    }
                    _ => {}
                }
            }
        } else if ad_type == 1 {
            // Long AD: 16 bytes (len: u32, lbn: u32, part_ref: u16, impl: 6B)
            let mut p = 0usize;
            while p + 16 <= cur_ad.len() {
                let raw_len = u32_le(&cur_ad, p);
                let lbn = u32_le(&cur_ad, p + 4);
                p += 16;
                let etype = raw_len >> 30;
                let elen = (raw_len & 0x3FFF_FFFF) as u64;
                if elen == 0 { continue; }
                match etype {
                    0 => extents.push(Extent::Recorded { offset: (part_start as u64 + lbn as u64) * bs, len: elen }),
                    1 | 2 => extents.push(Extent::Zero { len: elen }),
                    3 => {
                        next_ad = Some(read_at(f, (part_start as u64 + lbn as u64) * bs, elen as usize)?);
                        break;
                    }
                    _ => {}
                }
            }
        } else {
            return Err(format!("Unsupported UDF allocation descriptor type {}", ad_type));
        }
        cur_ad = next_ad.unwrap_or_default();
    }
    Ok((is_dir, info_len, extents, None))
}

fn read_udf_entry_to_vec(
    f: &mut File,
    icb_lbn: u32,
    part_start: u32,
    block_size: u32,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let (_, info_len, extents, inline) = parse_udf_fe_extents(f, icb_lbn, part_start, block_size)?;
    if let Some(data) = inline {
        return Ok(data.into_iter().take(max_bytes).collect());
    }
    let want = (info_len as usize).min(max_bytes);
    let mut out = Vec::with_capacity(want);
    for ex in extents {
        if out.len() >= want { break; }
        let rem = want - out.len();
        match ex {
            Extent::Zero { len } => {
                let take = (len as usize).min(rem);
                out.resize(out.len() + take, 0);
            }
            Extent::Recorded { offset, len } => {
                let take = (len as usize).min(rem);
                let chunk = read_at(f, offset, take)?;
                out.extend_from_slice(&chunk);
            }
        }
    }
    Ok(out)
}

fn walk_udf_dir(
    f: &mut File,
    dir_icb_lbn: u32,
    part_start: u32,
    block_size: u32,
    prefix: &str,
    depth: u32,
    out: &mut Vec<ArchiveEntry>,
) -> Result<(), String> {
    if depth > 16 || out.len() >= 25_000 { return Ok(()); }
    let data = read_udf_entry_to_vec(f, dir_icb_lbn, part_start, block_size, 16 * 1024 * 1024)?;
    let mut pos = 0usize;
    while pos + 38 <= data.len() {
        let tag = u16_le(&data, pos);
        if tag != 257 { break; } // File Identifier Descriptor
        let fchars = data[pos + 18];
        let l_fi = data[pos + 19] as usize;
        let child_lbn = u32_le(&data, pos + 24);
        let l_iu = u16_le(&data, pos + 36) as usize;
        let rec_len = (38 + l_iu + l_fi + 3) & !3;
        if pos + rec_len > data.len() { break; }
        let fi_start = pos + 38 + l_iu;
        let fi_bytes = &data[fi_start..fi_start + l_fi];
        pos += rec_len;

        // Skip parent ("..") and deleted entries
        if (fchars & 0x08) != 0 || (fchars & 0x04) != 0 || l_fi == 0 {
            continue;
        }
        let name = decode_osta_chars(fi_bytes);
        if name.is_empty() || name == "." || name == ".." { continue; }
        let rel = if prefix.is_empty() { name } else { format!("{}/{}", prefix, name) };
        let is_dir = (fchars & 0x02) != 0;

        if is_dir {
            out.push(ArchiveEntry {
                path_lower: rel.to_lowercase(),
                rel_path: rel.clone(),
                size: 0,
                is_dir: true,
                udf_icb_lbn: child_lbn,
                udf_part_start: part_start,
                udf_block_size: block_size,
                iso_lba: 0,
                is_udf: true,
            });
            let _ = walk_udf_dir(f, child_lbn, part_start, block_size, &rel, depth + 1, out);
        } else {
            let sz = parse_udf_fe_extents(f, child_lbn, part_start, block_size)
                .map(|(_, ilen, _, _)| ilen)
                .unwrap_or(0);
            out.push(ArchiveEntry {
                path_lower: rel.to_lowercase(),
                rel_path: rel,
                size: sz,
                is_dir: false,
                udf_icb_lbn: child_lbn,
                udf_part_start: part_start,
                udf_block_size: block_size,
                iso_lba: 0,
                is_udf: true,
            });
        }
    }
    Ok(())
}

fn try_open_udf(f: &mut File, file_len: u64) -> Result<(String, Vec<ArchiveEntry>), String> {
    // Check Anchor Volume Descriptor Pointer at sector 256 (or last sector fallback)
    let mut avdp = read_at(f, 256 * SEC, SEC as usize)?;
    if avdp.len() < 24 || u16_le(&avdp, 0) != 2 {
        let last_sec = (file_len / SEC).saturating_sub(1);
        avdp = read_at(f, last_sec * SEC, SEC as usize)?;
        if avdp.len() < 24 || u16_le(&avdp, 0) != 2 {
            return Err("No UDF AVDP anchor".into());
        }
    }
    let mvds_len = u32_le(&avdp, 16) as u64;
    let mvds_loc = u32_le(&avdp, 20) as u64;
    let n_secs = (mvds_len / SEC).clamp(1, 64);

    let mut vol_id = String::new();
    let mut part_start: Option<u32> = None;
    let mut block_size: u32 = 2048;
    let mut fsd_lbn: Option<u32> = None;

    for i in 0..n_secs {
        let sec = read_at(f, (mvds_loc + i) * SEC, SEC as usize)?;
        if sec.len() < 512 { break; }
        match u16_le(&sec, 0) {
            8 => break, // Terminating Descriptor
            1 => {
                // Primary Volume Descriptor -> Volume Identifier at offset 24 (32 bytes dstring)
                let v = decode_dstring(&sec[24..56]);
                if !v.is_empty() { vol_id = v; }
            }
            5 => {
                // Partition Descriptor -> Starting Location at offset 188
                if part_start.is_none() {
                    part_start = Some(u32_le(&sec, 188));
                }
            }
            6 => {
                // Logical Volume Descriptor -> block size at 212, FSD long_ad at 248 (lbn at 252)
                let bs = u32_le(&sec, 212);
                if (512..=4096).contains(&bs) { block_size = bs; }
                let lv = decode_dstring(&sec[84..212]);
                if vol_id.is_empty() && !lv.is_empty() { vol_id = lv; }
                fsd_lbn = Some(u32_le(&sec, 252));
            }
            _ => {}
        }
    }

    let pstart = part_start.ok_or_else(|| "UDF Partition Descriptor missing".to_string())?;
    let flbn = fsd_lbn.ok_or_else(|| "UDF File Set Descriptor missing".to_string())?;
    let bs = block_size as u64;
    let fsd = read_at(f, (pstart as u64 + flbn as u64) * bs, bs as usize)?;
    if fsd.len() < 416 || u16_le(&fsd, 0) != 256 {
        return Err("Invalid UDF File Set Descriptor".into());
    }
    let root_icb_lbn = u32_le(&fsd, 404); // long_ad at 400 -> lbn at 404

    let mut entries = Vec::new();
    walk_udf_dir(f, root_icb_lbn, pstart, block_size, "", 0, &mut entries)?;
    if entries.is_empty() {
        return Err("UDF root directory empty".into());
    }
    Ok((vol_id, entries))
}

fn try_open_iso9660(f: &mut File, file_len: u64) -> Result<(String, Vec<ArchiveEntry>), String> {
    let mut root_lba = 0u32;
    let mut root_sz = 0u32;
    let mut vol_id = String::new();
    let mut found_pvd = false;
    let mut is_joliet = false;

    for sec in 16u64..64 {
        if (sec + 1) * SEC > file_len { break; }
        let vd = read_at(f, sec * SEC, SEC as usize)?;
        if vd.len() < 190 || &vd[1..6] != b"CD001" { break; }
        match vd[0] {
            255 => break,
            1 if !is_joliet => {
                found_pvd = true;
                vol_id = String::from_utf8_lossy(&vd[40..72]).trim().to_string();
                root_lba = u32_le(&vd, 158);
                root_sz = u32_le(&vd, 166);
            }
            2 => {
                // Prefer Joliet SVD (UTF-16BE filenames) when present!
                let esc = &vd[88..91];
                if esc == b"%/@" || esc == b"%/C" || esc == b"%/E" {
                    found_pvd = true;
                    is_joliet = true;
                    let u16s: Vec<u16> = vd[40..72].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                    let jv = String::from_utf16_lossy(&u16s).trim().to_string();
                    if !jv.is_empty() { vol_id = jv; }
                    root_lba = u32_le(&vd, 158);
                    root_sz = u32_le(&vd, 166);
                }
            }
            _ => {}
        }
    }
    if !found_pvd || root_lba == 0 {
        return Err("Not a valid ISO 9660 image".into());
    }

    fn walk(f: &mut File, lba: u32, sz: u32, prefix: &str, depth: u32, joliet: bool, file_len: u64, out: &mut Vec<ArchiveEntry>) {
        if depth > 16 || out.len() >= 25_000 { return; }
        let off = lba as u64 * SEC;
        if off >= file_len { return; }
        let rlen = (sz as u64).min(file_len - off).min(8 * 1024 * 1024) as usize;
        let Ok(data) = read_at(f, off, rlen) else { return; };
        let mut pos = 0usize;
        while pos < data.len() {
            let rec_len = data[pos] as usize;
            if rec_len == 0 {
                pos = ((pos / SEC as usize) + 1) * SEC as usize;
                continue;
            }
            if pos + rec_len > data.len() || rec_len < 34 { break; }
            let e_lba = u32_le(&data, pos + 2);
            let e_sz = u32_le(&data, pos + 10);
            let flags = data[pos + 25];
            let nlen = data[pos + 32] as usize;
            if pos + 33 + nlen > data.len() { break; }
            let raw = &data[pos + 33..pos + 33 + nlen];
            pos += rec_len;
            if raw == [0] || raw == [1] { continue; }
            let nm = if joliet {
                let u16s: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                String::from_utf16_lossy(&u16s).split(';').next().unwrap_or("").trim_end_matches('.').to_string()
            } else {
                String::from_utf8_lossy(raw).split(';').next().unwrap_or("").trim_end_matches('.').to_string()
            };
            if nm.is_empty() { continue; }
            let rel = if prefix.is_empty() { nm } else { format!("{}/{}", prefix, nm) };
            let is_dir = (flags & 0x02) != 0;
            out.push(ArchiveEntry {
                path_lower: rel.to_lowercase(),
                rel_path: rel.clone(),
                size: if is_dir { 0 } else { e_sz as u64 },
                is_dir,
                udf_icb_lbn: 0,
                udf_part_start: 0,
                udf_block_size: 2048,
                iso_lba: e_lba,
                is_udf: false,
            });
            if is_dir {
                walk(f, e_lba, e_sz, &rel, depth + 1, joliet, file_len, out);
            }
        }
    }

    let mut entries = Vec::new();
    walk(f, root_lba, root_sz, "", 0, is_joliet, file_len, &mut entries);
    Ok((vol_id, entries))
}

impl IsoArchive {
    pub fn open(iso_path: &str) -> Result<Self, String> {
        let mut f = File::open(iso_path).map_err(|e| format!("Cannot open ISO: {}", e))?;
        let file_len = f.metadata().map_err(|e| e.to_string())?.len();
        let (is_udf, volume_id, entries) = match try_open_udf(&mut f, file_len) {
            Ok((v, e)) => (true, v, e),
            Err(_) => {
                let (v, e) = try_open_iso9660(&mut f, file_len)?;
                (false, v, e)
            }
        };
        let mut by_lower = HashMap::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            by_lower.insert(e.path_lower.clone(), i);
        }
        Ok(Self { file: f, file_len, is_udf, volume_id, entries, by_lower })
    }

    pub fn find(&self, rel_path: &str) -> Option<&ArchiveEntry> {
        let key = rel_path.replace('\\', "/").trim_start_matches('/').to_lowercase();
        self.by_lower.get(&key).map(|&i| &self.entries[i])
    }

    pub fn read_file_bytes(&mut self, rel_path: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        let entry = self.find(rel_path).cloned().ok_or_else(|| format!("Entry not found in ISO: {}", rel_path))?;
        if entry.is_dir { return Err("Entry is a directory".into()); }
        if entry.is_udf {
            read_udf_entry_to_vec(&mut self.file, entry.udf_icb_lbn, entry.udf_part_start, entry.udf_block_size, max_bytes)
        } else {
            let take = (entry.size as usize).min(max_bytes);
            read_at(&mut self.file, entry.iso_lba as u64 * SEC, take)
        }
    }

    pub fn extract_file_to_path<F>(
        &mut self,
        rel_path: &str,
        dst_path: &Path,
        cancel: &Arc<AtomicBool>,
        mut on_chunk: F,
    ) -> Result<u64, String>
    where
        F: FnMut(u64),
    {
        let entry = self.find(rel_path).cloned().ok_or_else(|| format!("Entry not found in ISO: {}", rel_path))?;
        if entry.is_dir { return Err("Cannot extract directory as file".into()); }
        if let Some(p) = dst_path.parent() { let _ = fs::create_dir_all(p); }
        if dst_path.exists() {
            crate::win32::set_hidden_readonly(&dst_path.to_string_lossy(), false);
        }
        let mut wf = File::create(dst_path).map_err(|e| format!("Cannot create {}: {}", dst_path.display(), e))?;
        let written = self.stream_entry(&entry, &mut wf, cancel, &mut on_chunk)?;
        let _ = wf.flush();
        Ok(written)
    }

    fn stream_entry<W: Write, F: FnMut(u64)>(
        &mut self,
        entry: &ArchiveEntry,
        w: &mut W,
        cancel: &Arc<AtomicBool>,
        on_chunk: &mut F,
    ) -> Result<u64, String> {
        const BUF_SZ: usize = 4 * 1024 * 1024;
        let mut buf = vec![0u8; BUF_SZ];
        let mut written: u64 = 0;

        if entry.is_udf {
            let (_, info_len, extents, inline) = parse_udf_fe_extents(&mut self.file, entry.udf_icb_lbn, entry.udf_part_start, entry.udf_block_size)?;
            if let Some(data) = inline {
                let take = (info_len as usize).min(data.len());
                w.write_all(&data[..take]).map_err(|e| e.to_string())?;
                on_chunk(take as u64);
                return Ok(take as u64);
            }
            for ex in extents {
                if written >= info_len { break; }
                let mut rem = (info_len - written).min(match ex {
                    Extent::Recorded { len, .. } => len,
                    Extent::Zero { len } => len,
                });
                match ex {
                    Extent::Zero { .. } => {
                        let z = vec![0u8; BUF_SZ.min(rem as usize)];
                        while rem > 0 {
                            if cancel.load(Ordering::Relaxed) { return Err("Cancelled by user.".into()); }
                            let take = (rem.min(z.len() as u64)) as usize;
                            w.write_all(&z[..take]).map_err(|e| e.to_string())?;
                            rem -= take as u64;
                            written += take as u64;
                            on_chunk(take as u64);
                        }
                    }
                    Extent::Recorded { offset, .. } => {
                        self.file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
                        while rem > 0 {
                            if cancel.load(Ordering::Relaxed) { return Err("Cancelled by user.".into()); }
                            let want = (rem.min(BUF_SZ as u64)) as usize;
                            let n = self.file.read(&mut buf[..want]).map_err(|e| e.to_string())?;
                            if n == 0 { break; }
                            w.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                            rem -= n as u64;
                            written += n as u64;
                            on_chunk(n as u64);
                        }
                    }
                }
            }
        } else {
            let mut rem = entry.size;
            self.file.seek(SeekFrom::Start(entry.iso_lba as u64 * SEC)).map_err(|e| e.to_string())?;
            while rem > 0 {
                if cancel.load(Ordering::Relaxed) { return Err("Cancelled by user.".into()); }
                let want = (rem.min(BUF_SZ as u64)) as usize;
                let n = self.file.read(&mut buf[..want]).map_err(|e| e.to_string())?;
                if n == 0 { break; }
                w.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                rem -= n as u64;
                written += n as u64;
                on_chunk(n as u64);
            }
        }
        Ok(written)
    }

    pub fn extract_all_to_dir<F>(
        &mut self,
        dst_root: &Path,
        skip_rel_lower: &[&str],
        cancel: &Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<u64, String>
    where
        F: FnMut(f64, String),
    {
        fs::create_dir_all(dst_root).map_err(|e| e.to_string())?;
        let items: Vec<ArchiveEntry> = self.entries.clone();
        let total_bytes: u64 = items
            .iter()
            .filter(|e| !e.is_dir && !skip_rel_lower.iter().any(|&s| e.path_lower == s))
            .map(|e| e.size)
            .sum();

        let mut done: u64 = 0;
        let t0 = Instant::now();
        let mut last_emit = Instant::now();

        for entry in items {
            if cancel.load(Ordering::Relaxed) { return Err("Cancelled by user.".into()); }
            if skip_rel_lower.iter().any(|&s| entry.path_lower == s) { continue; }
            let target = dst_root.join(entry.rel_path.replace('/', "\\"));
            if entry.is_dir {
                fs::create_dir_all(&target).map_err(|e| e.to_string())?;
                continue;
            }
            if let Some(p) = target.parent() { fs::create_dir_all(p).map_err(|e| e.to_string())?; }
            if target.exists() {
                crate::win32::set_hidden_readonly(&target.to_string_lossy(), false);
            }
            let fname = Path::new(&entry.rel_path).file_name().unwrap_or_default().to_string_lossy().to_string();
            let mut wf = File::create(&target).map_err(|e| format!("Cannot create {}: {}", target.display(), e))?;
            self.stream_entry(&entry, &mut wf, cancel, &mut |chunk| {
                done += chunk;
                if last_emit.elapsed().as_millis() >= 90 || done >= total_bytes {
                    last_emit = Instant::now();
                    let pct = if total_bytes > 0 { 100.0 * done as f64 / total_bytes as f64 } else { 100.0 };
                    let spd = (done as f64 / 1048576.0) / t0.elapsed().as_secs_f64().max(0.001);
                    on_progress(
                        pct,
                        format!(
                            "Extracting {} ({}/{}) — {:.1} MB/s",
                            fname,
                            crate::win32::format_bytes(done),
                            crate::win32::format_bytes(total_bytes),
                            spd
                        ),
                    );
                }
            })?;
            let _ = wf.flush();
        }
        Ok(done)
    }
}
