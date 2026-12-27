// imapi_ffi.rs — Safe Rust bindings to our statically linked C++ IMAPI2/IMAPI2FS COM shim
use crate::models::OpticalDrive;
use crate::win32::{from_wide, to_wide};
use std::ffi::c_void;

type BfProgressCb = extern "C" fn(f64, *const u16, u64, u64, *mut c_void);
type BfLogCb = extern "C" fn(*const u16, *mut c_void);

extern "C" {
    fn bf_imapi_is_available() -> i32;
    fn bf_imapi_list_drives(out_buf: *mut u16, out_cap: usize, err_buf: *mut u16, err_cap: usize) -> i32;
    fn bf_imapi_create_iso(
        src_dir: *const u16,
        out_iso: *const u16,
        label: *const u16,
        fs_mode: i32,
        boot_bios: *const u16,
        boot_uefi: *const u16,
        cb: Option<BfProgressCb>,
        log_cb: Option<BfLogCb>,
        user: *mut c_void,
        out_bytes: *mut u64,
        err_buf: *mut u16,
        err_cap: usize,
    ) -> i32;
    fn bf_imapi_burn_iso(
        drive: *const u16,
        iso_path: *const u16,
        verify: i32,
        eject: i32,
        finalize: i32,
        cb: Option<BfProgressCb>,
        log_cb: Option<BfLogCb>,
        user: *mut c_void,
        err_buf: *mut u16,
        err_cap: usize,
    ) -> i32;
    fn bf_imapi_erase(drive: *const u16, full: i32, err_buf: *mut u16, err_cap: usize) -> i32;
    fn bf_imapi_eject(drive: *const u16) -> i32;
}

struct CbCtx<'a> {
    progress: &'a mut dyn FnMut(f64, String, u64, u64),
    log: &'a mut dyn FnMut(String),
}

extern "C" fn tramp_progress(pct: f64, stage: *const u16, done: u64, total: u64, user: *mut c_void) {
    if user.is_null() { return; }
    let ctx = unsafe { &mut *(user as *mut CbCtx) };
    let mut len = 0usize;
    if !stage.is_null() {
        unsafe { while *stage.add(len) != 0 && len < 512 { len += 1; } }
        let s = unsafe { String::from_utf16_lossy(core::slice::from_raw_parts(stage, len)) };
        (ctx.progress)(pct, s, done, total);
    }
}

extern "C" fn tramp_log(msg: *const u16, user: *mut c_void) {
    if user.is_null() || msg.is_null() { return; }
    let ctx = unsafe { &mut *(user as *mut CbCtx) };
    let mut len = 0usize;
    unsafe { while *msg.add(len) != 0 && len < 1024 { len += 1; } }
    let s = unsafe { String::from_utf16_lossy(core::slice::from_raw_parts(msg, len)) };
    (ctx.log)(s);
}

pub fn is_available() -> bool {
    unsafe { bf_imapi_is_available() != 0 }
}

pub fn list_optical_drives() -> Vec<OpticalDrive> {
    let mut out = vec![0u16; 16384];
    let mut err = vec![0u16; 512];
    let n = unsafe { bf_imapi_list_drives(out.as_mut_ptr(), out.len(), err.as_mut_ptr(), err.len()) };
    if n <= 0 { return Vec::new(); }
    let text = from_wide(&out);
    let mut list = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split('|').collect();
        if cols.len() >= 8 {
            list.push(OpticalDrive {
                id: cols[0].to_string(),
                name: cols[1].trim().to_string(),
                path: cols[2].trim_end_matches('\\').to_string(),
                has_media: cols[3] == "1",
                media_type: cols[4].parse().unwrap_or(0),
                is_blank: cols[5] == "1",
                free_bytes: cols[6].parse().unwrap_or(0),
                total_bytes: cols[7].parse().unwrap_or(0),
            });
        }
    }
    list
}

pub fn create_iso(
    src_dir: &str,
    out_iso: &str,
    label: &str,
    fs_mode: i32,
    boot_bios: &str,
    boot_uefi: &str,
    progress: &mut dyn FnMut(f64, String, u64, u64),
    log: &mut dyn FnMut(String),
) -> Result<u64, String> {
    let ws = to_wide(src_dir);
    let wo = to_wide(out_iso);
    let wl = to_wide(label);
    let wb = to_wide(boot_bios);
    let wu = to_wide(boot_uefi);
    let mut err = vec![0u16; 1024];
    let mut out_bytes: u64 = 0;
    let mut ctx = CbCtx { progress, log };
    let rc = unsafe {
        bf_imapi_create_iso(
            ws.as_ptr(), wo.as_ptr(), wl.as_ptr(), fs_mode,
            wb.as_ptr(), wu.as_ptr(),
            Some(tramp_progress), Some(tramp_log),
            &mut ctx as *mut CbCtx as *mut c_void,
            &mut out_bytes, err.as_mut_ptr(), err.len(),
        )
    };
    if rc != 0 { Err(from_wide(&err)) } else { Ok(out_bytes) }
}

pub fn burn_iso(
    drive: &str,
    iso_path: &str,
    verify: bool,
    eject: bool,
    finalize: bool,
    progress: &mut dyn FnMut(f64, String, u64, u64),
    log: &mut dyn FnMut(String),
) -> Result<(), String> {
    let wd = to_wide(drive);
    let wi = to_wide(iso_path);
    let mut err = vec![0u16; 1024];
    let mut ctx = CbCtx { progress, log };
    let rc = unsafe {
        bf_imapi_burn_iso(
            wd.as_ptr(), wi.as_ptr(),
            if verify { 1 } else { 0 }, if eject { 1 } else { 0 }, if finalize { 1 } else { 0 },
            Some(tramp_progress), Some(tramp_log),
            &mut ctx as *mut CbCtx as *mut c_void,
            err.as_mut_ptr(), err.len(),
        )
    };
    if rc != 0 { Err(from_wide(&err)) } else { Ok(()) }
}

pub fn erase_disc(drive: &str, full: bool) -> Result<(), String> {
    let wd = to_wide(drive);
    let mut err = vec![0u16; 512];
    let rc = unsafe { bf_imapi_erase(wd.as_ptr(), if full { 1 } else { 0 }, err.as_mut_ptr(), err.len()) };
    if rc != 0 { Err(from_wide(&err)) } else { Ok(()) }
}

pub fn eject_disc(drive: &str) -> Result<(), String> {
    let wd = to_wide(drive);
    if unsafe { bf_imapi_eject(wd.as_ptr()) } == 0 { Ok(()) } else { Err("Eject failed".into()) }
}
