// ui_dialogs.rs — Native Win32 modal & utility dialogs:
// 1. Rufus Windows User Experience (exact layout match!)
// 2. Hardware CNG Parallel Checksums (MD5/SHA-1/SHA-256/SHA-512 + verify)
// 3. Live Diagnostic Log Viewer
// 4. Official OS Icon Studio (27 embedded icons + Extract from ISO + Apply Now)
// 5. Native C++ IMAPI2 CD/DVD/Blu-ray Burner
// 6. Folder -> Bootable ISO Builder & USB -> Raw Image Capture
// 7. Restore to Normal Single-Partition USB (choose Partition Scheme + File System + Label)
// 8. Official OS Downloads
#![allow(non_snake_case, dead_code)]

use crate::app_log;
use crate::crypto_hash::{compute_hashes_parallel, HashBundle};
use crate::hardware::list_storage_devices;
use crate::icons::{
    apply_icon_to_directory, apply_registry_drive_icon, convert_any_to_ico, destroy_hicon,
    load_hicon_from_embedded, load_hicon_from_file, remove_drive_icon,
};
use crate::imapi_ffi;
use crate::iso_inspector::inspect_image_file;
use crate::models::{find_os, OpticalDrive, WueOptions, OS_CATALOG};
use crate::orchestrator::folder_to_bootable_iso;
use crate::win32::{
    format_bytes, open_url, pick_folder, pick_open_file, pick_save_file, portable_data_dir,
    to_wide, GetModuleHandleW, HICON, HWND, UINT,
};
use crate::win32_ui::*;
use std::fs;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

fn white_brush() -> HBRUSH {
    unsafe { CreateSolidBrush(rgb(255, 255, 255)) }
}

fn hinst() -> crate::win32::HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

fn handle_white_ctlcolor(wparam: WPARAM) -> LRESULT {
    unsafe {
        let hdc = wparam as HDC;
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, rgb(24, 24, 28));
        SetBkColor(hdc, rgb(255, 255, 255));
        white_brush() as LRESULT
    }
}

fn make_dialog_win(class: &str, proc_fn: WNDPROC, parent: HWND, title: &str, w: i32, h: i32, user: isize) -> HWND {
    let hi = hinst();
    register_class(class, proc_fn, hi, white_brush());
    let (x, y) = center_rect(w, h);
    let wc = to_wide(class);
    let wt = to_wide(title);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            wc.as_ptr(),
            wt.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
            x, y, w, h, parent, null_mut(), hi, null_mut(),
        )
    };
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, user); }
    hwnd
}

// ============================================================================
// 1. EXACT RUFUS "Windows User Experience" Modal Dialog
// ============================================================================
struct WueState {
    opts: WueOptions,
    accepted: bool,
    cb_hw: HWND,
    cb_nro: HWND,
    cb_local: HWND,
    ed_user: HWND,
    cb_reg: HWND,
    cb_tel: HWND,
    cb_bit: HWND,
    cb_rep: HWND,
    has_existing: bool,
}

const ID_WUE_LOCAL: i32 = 1003;
const ID_WUE_OK: i32 = 1;
const ID_WUE_CANCEL: i32 = 2;

extern "system" fn wue_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WueState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let id = (wp & 0xFFFF) as i32;
            let code = ((wp >> 16) & 0xFFFF) as u16;
            if id == ID_WUE_LOCAL && code == BN_CLICKED {
                enable(st.ed_user, is_checked(st.cb_local));
                return 0;
            }
            if id == ID_WUE_OK && code == BN_CLICKED {
                st.opts.bypass_hw = is_checked(st.cb_hw);
                st.opts.bypass_nro = is_checked(st.cb_nro);
                st.opts.create_local = is_checked(st.cb_local);
                st.opts.local_username = get_text(st.ed_user).trim().to_string();
                st.opts.match_regional = is_checked(st.cb_reg);
                st.opts.disable_telemetry = is_checked(st.cb_tel);
                st.opts.disable_bitlocker = is_checked(st.cb_bit);
                if st.has_existing {
                    st.opts.replace_existing_unattend = is_checked(st.cb_rep);
                }
                st.accepted = true;
                unsafe { DestroyWindow(hwnd); }
                return 0;
            }
            if id == ID_WUE_CANCEL && code == BN_CLICKED {
                unsafe { DestroyWindow(hwnd); }
                return 0;
            }
        }
        WM_CLOSE => { unsafe { DestroyWindow(hwnd); } return 0; }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_wue_dialog(owner: HWND, opts: &mut WueOptions, has_existing_unattend: bool) -> bool {
    let hi = hinst();
    let f_norm = make_font("Segoe UI", 13, false);
    let f_head = make_font("Segoe UI", 13, false);
    let h = if has_existing_unattend { 326 } else { 296 };
    let mut state = Box::new(WueState {
        opts: opts.clone(),
        accepted: false,
        cb_hw: null_mut(), cb_nro: null_mut(), cb_local: null_mut(), ed_user: null_mut(),
        cb_reg: null_mut(), cb_tel: null_mut(), cb_bit: null_mut(), cb_rep: null_mut(),
        has_existing: has_existing_unattend,
    });
    let hwnd = make_dialog_win("BF_WUE_DLG", wue_proc, owner, "Windows User Experience", 470, h, state.as_mut() as *mut _ as isize);

    // Question icon matching Rufus screenshot
    let ic_ctrl = create_ctrl(hwnd, hi, "STATIC", "", SS_ICON, 0, 18, 18, 36, 36, 1000, f_norm);
    let q_icon = unsafe { LoadIconW(null_mut(), IDI_QUESTION) };
    unsafe { SendMessageW(ic_ctrl, STM_SETICON, q_icon as usize, 0); }

    create_ctrl(hwnd, hi, "STATIC", "Customize Windows installation?", SS_LEFT, 0, 62, 18, 360, 22, 1001, f_head);
    state.cb_hw = create_ctrl(hwnd, hi, "BUTTON", "Remove requirement for 4GB+ RAM, Secure Boot and TPM 2.0", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 46, 380, 22, 1002, f_norm);
    state.cb_nro = create_ctrl(hwnd, hi, "BUTTON", "Remove requirement for an online Microsoft account", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 74, 380, 22, 1004, f_norm);
    state.cb_local = create_ctrl(hwnd, hi, "BUTTON", "Create a local account with username:", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 102, 240, 22, ID_WUE_LOCAL, f_norm);
    state.ed_user = create_ctrl(hwnd, hi, "EDIT", &opts.local_username, ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 305, 101, 134, 24, 1005, f_norm);
    state.cb_reg = create_ctrl(hwnd, hi, "BUTTON", "Set regional options to the same values as this user's", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 132, 380, 22, 1006, f_norm);
    state.cb_tel = create_ctrl(hwnd, hi, "BUTTON", "Disable data collection (Skip privacy questions)", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 160, 380, 22, 1007, f_norm);
    state.cb_bit = create_ctrl(hwnd, hi, "BUTTON", "Disable BitLocker automatic device encryption", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 188, 380, 22, 1008, f_norm);

    let btn_y = if has_existing_unattend {
        state.cb_rep = create_ctrl(hwnd, hi, "BUTTON", "Replace existing autounattend.xml found inside ISO (e.g. Tiny11)", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 62, 216, 385, 22, 1009, f_norm);
        set_checked(state.cb_rep, opts.replace_existing_unattend);
        252
    } else {
        222
    };

    create_ctrl(hwnd, hi, "BUTTON", "OK", BS_DEFPUSHBUTTON | WS_TABSTOP, 0, 258, btn_y, 88, 26, ID_WUE_OK, f_norm);
    create_ctrl(hwnd, hi, "BUTTON", "Cancel", BS_PUSHBUTTON | WS_TABSTOP, 0, 354, btn_y, 88, 26, ID_WUE_CANCEL, f_norm);

    set_checked(state.cb_hw, opts.bypass_hw);
    set_checked(state.cb_nro, opts.bypass_nro);
    set_checked(state.cb_local, opts.create_local);
    enable(state.ed_user, opts.create_local);
    set_checked(state.cb_reg, opts.match_regional);
    set_checked(state.cb_tel, opts.disable_telemetry);
    set_checked(state.cb_bit, opts.disable_bitlocker);

    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f_norm); DeleteObject(f_head); }
    if state.accepted {
        *opts = state.opts.clone();
        true
    } else {
        false
    }
}

// ============================================================================
// 2. Hardware CNG Parallel Checksums Dialog
// ============================================================================
const WM_HASH_PROG: UINT = WM_APP + 21;
const WM_HASH_DONE: UINT = WM_APP + 22;

struct HashState {
    path: String,
    cancel: Arc<AtomicBool>,
    ed_md5: HWND, ed_sha1: HWND, ed_sha256: HWND, ed_sha512: HWND,
    ed_exp: HWND, lbl_match: HWND, lbl_stat: HWND, prog: HWND,
    last: Option<HashBundle>,
}

extern "system" fn hash_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut HashState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_HASH_PROG if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let b = unsafe { Box::from_raw(lp as *mut String) };
            unsafe { SendMessageW(st.prog, PBM_SETPOS, wp, 0); }
            set_text(st.lbl_stat, &b);
            return 0;
        }
        WM_HASH_DONE if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let res = unsafe { Box::from_raw(lp as *mut Result<HashBundle, String>) };
            match *res {
                Ok(hb) => {
                    set_text(st.ed_md5, &hb.md5);
                    set_text(st.ed_sha1, &hb.sha1);
                    set_text(st.ed_sha256, &hb.sha256);
                    set_text(st.ed_sha512, &hb.sha512);
                    unsafe { SendMessageW(st.prog, PBM_SETPOS, 100, 0); }
                    let mb = (hb.size_bytes as f64 / 1048576.0) / hb.elapsed_secs.max(0.001);
                    set_text(st.lbl_stat, &format!("Done in {:.2}s ({:.1} MB/s)", hb.elapsed_secs, mb));
                    st.last = Some(hb);
                }
                Err(e) => set_text(st.lbl_stat, &e),
            }
            return 0;
        }
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let id = (wp & 0xFFFF) as i32;
            match id {
                2001 => set_clipboard_text(hwnd, &get_text(st.ed_md5)),
                2002 => set_clipboard_text(hwnd, &get_text(st.ed_sha1)),
                2003 => set_clipboard_text(hwnd, &get_text(st.ed_sha256)),
                2004 => set_clipboard_text(hwnd, &get_text(st.ed_sha512)),
                2005 => {
                    if let Some(ref hb) = st.last {
                        let exp = get_text(st.ed_exp);
                        if let Some(alg) = hb.match_hex(&exp) {
                            set_text(st.lbl_match, &format!("MATCH — Verified authentic {} checksum!", alg));
                        } else {
                            set_text(st.lbl_match, "MISMATCH — Hash does NOT match MD5 / SHA-1 / SHA-256 / SHA-512!");
                        }
                    } else {
                        set_text(st.lbl_match, "Wait for hashing to finish first.");
                    }
                }
                2006 => { st.cancel.store(true, Ordering::Relaxed); unsafe { DestroyWindow(hwnd); } }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            st.cancel.store(true, Ordering::Relaxed);
            unsafe { DestroyWindow(hwnd); }
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_checksum_dialog(owner: HWND, file_path: &str) {
    if file_path.is_empty() || !Path::new(file_path).is_file() {
        msg_box(owner, "Checksums", "Select a valid ISO / IMG file first.", MB_ICONINFORMATION);
        return;
    }
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let fm = make_font("Consolas", 11, false);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut st = Box::new(HashState {
        path: file_path.to_string(),
        cancel: cancel.clone(),
        ed_md5: null_mut(), ed_sha1: null_mut(), ed_sha256: null_mut(), ed_sha512: null_mut(),
        ed_exp: null_mut(), lbl_match: null_mut(), lbl_stat: null_mut(), prog: null_mut(),
        last: None,
    });
    let hwnd = make_dialog_win("BF_HASH_DLG", hash_proc, owner, "Checksums (Hardware CNG Parallel)", 600, 320, st.as_mut() as *mut _ as isize);
    let fname = Path::new(file_path).file_name().unwrap_or_default().to_string_lossy().to_string();
    create_ctrl(hwnd, hi, "STATIC", &format!("File: {}", fname), SS_LEFT, 0, 14, 12, 560, 20, 0, f);
    create_ctrl(hwnd, hi, "STATIC", "MD5:", SS_LEFT, 0, 14, 42, 62, 20, 0, f);
    st.ed_md5 = create_ctrl(hwnd, hi, "EDIT", "", ES_READONLY | ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 80, 40, 420, 22, 0, fm);
    create_ctrl(hwnd, hi, "BUTTON", "Copy", BS_PUSHBUTTON, 0, 508, 39, 68, 24, 2001, f);
    create_ctrl(hwnd, hi, "STATIC", "SHA-1:", SS_LEFT, 0, 14, 70, 62, 20, 0, f);
    st.ed_sha1 = create_ctrl(hwnd, hi, "EDIT", "", ES_READONLY | ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 80, 68, 420, 22, 0, fm);
    create_ctrl(hwnd, hi, "BUTTON", "Copy", BS_PUSHBUTTON, 0, 508, 67, 68, 24, 2002, f);
    create_ctrl(hwnd, hi, "STATIC", "SHA-256:", SS_LEFT, 0, 14, 98, 62, 20, 0, f);
    st.ed_sha256 = create_ctrl(hwnd, hi, "EDIT", "", ES_READONLY | ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 80, 96, 420, 22, 0, fm);
    create_ctrl(hwnd, hi, "BUTTON", "Copy", BS_PUSHBUTTON, 0, 508, 95, 68, 24, 2003, f);
    create_ctrl(hwnd, hi, "STATIC", "SHA-512:", SS_LEFT, 0, 14, 126, 62, 20, 0, f);
    st.ed_sha512 = create_ctrl(hwnd, hi, "EDIT", "", ES_READONLY | ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 80, 124, 420, 22, 0, fm);
    create_ctrl(hwnd, hi, "BUTTON", "Copy", BS_PUSHBUTTON, 0, 508, 123, 68, 24, 2004, f);

    create_ctrl(hwnd, hi, "STATIC", "Expected:", SS_LEFT, 0, 14, 162, 62, 20, 0, f);
    st.ed_exp = create_ctrl(hwnd, hi, "EDIT", "", ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 80, 160, 420, 22, 0, fm);
    create_ctrl(hwnd, hi, "BUTTON", "Verify", BS_PUSHBUTTON, 0, 508, 159, 68, 24, 2005, f);
    st.lbl_match = create_ctrl(hwnd, hi, "STATIC", "", SS_LEFT, 0, 80, 188, 496, 20, 0, f);

    st.prog = create_ctrl(hwnd, hi, "msctls_progress32", "", 0, 0, 14, 218, 562, 18, 0, f);
    unsafe { SendMessageW(st.prog, PBM_SETRANGE32, 0, 100); }
    st.lbl_stat = create_ctrl(hwnd, hi, "STATIC", "Computing MD5 / SHA-1 / SHA-256 / SHA-512 in parallel...", SS_LEFT, 0, 14, 244, 460, 20, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Close", BS_PUSHBUTTON, 0, 496, 242, 80, 26, 2006, f);

    let p_owned = file_path.to_string();
    let hw_num = hwnd as usize;
    thread::spawn(move || {
        let res = compute_hashes_parallel(&p_owned, cancel, |pct, msg| {
            let b = Box::into_raw(Box::new(msg));
            unsafe { PostMessageW(hw_num as HWND, WM_HASH_PROG, pct as usize, b as isize); }
        });
        let b = Box::into_raw(Box::new(res));
        unsafe { PostMessageW(hw_num as HWND, WM_HASH_DONE, 0, b as isize); }
    });

    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); DeleteObject(fm); }
}

// ============================================================================
// 3. Live Log Dialog
// ============================================================================
struct LogState { ed: HWND }

extern "system" fn log_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut LogState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &*ptr };
            match (wp & 0xFFFF) as i32 {
                3001 => set_clipboard_text(hwnd, &get_text(st.ed)),
                3002 => {
                    if let Some(p) = pick_save_file(hwnd, "Save BootForge Log", "bootforge.log", &[("Log Files", "*.log"), ("All Files", "*.*")]) {
                        let _ = fs::write(p, get_text(st.ed).as_bytes());
                    }
                }
                3003 => { app_log::clear(); set_text(st.ed, ""); }
                3004 => { set_text(st.ed, &app_log::dump_all()); }
                3005 => { unsafe { DestroyWindow(hwnd); } }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE => { unsafe { DestroyWindow(hwnd); } return 0; }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_log_dialog(owner: HWND) {
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let fm = make_font("Consolas", 11, false);
    let mut st = Box::new(LogState { ed: null_mut() });
    let hwnd = make_dialog_win("BF_LOG_DLG", log_proc, owner, "BootForge Log", 660, 420, st.as_mut() as *mut _ as isize);
    st.ed = create_ctrl(hwnd, hi, "EDIT", &app_log::dump_all(), ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY | WS_VSCROLL | WS_HSCROLL, WS_EX_CLIENTEDGE, 12, 12, 622, 324, 0, fm);
    create_ctrl(hwnd, hi, "BUTTON", "Copy", BS_PUSHBUTTON, 0, 12, 344, 76, 26, 3001, f);
    create_ctrl(hwnd, hi, "BUTTON", "Save...", BS_PUSHBUTTON, 0, 96, 344, 76, 26, 3002, f);
    create_ctrl(hwnd, hi, "BUTTON", "Clear", BS_PUSHBUTTON, 0, 180, 344, 76, 26, 3003, f);
    create_ctrl(hwnd, hi, "BUTTON", "Refresh", BS_PUSHBUTTON, 0, 264, 344, 76, 26, 3004, f);
    create_ctrl(hwnd, hi, "BUTTON", "Close", BS_PUSHBUTTON, 0, 558, 344, 76, 26, 3005, f);
    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); DeleteObject(fm); }
}

// ============================================================================
// 4. Official OS Icon Studio (27 embedded icons + ISO Extract + Change Later)
// ============================================================================
struct IconState {
    os_id: String,
    custom_ico: String,
    label_out: String,
    iso_path: String,
    usb_root: String,
    reg_icons: bool,
    cmb_os: HWND,
    pic: HWND,
    lbl_src: HWND,
    ed_lbl: HWND,
    cb_reg: HWND,
    cur_hicon: HICON,
    applied: bool,
}

fn update_icon_preview(st: &mut IconState) {
    let new_ic = if !st.custom_ico.is_empty() && Path::new(&st.custom_ico).is_file() {
        load_hicon_from_file(&st.custom_ico, 64)
    } else {
        load_hicon_from_embedded(&st.os_id, 64)
    };
    if !new_ic.is_null() {
        let old = st.cur_hicon;
        unsafe { SendMessageW(st.pic, STM_SETICON, new_ic as usize, 0); }
        st.cur_hicon = new_ic;
        destroy_hicon(old);
    }
}

extern "system" fn icon_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut IconState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let id = (wp & 0xFFFF) as i32;
            let code = ((wp >> 16) & 0xFFFF) as u16;
            if id == 4001 && code == CBN_SELCHANGE {
                let idx = combo_get_idx(st.cmb_os).max(0) as usize;
                if let Some(entry) = OS_CATALOG.get(idx) {
                    st.os_id = entry.id.to_string();
                    st.custom_ico.clear();
                    set_text(st.lbl_src, &format!("Source: Embedded {} icon", entry.name));
                    update_icon_preview(st);
                }
            } else if id == 4002 {
                // Import custom PNG / JPG / BMP / GIF / ICO / ICNS / EXE / DLL
                if let Some(p) = pick_open_file(hwnd, "Choose OS Logo / Icon File", &[("Images, Icons & EXEs", "*.ico;*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.icns;*.exe;*.dll"), ("All Files", "*.*")]) {
                    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
                    let out = portable_data_dir().join(format!("custom_logo_{}.ico", ts));
                    if convert_any_to_ico(Path::new(&p), &out) {
                        st.custom_ico = out.to_string_lossy().to_string();
                        set_text(st.lbl_src, &format!("Source: {} (multi-res 16–256 .ico ready)", Path::new(&p).file_name().unwrap_or_default().to_string_lossy()));
                        update_icon_preview(st);
                    } else {
                        msg_box(hwnd, "Icon Studio", "Could not convert selected file to a multi-resolution Windows .ico icon.", MB_ICONERROR);
                    }
                }
            } else if id == 4003 {
                // Extract official icon from ISO
                let iso = if !st.iso_path.is_empty() && Path::new(&st.iso_path).is_file() {
                    Some(st.iso_path.clone())
                } else {
                    pick_open_file(hwnd, "Select ISO to Extract Official Icon", &[("ISO Images", "*.iso"), ("All Files", "*.*")])
                };
                if let Some(path) = iso {
                    if let Ok(info) = inspect_image_file(&path, true) {
                        if info.embedded_icon.found {
                            st.custom_ico = info.embedded_icon.ico_path;
                            set_text(st.lbl_src, &format!("Extracted: {}", info.embedded_icon.source_label));
                            update_icon_preview(st);
                        } else {
                            st.os_id = info.os_id;
                            st.custom_ico.clear();
                            let idx = OS_CATALOG.iter().position(|o| o.id == st.os_id).unwrap_or(26);
                            combo_set_idx(st.cmb_os, idx as i32);
                            set_text(st.lbl_src, &format!("No icon file inside ISO — matched {}", info.os_name));
                            update_icon_preview(st);
                        }
                    } else {
                        msg_box(hwnd, "Icon Studio", "Failed to mount or inspect the selected ISO.", MB_ICONERROR);
                    }
                }
            } else if id == 4004 {
                // Apply icon NOW non-destructively to USB drive or folder with cache-busting filename!
                let target = if !st.usb_root.is_empty() {
                    Some(st.usb_root.clone())
                } else {
                    pick_folder(hwnd, "Select USB Drive or Folder to Apply Icon")
                };
                if let Some(dir) = target {
                    if !Path::new(&dir).exists() {
                        msg_box(hwnd, "Icon Studio", &format!("Drive '{}' is not formatted or mounted yet.\n\nFormat/create the bootable USB first, or choose a different formatted folder.", dir), MB_ICONWARNING);
                        return 0;
                    }
                    let lbl = get_text(st.ed_lbl);
                    let reg = is_checked(st.cb_reg);
                    match apply_icon_to_directory(Path::new(&dir), &st.os_id, &lbl, &st.custom_ico, true) {
                        Ok(ico_name) => {
                            let mut reg_msg = String::new();
                            if reg && dir.len() >= 2 && dir.as_bytes()[1] == b':' {
                                let ico_path = Path::new(&dir).join(&ico_name).to_string_lossy().to_string();
                                match apply_registry_drive_icon(&dir, &ico_path, &lbl) {
                                    Ok(()) => reg_msg = "\nExplorer DriveIcons registry updated for instant refresh.".into(),
                                    Err(e) => reg_msg = format!("\nNote: DriveIcons skipped ({}).", e),
                                }
                            }
                            st.label_out = lbl;
                            st.reg_icons = reg;
                            st.applied = true;
                            app_log::log(format!("Applied OS icon '{}' ({}) to {}", st.os_id, ico_name, dir));
                            msg_box(hwnd, "Icon Studio — Updated!", &format!("Updated icon ({}) & autorun.inf on {}!{}\nPress F5 in File Explorer to view.", ico_name, dir, reg_msg), MB_ICONINFORMATION);
                        }
                        Err(e) => {
                            msg_box(hwnd, "Icon Studio", &format!("{}\n\n(Tip: If the USB is RAW/unformatted after a failed format, run START first.)", e), MB_ICONERROR);
                        }
                    }
                }
            } else if id == 4007 {
                // Remove custom icon & reset Explorer DriveIcons
                let target = if !st.usb_root.is_empty() {
                    Some(st.usb_root.clone())
                } else {
                    pick_folder(hwnd, "Select USB Drive or Folder to Remove Icon")
                };
                if let Some(dir) = target {
                    match remove_drive_icon(Path::new(&dir)) {
                        Ok(()) => {
                            app_log::log(format!("Removed BootForge icon & DriveIcons entry from {}", dir));
                            msg_box(hwnd, "Icon Studio", &format!("Removed BootForge icon & reset default icon on {}.", dir), MB_ICONINFORMATION);
                        }
                        Err(e) => { msg_box(hwnd, "Icon Studio", &e, MB_ICONERROR); }
                    }
                }
            } else if id == 4005 {
                st.label_out = get_text(st.ed_lbl);
                st.reg_icons = is_checked(st.cb_reg);
                st.applied = true;
                unsafe { DestroyWindow(hwnd); }
            } else if id == 4006 {
                unsafe { DestroyWindow(hwnd); }
            }
            return 0;
        }
        WM_CLOSE => {
            if !ptr.is_null() { destroy_hicon(unsafe { (*ptr).cur_hicon }); }
            unsafe { DestroyWindow(hwnd); }
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_icon_studio_dialog(
    owner: HWND,
    os_id: &mut String,
    custom_ico: &mut String,
    label: &mut String,
    iso_path: &str,
    usb_root: &str,
    reg_icons: &mut bool,
) -> bool {
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let mut st = Box::new(IconState {
        os_id: os_id.clone(),
        custom_ico: custom_ico.clone(),
        label_out: label.clone(),
        iso_path: iso_path.to_string(),
        usb_root: usb_root.to_string(),
        reg_icons: *reg_icons,
        cmb_os: null_mut(), pic: null_mut(), lbl_src: null_mut(), ed_lbl: null_mut(), cb_reg: null_mut(),
        cur_hicon: null_mut(), applied: false,
    });
    let hwnd = make_dialog_win("BF_ICON_DLG", icon_proc, owner, "Official OS Icon Studio (Update Logo Anytime)", 532, 304, st.as_mut() as *mut _ as isize);

    st.pic = create_ctrl(hwnd, hi, "STATIC", "", SS_ICON | SS_CENTERIMAGE, WS_EX_CLIENTEDGE, 16, 18, 86, 86, 0, f);
    create_ctrl(hwnd, hi, "STATIC", "Official OS Icon (27 embedded):", SS_LEFT, 0, 118, 18, 380, 18, 0, f);
    st.cmb_os = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 0, 118, 40, 384, 240, 4001, f);
    for e in OS_CATALOG { combo_add(st.cmb_os, &format!("{} ({})", e.name, e.family)); }
    let idx = OS_CATALOG.iter().position(|o| o.id.eq_ignore_ascii_case(&st.os_id)).unwrap_or(26);
    combo_set_idx(st.cmb_os, idx as i32);

    create_ctrl(hwnd, hi, "BUTTON", "Extract from ISO...", BS_PUSHBUTTON, 0, 118, 74, 184, 28, 4003, f);
    create_ctrl(hwnd, hi, "BUTTON", "Import Logo (PNG/JPG/ICO)...", BS_PUSHBUTTON, 0, 314, 74, 188, 28, 4002, f);

    let src_txt = if !st.custom_ico.is_empty() { format!("Source: {}", Path::new(&st.custom_ico).file_name().unwrap_or_default().to_string_lossy()) } else { format!("Source: Embedded {} icon", find_os(&st.os_id).name) };
    st.lbl_src = create_ctrl(hwnd, hi, "STATIC", &src_txt, SS_LEFT, 0, 16, 118, 486, 20, 0, f);

    create_ctrl(hwnd, hi, "STATIC", "Drive Label:", SS_LEFT, 0, 16, 150, 90, 20, 0, f);
    st.ed_lbl = create_ctrl(hwnd, hi, "EDIT", label, ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 118, 147, 384, 24, 0, f);
    st.cb_reg = create_ctrl(hwnd, hi, "BUTTON", "Update Windows Explorer DriveIcons registry (instant icon refresh)", BS_AUTOCHECKBOX, 0, 16, 184, 486, 22, 0, f);
    set_checked(st.cb_reg, *reg_icons);

    let apply_txt = if !usb_root.is_empty() { format!("Apply to {} Now", usb_root) } else { "Apply to Drive/Folder...".into() };
    create_ctrl(hwnd, hi, "BUTTON", &apply_txt, BS_PUSHBUTTON, 0, 16, 224, 174, 28, 4004, f);
    create_ctrl(hwnd, hi, "BUTTON", "Remove Icon", BS_PUSHBUTTON, 0, 198, 224, 108, 28, 4007, f);
    create_ctrl(hwnd, hi, "BUTTON", "Use Selected", BS_DEFPUSHBUTTON, 0, 326, 224, 96, 28, 4005, f);
    create_ctrl(hwnd, hi, "BUTTON", "Cancel", BS_PUSHBUTTON, 0, 428, 224, 74, 28, 4006, f);

    update_icon_preview(&mut st);
    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); }
    if st.applied {
        *os_id = st.os_id.clone();
        *custom_ico = st.custom_ico.clone();
        *label = st.label_out.clone();
        *reg_icons = st.reg_icons;
        true
    } else {
        false
    }
}

// ============================================================================
// 5. Native C++ IMAPI2 CD / DVD / Blu-ray Burner
// ============================================================================
const WM_BURN_STAT: UINT = WM_APP + 31;
const WM_BURN_DONE: UINT = WM_APP + 32;

struct BurnState {
    drives: Vec<OpticalDrive>,
    cmb: HWND, ed_iso: HWND, cb_ver: HWND, cb_ej: HWND, cb_fin: HWND,
    prog: HWND, lbl: HWND,
}

extern "system" fn burn_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut BurnState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_BURN_STAT if !ptr.is_null() => {
            let st = unsafe { &*ptr };
            let m = unsafe { Box::from_raw(lp as *mut String) };
            unsafe { SendMessageW(st.prog, PBM_SETPOS, wp, 0); }
            set_text(st.lbl, &m);
            return 0;
        }
        WM_BURN_DONE if !ptr.is_null() => {
            let st = unsafe { &*ptr };
            let r = unsafe { Box::from_raw(lp as *mut Result<String, String>) };
            match *r {
                Ok(m) => { set_text(st.lbl, &m); msg_box(hwnd, "CD / DVD Burner", &m, MB_ICONINFORMATION); }
                Err(e) => { set_text(st.lbl, &e); msg_box(hwnd, "CD / DVD Burner", &e, MB_ICONERROR); }
            }
            return 0;
        }
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            let id = (wp & 0xFFFF) as i32;
            match id {
                5001 => {
                    st.drives = imapi_ffi::list_optical_drives();
                    combo_clear(st.cmb);
                    for d in &st.drives {
                        combo_add(st.cmb, &format!("{} ({}) {}", d.name, d.path, if d.has_media { if d.is_blank { "[Blank]" } else { "[Has Disc]" } } else { "[Empty]" }));
                    }
                    if !st.drives.is_empty() { combo_set_idx(st.cmb, 0); }
                    set_text(st.lbl, &format!("IMAPI2 Ready — {} optical drive(s) detected.", st.drives.len()));
                }
                5002 => {
                    if let Some(p) = pick_open_file(hwnd, "Select ISO to Burn", &[("ISO Images", "*.iso"), ("All Files", "*.*")]) {
                        set_text(st.ed_iso, &p);
                    }
                }
                5003 => {
                    let di = combo_get_idx(st.cmb);
                    if di < 0 || di as usize >= st.drives.len() { msg_box(hwnd, "Burner", "No CD/DVD/BD recorder detected.", MB_ICONWARNING); return 0; }
                    let iso = get_text(st.ed_iso);
                    if !Path::new(&iso).is_file() { msg_box(hwnd, "Burner", "Select a valid ISO file first.", MB_ICONWARNING); return 0; }
                    let drive = st.drives[di as usize].path.clone();
                    let ver = is_checked(st.cb_ver);
                    let ej = is_checked(st.cb_ej);
                    let fin = is_checked(st.cb_fin);
                    let hw = hwnd as usize;
                    thread::spawn(move || {
                        let r = imapi_ffi::burn_iso(&drive, &iso, ver, ej, fin, &mut |p, s, _, _| {
                            let b = Box::into_raw(Box::new(s));
                            unsafe { PostMessageW(hw as HWND, WM_BURN_STAT, p as usize, b as isize); }
                        }, &mut |ln| app_log::log(ln))
                        .map(|_| "Disc burned successfully!".to_string());
                        let b = Box::into_raw(Box::new(r));
                        unsafe { PostMessageW(hw as HWND, WM_BURN_DONE, 0, b as isize); }
                    });
                }
                5004 => {
                    let di = combo_get_idx(st.cmb);
                    if di >= 0 && (di as usize) < st.drives.len() {
                        let _ = imapi_ffi::erase_disc(&st.drives[di as usize].path, false);
                        set_text(st.lbl, "Erase command completed.");
                    }
                }
                5005 => {
                    let di = combo_get_idx(st.cmb);
                    if di >= 0 && (di as usize) < st.drives.len() {
                        let _ = imapi_ffi::eject_disc(&st.drives[di as usize].path);
                    }
                }
                5006 => { unsafe { DestroyWindow(hwnd); } }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE => { unsafe { DestroyWindow(hwnd); } return 0; }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_burner_dialog(owner: HWND, default_iso: &str) {
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let mut st = Box::new(BurnState {
        drives: Vec::new(), cmb: null_mut(), ed_iso: null_mut(),
        cb_ver: null_mut(), cb_ej: null_mut(), cb_fin: null_mut(), prog: null_mut(), lbl: null_mut(),
    });
    let hwnd = make_dialog_win("BF_BURN_DLG", burn_proc, owner, "CD / DVD / Blu-ray Burner (Native C++ IMAPI2)", 540, 290, st.as_mut() as *mut _ as isize);
    create_ctrl(hwnd, hi, "STATIC", "Optical Drive:", SS_LEFT, 0, 16, 18, 92, 20, 0, f);
    st.cmb = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 114, 15, 316, 140, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Refresh", BS_PUSHBUTTON, 0, 438, 14, 78, 25, 5001, f);
    create_ctrl(hwnd, hi, "STATIC", "ISO Image:", SS_LEFT, 0, 16, 54, 92, 20, 0, f);
    st.ed_iso = create_ctrl(hwnd, hi, "EDIT", default_iso, ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 114, 51, 316, 24, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Browse...", BS_PUSHBUTTON, 0, 438, 50, 78, 25, 5002, f);
    st.cb_ver = create_ctrl(hwnd, hi, "BUTTON", "Verify disc after burn", BS_AUTOCHECKBOX, 0, 114, 88, 180, 22, 0, f);
    st.cb_ej = create_ctrl(hwnd, hi, "BUTTON", "Eject when done", BS_AUTOCHECKBOX, 0, 300, 88, 150, 22, 0, f);
    st.cb_fin = create_ctrl(hwnd, hi, "BUTTON", "Finalize disc (close session)", BS_AUTOCHECKBOX, 0, 114, 114, 240, 22, 0, f);
    set_checked(st.cb_ver, true);
    set_checked(st.cb_ej, true);
    set_checked(st.cb_fin, true);
    st.prog = create_ctrl(hwnd, hi, "msctls_progress32", "", 0, 0, 16, 152, 500, 20, 0, f);
    unsafe { SendMessageW(st.prog, PBM_SETRANGE32, 0, 100); }
    st.lbl = create_ctrl(hwnd, hi, "STATIC", "Checking IMAPI2 recorders...", SS_LEFT, 0, 16, 180, 500, 20, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Burn ISO", BS_DEFPUSHBUTTON, 0, 16, 212, 110, 28, 5003, f);
    create_ctrl(hwnd, hi, "BUTTON", "Quick Erase RW", BS_PUSHBUTTON, 0, 134, 212, 120, 28, 5004, f);
    create_ctrl(hwnd, hi, "BUTTON", "Eject", BS_PUSHBUTTON, 0, 262, 212, 80, 28, 5005, f);
    create_ctrl(hwnd, hi, "BUTTON", "Close", BS_PUSHBUTTON, 0, 436, 212, 80, 28, 5006, f);

    // Trigger initial scan
    unsafe { PostMessageW(hwnd, WM_COMMAND, 5001, 0); }
    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); }
}

// ============================================================================
// 6. Folder -> Bootable ISO Builder (C++ IMAPI2FS)
// ============================================================================
struct IsoBldState {
    os_id: String,
    custom_ico: String,
    ed_src: HWND, ed_out: HWND, ed_lbl: HWND, cb_icon: HWND, cmb_fs: HWND, prog: HWND, lbl: HWND,
    cancel: Arc<AtomicBool>,
}

const WM_ISO_STAT: UINT = WM_APP + 41;
const WM_ISO_DONE: UINT = WM_APP + 42;

extern "system" fn isobld_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut IsoBldState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_ISO_STAT if !ptr.is_null() => {
            let st = unsafe { &*ptr };
            let m = unsafe { Box::from_raw(lp as *mut String) };
            unsafe { SendMessageW(st.prog, PBM_SETPOS, wp, 0); }
            set_text(st.lbl, &m);
            return 0;
        }
        WM_ISO_DONE if !ptr.is_null() => {
            let st = unsafe { &*ptr };
            let r = unsafe { Box::from_raw(lp as *mut Result<u64, String>) };
            match *r {
                Ok(sz) => {
                    let m = format!("Created bootable ISO ({})!", format_bytes(sz));
                    set_text(st.lbl, &m);
                    msg_box(hwnd, "ISO Builder", &m, MB_ICONINFORMATION);
                }
                Err(e) => { set_text(st.lbl, &e); msg_box(hwnd, "ISO Builder", &e, MB_ICONERROR); }
            }
            return 0;
        }
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            match (wp & 0xFFFF) as i32 {
                6001 => {
                    if let Some(p) = pick_folder(hwnd, "Select Source Folder / USB Drive") {
                        set_text(st.ed_src, &p);
                    }
                }
                6002 => {
                    if let Some(p) = pick_save_file(hwnd, "Save Bootable ISO As", "BootForge.iso", &[("ISO Image", "*.iso")]) {
                        set_text(st.ed_out, &p);
                    }
                }
                6003 => {
                    let src = get_text(st.ed_src);
                    let out = get_text(st.ed_out);
                    let lbl = get_text(st.ed_lbl);
                    let fs_mode = combo_get_idx(st.cmb_fs).max(0);
                    let emb = is_checked(st.cb_icon);
                    if !Path::new(&src).is_dir() || out.trim().is_empty() {
                        msg_box(hwnd, "ISO Builder", "Choose both a valid source folder/USB and destination .iso path.", MB_ICONWARNING);
                        return 0;
                    }
                    let os_id = st.os_id.clone();
                    let ci = st.custom_ico.clone();
                    let cancel = st.cancel.clone();
                    let hw = hwnd as usize;
                    thread::spawn(move || {
                        let r = folder_to_bootable_iso(
                            &src, &out, &lbl, fs_mode, &os_id, &ci, emb, "", "", None, cancel,
                            |p, s| { let b = Box::into_raw(Box::new(s)); unsafe { PostMessageW(hw as HWND, WM_ISO_STAT, p as usize, b as isize); } },
                            |ln| app_log::log(ln),
                        );
                        let b = Box::into_raw(Box::new(r));
                        unsafe { PostMessageW(hw as HWND, WM_ISO_DONE, 0, b as isize); }
                    });
                }
                6004 => { st.cancel.store(true, Ordering::Relaxed); unsafe { DestroyWindow(hwnd); } }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            st.cancel.store(true, Ordering::Relaxed);
            unsafe { DestroyWindow(hwnd); }
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_iso_builder_dialog(owner: HWND, default_src: &str, os_id: &str, custom_ico: &str) {
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let mut st = Box::new(IsoBldState {
        os_id: os_id.to_string(), custom_ico: custom_ico.to_string(),
        ed_src: null_mut(), ed_out: null_mut(), ed_lbl: null_mut(), cb_icon: null_mut(), cmb_fs: null_mut(),
        prog: null_mut(), lbl: null_mut(), cancel: Arc::new(AtomicBool::new(false)),
    });
    let hwnd = make_dialog_win("BF_ISOBLD_DLG", isobld_proc, owner, "Build Bootable ISO (Folder / USB -> ISO)", 540, 290, st.as_mut() as *mut _ as isize);
    create_ctrl(hwnd, hi, "STATIC", "Source Folder:", SS_LEFT, 0, 16, 18, 96, 20, 0, f);
    st.ed_src = create_ctrl(hwnd, hi, "EDIT", default_src, ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 118, 15, 312, 24, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Browse...", BS_PUSHBUTTON, 0, 438, 14, 78, 25, 6001, f);
    create_ctrl(hwnd, hi, "STATIC", "Output ISO:", SS_LEFT, 0, 16, 54, 96, 20, 0, f);
    st.ed_out = create_ctrl(hwnd, hi, "EDIT", "", ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 118, 51, 312, 24, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Save As...", BS_PUSHBUTTON, 0, 438, 50, 78, 25, 6002, f);
    create_ctrl(hwnd, hi, "STATIC", "Volume Label:", SS_LEFT, 0, 16, 90, 96, 20, 0, f);
    st.ed_lbl = create_ctrl(hwnd, hi, "EDIT", "BOOTFORGE_ISO", ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 118, 87, 178, 24, 0, f);
    st.cmb_fs = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST, 0, 306, 87, 210, 140, 0, f);
    combo_add(st.cmb_fs, "ISO9660 + Joliet + UDF");
    combo_add(st.cmb_fs, "ISO9660 + Joliet");
    combo_add(st.cmb_fs, "UDF 1.02 Only");
    combo_set_idx(st.cmb_fs, 0);
    st.cb_icon = create_ctrl(hwnd, hi, "BUTTON", "Embed Official OS icon & autorun.inf (stages safely in temp dir)", BS_AUTOCHECKBOX, 0, 118, 122, 400, 22, 0, f);
    set_checked(st.cb_icon, true);
    st.prog = create_ctrl(hwnd, hi, "msctls_progress32", "", 0, 0, 16, 158, 500, 20, 0, f);
    unsafe { SendMessageW(st.prog, PBM_SETRANGE32, 0, 100); }
    st.lbl = create_ctrl(hwnd, hi, "STATIC", "Ready — El Torito BIOS/UEFI boot files auto-detected.", SS_LEFT, 0, 16, 185, 500, 20, 0, f);
    create_ctrl(hwnd, hi, "BUTTON", "Build ISO", BS_DEFPUSHBUTTON, 0, 316, 214, 110, 28, 6003, f);
    create_ctrl(hwnd, hi, "BUTTON", "Close", BS_PUSHBUTTON, 0, 436, 214, 80, 28, 6004, f);
    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); }
}

// ============================================================================
// 7. Clean & Restore to Normal Single-Partition USB Picker Dialog
// ============================================================================
struct RestoreState {
    scheme: String,
    fs_type: String,
    label: String,
    accepted: bool,
    cmb_scheme: HWND,
    cmb_fs: HWND,
    ed_lbl: HWND,
}

extern "system" fn restore_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut RestoreState;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_COMMAND if !ptr.is_null() => {
            let st = unsafe { &mut *ptr };
            match (wp & 0xFFFF) as i32 {
                1 => {
                    st.scheme = if combo_get_idx(st.cmb_scheme) == 1 { "GPT".into() } else { "MBR".into() };
                    st.fs_type = match combo_get_idx(st.cmb_fs) {
                        1 => "FAT32", 2 => "exFAT", 3 => "UDF", 4 => "ReFS", _ => "NTFS",
                    }.into();
                    st.label = get_text(st.ed_lbl).trim().to_string();
                    st.accepted = true;
                    unsafe { DestroyWindow(hwnd); }
                }
                2 => { unsafe { DestroyWindow(hwnd); } }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE => { unsafe { DestroyWindow(hwnd); } return 0; }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_restore_usb_dialog(
    owner: HWND,
    dev_desc: &str,
    default_scheme: &str,
    default_fs: &str,
    default_label: &str,
) -> Option<(String, String, String)> {
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let f_sm = make_font("Segoe UI", 11, false);
    let mut st = Box::new(RestoreState {
        scheme: default_scheme.to_string(),
        fs_type: default_fs.to_string(),
        label: default_label.to_string(),
        accepted: false,
        cmb_scheme: null_mut(),
        cmb_fs: null_mut(),
        ed_lbl: null_mut(),
    });
    let hwnd = make_dialog_win("BF_RESTORE_DLG", restore_proc, owner, "Clean & Restore Normal Single-Partition USB", 430, 268, st.as_mut() as *mut _ as isize);

    create_ctrl(hwnd, hi, "STATIC", &format!("Device: {}", dev_desc), SS_LEFT, 0, 16, 14, 384, 20, 0, f);
    create_ctrl(hwnd, hi, "STATIC", "Deletes ALL partitions & bootloaders, then creates 1 clean partition:", SS_LEFT, 0, 16, 36, 384, 18, 0, f_sm);

    create_ctrl(hwnd, hi, "STATIC", "Partition type (scheme):", SS_LEFT, 0, 16, 66, 180, 18, 0, f);
    st.cmb_scheme = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 16, 86, 184, 120, 0, f);
    combo_add(st.cmb_scheme, "MBR (Legacy / Standard)");
    combo_add(st.cmb_scheme, "GPT (Modern / >2TB)");
    combo_set_idx(st.cmb_scheme, if default_scheme.eq_ignore_ascii_case("GPT") { 1 } else { 0 });

    create_ctrl(hwnd, hi, "STATIC", "File system:", SS_LEFT, 0, 214, 66, 180, 18, 0, f);
    st.cmb_fs = create_ctrl(hwnd, hi, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_TABSTOP, 0, 214, 86, 186, 160, 0, f);
    for fs_n in ["NTFS", "FAT32", "exFAT", "UDF", "ReFS"] { combo_add(st.cmb_fs, fs_n); }
    combo_set_idx(st.cmb_fs, match default_fs.to_uppercase().as_str() {
        "FAT32" => 1, "EXFAT" => 2, "UDF" => 3, "REFS" => 4, _ => 0,
    });

    create_ctrl(hwnd, hi, "STATIC", "Volume label:", SS_LEFT, 0, 16, 122, 160, 18, 0, f);
    st.ed_lbl = create_ctrl(hwnd, hi, "EDIT", default_label, ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 16, 142, 384, 24, 0, f);
    create_ctrl(hwnd, hi, "STATIC", "Tip: FAT32 (≤32GB) for TVs/BIOS • exFAT for >4GB files • NTFS for Windows", SS_LEFT, 0, 16, 174, 388, 18, 0, f_sm);

    create_ctrl(hwnd, hi, "BUTTON", "Wipe && Format", BS_DEFPUSHBUTTON | WS_TABSTOP, 0, 200, 198, 114, 27, 1, f);
    create_ctrl(hwnd, hi, "BUTTON", "Cancel", BS_PUSHBUTTON | WS_TABSTOP, 0, 322, 198, 78, 27, 2, f);

    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); DeleteObject(f_sm); }
    if st.accepted { Some((st.scheme.clone(), st.fs_type.clone(), st.label.clone())) } else { None }
}

// ============================================================================
// 8. Official OS Downloads Dialog
// ============================================================================
extern "system" fn dl_proc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return handle_white_ctlcolor(wp),
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as i32;
            if (8000..8030).contains(&id) {
                if let Some(e) = OS_CATALOG.get((id - 8000) as usize) {
                    if !e.download_url.is_empty() { open_url(e.download_url); }
                }
                return 0;
            }
            if id == 8099 { unsafe { DestroyWindow(hwnd); } return 0; }
        }
        WM_CLOSE => { unsafe { DestroyWindow(hwnd); } return 0; }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn show_downloads_dialog(owner: HWND) {
    let hi = hinst();
    let f = make_font("Segoe UI", 12, false);
    let hwnd = make_dialog_win("BF_DL_DLG", dl_proc, owner, "Official OS Downloads", 440, 440, 0);
    create_ctrl(hwnd, hi, "STATIC", "Open official vendor download pages in your browser:", SS_LEFT, 0, 16, 12, 400, 20, 0, f);
    let mut y = 38;
    for (i, e) in OS_CATALOG.iter().enumerate() {
        if e.download_url.is_empty() || y > 350 { continue; }
        create_ctrl(hwnd, hi, "BUTTON", &format!("{} ({})", e.name, e.family), BS_PUSHBUTTON, 0, 16, y, 392, 24, 8000 + i as i32, f);
        y += 28;
    }
    create_ctrl(hwnd, hi, "BUTTON", "Close", BS_PUSHBUTTON, 0, 328, 368, 80, 26, 8099, f);
    run_modal_loop(owner, hwnd);
    unsafe { DeleteObject(f); }
}

#[allow(unused_imports)]
fn _keep_unused() { let _ = list_storage_devices; }
