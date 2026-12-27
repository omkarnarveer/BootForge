// win32.rs — Zero-dependency Rust FFI layer for Windows kernel/shell/dialog/volume APIs & CRC32
#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};

pub type HANDLE = *mut core::ffi::c_void;
pub type HWND = *mut core::ffi::c_void;
pub type HINSTANCE = *mut core::ffi::c_void;
pub type HICON = *mut core::ffi::c_void;
pub type HRSRC = *mut core::ffi::c_void;
pub type HGLOBAL = *mut core::ffi::c_void;
pub type BOOL = i32;
pub type DWORD = u32;
pub type WORD = u16;
pub type UINT = u32;

pub const INVALID_HANDLE_VALUE: HANDLE = (-1isize) as HANDLE;
pub const GENERIC_READ: DWORD = 0x80000000;
pub const GENERIC_WRITE: DWORD = 0x40000000;
pub const FILE_SHARE_READ: DWORD = 0x00000001;
pub const FILE_SHARE_WRITE: DWORD = 0x00000002;
pub const OPEN_EXISTING: DWORD = 3;
pub const FILE_FLAG_WRITE_THROUGH: DWORD = 0x80000000;
pub const FILE_FLAG_SEQUENTIAL_SCAN: DWORD = 0x08000000;
pub const FILE_ATTRIBUTE_READONLY: DWORD = 0x01;
pub const FILE_ATTRIBUTE_HIDDEN: DWORD = 0x02;
pub const FILE_ATTRIBUTE_NORMAL: DWORD = 0x80;
pub const CREATE_NO_WINDOW: DWORD = 0x08000000;

pub const FSCTL_LOCK_VOLUME: DWORD = 0x00090018;
pub const FSCTL_UNLOCK_VOLUME: DWORD = 0x0009001C;
pub const FSCTL_DISMOUNT_VOLUME: DWORD = 0x00090020;
pub const IOCTL_DISK_GET_LENGTH_INFO: DWORD = 0x0007405C;
pub const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: DWORD = 0x000700A0;
pub const IOCTL_DISK_UPDATE_PROPERTIES: DWORD = 0x00070140;

#[repr(C)]
pub struct OPENFILENAMEW {
    pub lStructSize: DWORD,
    pub hwndOwner: HWND,
    pub hInstance: HINSTANCE,
    pub lpstrFilter: *const u16,
    pub lpstrCustomFilter: *mut u16,
    pub nMaxCustFilter: DWORD,
    pub nFilterIndex: DWORD,
    pub lpstrFile: *mut u16,
    pub nMaxFile: DWORD,
    pub lpstrFileTitle: *mut u16,
    pub nMaxFileTitle: DWORD,
    pub lpstrInitialDir: *const u16,
    pub lpstrTitle: *const u16,
    pub Flags: DWORD,
    pub nFileOffset: WORD,
    pub nFileExtension: WORD,
    pub lpstrDefExt: *const u16,
    pub lCustData: isize,
    pub lpfnHook: *const core::ffi::c_void,
    pub lpTemplateName: *const u16,
    pub pvReserved: *mut core::ffi::c_void,
    pub dwReserved: DWORD,
    pub FlagsEx: DWORD,
}

#[repr(C)]
pub struct BROWSEINFOW {
    pub hwndOwner: HWND,
    pub pidlRoot: *mut core::ffi::c_void,
    pub pszDisplayName: *mut u16,
    pub lpszTitle: *const u16,
    pub ulFlags: UINT,
    pub lpfn: *const core::ffi::c_void,
    pub lParam: isize,
    pub iImage: i32,
}

#[link(name = "kernel32")]
extern "system" {
    pub fn CreateFileW(lpFileName: *const u16, dwDesiredAccess: DWORD, dwShareMode: DWORD, lpSecurityAttributes: *const core::ffi::c_void, dwCreationDisposition: DWORD, dwFlagsAndAttributes: DWORD, hTemplateFile: HANDLE) -> HANDLE;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn DeviceIoControl(hDevice: HANDLE, dwIoControlCode: DWORD, lpInBuffer: *const core::ffi::c_void, nInBufferSize: DWORD, lpOutBuffer: *mut core::ffi::c_void, nOutBufferSize: DWORD, lpBytesReturned: *mut DWORD, lpOverlapped: *mut core::ffi::c_void) -> BOOL;
    pub fn SetFilePointerEx(hFile: HANDLE, liDistanceToMove: i64, lpNewFilePointer: *mut i64, dwMoveMethod: DWORD) -> BOOL;
    pub fn ReadFile(hFile: HANDLE, lpBuffer: *mut u8, nNumberOfBytesToRead: DWORD, lpNumberOfBytesRead: *mut DWORD, lpOverlapped: *mut core::ffi::c_void) -> BOOL;
    pub fn WriteFile(hFile: HANDLE, lpBuffer: *const u8, nNumberOfBytesToWrite: DWORD, lpNumberOfBytesWritten: *mut DWORD, lpOverlapped: *mut core::ffi::c_void) -> BOOL;
    pub fn GetLastError() -> DWORD;
    pub fn SetVolumeLabelW(lpRootPathName: *const u16, lpVolumeName: *const u16) -> BOOL;
    pub fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: DWORD) -> BOOL;
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
    pub fn FindResourceW(hModule: HINSTANCE, lpName: *const u16, lpType: *const u16) -> HRSRC;
    pub fn LoadResource(hModule: HINSTANCE, hResInfo: HRSRC) -> HGLOBAL;
    pub fn LockResource(hResData: HGLOBAL) -> *const u8;
    pub fn SizeofResource(hModule: HINSTANCE, hResInfo: HRSRC) -> DWORD;
    pub fn AttachConsole(dwProcessId: DWORD) -> BOOL;
    pub fn AllocConsole() -> BOOL;
    pub fn GetVolumeInformationW(lpRootPathName: *const u16, lpVolumeNameBuffer: *mut u16, nVolumeNameSize: DWORD, lpVolumeSerialNumber: *mut DWORD, lpMaximumComponentLength: *mut DWORD, lpFileSystemFlags: *mut DWORD, lpFileSystemNameBuffer: *mut u16, nFileSystemNameSize: DWORD) -> BOOL;
    pub fn GetDiskFreeSpaceExW(lpDirectoryName: *const u16, lpFreeBytesAvailableToCaller: *mut u64, lpTotalNumberOfBytes: *mut u64, lpTotalNumberOfFreeBytes: *mut u64) -> BOOL;
    pub fn GetDriveTypeW(lpRootPathName: *const u16) -> UINT;
}

#[link(name = "comdlg32")]
extern "system" {
    pub fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
    pub fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
}

#[link(name = "shell32")]
extern "system" {
    pub fn SHBrowseForFolderW(lpbi: *mut BROWSEINFOW) -> *mut core::ffi::c_void;
    pub fn SHGetPathFromIDListW(pidl: *const core::ffi::c_void, pszPath: *mut u16) -> BOOL;
    pub fn SHChangeNotify(wEventId: i32, uFlags: UINT, dwItem1: *const core::ffi::c_void, dwItem2: *const core::ffi::c_void);
    pub fn ShellExecuteW(hwnd: HWND, lpOperation: *const u16, lpFile: *const u16, lpParameters: *const u16, lpDirectory: *const u16, nShowCmd: i32) -> isize;
    pub fn IsUserAnAdmin() -> BOOL;
}

#[link(name = "ole32")]
extern "system" {
    pub fn CoTaskMemFree(pv: *mut core::ffi::c_void);
    pub fn CoInitializeEx(pvReserved: *mut core::ffi::c_void, dwCoInit: DWORD) -> i32;
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn relaunch_as_admin(iso_arg: Option<&str>) -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().to_string(),
        Err(_) => return false,
    };
    let verb = to_wide("runas");
    let file = to_wide(&exe);
    let params = iso_arg.map(|s| to_wide(&format!("\"{}\"", s)));
    let p_ptr = params.as_ref().map(|v| v.as_ptr()).unwrap_or(null());
    let ret = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), p_ptr, null(), 1) };
    ret > 32
}

pub fn open_url(url: &str) {
    let verb = to_wide("open");
    let target = to_wide(url);
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), null(), null(), 1); }
}

pub fn load_embedded_rcdata(res_id: u16) -> Option<&'static [u8]> {
    unsafe {
        let hmod = GetModuleHandleW(null());
        let name = res_id as usize as *const u16;
        let rt_rcdata = 10usize as *const u16;
        let hres = FindResourceW(hmod, name, rt_rcdata);
        if hres.is_null() { return None; }
        let hglob = LoadResource(hmod, hres);
        if hglob.is_null() { return None; }
        let ptr = LockResource(hglob);
        let len = SizeofResource(hmod, hres) as usize;
        if ptr.is_null() || len == 0 { return None; }
        Some(core::slice::from_raw_parts(ptr, len))
    }
}

pub fn portable_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("BootForge.data");
            if std::fs::create_dir_all(&p).is_ok() {
                let probe = p.join(".wt");
                if std::fs::write(&probe, b"1").is_ok() {
                    let _ = std::fs::remove_file(&probe);
                    return p;
                }
            }
        }
    }
    let fallback = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into())).join("BootForge");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

pub fn get_free_disk_bytes(dir_or_root: &str) -> u64 {
    let w = to_wide(dir_or_root);
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut free: u64 = 0;
    if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) != 0 } {
        avail
    } else {
        0
    }
}

// Pick a temp work directory on a fixed drive with enough free space (avoids filling C:\ during ESD->WIM split!)
pub fn pick_temp_work_dir(needed_bytes: u64) -> PathBuf {
    let local = portable_data_dir();
    if needed_bytes == 0 || get_free_disk_bytes(&local.to_string_lossy()) >= needed_bytes {
        return local;
    }
    let mut best_path: Option<PathBuf> = None;
    let mut best_free: u64 = 0;
    for c in b'C'..=b'Z' {
        let root = format!("{}:\\", c as char);
        let wr = to_wide(&root);
        // DRIVE_FIXED == 3
        if unsafe { GetDriveTypeW(wr.as_ptr()) } == 3 {
            let avail = get_free_disk_bytes(&root);
            if avail > best_free {
                best_free = avail;
                best_path = Some(PathBuf::from(root).join("BootForge.tmp"));
            }
        }
    }
    if let Some(p) = best_path {
        if best_free >= needed_bytes && std::fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    local
}

pub fn format_bytes(bytes: u64) -> String {
    let mut n = bytes as f64;
    for u in ["B", "KB", "MB", "GB", "TB"] {
        if n < 1024.0 || u == "TB" {
            return if u == "B" { format!("{:.0} B", n) } else { format!("{:.2} {}", n, u) };
        }
        n /= 1024.0;
    }
    format!("{:.2} TB", n)
}

pub fn format_duration(sec: f64) -> String {
    if sec < 0.0 || sec > 604800.0 { return "--:--".into(); }
    let s = sec as u64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let r = s % 60;
    if h > 0 { format!("{}:{:02}:{:02}", h, m, r) } else { format!("{:02}:{:02}", m, r) }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFFFFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB88320 } else { crc >> 1 };
        }
    }
    crc ^ 0xFFFFFFFF
}

pub fn sanitize_label(label: &str, fs: &str) -> String {
    let f = fs.to_uppercase();
    let raw = if label.trim().is_empty() { "BOOTFORGE" } else { label.trim() };
    if f == "FAT32" {
        let mut s = String::new();
        for c in raw.to_uppercase().chars() {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' { s.push(c); }
            else if c == ' ' { s.push('_'); }
        }
        let s = s.trim_matches('_').chars().take(11).collect::<String>();
        if s.is_empty() { "BOOTFORGE".into() } else { s }
    } else {
        let max_len = if f == "EXFAT" { 11 } else { 32 };
        let invalid = "*?/\\|.,;:+=[]<>\"";
        let s: String = raw.chars().filter(|c| !invalid.contains(*c)).take(max_len).collect();
        let s = s.trim().to_string();
        if s.is_empty() { "BOOTFORGE".into() } else { s }
    }
}

pub fn get_volume_label(root: &str) -> String {
    let wroot = to_wide(root);
    let mut name_buf = [0u16; 260];
    let ok = unsafe {
        GetVolumeInformationW(wroot.as_ptr(), name_buf.as_mut_ptr(), 260, null_mut(), null_mut(), null_mut(), null_mut(), 0)
    };
    if ok != 0 { from_wide(&name_buf) } else { String::new() }
}

pub fn set_volume_label(root: &str, label: &str) -> bool {
    let wr = to_wide(root);
    let wl = to_wide(label);
    unsafe { SetVolumeLabelW(wr.as_ptr(), wl.as_ptr()) != 0 }
}

pub fn set_hidden_readonly(path: &str, hide: bool) {
    let wp = to_wide(path);
    let attrs = if hide { FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_READONLY } else { FILE_ATTRIBUTE_NORMAL };
    unsafe { SetFileAttributesW(wp.as_ptr(), attrs); }
}

pub fn run_hidden(exe: &str, args: &[&str]) -> std::io::Result<(i32, String)> {
    let out = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()?;
    let code = out.status.code().unwrap_or(-1);
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    Ok((code, text))
}

pub fn run_powershell(script: &str) -> std::io::Result<(i32, String)> {
    run_hidden("powershell.exe", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
}

// Native Windows Open File Dialog (100% reliable on Win32 STA thread!)
pub fn pick_open_file(owner: HWND, title: &str, filter_pairs: &[(&str, &str)]) -> Option<String> {
    let mut filter = Vec::<u16>::new();
    for (desc, pat) in filter_pairs {
        filter.extend(OsStr::new(desc).encode_wide()); filter.push(0);
        filter.extend(OsStr::new(pat).encode_wide()); filter.push(0);
    }
    filter.push(0);
    let mut file_buf = vec![0u16; 4096];
    let wtitle = to_wide(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: core::mem::size_of::<OPENFILENAMEW>() as DWORD,
        hwndOwner: owner,
        hInstance: null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as DWORD,
        lpstrFileTitle: null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: null(),
        lpstrTitle: wtitle.as_ptr(),
        Flags: 0x00080000 | 0x00001000 | 0x00000800 | 0x00000008, // EXPLORER | FILEMUSTEXIST | PATHMUSTEXIST | NOCHANGEDIR
        nFileOffset: 0, nFileExtension: 0, lpstrDefExt: null(), lCustData: 0,
        lpfnHook: null(), lpTemplateName: null(), pvReserved: null_mut(), dwReserved: 0, FlagsEx: 0,
    };
    if unsafe { GetOpenFileNameW(&mut ofn) != 0 } {
        Some(from_wide(&file_buf))
    } else { None }
}

pub fn pick_save_file(owner: HWND, title: &str, default_name: &str, filter_pairs: &[(&str, &str)]) -> Option<String> {
    let mut filter = Vec::<u16>::new();
    for (desc, pat) in filter_pairs {
        filter.extend(OsStr::new(desc).encode_wide()); filter.push(0);
        filter.extend(OsStr::new(pat).encode_wide()); filter.push(0);
    }
    filter.push(0);
    let mut file_buf = vec![0u16; 4096];
    let def_w = to_wide(default_name);
    let copy_len = def_w.len().min(file_buf.len());
    file_buf[..copy_len].copy_from_slice(&def_w[..copy_len]);
    let wtitle = to_wide(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: core::mem::size_of::<OPENFILENAMEW>() as DWORD,
        hwndOwner: owner,
        hInstance: null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as DWORD,
        lpstrFileTitle: null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: null(),
        lpstrTitle: wtitle.as_ptr(),
        Flags: 0x00080000 | 0x00000002 | 0x00000008, // EXPLORER | OVERWRITEPROMPT | NOCHANGEDIR
        nFileOffset: 0, nFileExtension: 0, lpstrDefExt: null(), lCustData: 0,
        lpfnHook: null(), lpTemplateName: null(), pvReserved: null_mut(), dwReserved: 0, FlagsEx: 0,
    };
    if unsafe { GetSaveFileNameW(&mut ofn) != 0 } {
        Some(from_wide(&file_buf))
    } else { None }
}

pub fn pick_folder(owner: HWND, title: &str) -> Option<String> {
    let mut disp = [0u16; 260];
    let wtitle = to_wide(title);
    let mut bi = BROWSEINFOW {
        hwndOwner: owner,
        pidlRoot: null_mut(),
        pszDisplayName: disp.as_mut_ptr(),
        lpszTitle: wtitle.as_ptr(),
        ulFlags: 0x00000040 | 0x00000001, // BIF_NEWDIALOGSTYLE | BIF_RETURNONLYFSDIRS
        lpfn: null(), lParam: 0, iImage: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&mut bi);
        if pidl.is_null() { return None; }
        let mut path_buf = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl);
        if ok != 0 { Some(from_wide(&path_buf)) } else { None }
    }
}

pub struct SafeHandle(pub HANDLE);
impl Drop for SafeHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0); }
        }
    }
}

pub fn open_physical_disk(path: &str, write: bool) -> Result<SafeHandle, String> {
    let wp = to_wide(path);
    let access = GENERIC_READ | if write { GENERIC_WRITE } else { 0 };
    let flags = if write { FILE_FLAG_WRITE_THROUGH } else { FILE_FLAG_SEQUENTIAL_SCAN };
    let h = unsafe { CreateFileW(wp.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, flags, null_mut()) };
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        return Err(format!("Cannot open {} (Win32 error {}). Administrator privileges required.", path, err));
    }
    Ok(SafeHandle(h))
}

pub fn get_disk_size_and_sector(h: HANDLE) -> (u64, u32) {
    let mut len: i64 = 0;
    let mut ret: DWORD = 0;
    let mut sec: u32 = 512;
    let ok_len = unsafe {
        DeviceIoControl(h, IOCTL_DISK_GET_LENGTH_INFO, null(), 0, &mut len as *mut i64 as *mut _, 8, &mut ret, null_mut())
    };
    let mut geom = [0u8; 256];
    if unsafe { DeviceIoControl(h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, null(), 0, geom.as_mut_ptr() as *mut _, 256, &mut ret, null_mut()) != 0 } {
        let bps = u32::from_le_bytes([geom[20], geom[21], geom[22], geom[23]]);
        if (512..=4096).contains(&bps) { sec = bps; }
        if ok_len == 0 {
            len = i64::from_le_bytes([geom[24], geom[25], geom[26], geom[27], geom[28], geom[29], geom[30], geom[31]]);
        }
    }
    (len.max(0) as u64, sec)
}

pub fn read_raw_at(h: HANDLE, offset: u64, length: usize, sec: u32) -> Result<Vec<u8>, String> {
    let s = sec as u64;
    let a_off = (offset / s) * s;
    let lead = (offset - a_off) as usize;
    let a_len = ((lead + length + sec as usize - 1) / sec as usize) * sec as usize;
    let mut np: i64 = 0;
    if unsafe { SetFilePointerEx(h, a_off as i64, &mut np, 0) == 0 } {
        return Err(format!("Seek failed at offset {}", offset));
    }
    let mut buf = vec![0u8; a_len];
    let mut got: DWORD = 0;
    if unsafe { ReadFile(h, buf.as_mut_ptr(), a_len as DWORD, &mut got, null_mut()) == 0 } {
        return Err(format!("ReadFile failed at offset {} (Win32 {})", offset, unsafe { GetLastError() }));
    }
    let end = (lead + length).min(got as usize);
    if end <= lead { return Ok(Vec::new()); }
    Ok(buf[lead..end].to_vec())
}

pub fn write_raw_exact(h: HANDLE, offset: u64, data: &[u8], sec: u32) -> Result<(), String> {
    if offset % (sec as u64) != 0 || data.len() % (sec as usize) != 0 {
        return Err("Unaligned raw write blocked.".into());
    }
    let mut np: i64 = 0;
    if unsafe { SetFilePointerEx(h, offset as i64, &mut np, 0) == 0 } {
        return Err(format!("Seek failed at {}", offset));
    }
    let mut w: DWORD = 0;
    if unsafe { WriteFile(h, data.as_ptr(), data.len() as DWORD, &mut w, null_mut()) == 0 } || w as usize != data.len() {
        return Err(format!("WriteFile failed at {} (Win32 {})", offset, unsafe { GetLastError() }));
    }
    Ok(())
}

pub fn lock_and_dismount_volumes(letters: &[String]) -> Vec<SafeHandle> {
    let mut out = Vec::new();
    for raw in letters {
        let lt = raw.trim().trim_end_matches(|c| c == '\\' || c == ':');
        if lt.is_empty() { continue; }
        let p = to_wide(&format!("\\\\.\\{}:", lt));
        let h = unsafe { CreateFileW(p.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            let mut r: DWORD = 0;
            unsafe {
                DeviceIoControl(h, FSCTL_LOCK_VOLUME, null(), 0, null_mut(), 0, &mut r, null_mut());
                DeviceIoControl(h, FSCTL_DISMOUNT_VOLUME, null(), 0, null_mut(), 0, &mut r, null_mut());
            }
            out.push(SafeHandle(h));
        }
    }
    out
}

pub fn unlock_volumes(handles: Vec<SafeHandle>) {
    for sh in handles {
        let mut r: DWORD = 0;
        unsafe { DeviceIoControl(sh.0, FSCTL_UNLOCK_VOLUME, null(), 0, null_mut(), 0, &mut r, null_mut()); }
        drop(sh);
    }
}

pub fn refresh_disk_properties(h: HANDLE) {
    let mut r: DWORD = 0;
    unsafe { DeviceIoControl(h, IOCTL_DISK_UPDATE_PROPERTIES, null(), 0, null_mut(), 0, &mut r, null_mut()); }
}
