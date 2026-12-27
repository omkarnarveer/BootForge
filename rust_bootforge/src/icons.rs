// icons.rs — Embedded 27-OS ICO resources, ISO embedded icon extractor ([AutoRun.Amd64] > [AutoRun]),
// Apple .icns parser, Win32 PrivateExtractIconsW PE icon extractor, autorun.inf & DriveIcons registry writer
#![allow(non_snake_case, non_camel_case_types, dead_code)]

use crate::models::{find_os, ExtractedIcon};
use crate::win32::{
    is_admin, load_embedded_rcdata, portable_data_dir, run_hidden, run_powershell,
    set_hidden_readonly, set_volume_label, to_wide, HICON, SHChangeNotify,
};
use std::fs;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};

#[link(name = "user32")]
extern "system" {
    fn PrivateExtractIconsW(lpszFile: *const u16, nIconIndex: i32, cxIcon: i32, cyIcon: i32, phicon: *mut HICON, piconid: *mut u32, nIcons: u32, flags: u32) -> u32;
    fn DestroyIcon(hIcon: HICON) -> i32;
    fn CreateIconFromResourceEx(presbits: *const u8, dwResSize: u32, fIcon: i32, dwVer: u32, cxDesired: i32, cyDesired: i32, Flags: u32) -> HICON;
    fn LoadImageW(hInst: *mut core::ffi::c_void, name: *const u16, typ: u32, cx: i32, cy: i32, fuLoad: u32) -> HICON;
    fn LookupIconIdFromDirectoryEx(presbits: *const u8, fIcon: i32, cxDesired: i32, cyDesired: i32, Flags: u32) -> i32;
    fn GetIconInfo(hIcon: HICON, piconinfo: *mut ICONINFO) -> i32;
    fn GetDC(hWnd: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn ReleaseDC(hWnd: *mut core::ffi::c_void, hDC: *mut core::ffi::c_void) -> i32;
}

#[repr(C)]
struct ICONINFO {
    fIcon: i32, xHotspot: u32, yHotspot: u32,
    hbmMask: *mut core::ffi::c_void,
    hbmColor: *mut core::ffi::c_void,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    biSize: u32, biWidth: i32, biHeight: i32, biPlanes: u16, biBitCount: u16,
    biCompression: u32, biSizeImage: u32, biXPelsPerMeter: i32, biYPelsPerMeter: i32,
    biClrUsed: u32, biClrImportant: u32,
}

#[repr(C)]
struct BITMAP {
    bmType: i32, bmWidth: i32, bmHeight: i32, bmWidthBytes: i32, bmPlanes: u16, bmBitsPixel: u16, bmBits: *mut core::ffi::c_void,
}

#[link(name = "gdi32")]
extern "system" {
    fn GetObjectW(h: *mut core::ffi::c_void, c: i32, pv: *mut core::ffi::c_void) -> i32;
    fn GetDIBits(hdc: *mut core::ffi::c_void, hbm: *mut core::ffi::c_void, start: u32, cLines: u32, lpvBits: *mut u8, lpbmi: *mut BITMAPINFOHEADER, usage: u32) -> i32;
    fn DeleteObject(ho: *mut core::ffi::c_void) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(hKey: isize, lpSubKey: *const u16, Reserved: u32, lpClass: *const u16, dwOptions: u32, samDesired: u32, lpSecurityAttributes: *const core::ffi::c_void, phkResult: *mut isize, lpdwDisposition: *mut u32) -> i32;
    fn RegSetValueExW(hKey: isize, lpValueName: *const u16, Reserved: u32, dwType: u32, lpData: *const u8, cbData: u32) -> i32;
    fn RegDeleteTreeW(hKey: isize, lpSubKey: *const u16) -> i32;
    fn RegCloseKey(hKey: isize) -> i32;
}

pub fn destroy_hicon(h: HICON) {
    if !h.is_null() {
        unsafe { DestroyIcon(h); }
    }
}

pub fn get_embedded_ico_bytes(os_id: &str) -> Option<&'static [u8]> {
    load_embedded_rcdata(find_os(os_id).res_id)
}

pub fn load_hicon_from_embedded(os_id: &str, size: i32) -> HICON {
    if let Some(bytes) = get_embedded_ico_bytes(os_id) {
        let h = load_hicon_from_ico_bytes(bytes, size);
        if !h.is_null() { return h; }
    }
    null_mut()
}

pub fn load_hicon_from_file(path: &str, size: i32) -> HICON {
    let wp = to_wide(path);
    let h = unsafe { LoadImageW(null_mut(), wp.as_ptr(), 1, size, size, 0x0010) }; // IMAGE_ICON | LR_LOADFROMFILE
    if !h.is_null() {
        return h;
    }
    // Fallback for PNG-compressed single-frame .ico files (e.g. macOS .icns conversions)
    if let Ok(bytes) = fs::read(path) {
        return load_hicon_from_ico_bytes(&bytes, size);
    }
    null_mut()
}

pub fn load_hicon_from_ico_bytes(data: &[u8], size: i32) -> HICON {
    if data.len() < 22 { return null_mut(); }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    if count == 0 || data.len() < 6 + count * 16 { return null_mut(); }
    // Choose closest frame >= size, else largest
    let mut best_idx = 0usize;
    let mut best_w = 0usize;
    for i in 0..count {
        let off = 6 + i * 16;
        let w = if data[off] == 0 { 256 } else { data[off] as usize };
        if w == size as usize { best_idx = i; break; }
        if w > best_w { best_w = w; best_idx = i; }
    }
    let off = 6 + best_idx * 16;
    let img_sz = u32::from_le_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]]) as usize;
    let img_off = u32::from_le_bytes([data[off + 12], data[off + 13], data[off + 14], data[off + 15]]) as usize;
    if img_off + img_sz > data.len() { return null_mut(); }
    unsafe {
        CreateIconFromResourceEx(data[img_off..].as_ptr(), img_sz as u32, 1, 0x00030000, size, size, 0)
    }
}

// Parse Apple .icns container returning raw largest embedded PNG bytes (zero dependencies!)
pub fn parse_icns_png_payload(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 || &data[0..4] != b"icns" { return None; }
    let total = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let mut pos = 8usize;
    let mut best: Option<Vec<u8>> = None;
    let mut best_len = 0usize;
    while pos + 8 <= data.len().min(total) {
        let elem_len = u32::from_be_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
        if elem_len < 8 || pos + elem_len > data.len() { break; }
        let payload = &data[pos + 8..pos + elem_len];
        if payload.len() >= 8 && &payload[0..8] == b"\x89PNG\r\n\x1a\n" && payload.len() > best_len {
            best_len = payload.len();
            best = Some(payload.to_vec());
        }
        pos += elem_len;
    }
    best
}

// Wrap a raw PNG frame into a single-entry valid PNG-encoded Windows .ico file
fn wrap_png_as_ico(png: &[u8], out_ico: &Path) -> Result<(), String> {
    if png.len() < 24 || &png[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("Not a valid PNG stream".into());
    }
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    let bw = if w >= 256 { 0u8 } else { w as u8 };
    let bh = if h >= 256 { 0u8 } else { h as u8 };
    let mut out = Vec::with_capacity(22 + png.len());
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&[bw, bh, 0, 0, 1, 0, 32, 0]);
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(png);
    if let Some(p) = out_ico.parent() { let _ = fs::create_dir_all(p); }
    fs::write(out_ico, out).map_err(|e| e.to_string())
}

// Extract highest-resolution embedded icon from Windows .exe / .dll into a valid uncompressed 32-bit BMP ICO
pub fn extract_pe_icon_to_ico(pe_path: &Path, out_ico: &Path) -> bool {
    let wp = to_wide(&pe_path.to_string_lossy());
    let mut hicon: HICON = null_mut();
    let mut id: u32 = 0;
    let n = unsafe { PrivateExtractIconsW(wp.as_ptr(), 0, 64, 64, &mut hicon, &mut id, 1, 0) };
    if n == 0 || hicon.is_null() { return false; }
    let ok = write_hicon_to_ico(hicon, out_ico);
    unsafe { DestroyIcon(hicon); }
    ok
}

fn write_hicon_to_ico(hicon: HICON, out_ico: &Path) -> bool {
    unsafe {
        let mut ii: ICONINFO = core::mem::zeroed();
        if GetIconInfo(hicon, &mut ii) == 0 || ii.hbmColor.is_null() {
            if !ii.hbmMask.is_null() { DeleteObject(ii.hbmMask); }
            return false;
        }
        let mut bm: BITMAP = core::mem::zeroed();
        GetObjectW(ii.hbmColor, core::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _);
        let w = bm.bmWidth.max(16) as u32;
        let h = bm.bmHeight.max(16) as u32;
        let mut bih = BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32, biHeight: h as i32, biPlanes: 1, biBitCount: 32,
            biCompression: 0, biSizeImage: w * h * 4,
            biXPelsPerMeter: 0, biYPelsPerMeter: 0, biClrUsed: 0, biClrImportant: 0,
        };
        let hdc = GetDC(null_mut());
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(hdc, ii.hbmColor, 0, h, pixels.as_mut_ptr(), &mut bih, 0);
        ReleaseDC(null_mut(), hdc);
        DeleteObject(ii.hbmColor);
        if !ii.hbmMask.is_null() { DeleteObject(ii.hbmMask); }
        if got == 0 { return false; }

        // Build ICO containing 32-bit bottom-up DIB + zeroed AND mask
        let mask_stride = ((w + 31) / 32) * 4;
        let mask_bytes = vec![0u8; (mask_stride * h) as usize];
        let dib_sz = 40 + pixels.len() + mask_bytes.len();
        bih.biHeight = (h * 2) as i32; // ICO spec: combined XOR+AND height
        let mut ico = Vec::with_capacity(22 + dib_sz);
        ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
        ico.extend_from_slice(&[if w >= 256 { 0 } else { w as u8 }, if h >= 256 { 0 } else { h as u8 }, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(dib_sz as u32).to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        let hdr_bytes = core::slice::from_raw_parts(&bih as *const _ as *const u8, 40);
        ico.extend_from_slice(hdr_bytes);
        ico.extend_from_slice(&pixels);
        ico.extend_from_slice(&mask_bytes);
        if let Some(p) = out_ico.parent() { let _ = fs::create_dir_all(p); }
        fs::write(out_ico, ico).is_ok()
    }
}

// Build a true multi-resolution Windows Explorer-compatible .ico (16/32/48/64/256) from any PNG/JPG/BMP/GIF/TIFF
// using built-in Windows System.Drawing (handles non-square & 4K logos cleanly!).
fn convert_image_to_multires_ico(src: &Path, out_ico: &Path) -> bool {
    let src_esc = src.to_string_lossy().replace('\'', "''");
    let dst_esc = out_ico.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$ErrorActionPreference='Stop'; \
         Add-Type -AssemblyName System.Drawing; \
         $img=[System.Drawing.Image]::FromFile('{src_esc}'); \
         $sizes=@(16,32,48,64,256); \
         $frames=New-Object System.Collections.Generic.List[byte[]]; \
         foreach($sz in $sizes){{ \
             $bmp=New-Object System.Drawing.Bitmap($sz,$sz,[System.Drawing.Imaging.PixelFormat]::Format32bppArgb); \
             $g=[System.Drawing.Graphics]::FromImage($bmp); \
             $g.Clear([System.Drawing.Color]::Transparent); \
             $g.InterpolationMode=[System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic; \
             $g.SmoothingMode=[System.Drawing.Drawing2D.SmoothingMode]::HighQuality; \
             $g.PixelOffsetMode=[System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality; \
             $scale=[Math]::Min($sz / [double]$img.Width, $sz / [double]$img.Height); \
             $nw=[Math]::Max(1,[int][Math]::Round($img.Width * $scale)); \
             $nh=[Math]::Max(1,[int][Math]::Round($img.Height * $scale)); \
             $ox=[int](($sz - $nw)/2); $oy=[int](($sz - $nh)/2); \
             $g.DrawImage($img,$ox,$oy,$nw,$nh); \
             $g.Dispose(); \
             if($sz -eq 256){{ \
                 $ms=New-Object System.IO.MemoryStream; \
                 $bmp.Save($ms,[System.Drawing.Imaging.ImageFormat]::Png); \
                 $frames.Add($ms.ToArray()); $ms.Dispose(); \
             }} else {{ \
                 $rect=New-Object System.Drawing.Rectangle(0,0,$sz,$sz); \
                 $bd=$bmp.LockBits($rect,[System.Drawing.Imaging.ImageLockMode]::ReadOnly,[System.Drawing.Imaging.PixelFormat]::Format32bppArgb); \
                 $px=New-Object byte[]($sz*$sz*4); \
                 [System.Runtime.InteropServices.Marshal]::Copy($bd.Scan0,$px,0,$px.Length); \
                 $bmp.UnlockBits($bd); \
                 $ms=New-Object System.IO.MemoryStream; $bw=New-Object System.IO.BinaryWriter($ms); \
                 $bw.Write([uint32]40); $bw.Write([int32]$sz); $bw.Write([int32]($sz*2)); \
                 $bw.Write([uint16]1); $bw.Write([uint16]32); $bw.Write([uint32]0); \
                 $bw.Write([uint32]($sz*$sz*4)); $bw.Write([int32]0); $bw.Write([int32]0); \
                 $bw.Write([uint32]0); $bw.Write([uint32]0); \
                 for($y=$sz-1;$y -ge 0;$y--){{ $bw.Write($px,$y*$sz*4,$sz*4) }}; \
                 $maskStride=[int]([Math]::Ceiling($sz/32.0)*4); \
                 $bw.Write((New-Object byte[]($maskStride*$sz))); \
                 $bw.Flush(); $frames.Add($ms.ToArray()); $bw.Dispose(); $ms.Dispose(); \
             }} \
             $bmp.Dispose(); \
         }} \
         $img.Dispose(); \
         $fs=[System.IO.File]::Create('{dst_esc}'); $w=New-Object System.IO.BinaryWriter($fs); \
         $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count); \
         $off=6+(16*$sizes.Count); \
         for($i=0;$i -lt $sizes.Count;$i++){{ \
             $sz=$sizes[$i]; $b=if($sz -ge 256){{[byte]0}}else{{[byte]$sz}}; \
             $w.Write($b); $w.Write($b); $w.Write([byte]0); $w.Write([byte]0); \
             $w.Write([uint16]1); $w.Write([uint16]32); \
             $w.Write([uint32]$frames[$i].Length); $w.Write([uint32]$off); \
             $off+=$frames[$i].Length; \
         }} \
         for($i=0;$i -lt $frames.Count;$i++){{ $w.Write($frames[$i]) }}; \
         $w.Dispose(); $fs.Dispose()"
    );
    matches!(run_powershell(&ps), Ok((0, _))) && out_ico.is_file() && fs::metadata(out_ico).map(|m| m.len() > 100).unwrap_or(false)
}

pub fn convert_any_to_ico(src: &Path, out_ico: &Path) -> bool {
    let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if let Some(p) = out_ico.parent() {
        if !p.exists() && p.parent().is_some() { let _ = fs::create_dir_all(p); }
    }
    // Avoid truncating file when source and destination resolve to the exact same path
    if let (Ok(cs), Ok(cd)) = (fs::canonicalize(src), fs::canonicalize(out_ico)) {
        if cs == cd { return true; }
    }
    match ext.as_str() {
        "ico" => {
            if let Ok(bytes) = fs::read(src) {
                if bytes.len() >= 22 && &bytes[0..4] == &[0, 0, 1, 0] {
                    return fs::write(out_ico, bytes).is_ok();
                }
            }
            false
        }
        "exe" | "dll" => extract_pe_icon_to_ico(src, out_ico),
        "icns" => {
            if let Ok(data) = fs::read(src) {
                if let Some(png) = parse_icns_png_payload(&data) {
                    let tmp = portable_data_dir().join("tmp_icns_frame.png");
                    if fs::write(&tmp, &png).is_ok() {
                        let ok = convert_image_to_multires_ico(&tmp, out_ico);
                        let _ = fs::remove_file(&tmp);
                        if ok { return true; }
                    }
                    return wrap_png_as_ico(&png, out_ico).is_ok();
                }
            }
            false
        }
        "png" => {
            if convert_image_to_multires_ico(src, out_ico) { return true; }
            if let Ok(png) = fs::read(src) {
                return wrap_png_as_ico(&png, out_ico).is_ok();
            }
            false
        }
        "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" => convert_image_to_multires_ico(src, out_ico),
        _ => false,
    }
}

// Prioritize [AutoRun.Amd64] / [AutoRun.x64] (real Windows setup.exe icon!) over [AutoRun]
pub fn parse_autorun_icon_ref(text: &str) -> Option<String> {
    let mut amd64_ref: Option<String> = None;
    let mut gen_ref: Option<String> = None;
    let mut sec = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') { continue; }
        if line.starts_with('[') && line.ends_with(']') {
            sec = line[1..line.len() - 1].trim().to_lowercase();
            continue;
        }
        if line.to_lowercase().starts_with("icon=") {
            let mut val = line[5..].trim().trim_matches('"').to_string();
            if let Some(comma) = val.rfind(',') {
                if val[comma + 1..].trim().chars().all(|c| c.is_ascii_digit() || c == '-') {
                    val.truncate(comma);
                }
            }
            let clean = val.trim().trim_start_matches(|c| c == '.' || c == '\\' || c == '/').replace('/', "\\");
            if clean.is_empty() { continue; }
            if sec == "autorun.amd64" || sec == "autorun.x64" { amd64_ref = Some(clean); }
            else if sec == "autorun" { gen_ref = Some(clean); }
        }
    }
    amd64_ref.or(gen_ref)
}

pub fn extract_official_icon_from_archive(arch: &mut crate::udf_reader::IsoArchive) -> ExtractedIcon {
    let out_dir = portable_data_dir().join("iso_icons");
    let _ = fs::create_dir_all(&out_dir);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let out_ico = out_dir.join(format!("iso_{}.ico", stamp));
    let tmp_dir = out_dir.join(format!("tmp_{}", stamp));
    let _ = fs::create_dir_all(&tmp_dir);
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

    let try_entry = |arch: &mut crate::udf_reader::IsoArchive, rel: &str, label: String| -> Option<ExtractedIcon> {
        let entry = arch.find(rel)?.clone();
        let ext = Path::new(&entry.rel_path).extension().and_then(|s| s.to_str()).unwrap_or("bin");
        let tmp_file = tmp_dir.join(format!("cand.{}", ext));
        let res = if arch.extract_file_to_path(&entry.path_lower, &tmp_file, &cancel, |_| {}).is_ok()
            && convert_any_to_ico(&tmp_file, &out_ico)
        {
            Some(ExtractedIcon { found: true, ico_path: out_ico.to_string_lossy().to_string(), source_label: label })
        } else {
            None
        };
        let _ = fs::remove_file(&tmp_file);
        res
    };

    // 1. autorun.inf ([AutoRun.Amd64] > [AutoRun]) straight from memory (zero mount!)
    if let Ok(raw) = arch.read_file_bytes("autorun.inf", 65536) {
        let txt = String::from_utf8_lossy(&raw);
        if let Some(rel) = parse_autorun_icon_ref(&txt) {
            let fname = Path::new(&rel).file_name().unwrap_or_default().to_string_lossy().to_string();
            if let Some(hit) = try_entry(arch, &rel, format!("autorun.inf -> {}", fname)) {
                let _ = fs::remove_dir_all(&tmp_dir);
                return hit;
            }
        }
    }

    // 2. macOS .VolumeIcon.icns
    for name in [".VolumeIcon.icns", "VolumeIcon.icns"] {
        if let Some(hit) = try_entry(arch, name, format!("macOS {}", name)) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return hit;
        }
    }

    // 3. Direct .ico / .icns files inside standard folders
    let ico_cands: Vec<String> = arch.entries.iter()
        .filter(|e| !e.is_dir)
        .filter(|e| {
            let pl = &e.path_lower;
            pl.ends_with(".ico") || pl.ends_with(".icns")
        })
        .map(|e| e.rel_path.clone())
        .take(12)
        .collect();
    for rel in ico_cands {
        let fname = Path::new(&rel).file_name().unwrap_or_default().to_string_lossy().to_string();
        if let Some(hit) = try_entry(arch, &rel, format!("Embedded {}", fname)) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return hit;
        }
    }

    // 4. PE setup executables
    for rel in ["setup.exe", "sources/setup.exe", "sources/SetupPrep.exe", "autorun.exe", "install.exe"] {
        let fname = Path::new(rel).file_name().unwrap_or_default().to_string_lossy().to_string();
        if let Some(hit) = try_entry(arch, rel, format!("Extracted from {}", fname)) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return hit;
        }
    }
    let _ = fs::remove_dir_all(&tmp_dir);
    ExtractedIcon::default()
}

pub fn extract_official_icon_from_folder(folder: &Path) -> ExtractedIcon {
    let out_dir = portable_data_dir().join("iso_icons");
    let _ = fs::create_dir_all(&out_dir);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let out_ico = out_dir.join(format!("iso_{}.ico", stamp));

    // 1. autorun.inf ([AutoRun.Amd64] > [AutoRun])
    if let Ok(entries) = fs::read_dir(folder) {
        for e in entries.flatten() {
            let nm = e.file_name().to_string_lossy().to_string();
            if nm.eq_ignore_ascii_case("autorun.inf") {
                if let Ok(txt) = fs::read_to_string(e.path()) {
                    if let Some(rel) = parse_autorun_icon_ref(&txt) {
                        let cand = folder.join(&rel);
                        if cand.is_file() && convert_any_to_ico(&cand, &out_ico) {
                            let label = format!("autorun.inf -> {}", cand.file_name().unwrap_or_default().to_string_lossy());
                            return ExtractedIcon { found: true, ico_path: out_ico.to_string_lossy().to_string(), source_label: label };
                        }
                    }
                }
            }
        }
    }

    // 2. macOS .VolumeIcon.icns
    for name in [".VolumeIcon.icns", "VolumeIcon.icns"] {
        let p = folder.join(name);
        if p.is_file() && convert_any_to_ico(&p, &out_ico) {
            return ExtractedIcon { found: true, ico_path: out_ico.to_string_lossy().to_string(), source_label: format!("macOS {}", name) };
        }
    }

    // 3. Direct .ico / .icns files
    for sub in ["", "boot", "sources", "isolinux", "EFI\\BOOT", ".disk"] {
        let dir = if sub.is_empty() { folder.to_path_buf() } else { folder.join(sub) };
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if (ext == "ico" || ext == "icns") && convert_any_to_ico(&p, &out_ico) {
                    return ExtractedIcon { found: true, ico_path: out_ico.to_string_lossy().to_string(), source_label: format!("Embedded {}", p.file_name().unwrap_or_default().to_string_lossy()) };
                }
            }
        }
    }

    // 4. setup.exe / sources\setup.exe / autorun.exe
    for rel in ["setup.exe", "sources\\setup.exe", "sources\\SetupPrep.exe", "autorun.exe", "install.exe"] {
        let p = folder.join(rel);
        if p.is_file() && extract_pe_icon_to_ico(&p, &out_ico) {
            return ExtractedIcon { found: true, ico_path: out_ico.to_string_lossy().to_string(), source_label: format!("Extracted from {}", p.file_name().unwrap_or_default().to_string_lossy()) };
        }
    }
    ExtractedIcon::default()
}

pub fn refresh_explorer_icon_cache(target_dir: &str) {
    let wt = to_wide(target_dir);
    unsafe {
        // SHCNE_UPDATEDIR (0x1000) & SHCNE_UPDATEITEM (0x2000) with SHCNF_PATHW (0x0005)
        SHChangeNotify(0x00001000, 0x0005, wt.as_ptr() as *const _, null());
        SHChangeNotify(0x00002000, 0x0005, wt.as_ptr() as *const _, null());
        // SHCNE_ASSOCCHANGED (0x08000000) forces shell icon redraw without Explorer restart
        SHChangeNotify(0x08000000, 0x0000, null(), null());
    }
    let _ = run_hidden("ie4uinit.exe", &["-show"]);
}

// Writes a cache-busting `bootforge_<ts>.ico` (removing previous `bootforge_*.ico`) + `autorun.inf`
// and updates volume label if target is a drive root. Returns the written `.ico` filename!
pub fn apply_icon_to_directory(target_dir: &Path, os_id: &str, label: &str, custom_ico_path: &str, hide_files: bool) -> Result<String, String> {
    if !target_dir.exists() {
        if target_dir.parent().is_none() {
            return Err(format!("Drive '{}' is not mounted or formatted yet.", target_dir.display()));
        }
        fs::create_dir_all(target_dir).map_err(|e| format!("Cannot access {}: {}", target_dir.display(), e))?;
    }

    // Remove previous BootForge icons (clear hidden/readonly first so overwrite never hits Access Denied)
    let inf_dest = target_dir.join("autorun.inf");
    set_hidden_readonly(&inf_dest.to_string_lossy(), false);
    if let Ok(entries) = fs::read_dir(target_dir) {
        for e in entries.flatten() {
            let nm = e.file_name().to_string_lossy().to_lowercase();
            if nm.starts_with("bootforge_") && nm.ends_with(".ico") {
                let p = e.path();
                // Do not delete source custom icon if user pointed directly to a file inside target_dir!
                let same_as_src = !custom_ico_path.is_empty()
                    && fs::canonicalize(&p).ok() == fs::canonicalize(custom_ico_path).ok()
                    && fs::canonicalize(&p).is_ok();
                if !same_as_src {
                    set_hidden_readonly(&p.to_string_lossy(), false);
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    // Cache-busting filename guarantees Windows Explorer immediately renders the new icon!
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let ico_name = format!("bootforge_{}.ico", ts);
    let ico_dest = target_dir.join(&ico_name);

    if !custom_ico_path.is_empty() && Path::new(custom_ico_path).is_file() {
        if !convert_any_to_ico(Path::new(custom_ico_path), &ico_dest) {
            return Err("Failed converting selected logo to a Windows multi-resolution .ico icon.".into());
        }
    } else if let Some(bytes) = get_embedded_ico_bytes(os_id) {
        fs::write(&ico_dest, bytes).map_err(|e| format!("Cannot write {} (is drive formatted & writable?): {}", ico_dest.display(), e))?;
    } else {
        return Err(format!("Embedded icon '{}' not found.", os_id));
    }

    let clean_lbl = if label.trim().is_empty() { "Bootable Media" } else { label.trim() };
    let inf = format!("[autorun]\r\nicon={},0\r\nlabel={}\r\n", ico_name, clean_lbl);
    fs::write(&inf_dest, inf.as_bytes()).map_err(|e| format!("Cannot write autorun.inf: {}", e))?;

    if hide_files {
        set_hidden_readonly(&ico_dest.to_string_lossy(), true);
        set_hidden_readonly(&inf_dest.to_string_lossy(), true);
    }

    // If targeting a drive root (e.g., "J:\"), also update its Windows filesystem volume label
    let ts_str = target_dir.to_string_lossy().to_string();
    if ts_str.len() <= 3 && ts_str.as_bytes().get(1) == Some(&b':') {
        let root = format!("{}:\\", ts_str.chars().next().unwrap().to_ascii_uppercase());
        let _ = set_volume_label(&root, &crate::win32::sanitize_label(clean_lbl, "NTFS"));
    }
    refresh_explorer_icon_cache(&ts_str);
    Ok(ico_name)
}

pub fn apply_registry_drive_icon(drive_letter: &str, ico_path: &str, label: &str) -> Result<(), String> {
    if !is_admin() { return Err("Administrator rights required for local DriveIcons registry entry.".into()); }
    let lt: String = drive_letter.trim().trim_end_matches(|c| c == '\\' || c == ':').to_uppercase().chars().take(1).collect();
    if lt.is_empty() { return Err("Invalid drive letter.".into()); }
    const HKEY_LOCAL_MACHINE: isize = 0x80000002u32 as isize;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;

    let set_sz = |sub: &str, val: &str| -> Result<(), String> {
        let wsub = to_wide(sub);
        let wval = to_wide(val);
        let mut hkey: isize = 0;
        let mut disp: u32 = 0;
        let rc = unsafe { RegCreateKeyExW(HKEY_LOCAL_MACHINE, wsub.as_ptr(), 0, null(), 0, KEY_SET_VALUE, null(), &mut hkey, &mut disp) };
        if rc != 0 { return Err(format!("RegCreateKeyExW failed (code {})", rc)); }
        let empty = to_wide("");
        let rc2 = unsafe { RegSetValueExW(hkey, empty.as_ptr(), 0, REG_SZ, wval.as_ptr() as *const u8, (wval.len() * 2) as u32) };
        unsafe { RegCloseKey(hkey); }
        if rc2 != 0 { return Err(format!("RegSetValueExW failed (code {})", rc2)); }
        Ok(())
    };
    let base = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\DriveIcons\\{}", lt);
    set_sz(&format!("{}\\DefaultIcon", base), &format!("{},0", ico_path))?;
    if !label.trim().is_empty() {
        let _ = set_sz(&format!("{}\\DefaultLabel", base), label.trim());
    }
    refresh_explorer_icon_cache(&format!("{}:\\", lt));
    Ok(())
}

pub fn remove_drive_icon(target_dir: &Path) -> Result<(), String> {
    if target_dir.exists() {
        let inf = target_dir.join("autorun.inf");
        if inf.exists() {
            set_hidden_readonly(&inf.to_string_lossy(), false);
            let _ = fs::remove_file(&inf);
        }
        if let Ok(entries) = fs::read_dir(target_dir) {
            for e in entries.flatten() {
                let nm = e.file_name().to_string_lossy().to_lowercase();
                if nm.starts_with("bootforge_") && nm.ends_with(".ico") {
                    let p = e.path();
                    set_hidden_readonly(&p.to_string_lossy(), false);
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
    let s = target_dir.to_string_lossy().to_string();
    if s.len() <= 3 && s.as_bytes().get(1) == Some(&b':') && is_admin() {
        let lt = s.chars().next().unwrap().to_ascii_uppercase();
        const HKEY_LOCAL_MACHINE: isize = 0x80000002u32 as isize;
        let sub = to_wide(&format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\DriveIcons\\{}", lt));
        unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, sub.as_ptr()); }
    }
    refresh_explorer_icon_cache(&s);
    Ok(())
}
