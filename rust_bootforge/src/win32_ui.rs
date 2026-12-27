// win32_ui.rs — Pure zero-dependency Win32 GUI + Common Controls v6 + GDI + Drag&Drop FFI
#![allow(non_snake_case, non_camel_case_types, dead_code)]

use crate::win32::{from_wide, to_wide, BOOL, DWORD, HICON, HINSTANCE, HWND, UINT};
use std::ptr::{null, null_mut};

pub type HMENU = *mut core::ffi::c_void;
pub type HFONT = *mut core::ffi::c_void;
pub type HBRUSH = *mut core::ffi::c_void;
pub type HCURSOR = *mut core::ffi::c_void;
pub type HDC = *mut core::ffi::c_void;
pub type HGDIOBJ = *mut core::ffi::c_void;
pub type HDROP = *mut core::ffi::c_void;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type COLORREF = u32;
pub type WNDPROC = extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT;

pub const WS_OVERLAPPED: DWORD = 0x00000000;
pub const WS_CAPTION: DWORD = 0x00C00000;
pub const WS_SYSMENU: DWORD = 0x00080000;
pub const WS_MINIMIZEBOX: DWORD = 0x00020000;
pub const WS_MAXIMIZEBOX: DWORD = 0x00010000;
pub const WS_THICKFRAME: DWORD = 0x00040000;
pub const WS_CHILD: DWORD = 0x40000000;
pub const WS_VISIBLE: DWORD = 0x10000000;
pub const WS_TABSTOP: DWORD = 0x00010000;
pub const WS_VSCROLL: DWORD = 0x00200000;
pub const WS_HSCROLL: DWORD = 0x00100000;
pub const WS_BORDER: DWORD = 0x00800000;
pub const WS_DISABLED: DWORD = 0x08000000;
pub const WS_CLIPCHILDREN: DWORD = 0x02000000;
pub const WS_EX_CLIENTEDGE: DWORD = 0x00000200;
pub const WS_EX_DLGMODALFRAME: DWORD = 0x00000001;
pub const WS_EX_ACCEPTFILES: DWORD = 0x00000010;

pub const SS_LEFT: DWORD = 0x0000;
pub const SS_CENTER: DWORD = 0x0001;
pub const SS_RIGHT: DWORD = 0x0002;
pub const SS_ICON: DWORD = 0x0003;
pub const SS_ETCHEDHORZ: DWORD = 0x0010;
pub const SS_CENTERIMAGE: DWORD = 0x0200;
pub const SS_NOTIFY: DWORD = 0x0100;
pub const SS_ENDELLIPSIS: DWORD = 0x4000;
pub const SS_PATHELLIPSIS: DWORD = 0x8000;

pub const BS_PUSHBUTTON: DWORD = 0x0000;
pub const BS_DEFPUSHBUTTON: DWORD = 0x0001;
pub const BS_AUTOCHECKBOX: DWORD = 0x0003;
pub const BS_CHECKBOX: DWORD = 0x0002;
pub const BS_ICON: DWORD = 0x0040;
pub const BS_FLAT: DWORD = 0x8000;

pub const CBS_DROPDOWNLIST: DWORD = 0x0003;
pub const CBS_HASSTRINGS: DWORD = 0x0200;
pub const CBS_AUTOHSCROLL: DWORD = 0x0040;

pub const ES_AUTOHSCROLL: DWORD = 0x0080;
pub const ES_MULTILINE: DWORD = 0x0004;
pub const ES_AUTOVSCROLL: DWORD = 0x0040;
pub const ES_READONLY: DWORD = 0x0800;

pub const TBS_HORZ: DWORD = 0x0000;
pub const TBS_AUTOTICKS: DWORD = 0x0001;
pub const TBM_SETRANGE: UINT = 0x0406;
pub const TBM_SETPOS: UINT = 0x0405;
pub const TBM_GETPOS: UINT = 0x0400;
pub const TBM_SETTICFREQ: UINT = 0x0414;

pub const PBM_SETRANGE32: UINT = 0x0406;
pub const PBM_SETPOS: UINT = 0x0402;
pub const PBM_SETBARCOLOR: UINT = 0x0409;
pub const PBM_SETBKCOLOR: UINT = 0x2001;
pub const PBM_SETSTATE: UINT = 0x0410;
pub const PBST_NORMAL: WPARAM = 1;
pub const PBST_ERROR: WPARAM = 2;
pub const PBST_PAUSED: WPARAM = 3;

pub const WM_CREATE: UINT = 0x0001;
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_QUIT: UINT = 0x0012;
pub const WM_PAINT: UINT = 0x000F;
pub const WM_SETFONT: UINT = 0x0030;
pub const WM_COMMAND: UINT = 0x0111;
pub const WM_HSCROLL: UINT = 0x0114;
pub const WM_CTLCOLORSTATIC: UINT = 0x0138;
pub const WM_CTLCOLORBTN: UINT = 0x0135;
pub const WM_DEVICECHANGE: UINT = 0x0219;
pub const WM_DROPFILES: UINT = 0x0233;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_APP: UINT = 0x8000;
pub const WM_SETICON: UINT = 0x0080;

pub const BM_GETCHECK: UINT = 0x00F0;
pub const BM_SETCHECK: UINT = 0x00F1;
pub const BST_CHECKED: usize = 1;
pub const BST_UNCHECKED: usize = 0;
pub const BN_CLICKED: u16 = 0;

pub const CB_ADDSTRING: UINT = 0x0143;
pub const CB_RESETCONTENT: UINT = 0x014B;
pub const CB_SETCURSEL: UINT = 0x014E;
pub const CB_GETCURSEL: UINT = 0x0147;
pub const CBN_SELCHANGE: u16 = 1;

pub const STM_SETICON: UINT = 0x0170;
pub const BM_SETIMAGE: UINT = 0x00F7;

pub const SW_SHOW: i32 = 5;
pub const SW_HIDE: i32 = 0;
pub const MB_OK: UINT = 0x0;
pub const MB_YESNO: UINT = 0x4;
pub const MB_ICONINFORMATION: UINT = 0x40;
pub const MB_ICONWARNING: UINT = 0x30;
pub const MB_ICONERROR: UINT = 0x10;
pub const MB_ICONQUESTION: UINT = 0x20;
pub const IDYES: i32 = 6;

pub const COLOR_WINDOW: i32 = 5;
pub const TRANSPARENT: i32 = 1;
pub const TPM_LEFTALIGN: UINT = 0x0000;
pub const TPM_TOPALIGN: UINT = 0x0000;
pub const TPM_RETURNCMD: UINT = 0x0100;
pub const MF_STRING: UINT = 0x0000;
pub const MF_SEPARATOR: UINT = 0x0800;

pub const GWLP_USERDATA: i32 = -21;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
pub const IDC_ARROW: *const u16 = 32512 as *const u16;
pub const IDI_QUESTION: *const u16 = 32514 as *const u16;
pub const IDI_INFORMATION: *const u16 = 32516 as *const u16;

pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: Option<WNDPROC>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt_x: i32,
    pub pt_y: i32,
}

#[repr(C)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
pub struct INITCOMMONCONTROLSEX {
    pub dwSize: DWORD,
    pub dwICC: DWORD,
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        dwExStyle: DWORD, lpClassName: *const u16, lpWindowName: *const u16, dwStyle: DWORD,
        X: i32, Y: i32, nWidth: i32, nHeight: i32, hWndParent: HWND, hMenu: HMENU,
        hInstance: HINSTANCE, lpParam: *mut core::ffi::c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    pub fn UpdateWindow(hWnd: HWND) -> BOOL;
    pub fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    pub fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
    pub fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    pub fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub fn PostQuitMessage(nExitCode: i32);
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn IsDialogMessageW(hDlg: HWND, lpMsg: *const MSG) -> BOOL;
    pub fn SetWindowPos(hWnd: HWND, hWndInsertAfter: HWND, X: i32, Y: i32, cx: i32, cy: i32, uFlags: UINT) -> BOOL;
    pub fn MoveWindow(hWnd: HWND, X: i32, Y: i32, nWidth: i32, nHeight: i32, bRepaint: BOOL) -> BOOL;
    pub fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn GetSystemMetrics(nIndex: i32) -> i32;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub fn LoadIconW(hInstance: HINSTANCE, lpIconName: *const u16) -> HICON;
    pub fn MessageBoxW(hWnd: HWND, lpText: *const u16, lpCaption: *const u16, uType: UINT) -> i32;
    pub fn SetWindowLongPtrW(hWnd: HWND, nIndex: i32, dwNewLong: isize) -> isize;
    pub fn GetWindowLongPtrW(hWnd: HWND, nIndex: i32) -> isize;
    pub fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(hMenu: HMENU, uFlags: UINT, uIDNewItem: usize, lpNewItem: *const u16) -> BOOL;
    pub fn TrackPopupMenu(hMenu: HMENU, uFlags: UINT, x: i32, y: i32, nReserved: i32, hWnd: HWND, prcRect: *const RECT) -> i32;
    pub fn DestroyMenu(hMenu: HMENU) -> BOOL;
    pub fn SetFocus(hWnd: HWND) -> HWND;
    pub fn GetDpiForWindow(hWnd: HWND) -> UINT;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn OpenClipboard(hWndNewOwner: HWND) -> BOOL;
    pub fn CloseClipboard() -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn SetClipboardData(uFormat: UINT, hMem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    pub fn GetCursorPos(lpPoint: *mut [i32; 2]) -> BOOL;
    pub fn DrawIconEx(hdc: HDC, xLeft: i32, yTop: i32, hIcon: HICON, cxWidth: i32, cyWidth: i32, istepIfAniCur: UINT, hbrFlickerFreeDraw: HBRUSH, diFlags: UINT) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GlobalAlloc(uFlags: UINT, dwBytes: usize) -> *mut core::ffi::c_void;
    pub fn GlobalLock(hMem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    pub fn GlobalUnlock(hMem: *mut core::ffi::c_void) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateFontW(
        cHeight: i32, cWidth: i32, cEscapement: i32, cOrientation: i32, cWeight: i32,
        bItalic: DWORD, bUnderline: DWORD, bStrikeOut: DWORD, iCharSet: DWORD,
        iOutPrecision: DWORD, iClipPrecision: DWORD, iQuality: DWORD, iPitchAndFamily: DWORD,
        pszFaceName: *const u16,
    ) -> HFONT;
    pub fn CreateSolidBrush(color: COLORREF) -> HBRUSH;
    pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    pub fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    pub fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub fn SetBkColor(hdc: HDC, color: COLORREF) -> COLORREF;
}

#[link(name = "comctl32")]
extern "system" {
    pub fn InitCommonControlsEx(picce: *const INITCOMMONCONTROLSEX) -> BOOL;
}

#[link(name = "shell32")]
extern "system" {
    pub fn DragAcceptFiles(hWnd: HWND, fAccept: BOOL);
    pub fn DragQueryFileW(hDrop: HDROP, iFile: UINT, lpszFile: *mut u16, cch: UINT) -> UINT;
    pub fn DragFinish(hDrop: HDROP);
}

pub fn init_common_controls() {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: core::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
        dwICC: 0x000040FF, // STANDARD_CLASSES | BAR | PROGRESS | LISTVIEW | WIN95
    };
    unsafe { InitCommonControlsEx(&icc); }
}

pub fn make_font(face: &str, px: i32, bold: bool) -> HFONT {
    let wf = to_wide(face);
    unsafe {
        CreateFontW(
            -px, 0, 0, 0,
            if bold { 600 } else { 400 },
            0, 0, 0, 1, 0, 0, 5, 0,
            wf.as_ptr(),
        )
    }
}

pub fn register_class(class_name: &str, proc_fn: WNDPROC, hinst: HINSTANCE, bg: HBRUSH) {
    let wc = to_wide(class_name);
    let icon = unsafe { LoadIconW(hinst, 1usize as *const u16) };
    let cur = unsafe { LoadCursorW(null_mut(), IDC_ARROW) };
    let wcx = WNDCLASSEXW {
        cbSize: core::mem::size_of::<WNDCLASSEXW>() as UINT,
        style: 0x0003,
        lpfnWndProc: Some(proc_fn),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: cur,
        hbrBackground: bg,
        lpszMenuName: null(),
        lpszClassName: wc.as_ptr(),
        hIconSm: icon,
    };
    unsafe { RegisterClassExW(&wcx); }
}

pub fn create_ctrl(
    parent: HWND, hinst: HINSTANCE, class: &str, text: &str,
    style: DWORD, ex_style: DWORD, x: i32, y: i32, w: i32, h: i32, id: i32, font: HFONT,
) -> HWND {
    let wc = to_wide(class);
    let wt = to_wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style, wc.as_ptr(), wt.as_ptr(), WS_CHILD | WS_VISIBLE | style,
            x, y, w, h, parent, id as isize as HMENU, hinst, null_mut(),
        )
    };
    if !font.is_null() {
        unsafe { SendMessageW(hwnd, WM_SETFONT, font as usize, 1); }
    }
    hwnd
}

pub fn set_text(hwnd: HWND, text: &str) {
    let wt = to_wide(text);
    unsafe { SetWindowTextW(hwnd, wt.as_ptr()); }
}

pub fn get_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 { return String::new(); }
    let mut buf = vec![0u16; len as usize + 2];
    unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32); }
    from_wide(&buf)
}

pub fn set_checked(hwnd: HWND, checked: bool) {
    unsafe { SendMessageW(hwnd, BM_SETCHECK, if checked { BST_CHECKED } else { BST_UNCHECKED }, 0); }
}

pub fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) as usize == BST_CHECKED }
}

pub fn show(hwnd: HWND, vis: bool) {
    unsafe { ShowWindow(hwnd, if vis { SW_SHOW } else { SW_HIDE }); }
}

pub fn enable(hwnd: HWND, en: bool) {
    unsafe { EnableWindow(hwnd, if en { 1 } else { 0 }); }
}

pub fn combo_clear(hwnd: HWND) {
    unsafe { SendMessageW(hwnd, CB_RESETCONTENT, 0, 0); }
}

pub fn combo_add(hwnd: HWND, text: &str) {
    let wt = to_wide(text);
    unsafe { SendMessageW(hwnd, CB_ADDSTRING, 0, wt.as_ptr() as LPARAM); }
}

pub fn combo_set_idx(hwnd: HWND, idx: i32) {
    unsafe { SendMessageW(hwnd, CB_SETCURSEL, idx as WPARAM, 0); }
}

pub fn combo_get_idx(hwnd: HWND) -> i32 {
    unsafe { SendMessageW(hwnd, CB_GETCURSEL, 0, 0) as i32 }
}

pub fn msg_box(owner: HWND, title: &str, text: &str, flags: UINT) -> i32 {
    let wt = to_wide(title);
    let wm = to_wide(text);
    unsafe { MessageBoxW(owner, wm.as_ptr(), wt.as_ptr(), flags) }
}

pub fn set_clipboard_text(owner: HWND, text: &str) {
    let w = to_wide(text);
    let bytes = w.len() * 2;
    unsafe {
        if OpenClipboard(owner) == 0 { return; }
        EmptyClipboard();
        let hmem = GlobalAlloc(0x0042, bytes); // GMEM_MOVEABLE | GMEM_ZEROINIT
        if !hmem.is_null() {
            let p = GlobalLock(hmem) as *mut u16;
            if !p.is_null() {
                core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(hmem);
                SetClipboardData(13, hmem); // CF_UNICODETEXT
            }
        }
        CloseClipboard();
    }
}

pub fn dropped_files(hdrop: HDROP) -> Vec<String> {
    let count = unsafe { DragQueryFileW(hdrop, 0xFFFFFFFF, null_mut(), 0) };
    let mut out = Vec::new();
    for i in 0..count {
        let len = unsafe { DragQueryFileW(hdrop, i, null_mut(), 0) };
        let mut buf = vec![0u16; len as usize + 2];
        unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32); }
        let s = from_wide(&buf);
        if !s.is_empty() { out.push(s); }
    }
    unsafe { DragFinish(hdrop); }
    out
}

pub fn center_rect(w: i32, h: i32) -> (i32, i32) {
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    (((sw - w) / 2).max(20), ((sh - h) / 2).max(20))
}

pub fn run_modal_loop(parent: HWND, dlg: HWND) {
    if !parent.is_null() { enable(parent, false); }
    unsafe { ShowWindow(dlg, SW_SHOW); UpdateWindow(dlg); }
    let mut msg: MSG = unsafe { core::mem::zeroed() };
    while unsafe { IsWindow(dlg) != 0 && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 } {
        unsafe {
            if IsDialogMessageW(dlg, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    if !parent.is_null() {
        enable(parent, true);
        unsafe { SetForegroundWindow(parent); }
    }
}

#[link(name = "user32")]
extern "system" {
    pub fn IsWindow(hWnd: HWND) -> BOOL;
}
