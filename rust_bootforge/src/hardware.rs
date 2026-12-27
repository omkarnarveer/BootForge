// hardware.rs — High-speed physical storage I/O, safety interlocks, ISO mount/dismount,
// 8 MB double-buffered DD pipeline, multi-threaded tree copy, bad-block scanner & diskpart engine.
#![allow(dead_code)]

use crate::crypto_hash::CngHasher;
use crate::models::StorageDevice;
use crate::win32::{
    format_bytes, get_disk_size_and_sector, lock_and_dismount_volumes, open_physical_disk,
    refresh_disk_properties, run_powershell, sanitize_label, unlock_volumes,
    ReadFile, WriteFile, CREATE_NO_WINDOW,
};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

pub fn system_drive_letter() -> String {
    std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .trim_end_matches(|c| c == '\\' || c == ':')
        .to_uppercase()
}

pub fn list_storage_devices(include_internal: bool, show_usb_hdd: bool) -> Vec<StorageDevice> {
    let ps = r#"
$ErrorActionPreference = 'SilentlyContinue'
$sys = ($env:SystemDrive).TrimEnd('\', ':').ToUpper()
$pdMap = @{}
Get-PhysicalDisk | ForEach-Object { $pdMap[[int]$_.DeviceId] = $_ }
$disks = Get-Disk | Sort-Object Number
foreach ($d in $disks) {
    $idx = [int]$d.Number
    $bus = [string]$d.BusType
    $isUsb = ($bus -eq 'USB')
    $isRemovable = $isUsb -and ($d.PartitionStyle -ne 'RAW' -or $d.Size -lt 512GB)
    $pd = $pdMap[$idx]
    $mtype = if ($pd) { [string]$pd.MediaType } else { 'Unspecified' }
    $health = if ($pd) { [string]$pd.HealthStatus } else { [string]$d.HealthStatus }
    $isUsbHdd = $isUsb -and ($mtype -eq 'HDD' -or $mtype -eq 'SSD' -or $d.Size -ge 256GB)
    $parts = Get-Partition -DiskNumber $idx
    $letters = @()
    $lbl = ''
    $fs = ''
    $isSys = ($d.IsBoot -or $d.IsSystem)
    foreach ($p in $parts) {
        if ($p.DriveLetter) {
            $lt = ([string]$p.DriveLetter).ToUpper()
            $letters += ($lt + ':')
            if ($lt -eq $sys) { $isSys = $true }
            $v = Get-Volume -DriveLetter $p.DriveLetter
            if ($v -and -not $lbl) {
                $lbl = [string]$v.FileSystemLabel
                $fs = [string]$v.FileSystem
            }
        }
    }
    $mk = if ($mtype -eq 'SSD' -or $bus -eq 'NVMe') { 'SSD' } elseif ($mtype -eq 'HDD') { 'HDD' } elseif ($isUsb) { 'USB Flash' } else { $mtype }
    $model = ([string]$d.FriendlyName).Replace('|', ' ').Trim()
    $lbl = $lbl.Replace('|', ' ').Trim()
    $ltStr = ($letters -join ',')
    $flags = "$([int]$isRemovable)|$([int]$isUsbHdd)|$([int]$isSys)"
    Write-Output "$idx|$model|$bus|$mtype|$mk|$($d.Size)|$ltStr|$lbl|$fs|$flags|$health"
}
"#;
    let Ok((_, out)) = run_powershell(ps) else { return Vec::new(); };
    let mut list = Vec::new();
    for line in out.lines() {
        let line = line.trim();
        if line.is_empty() { continue; }
        let cols: Vec<&str> = line.split('|').collect();
        if cols.len() < 13 { continue; }
        let index: i32 = match cols[0].parse() { Ok(v) => v, Err(_) => continue };
        let bus = cols[2].to_string();
        let is_usb = bus.eq_ignore_ascii_case("USB");
        let is_removable = cols[9] == "1";
        let is_usb_hdd = cols[10] == "1";
        let is_system = cols[11] == "1";
        let letters: Vec<String> = cols[6]
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .collect();

        if !include_internal {
            if !is_usb { continue; }
            if is_system { continue; }
            if is_usb_hdd && !show_usb_hdd { continue; }
        }
        list.push(StorageDevice {
            index,
            model: cols[1].to_string(),
            interface_type: bus,
            media_type: cols[3].to_string(),
            media_kind: cols[4].to_string(),
            size: cols[5].parse().unwrap_or(0),
            drive_letters: letters,
            label: cols[7].to_string(),
            filesystem: cols[8].to_string(),
            is_removable: is_removable || is_usb,
            is_usb_hdd,
            is_system,
            health: if cols[12].is_empty() { "Unknown".into() } else { cols[12].to_string() },
        });
    }
    list
}

pub fn verify_disk_safe(disk_index: i32, allow_fixed: bool) -> Result<StorageDevice, String> {
    if disk_index < 0 { return Err("Invalid disk index.".into()); }
    let sys = system_drive_letter();
    let all = list_storage_devices(true, true);
    let dev = all
        .into_iter()
        .find(|d| d.index == disk_index)
        .ok_or_else(|| format!("PhysicalDrive{} not found.", disk_index))?;

    if dev.is_system {
        return Err(format!("Safety Block: Disk {} ({}) is the Windows system/boot disk.", dev.index, dev.model));
    }
    for lt in &dev.drive_letters {
        let clean = lt.trim_end_matches(|c| c == '\\' || c == ':').to_uppercase();
        if clean == sys {
            return Err(format!("Safety Block: Disk {} contains OS drive {}:\\.", dev.index, sys));
        }
    }
    if !allow_fixed && !dev.interface_type.eq_ignore_ascii_case("USB") {
        return Err(format!("Safety Block: Disk {} ({}) is an internal {} drive, not USB.", dev.index, dev.model, dev.interface_type));
    }
    Ok(dev)
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

pub fn mount_iso(iso_path: &str) -> Option<String> {
    let q = ps_quote(iso_path);
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         $img = Get-DiskImage -ImagePath '{q}' -ErrorAction SilentlyContinue; \
         if (-not $img -or -not $img.Attached) {{ $img = Mount-DiskImage -ImagePath '{q}' -Access ReadOnly -PassThru }}; \
         $dl = ''; \
         for ($i=0; $i -lt 15; $i++) {{ \
             $v = Get-DiskImage -ImagePath '{q}' | Get-Volume -ErrorAction SilentlyContinue | Where-Object {{ $_.DriveLetter }}; \
             if ($v) {{ $dl = ([string]$v[0].DriveLetter) + ':\\'; break }}; \
             Start-Sleep -Milliseconds 200 \
         }}; \
         Write-Output $dl",
    );
    let (rc, out) = run_powershell(&script).ok()?;
    if rc != 0 { return None; }
    let root = out.lines().rev().find(|l| !l.trim().is_empty())?.trim().to_string();
    if root.len() >= 2 && root.as_bytes()[1] == b':' { Some(root) } else { None }
}

pub fn dismount_iso(iso_path: &str) {
    let q = ps_quote(iso_path);
    let _ = run_powershell(&format!("Dismount-DiskImage -ImagePath '{}' -ErrorAction SilentlyContinue | Out-Null", q));
}

pub fn decompress_if_needed<F>(src_path: &str, mut on_progress: F) -> Result<(String, Option<PathBuf>), String>
where
    F: FnMut(f64, String),
{
    let p = Path::new(src_path);
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if !matches!(ext.as_str(), "gz" | "zip" | "xz" | "bz2") {
        return Ok((src_path.to_string(), None));
    }
    let tmp_dir = crate::win32::portable_data_dir().join("tmp_decomp");
    let _ = fs::create_dir_all(&tmp_dir);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("image.img");
    let out_file = tmp_dir.join(stem);
    on_progress(5.0, format!("Decompressing {}...", p.file_name().unwrap_or_default().to_string_lossy()));

    if ext == "zip" {
        let sub = tmp_dir.join(format!("zip_{}", std::process::id()));
        let _ = fs::remove_dir_all(&sub);
        let _ = fs::create_dir_all(&sub);
        let script = format!("Expand-Archive -Path '{}' -DestinationPath '{}' -Force", ps_quote(src_path), ps_quote(&sub.to_string_lossy()));
        let (rc, out) = run_powershell(&script).map_err(|e| e.to_string())?;
        if rc != 0 { return Err(format!("ZIP extraction failed: {}", out)); }
        let found = find_first_image(&sub).ok_or_else(|| "No .iso/.img/.raw file found inside ZIP archive.".to_string())?;
        return Ok((found.to_string_lossy().to_string(), Some(sub)));
    }
    if ext == "gz" {
        let script = format!(
            "$ErrorActionPreference='Stop'; \
             $in=[IO.File]::OpenRead('{}'); \
             $gz=New-Object IO.Compression.GZipStream($in,[IO.Compression.CompressionMode]::Decompress); \
             $out=[IO.File]::Create('{}'); \
             $gz.CopyTo($out, 8388608); \
             $out.Dispose(); $gz.Dispose(); $in.Dispose()",
            ps_quote(src_path), ps_quote(&out_file.to_string_lossy())
        );
        let (rc, out) = run_powershell(&script).map_err(|e| e.to_string())?;
        if rc != 0 { return Err(format!("GZip decompression failed: {}", out)); }
        return Ok((out_file.to_string_lossy().to_string(), Some(out_file)));
    }
    // .xz / .bz2 via Windows built-in tar.exe
    let out = Command::new("tar.exe")
        .args(["-xf", src_path, "-C", &tmp_dir.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("Decompression failed (tar.exe): {}", String::from_utf8_lossy(&out.stderr)));
    }
    let found = find_first_image(&tmp_dir).ok_or_else(|| "No extracted image found.".to_string())?;
    Ok((found.to_string_lossy().to_string(), Some(found)))
}

fn find_first_image(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() {
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if matches!(ext.as_str(), "iso" | "img" | "dd" | "raw" | "dmg") {
                return Some(p);
            }
        }
    }
    None
}

// High-speed hybrid file tree copy:
// - Small files (< 16 MB): parallel worker pool (8 threads)
// - Large files (>= 16 MB): sequential 8 MB double-buffered reader/writer pipeline
pub fn fast_copy_tree<F>(
    src: &Path,
    dst: &Path,
    cancel: Arc<AtomicBool>,
    skip_rel_lower: &[&str],
    mut on_progress: F,
) -> Result<u64, String>
where
    F: FnMut(f64, String),
{
    let mut small = Vec::<(PathBuf, PathBuf, u64)>::new();
    let mut large = Vec::<(PathBuf, PathBuf, u64)>::new();
    let mut total_bytes: u64 = 0;

    fn collect(
        base: &Path,
        cur: &Path,
        dst_base: &Path,
        skip: &[&str],
        small: &mut Vec<(PathBuf, PathBuf, u64)>,
        large: &mut Vec<(PathBuf, PathBuf, u64)>,
        total: &mut u64,
    ) -> Result<(), String> {
        let entries = fs::read_dir(cur).map_err(|e| format!("Cannot read {}: {}", cur.display(), e))?;
        for e in entries.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(base).map_err(|e| e.to_string())?;
            let rl = rel.to_string_lossy().replace('\\', "/").to_lowercase();
            if skip.iter().any(|&s| rl == s) { continue; }
            let target = dst_base.join(rel);
            if p.is_dir() {
                let _ = fs::create_dir_all(&target);
                collect(base, &p, dst_base, skip, small, large, total)?;
            } else if p.is_file() {
                let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
                *total += sz;
                if sz >= 16 * 1024 * 1024 {
                    large.push((p, target, sz));
                } else {
                    small.push((p, target, sz));
                }
            }
        }
        Ok(())
    }

    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    collect(src, src, dst, skip_rel_lower, &mut small, &mut large, &mut total_bytes)?;

    let done = Arc::new(AtomicU64::new(0));
    let t0 = Instant::now();
    let err_slot = Arc::new(Mutex::new(None::<String>));

    // 1. Copy small files in parallel (up to 8 threads)
    if !small.is_empty() {
        let queue = Arc::new(Mutex::new(small));
        let n_threads = 8usize.min(queue.lock().unwrap().len().max(1));
        thread::scope(|s| {
            let mut handles = Vec::new();
            for _ in 0..n_threads {
                let q = queue.clone();
                let c = cancel.clone();
                let d = done.clone();
                let er = err_slot.clone();
                handles.push(s.spawn(move || loop {
                    if c.load(Ordering::Relaxed) || er.lock().unwrap().is_some() { break; }
                    let item = q.lock().unwrap().pop();
                    let Some((sp, dp, sz)) = item else { break; };
                    if let Some(par) = dp.parent() { let _ = fs::create_dir_all(par); }
                    // Clear read-only on target if overwriting
                    if dp.exists() {
                        crate::win32::set_hidden_readonly(&dp.to_string_lossy(), false);
                    }
                    if let Err(e) = fs::copy(&sp, &dp) {
                        *er.lock().unwrap() = Some(format!("Copy failed ({}): {}", sp.display(), e));
                        break;
                    }
                    crate::win32::set_hidden_readonly(&dp.to_string_lossy(), false);
                    d.fetch_add(sz, Ordering::Relaxed);
                }));
            }
            while !handles.iter().all(|h| h.is_finished()) {
                thread::sleep(std::time::Duration::from_millis(80));
                let cur = done.load(Ordering::Relaxed);
                let pct = if total_bytes > 0 { 100.0 * cur as f64 / total_bytes as f64 } else { 100.0 };
                let spd = (cur as f64 / 1048576.0) / t0.elapsed().as_secs_f64().max(0.001);
                on_progress(pct, format!("Copying OS files ({}/{}) — {:.1} MB/s", format_bytes(cur), format_bytes(total_bytes), spd));
            }
            for h in handles { let _ = h.join(); }
        });
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled by user.".into()); }
        if let Some(e) = err_slot.lock().unwrap().take() { return Err(e); }
    }

    // 2. Copy large files with 8 MB double-buffered reader/writer overlap
    const CHUNK: usize = 8 * 1024 * 1024;
    for (sp, dp, _sz) in large {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled by user.".into()); }
        if let Some(par) = dp.parent() { let _ = fs::create_dir_all(par); }
        let fname = sp.file_name().unwrap_or_default().to_string_lossy().to_string();
        let (tx, rx) = sync_channel::<Result<Vec<u8>, String>>(2);
        let sp_clone = sp.clone();
        let c_clone = cancel.clone();
        let reader = thread::spawn(move || {
            let mut f = match File::open(&sp_clone) {
                Ok(f) => f,
                Err(e) => { let _ = tx.send(Err(e.to_string())); return; }
            };
            loop {
                if c_clone.load(Ordering::Relaxed) { let _ = tx.send(Err("Cancelled".into())); return; }
                let mut buf = vec![0u8; CHUNK];
                let mut filled = 0usize;
                while filled < CHUNK {
                    match f.read(&mut buf[filled..]) {
                        Ok(0) => break,
                        Ok(n) => filled += n,
                        Err(e) => { let _ = tx.send(Err(e.to_string())); return; }
                    }
                }
                if filled == 0 { break; }
                buf.truncate(filled);
                if tx.send(Ok(buf)).is_err() { break; }
            }
        });

        let mut wf = File::create(&dp).map_err(|e| format!("Cannot create {}: {}", dp.display(), e))?;
        let mut last_emit = Instant::now();
        for msg in rx {
            let chunk = msg?;
            wf.write_all(&chunk).map_err(|e| format!("Write failed ({}): {}", dp.display(), e))?;
            let cur = done.fetch_add(chunk.len() as u64, Ordering::Relaxed) + chunk.len() as u64;
            if last_emit.elapsed().as_millis() >= 90 || cur >= total_bytes {
                last_emit = Instant::now();
                let pct = if total_bytes > 0 { 100.0 * cur as f64 / total_bytes as f64 } else { 100.0 };
                let spd = (cur as f64 / 1048576.0) / t0.elapsed().as_secs_f64().max(0.001);
                on_progress(pct, format!("Copying {} ({}/{}) — {:.1} MB/s", fname, format_bytes(cur), format_bytes(total_bytes), spd));
            }
        }
        let _ = wf.flush();
        drop(wf);
        crate::win32::set_hidden_readonly(&dp.to_string_lossy(), false);
        let _ = reader.join();
    }
    Ok(done.load(Ordering::Relaxed))
}

// 8 MB double-buffered raw DD flash with simultaneous hardware CNG SHA-256 + optional readback verify
pub fn dd_write<F>(
    img_path: &str,
    disk_index: i32,
    letters: &[String],
    verify_readback: bool,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<String, String>
where
    F: FnMut(f64, String),
{
    let dev = verify_disk_safe(disk_index, false)?;
    let total = fs::metadata(img_path).map_err(|e| e.to_string())?.len();
    if dev.size > 0 && total > dev.size {
        return Err(format!("Image ({}) is larger than target USB ({}).", format_bytes(total), format_bytes(dev.size)));
    }
    let locked = lock_and_dismount_volumes(letters);
    let phys = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), true) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (_, sec) = get_disk_size_and_sector(phys.0);
    let sec_u = sec.max(512) as usize;

    let (tx, rx) = sync_channel::<Result<Vec<u8>, String>>(2);
    let img = img_path.to_string();
    let c_rd = cancel.clone();
    const CHUNK: usize = 8 * 1024 * 1024;
    let reader = thread::spawn(move || {
        let mut f = match File::open(&img) {
            Ok(f) => f,
            Err(e) => { let _ = tx.send(Err(e.to_string())); return; }
        };
        loop {
            if c_rd.load(Ordering::Relaxed) { let _ = tx.send(Err("Cancelled".into())); return; }
            let mut buf = vec![0u8; CHUNK];
            let mut got = 0usize;
            while got < CHUNK {
                match f.read(&mut buf[got..]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(e) => { let _ = tx.send(Err(e.to_string())); return; }
                }
            }
            if got == 0 { break; }
            buf.truncate(got);
            if tx.send(Ok(buf)).is_err() { break; }
        }
    });

    let mut hasher = CngHasher::new("SHA256")?;
    let mut written: u64 = 0;
    let t0 = Instant::now();
    let mut last_emit = Instant::now();
    let mut err: Option<String> = None;

    for msg in rx {
        match msg {
            Err(e) => { err = Some(e); break; }
            Ok(mut buf) => {
                hasher.update(&buf);
                let orig = buf.len() as u64;
                if buf.len() % sec_u != 0 {
                    let padded = ((buf.len() + sec_u - 1) / sec_u) * sec_u;
                    buf.resize(padded, 0);
                }
                let mut nw: u32 = 0;
                if unsafe { WriteFile(phys.0, buf.as_ptr(), buf.len() as u32, &mut nw, null_mut()) == 0 } {
                    err = Some(format!("Raw write failed at {} (Win32 {})", format_bytes(written), unsafe { crate::win32::GetLastError() }));
                    break;
                }
                written += orig;
                if last_emit.elapsed().as_millis() >= 90 || written >= total {
                    last_emit = Instant::now();
                    let frac = if verify_readback { 65.0 } else { 98.0 };
                    let pct = if total > 0 { frac * written as f64 / total as f64 } else { frac };
                    let spd = (written as f64 / 1048576.0) / t0.elapsed().as_secs_f64().max(0.001);
                    on_progress(pct, format!("DD writing {} / {} — {:.1} MB/s", format_bytes(written), format_bytes(total), spd));
                }
            }
        }
    }
    let _ = reader.join();
    refresh_disk_properties(phys.0);
    drop(phys);
    unlock_volumes(locked);
    if let Some(e) = err { return Err(e); }

    let src_sha = hasher.finish_hex();
    if verify_readback {
        on_progress(66.0, "Verifying written sectors (SHA-256 readback)...".into());
        let v_phys = open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), false)?;
        let mut vh = CngHasher::new("SHA256")?;
        let mut rem = total;
        let mut vbuf = vec![0u8; CHUNK];
        let mut vdone: u64 = 0;
        let tv = Instant::now();
        while rem > 0 {
            if cancel.load(Ordering::Relaxed) { return Err("Cancelled during verification.".into()); }
            let want = (rem.min(CHUNK as u64)) as usize;
            let req = ((want + sec_u - 1) / sec_u) * sec_u;
            let mut got: u32 = 0;
            if unsafe { ReadFile(v_phys.0, vbuf.as_mut_ptr(), req as u32, &mut got, null_mut()) == 0 } || got == 0 {
                return Err(format!("Readback verification failed at {}.", format_bytes(vdone)));
            }
            let take = want.min(got as usize);
            vh.update(&vbuf[..take]);
            vdone += take as u64;
            rem -= take as u64;
            let pct = 66.0 + 32.0 * (vdone as f64 / total.max(1) as f64);
            let spd = (vdone as f64 / 1048576.0) / tv.elapsed().as_secs_f64().max(0.001);
            on_progress(pct, format!("Verifying SHA-256 ({}/{}) — {:.1} MB/s", format_bytes(vdone), format_bytes(total), spd));
        }
        let dst_sha = vh.finish_hex();
        if src_sha != dst_sha {
            return Err(format!("Verification mismatch!\nSource SHA-256: {}\nUSB    SHA-256: {}", src_sha, dst_sha));
        }
    }
    Ok(src_sha)
}

pub fn dd_read<F>(disk_index: i32, out_path: &str, cancel: Arc<AtomicBool>, mut on_progress: F) -> Result<u64, String>
where
    F: FnMut(f64, String),
{
    let phys = open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), false)?;
    let (total, _) = get_disk_size_and_sector(phys.0);
    let mut out = File::create(out_path).map_err(|e| e.to_string())?;
    const CHUNK: usize = 8 * 1024 * 1024;
    let mut buf = vec![0u8; CHUNK];
    let mut done: u64 = 0;
    let t0 = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
        let mut got: u32 = 0;
        if unsafe { ReadFile(phys.0, buf.as_mut_ptr(), CHUNK as u32, &mut got, null_mut()) == 0 } { break; }
        if got == 0 { break; }
        out.write_all(&buf[..got as usize]).map_err(|e| e.to_string())?;
        done += got as u64;
        let pct = if total > 0 { 100.0 * done as f64 / total as f64 } else { 0.0 };
        let spd = (done as f64 / 1048576.0) / t0.elapsed().as_secs_f64().max(0.001);
        on_progress(pct, format!("Capturing raw image ({}/{}) — {:.1} MB/s", format_bytes(done), format_bytes(total), spd));
    }
    let _ = out.flush();
    Ok(done)
}

pub fn scan_bad_blocks<F>(
    disk_index: i32,
    letters: &[String],
    passes: u32,
    destructive: bool,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<(u64, u32), String>
where
    F: FnMut(f64, String),
{
    if destructive { verify_disk_safe(disk_index, false)?; }
    let locked = if destructive { lock_and_dismount_volumes(letters) } else { Vec::new() };
    let phys = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), destructive) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (total, sec) = get_disk_size_and_sector(phys.0);
    let sec_u = sec.max(512) as u64;
    let chunk = 4 * 1024 * 1024usize;
    let patterns: &[u8] = &[0xAA, 0x55, 0xFF, 0x00];
    let n_passes = passes.clamp(1, 4) as usize;
    let mut bad = 0u32;
    let mut checked: u64 = 0;

    if destructive {
        for p_idx in 0..n_passes {
            let pat = patterns[p_idx];
            let wbuf = vec![pat; chunk];
            let mut rbuf = vec![0u8; chunk];
            let mut off: u64 = 0;
            while off < total {
                if cancel.load(Ordering::Relaxed) { unlock_volumes(locked); return Err("Cancelled.".into()); }
                let len = ((total - off).min(chunk as u64) / sec_u * sec_u) as usize;
                if len == 0 { break; }
                let mut nw: u32 = 0;
                let mut nr: u32 = 0;
                unsafe { crate::win32::SetFilePointerEx(phys.0, off as i64, null_mut(), 0); }
                let wok = unsafe { WriteFile(phys.0, wbuf.as_ptr(), len as u32, &mut nw, null_mut()) != 0 };
                unsafe { crate::win32::SetFilePointerEx(phys.0, off as i64, null_mut(), 0); }
                let rok = wok && unsafe { ReadFile(phys.0, rbuf.as_mut_ptr(), len as u32, &mut nr, null_mut()) != 0 };
                if !rok || nw as usize != len || nr as usize != len || rbuf[..len] != wbuf[..len] {
                    bad += 1;
                }
                off += len as u64;
                checked += len as u64;
                let pct = 100.0 * ((p_idx as f64 + off as f64 / total.max(1) as f64) / n_passes as f64);
                on_progress(pct, format!("Bad-block pass {}/{} (0x{:02X}) — {} bad", p_idx + 1, n_passes, pat, bad));
            }
        }
        refresh_disk_properties(phys.0);
        drop(phys);
        unlock_volumes(locked);
    } else {
        let mut rbuf = vec![0u8; chunk];
        let mut off: u64 = 0;
        while off < total {
            if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
            let len = ((total - off).min(chunk as u64) / sec_u * sec_u) as usize;
            if len == 0 { break; }
            let mut nr: u32 = 0;
            if unsafe { ReadFile(phys.0, rbuf.as_mut_ptr(), len as u32, &mut nr, null_mut()) == 0 } || nr as usize != len {
                bad += 1;
            }
            off += len as u64;
            checked += len as u64;
            let pct = 100.0 * off as f64 / total.max(1) as f64;
            on_progress(pct, format!("Read-only surface scan ({}/{}) — {} bad", format_bytes(off), format_bytes(total), bad));
        }
    }
    Ok((checked, bad))
}

pub fn secure_wipe<F>(disk_index: i32, letters: &[String], full_zero: bool, cancel: Arc<AtomicBool>, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f64, String),
{
    verify_disk_safe(disk_index, false)?;
    let locked = lock_and_dismount_volumes(letters);
    let phys = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), true) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (total, sec) = get_disk_size_and_sector(phys.0);
    let sec_u = sec.max(512) as u64;
    let z = vec![0u8; 4 * 1024 * 1024];

    if full_zero {
        let mut off: u64 = 0;
        while off < total {
            if cancel.load(Ordering::Relaxed) { unlock_volumes(locked); return Err("Cancelled.".into()); }
            let len = ((total - off).min(z.len() as u64) / sec_u * sec_u) as usize;
            if len == 0 { break; }
            let mut nw: u32 = 0;
            let _ = unsafe { WriteFile(phys.0, z.as_ptr(), len as u32, &mut nw, null_mut()) };
            off += len as u64;
            on_progress(100.0 * off as f64 / total.max(1) as f64, format!("Zero-filling USB ({}/{})", format_bytes(off), format_bytes(total)));
        }
    } else {
        on_progress(20.0, "Clearing first & last 16 MB metadata...".into());
        let span = (16u64 * 1024 * 1024).min(total);
        for base in [0u64, total.saturating_sub(span) / sec_u * sec_u] {
            unsafe { crate::win32::SetFilePointerEx(phys.0, base as i64, null_mut(), 0); }
            let mut rem = span;
            while rem > 0 {
                let len = (rem.min(z.len() as u64) / sec_u * sec_u) as usize;
                if len == 0 { break; }
                let mut nw: u32 = 0;
                let _ = unsafe { WriteFile(phys.0, z.as_ptr(), len as u32, &mut nw, null_mut()) };
                rem -= len as u64;
            }
        }
    }
    refresh_disk_properties(phys.0);
    drop(phys);
    unlock_volumes(locked);
    Ok(())
}

pub fn pick_free_drive_letters(count: usize, exclude: &[String]) -> Vec<char> {
    let used: Vec<char> = (b'A'..=b'Z')
        .filter(|&c| {
            let root = format!("{}:\\", c as char);
            Path::new(&root).exists() || exclude.iter().any(|x| x.to_uppercase().starts_with(c as char))
        })
        .map(|c| c as char)
        .collect();
    let mut res = Vec::new();
    for c in (b'H'..=b'Z').rev().chain(b'D'..=b'G') {
        let ch = c as char;
        if !used.contains(&ch) && !res.contains(&ch) {
            res.push(ch);
            if res.len() >= count { break; }
        }
    }
    res
}

pub fn build_diskpart_script(
    disk_index: i32,
    disk_size_bytes: u64,
    scheme: &str,
    fs_type: &str,
    label: &str,
    cluster_size: u32,
    quick_format: bool,
    dual_uefi_ntfs: bool,
    persistence_mb: u32,
    main_letter: char,
    efi_letter: Option<char>,
    persist_letter: Option<char>,
) -> Result<String, String> {
    let is_gpt = scheme.eq_ignore_ascii_case("GPT");
    let fs_clean = match fs_type.to_uppercase().as_str() {
        "FAT32" => "fat32",
        "EXFAT" => "exfat",
        "UDF" => "udf",
        "REFS" => "refs",
        _ => "ntfs",
    };
    let clean_lbl = sanitize_label(label, fs_clean);
    let quick = if quick_format { " quick" } else { "" };
    let unit = if cluster_size > 0 && matches!(fs_clean, "ntfs" | "fat32" | "exfat") {
        format!(" unit={}", cluster_size)
    } else {
        String::new()
    };

    let reserve_efi: u64 = if dual_uefi_ntfs { 1024 } else { 0 };
    let reserve_per: u64 = if persistence_mb >= 64 { persistence_mb as u64 } else { 0 };
    let total_mb = disk_size_bytes / (1024 * 1024);

    if (reserve_efi > 0 || reserve_per > 0) && total_mb > 0 {
        let min_needed = reserve_efi + reserve_per + 64;
        if total_mb <= min_needed {
            return Err(format!(
                "USB disk ({} MB) is too small for requested extra partitions ({} MB reserved).",
                total_mb, reserve_efi + reserve_per
            ));
        }
    }

    // Never use `shrink` on an unformatted RAW partition (causes VDS_E_NOT_SUPPORTED / 0x80042401)!
    // Compute exact main partition MB leaving 8 MB headroom for GPT headers & 1 MB alignment.
    let main_mb = if (reserve_efi > 0 || reserve_per > 0) && total_mb > 0 {
        total_mb.saturating_sub(reserve_efi + reserve_per + 8)
    } else {
        0
    };
    if fs_clean == "fat32" && ((main_mb > 0 && main_mb > 32700) || (main_mb == 0 && total_mb > 32700)) {
        return Err("Windows diskpart cannot format FAT32 partitions larger than 32 GB. Select NTFS or exFAT.".into());
    }

    let mut s = format!(
        "select disk {}\r\nattributes disk clear readonly noerr\r\nonline disk noerr\r\nclean\r\n{}",
        disk_index,
        if is_gpt { "convert gpt\r\n" } else { "convert mbr\r\n" }
    );

    if main_mb > 0 {
        s.push_str(&format!("create partition primary size={}\r\n", main_mb));
    } else {
        s.push_str("create partition primary\r\n");
    }
    s.push_str(&format!("format fs={} label=\"{}\"{}{}\r\n", fs_clean, clean_lbl, unit, quick));
    if !is_gpt { s.push_str("active\r\n"); }
    s.push_str(&format!("assign letter={}\r\n", main_letter));

    if reserve_per > 0 {
        let plt = persist_letter.unwrap_or('P');
        if reserve_efi > 0 {
            s.push_str(&format!("create partition primary size={}\r\n", reserve_per));
        } else {
            s.push_str("create partition primary\r\n");
        }
        s.push_str("format fs=fat32 label=\"PERSIST\" quick\r\n");
        s.push_str(&format!("assign letter={}\r\n", plt));
    }
    if reserve_efi > 0 {
        let efi_lt = efi_letter.unwrap_or('U');
        s.push_str("create partition primary\r\n");
        s.push_str("format fs=fat32 label=\"EFI_BOOT\" quick\r\n");
        s.push_str(&format!("assign letter={}\r\n", efi_lt));
    }
    s.push_str("rescan\r\nexit\r\n");
    Ok(s)
}

// Pure-Rust spec-compliant MBR (512B) & GPT (Primary + Backup) builders — ZERO dependency on diskpart / VDS!
pub fn build_clean_mbr_sector(total_lbas: u64, fs_type: &str, dual_seed: u32) -> [u8; 512] {
    let mut mbr = [0u8; 512];
    let start_lba: u32 = 2048; // 1 MB aligned
    let avail = total_lbas.saturating_sub(start_lba as u64).min(0xFFFF_FFFF) as u32;
    let ptype: u8 = match fs_type.to_uppercase().as_str() {
        "FAT32" => 0x0C, // W95 FAT32 (LBA)
        _ => 0x07,       // NTFS / exFAT
    };
    mbr[440..444].copy_from_slice(&dual_seed.to_le_bytes()); // Windows Disk Signature
    let o = 446;
    mbr[o] = 0x80; // Active bootable flag
    mbr[o + 1] = 0xFE; mbr[o + 2] = 0xFF; mbr[o + 3] = 0xFF; // LBA CHS sentinel
    mbr[o + 4] = ptype;
    mbr[o + 5] = 0xFE; mbr[o + 6] = 0xFF; mbr[o + 7] = 0xFF;
    mbr[o + 8..o + 12].copy_from_slice(&start_lba.to_le_bytes());
    mbr[o + 12..o + 16].copy_from_slice(&avail.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    mbr
}

pub fn build_clean_gpt_layout(total_lbas: u64, sec: usize, seed: u64) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    // Returns (protective_mbr, primary_hdr, entries_arr, backup_hdr)
    let mut pmbr = vec![0u8; sec];
    pmbr[446 + 4] = 0xEE;
    pmbr[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
    let pmbr_cnt = total_lbas.saturating_sub(1).min(0xFFFF_FFFF) as u32;
    pmbr[446 + 12..446 + 16].copy_from_slice(&pmbr_cnt.to_le_bytes());
    pmbr[510] = 0x55;
    pmbr[511] = 0xAA;

    let mut arr = vec![0u8; 32 * sec]; // 128 entries * 128 bytes = 16384B (32 x 512B LBAs)
    // Microsoft Basic Data GUID: ebd0a0a2-b9e5-4433-87c0-68b6b72699c7 (mixed-endian)
    let basic_guid: [u8; 16] = [0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7];
    arr[0..16].copy_from_slice(&basic_guid);
    arr[16..24].copy_from_slice(&(seed ^ 0xA5A5_5A5A_1234_5678).to_le_bytes());
    arr[24..32].copy_from_slice(&(seed.rotate_left(17)).to_le_bytes());
    let first_lba: u64 = 2048;
    let last_lba: u64 = total_lbas.saturating_sub(34);
    arr[32..40].copy_from_slice(&first_lba.to_le_bytes());
    arr[40..48].copy_from_slice(&last_lba.to_le_bytes());
    let name: Vec<u16> = "Main Data".encode_utf16().collect();
    for (i, ch) in name.iter().enumerate().take(35) {
        arr[56 + i * 2..58 + i * 2].copy_from_slice(&ch.to_le_bytes());
    }
    let ecrc = crate::win32::crc32(&arr);
    let arr_lbas = (arr.len() / sec) as u64;
    let bak_lba = total_lbas - 1;
    let bak_elba = bak_lba - arr_lbas;

    let make_hdr = |cur: u64, alt: u64, elba: u64| -> Vec<u8> {
        let mut h = vec![0u8; sec];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&cur.to_le_bytes());
        h[32..40].copy_from_slice(&alt.to_le_bytes());
        h[40..48].copy_from_slice(&34u64.to_le_bytes());
        h[48..56].copy_from_slice(&(total_lbas.saturating_sub(34)).to_le_bytes());
        h[56..64].copy_from_slice(&seed.to_le_bytes());
        h[64..72].copy_from_slice(&(!seed).to_le_bytes());
        h[72..80].copy_from_slice(&elba.to_le_bytes());
        h[80..84].copy_from_slice(&128u32.to_le_bytes());
        h[84..88].copy_from_slice(&128u32.to_le_bytes());
        h[88..92].copy_from_slice(&ecrc.to_le_bytes());
        let hc = crate::win32::crc32(&h[..92]);
        h[16..20].copy_from_slice(&hc.to_le_bytes());
        h
    };
    let phdr = make_hdr(1, bak_lba, 2);
    let bhdr = make_hdr(bak_lba, 1, bak_elba);
    (pmbr, phdr, arr, bhdr)
}

fn ensure_vds_running(on_log: &mut dyn FnMut(String)) {
    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
$s = Get-Service -Name vds
if ($s -and $s.Status -ne 'Running') {
    Start-Service -Name vds
    for ($i=0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 250
        if ((Get-Service -Name vds).Status -eq 'Running') { break }
    }
}
Write-Output ((Get-Service -Name vds).Status)
"#;
    if let Ok((_, out)) = run_powershell(ps) {
        let st = out.lines().last().unwrap_or("Unknown").trim();
        on_log(format!("VDS service status: {}", st));
    }
    thread::sleep(std::time::Duration::from_millis(700));
}

fn partition_and_format_native_fallback(
    disk_index: i32,
    letters: &[String],
    scheme: &str,
    fs_type: &str,
    label: &str,
    cluster_size: u32,
    quick_format: bool,
    preferred_main: char,
    cancel: &Arc<AtomicBool>,
    on_log: &mut dyn FnMut(String),
) -> Result<String, String> {
    let _ = verify_disk_safe(disk_index, false)?;
    on_log("Using BootForge direct Win32 MBR/GPT partitioner + format.com (VDS-free!)...".into());
    let locked = lock_and_dismount_volumes(letters);
    let phys = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), true) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (total_bytes, sec_u32) = get_disk_size_and_sector(phys.0);
    let sec = sec_u32.max(512) as usize;
    let total_lbas = total_bytes / sec as u64;
    if total_lbas < 8192 {
        drop(phys); unlock_volumes(locked);
        return Err("Target disk is too small for raw partitioning.".into());
    }

    // Zero first 2 MB (clears stale MBR/GPT/old FAT32 headers cleanly)
    let zero = vec![0u8; 2 * 1024 * 1024];
    let _ = crate::win32::write_raw_exact(phys.0, 0, &zero, sec as u32);
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;

    let write_res = if scheme.eq_ignore_ascii_case("GPT") {
        let (pmbr, phdr, arr, bhdr) = build_clean_gpt_layout(total_lbas, sec, seed);
        let bak_elba = (total_lbas - 1) - (arr.len() / sec) as u64;
        crate::win32::write_raw_exact(phys.0, 0, &pmbr, sec as u32)
            .and_then(|_| crate::win32::write_raw_exact(phys.0, sec as u64, &phdr, sec as u32))
            .and_then(|_| crate::win32::write_raw_exact(phys.0, 2 * sec as u64, &arr, sec as u32))
            .and_then(|_| crate::win32::write_raw_exact(phys.0, bak_elba * sec as u64, &arr, sec as u32))
            .and_then(|_| crate::win32::write_raw_exact(phys.0, (total_lbas - 1) * sec as u64, &bhdr, sec as u32))
    } else {
        let mut s0 = vec![0u8; sec];
        let mbr = build_clean_mbr_sector(total_lbas, fs_type, seed as u32);
        s0[..512].copy_from_slice(&mbr);
        crate::win32::write_raw_exact(phys.0, 0, &s0, sec as u32)
    };
    refresh_disk_properties(phys.0);
    drop(phys);
    unlock_volumes(locked);
    write_res?;

    // Ask Windows PnP to rescan Disk partitions and ensure preferred_main letter is assigned
    thread::sleep(std::time::Duration::from_millis(1200));
    let ps_assign = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         Update-HostStorageCache; \
         Start-Sleep -Milliseconds 600; \
         $p = Get-Partition -DiskNumber {disk_index} | Where-Object {{ $_.Type -ne 'Reserved' }} | Select-Object -First 1; \
         if ($p -and -not $p.DriveLetter) {{ Set-Partition -DiskNumber {disk_index} -PartitionNumber $p.PartitionNumber -NewDriveLetter '{preferred_main}' }}; \
         $p = Get-Partition -DiskNumber {disk_index} | Where-Object {{ $_.DriveLetter }} | Select-Object -First 1; \
         if ($p) {{ Write-Output ([string]$p.DriveLetter) }}"
    );
    let assigned_letter = match run_powershell(&ps_assign) {
        Ok((_, out)) => out.lines().rev().find(|l| !l.trim().is_empty())
            .and_then(|l| l.trim().chars().next())
            .map(|c| c.to_ascii_uppercase())
            .filter(|c| ('D'..='Z').contains(c))
            .unwrap_or(preferred_main),
        Err(_) => preferred_main,
    };

    // Format volume directly using Windows format.com (bypasses VDS entirely!)
    let vol_arg = format!("{}:", assigned_letter);
    let fs_up = match fs_type.to_uppercase().as_str() {
        "FAT32" => "FAT32",
        "EXFAT" => "exFAT",
        "UDF" => "UDF",
        "REFS" => "ReFS",
        _ => "NTFS",
    };
    let clean_lbl = sanitize_label(label, fs_up);
    let v_arg = format!("/V:{}", clean_lbl);
    let fs_arg = format!("/FS:{}", fs_up);
    let a_arg = format!("/A:{}", cluster_size);
    let mut args = vec![vol_arg.as_str(), fs_arg.as_str(), v_arg.as_str(), "/Y"];
    if quick_format { args.push("/Q"); }
    if cluster_size > 0 && matches!(fs_up, "NTFS" | "FAT32" | "exFAT") { args.push(a_arg.as_str()); }

    on_log(format!("Formatting {} with format.com ({} / label='{}')...", vol_arg, fs_up, clean_lbl));
    let mut flines = Vec::new();
    let frc = run_tool_streaming("format.com", &args, cancel, |ln| {
        on_log(ln.clone());
        flines.push(ln);
    })?;
    if frc != 0 {
        // Fallback to PowerShell Format-Volume if format.com refused
        let q_flag = if quick_format { "$true" } else { "$false" };
        let ps_fmt = format!(
            "$ErrorActionPreference='Stop'; \
             Format-Volume -DriveLetter '{assigned_letter}' -FileSystem {fs_up} -NewFileSystemLabel '{}' -Confirm:$false -Force -Full:(-not {q_flag}) | Out-Null",
            clean_lbl.replace('\'', "''")
        );
        let (prc, pout) = run_powershell(&ps_fmt).map_err(|e| e.to_string())?;
        if prc != 0 {
            return Err(format!("format.com (rc={}) & Format-Volume failed:\n{}\n{}", frc, flines.join("\n"), pout));
        }
    }
    let root = format!("{}:\\", assigned_letter);
    for _ in 0..20 {
        if Path::new(&root).exists() { break; }
        thread::sleep(std::time::Duration::from_millis(200));
    }
    if !Path::new(&root).exists() {
        return Err(format!("Partitioned and formatted {}, but Windows did not mount it in time.", root));
    }
    Ok(root)
}

pub fn format_and_partition<F>(
    disk_index: i32,
    letters: &[String],
    scheme: &str,
    fs_type: &str,
    label: &str,
    cluster_size: u32,
    quick_format: bool,
    dual_uefi_ntfs: bool,
    persistence_mb: u32,
    cancel: &Arc<AtomicBool>,
    mut on_log: F,
) -> Result<(String, String, String), String>
where
    F: FnMut(String),
{
    let dev = verify_disk_safe(disk_index, false)?;
    let free = pick_free_drive_letters(3, letters);
    if free.is_empty() { return Err("No free drive letters available.".into()); }

    // Reuse first original USB letter if safe (so J:\ stays J:\ after formatting!)
    let preferred_main = letters
        .first()
        .and_then(|s| s.chars().next())
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| ('D'..='Z').contains(c) && !c.to_string().eq_ignore_ascii_case(&system_drive_letter()))
        .unwrap_or(free[0]);

    let extra_pool: Vec<char> = free.into_iter().filter(|&c| c != preferred_main).collect();
    let efi_lt = if dual_uefi_ntfs { extra_pool.first().copied() } else { None };
    let persist_lt = if persistence_mb >= 64 {
        extra_pool.get(if dual_uefi_ntfs { 1 } else { 0 }).copied()
    } else {
        None
    };

    let script = build_diskpart_script(
        disk_index, dev.size, scheme, fs_type, label, cluster_size, quick_format,
        dual_uefi_ntfs, persistence_mb, preferred_main, efi_lt, persist_lt,
    )?;
    let data_dir = crate::win32::portable_data_dir();
    let dp_path = data_dir.join("bf_diskpart.txt");
    let dp_log = data_dir.join("last_diskpart.log");
    fs::write(&dp_path, script.as_bytes()).map_err(|e| e.to_string())?;

    // Ensure VDS is running & settled (prevents Windows 11 21H2 cold-start 0x80042401 race!)
    ensure_vds_running(&mut on_log);

    let mut last_rc = -1;
    let mut last_lines = Vec::<String>::new();
    for attempt in 1..=2 {
        on_log(format!(
            "Running diskpart (attempt {}/2) on Disk {} ({} / {}, {} MB)...",
            attempt, disk_index, scheme, fs_type, dev.size / (1024 * 1024)
        ));
        last_lines.clear();
        last_rc = run_tool_streaming("diskpart.exe", &["/s", &dp_path.to_string_lossy()], cancel, |ln| {
            on_log(ln.clone());
            last_lines.push(ln);
        })?;
        if last_rc == 0 { break; }
        let _ = fs::write(&dp_log, format!("=== SCRIPT ===\r\n{}\r\n=== OUTPUT (attempt={}, rc={}) ===\r\n{}\r\n", script, attempt, last_rc, last_lines.join("\r\n")).as_bytes());
        if attempt == 1 {
            on_log(format!("diskpart returned 0x{:08X} — waiting 2s for VDS to settle and retrying...", last_rc as u32));
            thread::sleep(std::time::Duration::from_millis(2000));
        }
    }
    let _ = fs::remove_file(&dp_path);

    // If diskpart/VDS still fails on a single-partition job, automatically fall back to pure-Rust raw Win32 MBR/GPT + format.com!
    if last_rc != 0 {
        if !dual_uefi_ntfs && persistence_mb < 64 {
            on_log("diskpart/VDS failed — switching to direct Win32 MBR/GPT partitioner + format.com!".into());
            let root = partition_and_format_native_fallback(
                disk_index, letters, scheme, fs_type, label, cluster_size, quick_format,
                preferred_main, cancel, &mut on_log,
            )?;
            return Ok((root, String::new(), String::new()));
        }
        let hex = format!("0x{:08X}", last_rc as u32);
        let tail: String = last_lines.iter().rev().take(6).rev().cloned().collect::<Vec<_>>().join("\n");
        return Err(format!("diskpart failed ({}, code {}).\n{}\n(Full log: {})", hex, last_rc, tail, dp_log.display()));
    }

    let main_root = format!("{}:\\", preferred_main);
    let efi_root = efi_lt.map(|c| format!("{}:\\", c)).unwrap_or_default();
    let per_root = persist_lt.map(|c| format!("{}:\\", c)).unwrap_or_default();

    for _ in 0..25 {
        let m_ok = Path::new(&main_root).exists();
        let e_ok = efi_root.is_empty() || Path::new(&efi_root).exists();
        if m_ok && e_ok { break; }
        thread::sleep(std::time::Duration::from_millis(200));
    }
    if !Path::new(&main_root).exists() {
        return Err(format!("diskpart succeeded, but {} did not mount in time. Check Disk Management.", main_root));
    }
    Ok((main_root, efi_root, per_root))
}

// Assemble a genuine 16-bit x86 real-mode MBR bootstrap that forces BIOS drive ID (0x80..0x8F)
// while preserving the existing Windows Disk Signature [440..446], 4 Partition Entries [446..510], and 0x55AA.
pub fn build_bios_id_mbr_sector(existing_mbr: &[u8], bios_id: u8) -> Result<[u8; 512], String> {
    if existing_mbr.len() < 512 {
        return Err("Existing MBR sector must be 512 bytes.".into());
    }
    if !(0x80..=0x8F).contains(&bios_id) {
        return Err(format!("BIOS ID 0x{:02X} out of valid HDD range (0x80..0x8F).", bios_id));
    }
    let mut out = [0u8; 512];
    let code: &[u8] = &[
        // 0x00: setup segments, stack at 0x0000:0x7C00, relocate 512B to 0x0000:0x0600
        0xFA, 0x31, 0xC0, 0x8E, 0xD8, 0x8E, 0xC0, 0x8E, 0xD0, 0xBC, 0x00, 0x7C, 0xFB, 0xFC,
        0xBE, 0x00, 0x7C, 0xBF, 0x00, 0x06, 0xB9, 0x00, 0x01, 0xF3, 0xA5,
        0xEA, 0x1E, 0x06, 0x00, 0x00, // jmp 0x0000:0x061E
        // 0x1E: force DL = bios_id, scan 4 primary MBR entries at 0x07BE for active flag 0x80
        0xB2, bios_id,
        0xBE, 0xBE, 0x07, 0xB9, 0x04, 0x00,
        // 0x26: loop_part
        0xF6, 0x04, 0x80, 0x75, 0x09, // test [si],0x80; jnz found (0x34)
        0x83, 0xC6, 0x10, 0xE2, 0xF6, // add si,16; loop loop_part (0x26)
        // 0x30: err_hang
        0xCD, 0x18, 0xEB, 0xFE,       // int 0x18; jmp $
        // 0x34: found — populate INT 13h DAP at 0x0660 and read active VBR to 0x0000:0x7C00
        0x56,
        0x8B, 0x44, 0x08, 0xA3, 0x68, 0x06, // dap.lba[0..2] = [si+8]
        0x8B, 0x44, 0x0A, 0xA3, 0x6A, 0x06, // dap.lba[2..4] = [si+10]
        0xBE, 0x60, 0x06, 0xB4, 0x42, 0xCD, 0x13,
        0x5E, 0x72, 0xE5,                   // pop si; jc err_hang (0x30)
        0x81, 0x3E, 0xFE, 0x7D, 0x55, 0xAA, 0x75, 0xDD, // verify VBR 0xAA55; jne err_hang (0x30)
        0xB2, bios_id,                      // restore DL = bios_id before jumping to VBR
        0xEA, 0x00, 0x7C, 0x00, 0x00,       // jmp 0x0000:0x7C00
    ];
    debug_assert_eq!(code.len(), 0x5A);
    out[..code.len()].copy_from_slice(code);
    // 0x60: 16-byte INT 13h Disk Address Packet (1 sector -> 0x0000:0x7C00)
    out[0x60] = 0x10;
    out[0x62] = 0x01;
    out[0x64] = 0x00;
    out[0x65] = 0x7C;
    // Preserve Disk Signature + 4 Partition Entries + 0x55AA signature
    out[440..512].copy_from_slice(&existing_mbr[440..512]);
    Ok(out)
}

pub fn write_mbr_bios_id(disk_index: i32, letters: &[String], bios_id: u8) -> Result<(), String> {
    let _ = verify_disk_safe(disk_index, false)?;
    let locked = lock_and_dismount_volumes(letters);
    let phys = match open_physical_disk(&format!("\\\\.\\PhysicalDrive{}", disk_index), true) {
        Ok(h) => h,
        Err(e) => { unlock_volumes(locked); return Err(e); }
    };
    let (_, sec) = get_disk_size_and_sector(phys.0);
    let s = sec.max(512);
    let orig = match crate::win32::read_raw_at(phys.0, 0, s as usize, s) {
        Ok(b) => b,
        Err(e) => { drop(phys); unlock_volumes(locked); return Err(e); }
    };
    let mut patched = orig.clone();
    let mbr512 = match build_bios_id_mbr_sector(&orig, bios_id) {
        Ok(m) => m,
        Err(e) => { drop(phys); unlock_volumes(locked); return Err(e); }
    };
    patched[..512].copy_from_slice(&mbr512);
    let wr = crate::win32::write_raw_exact(phys.0, 0, &patched, s);
    refresh_disk_properties(phys.0);
    drop(phys);
    unlock_volumes(locked);
    wr
}

// Convert a bootable multi-partition USB drive back into a clean, normal single-partition USB drive
// (wipes all partitions & bootloaders, removes custom autorun/DriveIcons, formats FAT32 <= 32GB or exFAT > 32GB).
pub fn restore_normal_single_partition_usb<F, L>(
    disk_index: i32,
    letters: &[String],
    label: &str,
    scheme_override: Option<&str>,
    fs_override: Option<&str>,
    cancel: &Arc<AtomicBool>,
    mut on_progress: F,
    mut on_log: L,
) -> Result<String, String>
where
    F: FnMut(f64, String),
    L: FnMut(String),
{
    let dev = verify_disk_safe(disk_index, false)?;
    on_log(format!("=== Restoring Disk {} ({}) to Normal Single-Partition USB ===", disk_index, dev.model));
    on_progress(10.0, "Clearing old DriveIcons & metadata...".into());

    for lt in letters {
        let root = if lt.ends_with('\\') { lt.clone() } else { format!("{}\\", lt.trim_end_matches(':')) };
        if root.len() >= 2 && root.as_bytes()[1] == b':' {
            let norm = format!("{}:\\", root.chars().next().unwrap().to_ascii_uppercase());
            let _ = crate::icons::remove_drive_icon(Path::new(&norm));
        }
    }

    // Clear old bootloaders / partition headers (first & last 16 MB)
    on_progress(25.0, "Wiping existing partitions & boot sectors...".into());
    secure_wipe(disk_index, letters, false, cancel.clone(), |_, m| on_progress(30.0, m))?;

    let is_large = dev.size > 32 * 1024 * 1024 * 1024;
    let scheme = scheme_override.unwrap_or(if is_large { "GPT" } else { "MBR" });
    let fs_type = fs_override.unwrap_or(if is_large { "exFAT" } else { "FAT32" });
    if fs_type.eq_ignore_ascii_case("FAT32") && is_large {
        return Err("Windows cannot format FAT32 partitions larger than 32 GB. Choose exFAT or NTFS.".into());
    }
    let clean_lbl = if label.trim().is_empty() { "USB DRIVE" } else { label.trim() };

    on_progress(50.0, format!("Creating single {} partition ({})...", fs_type, scheme));
    let (main_root, _, _) = format_and_partition(
        disk_index, letters, scheme, fs_type, clean_lbl, 0, true, false, 0, cancel,
        |ln| on_log(ln),
    )?;
    // Ensure non-bootable normal USB has no leftover custom autorun icon
    let _ = crate::icons::remove_drive_icon(Path::new(&main_root));
    on_progress(100.0, format!("READY — {} restored to normal single-partition USB!", main_root));
    Ok(format!(
        "Restored '{}' to a normal single-partition USB drive!\n\nDrive: {}\nFormat: {} / {}\nLabel: {}",
        dev.model, main_root, scheme, fs_type, sanitize_label(clean_lbl, fs_type)
    ))
}

pub fn run_tool_streaming<F>(exe: &str, args: &[&str], cancel: &Arc<AtomicBool>, mut on_line: F) -> Result<i32, String>
where
    F: FnMut(String),
{
    let mut child = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to launch {}: {}", exe, e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = std::sync::mpsc::channel::<String>();

    // Split on BOTH \n and \r so tools like DISM emit clean single-line progress updates!
    fn pump<R: Read>(mut r: R, tx: std::sync::mpsc::Sender<String>) {
        let mut buf = [0u8; 4096];
        let mut cur = Vec::<u8>::with_capacity(256);
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' || b == b'\r' {
                            if !cur.is_empty() {
                                let s = String::from_utf8_lossy(&cur).trim().to_string();
                                cur.clear();
                                if !s.is_empty() { let _ = tx.send(s); }
                            }
                        } else if cur.len() < 1024 {
                            cur.push(b);
                        }
                    }
                }
            }
        }
        if !cur.is_empty() {
            let s = String::from_utf8_lossy(&cur).trim().to_string();
            if !s.is_empty() { let _ = tx.send(s); }
        }
    }

    let t1 = stdout.map(|s| {
        let tx = tx.clone();
        thread::spawn(move || pump(s, tx))
    });
    let t2 = stderr.map(|s| {
        let tx = tx.clone();
        thread::spawn(move || pump(s, tx))
    });
    drop(tx);

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Err("Cancelled by user.".into());
        }
        match rx.recv_timeout(std::time::Duration::from_millis(120)) {
            Ok(line) => {
                if !line.trim().is_empty() { on_line(line); }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(Some(_)) = child.try_wait() { break; }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    while let Ok(line) = rx.try_recv() {
        if !line.trim().is_empty() { on_line(line); }
    }
    if let Some(h) = t1 { let _ = h.join(); }
    if let Some(h) = t2 { let _ = h.join(); }
    let status = child.wait().map_err(|e| e.to_string())?;
    Ok(status.code().unwrap_or(-1))
}


