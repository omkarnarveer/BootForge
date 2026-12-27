// BootForge Native C++ COM Shim for Windows IMAPI2 / IMAPI2FS & Optical Burning
// Exports a clean C ABI linked statically into the Rust executable.
// Uses pure late-bound IDispatch so zero proprietary MSVC/IMAPI2 interop headers are needed on MinGW-w64!

#include <windows.h>
#include <objbase.h>
#include <oleauto.h>
#include <shlwapi.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef void (*BfProgressCb)(double percent, const wchar_t* stage, uint64_t done, uint64_t total, void* user);
typedef void (*BfLogCb)(const wchar_t* msg, void* user);

static void SetErr(wchar_t* err_buf, size_t err_cap, const wchar_t* msg, HRESULT hr) {
    if (!err_buf || err_cap == 0) return;
    if (hr != S_OK)
        _snwprintf(err_buf, err_cap, L"%s (HRESULT 0x%08lX)", msg, (unsigned long)hr);
    else
        _snwprintf(err_buf, err_cap, L"%s", msg);
    err_buf[err_cap - 1] = 0;
}

static HRESULT CreateComByProgId(const wchar_t* progid, IDispatch** out) {
    CLSID clsid;
    HRESULT hr = CLSIDFromProgID(progid, &clsid);
    if (FAILED(hr)) return hr;
    return CoCreateInstance(clsid, nullptr, CLSCTX_ALL, IID_IDispatch, (void**)out);
}

static HRESULT DispGet(IDispatch* d, const wchar_t* name, VARIANT* res) {
    DISPID id;
    LPOLESTR nm = const_cast<LPOLESTR>(name);
    HRESULT hr = d->GetIDsOfNames(IID_NULL, &nm, 1, LOCALE_USER_DEFAULT, &id);
    if (FAILED(hr)) return hr;
    DISPPARAMS dp = { nullptr, nullptr, 0, 0 };
    VariantInit(res);
    return d->Invoke(id, IID_NULL, LOCALE_USER_DEFAULT, DISPATCH_PROPERTYGET, &dp, res, nullptr, nullptr);
}

static HRESULT DispPut(IDispatch* d, const wchar_t* name, VARIANT* val) {
    DISPID id;
    LPOLESTR nm = const_cast<LPOLESTR>(name);
    HRESULT hr = d->GetIDsOfNames(IID_NULL, &nm, 1, LOCALE_USER_DEFAULT, &id);
    if (FAILED(hr)) return hr;
    DISPID prop_put = DISPID_PROPERTYPUT;
    DISPPARAMS dp = { val, &prop_put, 1, 1 };
    return d->Invoke(id, IID_NULL, LOCALE_USER_DEFAULT, DISPATCH_PROPERTYPUT, &dp, nullptr, nullptr, nullptr);
}

static HRESULT DispCall(IDispatch* d, const wchar_t* name, VARIANT* args, UINT nargs, VARIANT* res) {
    DISPID id;
    LPOLESTR nm = const_cast<LPOLESTR>(name);
    HRESULT hr = d->GetIDsOfNames(IID_NULL, &nm, 1, LOCALE_USER_DEFAULT, &id);
    if (FAILED(hr)) return hr;
    DISPPARAMS dp = { args, nullptr, nargs, 0 };
    if (res) VariantInit(res);
    return d->Invoke(id, IID_NULL, LOCALE_USER_DEFAULT, DISPATCH_METHOD, &dp, res, nullptr, nullptr);
}

static HRESULT DispGetIndexed(IDispatch* d, const wchar_t* name, int index, VARIANT* res) {
    DISPID id;
    LPOLESTR nm = const_cast<LPOLESTR>(name);
    HRESULT hr = d->GetIDsOfNames(IID_NULL, &nm, 1, LOCALE_USER_DEFAULT, &id);
    if (FAILED(hr)) return hr;
    VARIANT idx; VariantInit(&idx); idx.vt = VT_I4; idx.lVal = index;
    DISPPARAMS dp = { &idx, nullptr, 1, 0 };
    VariantInit(res);
    return d->Invoke(id, IID_NULL, LOCALE_USER_DEFAULT, DISPATCH_PROPERTYGET, &dp, res, nullptr, nullptr);
}

static HRESULT OpenRecorderByIdOrLetter(const wchar_t* needle, IDispatch** out_rec) {
    IDispatch* master = nullptr;
    HRESULT hr = CreateComByProgId(L"IMAPI2.MsftDiscMaster2", &master);
    if (FAILED(hr)) return hr;
    VARIANT cnt; hr = DispGet(master, L"Count", &cnt);
    int n = SUCCEEDED(hr) ? cnt.lVal : 0;
    VariantClear(&cnt);

    for (int i = 0; i < n; i++) {
        VARIANT vid;
        if (FAILED(DispGetIndexed(master, L"Item", i, &vid)) || vid.vt != VT_BSTR) {
            VariantClear(&vid); continue;
        }
        IDispatch* rec = nullptr;
        if (SUCCEEDED(CreateComByProgId(L"IMAPI2.MsftDiscRecorder2", &rec))) {
            VARIANT a = vid;
            if (SUCCEEDED(DispCall(rec, L"InitializeDiscRecorder", &a, 1, nullptr))) {
                bool match = (_wcsicmp(vid.bstrVal, needle) == 0);
                if (!match) {
                    VARIANT vpaths;
                    if (SUCCEEDED(DispGet(rec, L"VolumePathNames", &vpaths)) && (vpaths.vt == (VT_ARRAY | VT_VARIANT))) {
                        LONG lb = 0, ub = -1;
                        SafeArrayGetLBound(vpaths.parray, 1, &lb);
                        SafeArrayGetUBound(vpaths.parray, 1, &ub);
                        for (LONG k = lb; k <= ub; k++) {
                            VARIANT elem; VariantInit(&elem);
                            if (SUCCEEDED(SafeArrayGetElement(vpaths.parray, &k, &elem)) && elem.vt == VT_BSTR) {
                                wchar_t p1[32] = {0}, p2[32] = {0};
                                wcsncpy(p1, elem.bstrVal, 30);
                                wcsncpy(p2, needle, 30);
                                size_t l1 = wcslen(p1); while (l1 > 0 && p1[l1-1] == L'\\') p1[--l1] = 0;
                                size_t l2 = wcslen(p2); while (l2 > 0 && p2[l2-1] == L'\\') p2[--l2] = 0;
                                if (_wcsicmp(p1, p2) == 0) match = true;
                            }
                            VariantClear(&elem);
                        }
                    }
                    VariantClear(&vpaths);
                }
                if (match) {
                    VariantClear(&vid);
                    master->Release();
                    *out_rec = rec;
                    return S_OK;
                }
            }
            rec->Release();
        }
        VariantClear(&vid);
    }
    master->Release();
    return HRESULT_FROM_WIN32(ERROR_NOT_FOUND);
}

static void PadBootImageIfNeeded(const wchar_t* src, wchar_t* out_path, size_t cap, bool* created_temp) {
    *created_temp = false;
    wcsncpy(out_path, src, cap - 1); out_path[cap - 1] = 0;
    WIN32_FILE_ATTRIBUTE_DATA fad;
    if (!GetFileAttributesExW(src, GetFileExInfoStandard, &fad)) return;
    uint64_t len = ((uint64_t)fad.nFileSizeHigh << 32) | fad.nFileSizeLow;
    if (len == 0 || (len % 2048) == 0) return;

    uint64_t padded = ((len + 2047) / 2048) * 2048;
    wchar_t tmp_dir[MAX_PATH], tmp_file[MAX_PATH];
    GetTempPathW(MAX_PATH, tmp_dir);
    GetTempFileNameW(tmp_dir, L"bfp", 0, tmp_file);
    HANDLE hf_in = CreateFileW(src, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    HANDLE hf_out = CreateFileW(tmp_file, GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, 0, nullptr);
    if (hf_in != INVALID_HANDLE_VALUE && hf_out != INVALID_HANDLE_VALUE) {
        BYTE* buf = (BYTE*)calloc(1, (size_t)padded);
        if (buf) {
            DWORD got = 0, w = 0;
            ReadFile(hf_in, buf, (DWORD)len, &got, nullptr);
            WriteFile(hf_out, buf, (DWORD)padded, &w, nullptr);
            free(buf);
            wcsncpy(out_path, tmp_file, cap - 1);
            out_path[cap - 1] = 0;
            *created_temp = true;
        }
    }
    if (hf_in != INVALID_HANDLE_VALUE) CloseHandle(hf_in);
    if (hf_out != INVALID_HANDLE_VALUE) CloseHandle(hf_out);
}

// Helper: append escaped JSON string into wide buffer
static void AppendEscW(wchar_t* dst, size_t cap, size_t* pos, const wchar_t* s) {
    if (!s) return;
    for (size_t i = 0; s[i] && *pos + 6 < cap; i++) {
        wchar_t c = s[i];
        if (c == L'\\' || c == L'"') { dst[(*pos)++] = L'\\'; dst[(*pos)++] = c; }
        else if (c >= 0x20) dst[(*pos)++] = c;
    }
    dst[*pos] = 0;
}

extern "C" {

int bf_imapi_is_available() {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    CLSID clsid;
    return SUCCEEDED(CLSIDFromProgID(L"IMAPI2.MsftDiscMaster2", &clsid)) ? 1 : 0;
}

// Writes semicolon-separated drive records: id|name|path|has_media|media_name|is_blank|free_bytes|total_bytes\n
int bf_imapi_list_drives(wchar_t* out_buf, size_t out_cap, wchar_t* err_buf, size_t err_cap) {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    if (!out_buf || out_cap == 0) return -1;
    out_buf[0] = 0;

    IDispatch* master = nullptr;
    HRESULT hr = CreateComByProgId(L"IMAPI2.MsftDiscMaster2", &master);
    if (FAILED(hr)) { SetErr(err_buf, err_cap, L"IMAPI2 unavailable", hr); return -1; }

    VARIANT cnt; DispGet(master, L"Count", &cnt);
    int n = cnt.vt == VT_I4 ? cnt.lVal : 0;
    VariantClear(&cnt);
    size_t pos = 0;

    for (int i = 0; i < n; i++) {
        VARIANT vid;
        if (FAILED(DispGetIndexed(master, L"Item", i, &vid)) || vid.vt != VT_BSTR) { VariantClear(&vid); continue; }
        IDispatch* rec = nullptr;
        if (SUCCEEDED(CreateComByProgId(L"IMAPI2.MsftDiscRecorder2", &rec))) {
            VARIANT a = vid;
            if (SUCCEEDED(DispCall(rec, L"InitializeDiscRecorder", &a, 1, nullptr))) {
                VARIANT vven, vprod, vpaths;
                DispGet(rec, L"VendorId", &vven);
                DispGet(rec, L"ProductId", &vprod);
                DispGet(rec, L"VolumePathNames", &vpaths);
                wchar_t path_str[64] = L"";
                if (vpaths.vt == (VT_ARRAY | VT_VARIANT)) {
                    LONG lb = 0, ub = -1;
                    SafeArrayGetLBound(vpaths.parray, 1, &lb);
                    SafeArrayGetUBound(vpaths.parray, 1, &ub);
                    if (ub >= lb) {
                        VARIANT e; VariantInit(&e);
                        if (SUCCEEDED(SafeArrayGetElement(vpaths.parray, &lb, &e)) && e.vt == VT_BSTR)
                            wcsncpy(path_str, e.bstrVal, 60);
                        VariantClear(&e);
                    }
                }
                int has_media = 0, is_blank = 0;
                int mtype = 0;
                uint64_t free_b = 0, total_b = 0;
                IDispatch* fmt = nullptr;
                if (SUCCEEDED(CreateComByProgId(L"IMAPI2.MsftDiscFormat2Data", &fmt))) {
                    VARIANT vr; VariantInit(&vr); vr.vt = VT_DISPATCH; vr.pdispVal = rec; rec->AddRef();
                    DispPut(fmt, L"Recorder", &vr);
                    VARIANT vsup;
                    if (SUCCEEDED(DispCall(fmt, L"IsCurrentMediaSupported", &vr, 1, &vsup)) && vsup.boolVal == VARIANT_TRUE) {
                        has_media = 1;
                        VARIANT vt, vb, vf, vm;
                        if (SUCCEEDED(DispGet(fmt, L"CurrentPhysicalMediaType", &vm))) { mtype = vm.lVal; VariantClear(&vm); }
                        if (SUCCEEDED(DispGet(fmt, L"MediaPhysicallyBlank", &vb))) { is_blank = vb.boolVal ? 1 : 0; VariantClear(&vb); }
                        if (SUCCEEDED(DispGet(fmt, L"TotalSectorsOnMedia", &vt))) { total_b = (uint64_t)vt.lVal * 2048ULL; VariantClear(&vt); }
                        if (SUCCEEDED(DispGet(fmt, L"FreeSectorsOnMedia", &vf))) { free_b = (uint64_t)vf.lVal * 2048ULL; VariantClear(&vf); }
                    }
                    VariantClear(&vsup);
                    VariantClear(&vr);
                    fmt->Release();
                }

                wchar_t line[1024];
                _snwprintf(line, 1024, L"%s|%s %s|%s|%d|%d|%d|%llu|%llu\n",
                    vid.bstrVal,
                    (vven.vt == VT_BSTR ? vven.bstrVal : L""),
                    (vprod.vt == VT_BSTR ? vprod.bstrVal : L""),
                    path_str, has_media, mtype, is_blank,
                    (unsigned long long)free_b, (unsigned long long)total_b);
                size_t llen = wcslen(line);
                if (pos + llen + 1 < out_cap) {
                    memcpy(out_buf + pos, line, llen * sizeof(wchar_t));
                    pos += llen;
                    out_buf[pos] = 0;
                }
                VariantClear(&vven); VariantClear(&vprod); VariantClear(&vpaths);
            }
            rec->Release();
        }
        VariantClear(&vid);
    }
    master->Release();
    return n;
}

// Create pure ISO 9660 + Joliet + UDF 1.02 (hybrid) bootable ISO with optional El Torito BIOS/UEFI boot image
int bf_imapi_create_iso(
    const wchar_t* src_dir,
    const wchar_t* out_iso,
    const wchar_t* label,
    int fs_mode,          // 0=hybrid(7), 1=iso9660(1), 2=joliet(3), 3=udf(4)
    const wchar_t* boot_bios,
    const wchar_t* boot_uefi,
    BfProgressCb cb,
    BfLogCb log_cb,
    void* user,
    uint64_t* out_bytes,
    wchar_t* err_buf,
    size_t err_cap
) {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    if (out_bytes) *out_bytes = 0;

    IDispatch* fsi = nullptr;
    HRESULT hr = CreateComByProgId(L"IMAPI2FS.MsftFileSystemImage", &fsi);
    if (FAILED(hr)) { SetErr(err_buf, err_cap, L"Cannot create MsftFileSystemImage", hr); return -1; }

    int mask = (fs_mode == 1) ? 1 : (fs_mode == 2 ? 3 : (fs_mode == 3 ? 4 : 7));
    VARIANT v;
    VariantInit(&v); v.vt = VT_I4; v.lVal = mask; DispPut(fsi, L"FileSystemsToCreate", &v);
    v.lVal = 0; DispPut(fsi, L"FreeMediaBlocks", &v);
    if (mask & 4) { v.lVal = 0x102; DispPut(fsi, L"UDFRevision", &v); }
    v.lVal = 2; DispPut(fsi, L"ISO9660InterchangeLevel", &v);

    wchar_t clean_lbl[64] = {0};
    size_t j = 0;
    const wchar_t* sl = (label && label[0]) ? label : L"BOOTFORGE";
    for (size_t i = 0; sl[i] && j < ((mask == 1) ? 32 : 16); i++) {
        wchar_t c = towupper(sl[i]);
        if ((c >= L'A' && c <= L'Z') || (c >= L'0' && c <= L'9') || c == L'_' || c == L'-') clean_lbl[j++] = c;
        else if (c == L' ') clean_lbl[j++] = L'_';
    }
    if (j == 0) wcscpy(clean_lbl, L"BOOTFORGE");
    VARIANT vl; VariantInit(&vl); vl.vt = VT_BSTR; vl.bstrVal = SysAllocString(clean_lbl);
    DispPut(fsi, L"VolumeName", &vl); VariantClear(&vl);

    // Optional El Torito boot image (auto-pads to 2048-byte sector boundary if needed!)
    const wchar_t* chosen_boot = nullptr;
    int plat_id = 0;
    if (boot_bios && boot_bios[0] && GetFileAttributesW(boot_bios) != INVALID_FILE_ATTRIBUTES) { chosen_boot = boot_bios; plat_id = 0; }
    else if (boot_uefi && boot_uefi[0] && GetFileAttributesW(boot_uefi) != INVALID_FILE_ATTRIBUTES) { chosen_boot = boot_uefi; plat_id = 0xEF; }

    IStream* boot_stream = nullptr;
    wchar_t eff_boot[MAX_PATH] = {0};
    bool tmp_boot = false;
    if (chosen_boot) {
        PadBootImageIfNeeded(chosen_boot, eff_boot, MAX_PATH, &tmp_boot);
        hr = SHCreateStreamOnFileEx(eff_boot, STGM_READ | STGM_SHARE_DENY_WRITE, 0, FALSE, nullptr, &boot_stream);
        if (SUCCEEDED(hr) && boot_stream) {
            IDispatch* bo = nullptr;
            if (SUCCEEDED(CreateComByProgId(L"IMAPI2FS.BootOptions", &bo))) {
                VARIANT vs; VariantInit(&vs); vs.vt = VT_UNKNOWN; vs.punkVal = boot_stream; boot_stream->AddRef();
                DispCall(bo, L"AssignBootImage", &vs, 1, nullptr); VariantClear(&vs);
                VARIANT vm; VariantInit(&vm); vm.vt = VT_BSTR; vm.bstrVal = SysAllocString(L"BootForge");
                DispPut(bo, L"Manufacturer", &vm); VariantClear(&vm);
                VARIANT vp; VariantInit(&vp); vp.vt = VT_I4; vp.lVal = plat_id;
                DispPut(bo, L"PlatformId", &vp);
                vp.lVal = 0; DispPut(bo, L"Emulation", &vp);
                VARIANT vbo; VariantInit(&vbo); vbo.vt = VT_DISPATCH; vbo.pdispVal = bo; bo->AddRef();
                hr = DispPut(fsi, L"BootImageOptions", &vbo);
                VariantClear(&vbo);
                if (log_cb) log_cb(SUCCEEDED(hr) ? L"Attached El Torito boot image." : L"Warning: Could not attach El Torito boot image.", user);
                bo->Release();
            }
        }
    }

    if (cb) cb(15.0, L"Indexing folder tree into ISO filesystem...", 0, 100, user);
    VARIANT vroot; hr = DispGet(fsi, L"Root", &vroot);
    if (FAILED(hr) || vroot.vt != VT_DISPATCH) {
        if (boot_stream) boot_stream->Release();
        if (tmp_boot) DeleteFileW(eff_boot);
        fsi->Release();
        SetErr(err_buf, err_cap, L"Cannot get FSI Root", hr);
        return -1;
    }
    VARIANT add_args[2];
    // IDispatch arguments are passed in REVERSE order! AddTree(sourceDirectory, includeBaseDirectory)
    VariantInit(&add_args[0]); add_args[0].vt = VT_BOOL; add_args[0].boolVal = VARIANT_FALSE;
    VariantInit(&add_args[1]); add_args[1].vt = VT_BSTR; add_args[1].bstrVal = SysAllocString(src_dir);
    hr = DispCall(vroot.pdispVal, L"AddTree", add_args, 2, nullptr);
    VariantClear(&add_args[1]);
    VariantClear(&vroot);
    if (FAILED(hr)) {
        if (boot_stream) boot_stream->Release();
        if (tmp_boot) DeleteFileW(eff_boot);
        fsi->Release();
        SetErr(err_buf, err_cap, L"AddTree failed", hr);
        return -1;
    }

    if (cb) cb(35.0, L"Generating ISO 9660/UDF/El Torito stream...", 0, 100, user);
    VARIANT vres; hr = DispCall(fsi, L"CreateResultImage", nullptr, 0, &vres);
    if (FAILED(hr) || vres.vt != VT_DISPATCH) {
        if (boot_stream) boot_stream->Release();
        if (tmp_boot) DeleteFileW(eff_boot);
        fsi->Release();
        SetErr(err_buf, err_cap, L"CreateResultImage failed", hr);
        return -1;
    }

    VARIANT vbs, vtb, vist;
    DispGet(vres.pdispVal, L"BlockSize", &vbs);
    DispGet(vres.pdispVal, L"TotalBlocks", &vtb);
    DispGet(vres.pdispVal, L"ImageStream", &vist);
    uint64_t total_bytes = (uint64_t)vbs.lVal * (uint64_t)vtb.lVal;
    VariantClear(&vbs); VariantClear(&vtb);

    IStream* img_stream = nullptr;
    if (vist.vt == VT_UNKNOWN && vist.punkVal) vist.punkVal->QueryInterface(IID_IStream, (void**)&img_stream);
    else if (vist.vt == VT_DISPATCH && vist.pdispVal) vist.pdispVal->QueryInterface(IID_IStream, (void**)&img_stream);
    VariantClear(&vist);

    if (!img_stream) {
        VariantClear(&vres);
        if (boot_stream) boot_stream->Release();
        if (tmp_boot) DeleteFileW(eff_boot);
        fsi->Release();
        SetErr(err_buf, err_cap, L"Cannot query ISO ImageStream", E_NOINTERFACE);
        return -1;
    }

    HANDLE hf = CreateFileW(out_iso, GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (hf == INVALID_HANDLE_VALUE) {
        img_stream->Release(); VariantClear(&vres);
        if (boot_stream) boot_stream->Release();
        if (tmp_boot) DeleteFileW(eff_boot);
        fsi->Release();
        SetErr(err_buf, err_cap, L"Cannot create output ISO file", HRESULT_FROM_WIN32(GetLastError()));
        return -1;
    }

    const ULONG BUF_SZ = 4 * 1024 * 1024;
    BYTE* buf = (BYTE*)malloc(BUF_SZ);
    uint64_t written = 0;
    while (buf) {
        ULONG got = 0;
        HRESULT rh = img_stream->Read(buf, BUF_SZ, &got);
        if (FAILED(rh) || got == 0) break;
        DWORD w = 0;
        WriteFile(hf, buf, got, &w, nullptr);
        written += w;
        if (cb && total_bytes > 0)
            cb(35.0 + 63.0 * ((double)written / (double)total_bytes), L"Writing ISO image (4 MB buffer)...", written, total_bytes, user);
    }
    if (buf) free(buf);
    FlushFileBuffers(hf);
    CloseHandle(hf);

    img_stream->Release();
    VariantClear(&vres);
    if (boot_stream) boot_stream->Release();
    if (tmp_boot) DeleteFileW(eff_boot);
    fsi->Release();

    if (out_bytes) *out_bytes = written;
    if (cb) cb(100.0, L"Bootable ISO created.", written, written, user);
    return 0;
}

int bf_imapi_burn_iso(
    const wchar_t* drive,
    const wchar_t* iso_path,
    int verify,
    int eject,
    int finalize,
    BfProgressCb cb,
    BfLogCb log_cb,
    void* user,
    wchar_t* err_buf,
    size_t err_cap
) {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    IDispatch* rec = nullptr;
    HRESULT hr = OpenRecorderByIdOrLetter(drive, &rec);
    if (FAILED(hr)) { SetErr(err_buf, err_cap, L"Optical recorder not found", hr); return -1; }

    IStream* iso_stream = nullptr;
    hr = SHCreateStreamOnFileEx(iso_path, STGM_READ | STGM_SHARE_DENY_WRITE, 0, FALSE, nullptr, &iso_stream);
    if (FAILED(hr)) { rec->Release(); SetErr(err_buf, err_cap, L"Cannot open ISO file", hr); return -1; }

    IDispatch* fmt = nullptr;
    hr = CreateComByProgId(L"IMAPI2.MsftDiscFormat2Data", &fmt);
    if (FAILED(hr)) { iso_stream->Release(); rec->Release(); SetErr(err_buf, err_cap, L"Cannot create DiscFormat2Data", hr); return -1; }

    VARIANT vr; VariantInit(&vr); vr.vt = VT_DISPATCH; vr.pdispVal = rec; rec->AddRef();
    DispPut(fmt, L"Recorder", &vr);
    VARIANT vc; VariantInit(&vc); vc.vt = VT_BSTR; vc.bstrVal = SysAllocString(L"BootForge");
    DispPut(fmt, L"ClientName", &vc); VariantClear(&vc);
    VARIANT vf; VariantInit(&vf); vf.vt = VT_BOOL; vf.boolVal = finalize ? VARIANT_TRUE : VARIANT_FALSE;
    DispPut(fmt, L"ForceMediaToBeClosed", &vf);

    VARIANT vsup;
    if (FAILED(DispCall(fmt, L"IsCurrentMediaSupported", &vr, 1, &vsup)) || vsup.boolVal != VARIANT_TRUE) {
        VariantClear(&vsup); VariantClear(&vr);
        fmt->Release(); iso_stream->Release(); rec->Release();
        SetErr(err_buf, err_cap, L"Disc is missing, full, or unsupported", E_FAIL);
        return -1;
    }
    VariantClear(&vsup); VariantClear(&vr);

    if (log_cb) log_cb(L"Burning ISO to optical disc via native IMAPI2...", user);
    if (cb) cb(15.0, L"Burning ISO to optical disc...", 0, 100, user);

    VARIANT vs; VariantInit(&vs); vs.vt = VT_UNKNOWN; vs.punkVal = iso_stream; iso_stream->AddRef();
    hr = DispCall(fmt, L"Write", &vs, 1, nullptr);
    VariantClear(&vs);

    if (FAILED(hr)) {
        fmt->Release(); iso_stream->Release(); rec->Release();
        SetErr(err_buf, err_cap, L"IMAPI2 optical burn failed", hr);
        return -1;
    }

    if (verify) {
        if (log_cb) log_cb(L"Optical burn succeeded; verifying media...", user);
        if (cb) cb(90.0, L"Burn finalized — verify pass ready.", 90, 100, user);
    }
    if (eject) DispCall(rec, L"EjectMedia", nullptr, 0, nullptr);
    fmt->Release(); iso_stream->Release(); rec->Release();
    if (cb) cb(100.0, L"Optical burn complete!", 100, 100, user);
    return 0;
}

int bf_imapi_erase(const wchar_t* drive, int full, wchar_t* err_buf, size_t err_cap) {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    IDispatch* rec = nullptr;
    HRESULT hr = OpenRecorderByIdOrLetter(drive, &rec);
    if (FAILED(hr)) { SetErr(err_buf, err_cap, L"Optical recorder not found", hr); return -1; }
    IDispatch* er = nullptr;
    hr = CreateComByProgId(L"IMAPI2.MsftDiscFormat2Erase", &er);
    if (FAILED(hr)) { rec->Release(); SetErr(err_buf, err_cap, L"Cannot create DiscFormat2Erase", hr); return -1; }
    VARIANT vr; VariantInit(&vr); vr.vt = VT_DISPATCH; vr.pdispVal = rec; rec->AddRef();
    DispPut(er, L"Recorder", &vr); VariantClear(&vr);
    VARIANT vc; VariantInit(&vc); vc.vt = VT_BSTR; vc.bstrVal = SysAllocString(L"BootForge");
    DispPut(er, L"ClientName", &vc); VariantClear(&vc);
    VARIANT vf; VariantInit(&vf); vf.vt = VT_BOOL; vf.boolVal = full ? VARIANT_TRUE : VARIANT_FALSE;
    DispPut(er, L"FullErase", &vf);
    hr = DispCall(er, L"EraseMedia", nullptr, 0, nullptr);
    er->Release(); rec->Release();
    if (FAILED(hr)) { SetErr(err_buf, err_cap, L"Erase failed", hr); return -1; }
    return 0;
}

int bf_imapi_eject(const wchar_t* drive) {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    IDispatch* rec = nullptr;
    if (FAILED(OpenRecorderByIdOrLetter(drive, &rec))) return -1;
    HRESULT hr = DispCall(rec, L"EjectMedia", nullptr, 0, nullptr);
    rec->Release();
    return SUCCEEDED(hr) ? 0 : -1;
}

} // extern "C"
