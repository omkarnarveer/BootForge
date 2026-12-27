"""Safe Windows disk/USB/optical management, diskpart formatting, raw PhysicalDrive I/O,
DD cloning, CD/DVD ripping, bad-block scanning, ISO mounting, and file copying.
"""

import ctypes
import gzip
import json
import os
import shutil
import tempfile
import threading
import time
from ctypes import wintypes
from pathlib import Path
from typing import Callable, Dict, List, Optional, Tuple

from .utils import (
    format_bytes,
    is_admin,
    open_image_stream,
    run_cmd,
    run_powershell,
    sanitize_volume_label,
)

# Win32 constants for raw PhysicalDrive / Volume access
GENERIC_READ = 0x80000000
GENERIC_WRITE = 0x40000000
FILE_SHARE_READ = 0x00000001
FILE_SHARE_WRITE = 0x00000002
OPEN_EXISTING = 3
FILE_FLAG_WRITE_THROUGH = 0x80000000
FILE_FLAG_NO_BUFFERING = 0x20000000
FSCTL_LOCK_VOLUME = 0x00090018
FSCTL_UNLOCK_VOLUME = 0x0009001C
FSCTL_DISMOUNT_VOLUME = 0x00090020
IOCTL_DISK_GET_DRIVE_GEOMETRY_EX = 0x000700A0
INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value


def _system_drive_letter() -> str:
    return (os.environ.get("SystemDrive", "C:") or "C:").rstrip("\\:").upper()[:1]


def list_storage_devices(show_usb_hdd: bool = False) -> List[Dict]:
    """Enumerate removable USB drives (and optionally external USB HDD/SSDs) with strict safety flags."""
    ps_script = r"""
$ErrorActionPreference = 'SilentlyContinue'
$sysDrive = ($env:SystemDrive).TrimEnd('\')
$results = @()
$drives = Get-CimInstance Win32_DiskDrive
foreach ($d in $drives) {
    $letters = @()
    $labels = @()
    $fsList = @()
    $parts = Get-CimAssociatedInstance -InputObject $d -Association Win32_DiskDriveToDiskPartition
    foreach ($p in $parts) {
        $lds = Get-CimAssociatedInstance -InputObject $p -Association Win32_LogicalDiskToPartition
        foreach ($ld in $lds) {
            if ($ld.DeviceID) {
                $letters += $ld.DeviceID
                $labels += ($ld.VolumeName + '')
                $fsList += ($ld.FileSystem + '')
            }
        }
    }
    $results += [PSCustomObject]@{
        index = [int]$d.Index
        device_id = [string]$d.DeviceID
        model = [string]$d.Model
        interface = [string]$d.InterfaceType
        media_type = [string]$d.MediaType
        size = [int64]$d.Size
        serial = ([string]$d.SerialNumber).Trim()
        pnp_id = [string]$d.PNPDeviceID
        drive_letters = @($letters)
        labels = @($labels)
        filesystems = @($fsList)
        is_system = ($letters -contains $sysDrive)
    }
}
$results | ConvertTo-Json -Depth 4 -Compress
"""
    code, out, err = run_powershell(ps_script, timeout=30)
    if code != 0 or not out.strip():
        return []
    try:
        parsed = json.loads(out.strip())
    except json.JSONDecodeError:
        return []
    if isinstance(parsed, dict):
        parsed = [parsed]

    sys_letter = _system_drive_letter()
    devices = []
    for d in parsed:
        iface = (d.get("interface") or "").upper()
        mtype = (d.get("media_type") or "").lower()
        pnp = (d.get("pnp_id") or "").upper()
        letters = [str(x).rstrip("\\").upper() for x in (d.get("drive_letters") or []) if x]
        is_sys = bool(d.get("is_system")) or any(lt.startswith(sys_letter) for lt in letters)
        is_usb = ("USB" in iface) or ("USBSTOR" in pnp) or ("USB" in pnp)
        is_removable = ("removable" in mtype) or ("sdcard" in pnp.lower()) or (is_usb and "fixed" not in mtype)
        is_usb_fixed = is_usb and not is_removable

        if is_sys:
            continue
        if is_removable or (show_usb_hdd and is_usb_fixed):
            size_b = int(d.get("size") or 0)
            label_str = next((x for x in (d.get("labels") or []) if x), "")
            fs_str = next((x for x in (d.get("filesystems") or []) if x), "")
            devices.append({
                "index": int(d.get("index", -1)),
                "device_id": d.get("device_id", ""),
                "model": (d.get("model") or "USB Storage Device").strip(),
                "interface": iface or "USB",
                "media_type": d.get("media_type") or "Removable",
                "size": size_b,
                "size_text": format_bytes(size_b),
                "serial": d.get("serial", ""),
                "drive_letters": letters,
                "primary_letter": letters[0] if letters else "",
                "label": label_str,
                "filesystem": fs_str,
                "is_removable": is_removable,
                "is_usb_hdd": is_usb_fixed,
                "is_system": False,
                "display_name": (
                    f"{(d.get('model') or 'USB Drive').strip()} "
                    f"[{', '.join(letters) if letters else 'Unmounted'}] "
                    f"({format_bytes(size_b)})"
                    + (" [USB HDD]" if is_usb_fixed else "")
                ),
            })
    return devices


def list_cdrom_drives_cim() -> List[Dict]:
    """List CD/DVD/BD drives via CIM (works for reading/ripping even without IMAPI write rights)."""
    ps = r"""
Get-CimInstance Win32_CDROMDrive | ForEach-Object {
    [PSCustomObject]@{
        drive = [string]$_.Drive
        name = [string]$_.Caption
        media_loaded = [bool]$_.MediaLoaded
        volume_name = [string]$_.VolumeName
        size = [int64]$_.Size
    }
} | ConvertTo-Json -Depth 3 -Compress
"""
    code, out, err = run_powershell(ps, timeout=20)
    if code != 0 or not out.strip():
        return []
    try:
        parsed = json.loads(out.strip())
    except json.JSONDecodeError:
        return []
    if isinstance(parsed, dict):
        parsed = [parsed]
    return parsed


def verify_disk_is_safe(disk_index: int, allow_usb_hdd: bool = False) -> Dict:
    """Strictly verify target disk is NOT the Windows system drive and is a valid removable/USB device."""
    if disk_index < 0:
        raise ValueError(f"Invalid disk index: {disk_index}")
    # Inspect all physical drives
    ps = rf"""
$sysDrive = ($env:SystemDrive).TrimEnd('\')
$d = Get-CimInstance Win32_DiskDrive -Filter "Index = {int(disk_index)}"
if (-not $d) {{ exit 2 }}
$letters = @()
$parts = Get-CimAssociatedInstance -InputObject $d -Association Win32_DiskDriveToDiskPartition
foreach ($p in $parts) {{
    $lds = Get-CimAssociatedInstance -InputObject $p -Association Win32_LogicalDiskToPartition
    foreach ($ld in $lds) {{
        if ($ld.DeviceID) {{ $letters += $ld.DeviceID }}
    }}
}}
[PSCustomObject]@{{
    index = [int]$d.Index
    device_id = [string]$d.DeviceID
    model = [string]$d.Model
    interface = [string]$d.InterfaceType
    media_type = [string]$d.MediaType
    size = [int64]$d.Size
    pnp_id = [string]$d.PNPDeviceID
    drive_letters = @($letters)
    is_system = ($letters -contains $sysDrive)
}} | ConvertTo-Json -Depth 3 -Compress
"""
    code, out, err = run_powershell(ps, timeout=20)
    if code != 0 or not out.strip():
        raise RuntimeError(f"Target disk {disk_index} could not be verified or no longer exists.")
    info = json.loads(out.strip())
    sys_letter = _system_drive_letter()
    letters = [str(x).rstrip("\\").upper() for x in (info.get("drive_letters") or [])]
    if info.get("is_system") or any(lt.startswith(sys_letter) for lt in letters):
        raise PermissionError(
            f"SAFETY BLOCK: Disk {disk_index} ({info.get('model')}) contains system drive {sys_letter}:! Operation aborted."
        )
    iface = (info.get("interface") or "").upper()
    mtype = (info.get("media_type") or "").lower()
    pnp = (info.get("pnp_id") or "").upper()
    is_usb = ("USB" in iface) or ("USBSTOR" in pnp) or ("USB" in pnp)
    is_removable = ("removable" in mtype) or (is_usb and "fixed" not in mtype)
    if not is_removable and not (allow_usb_hdd and is_usb):
        raise PermissionError(
            f"SAFETY BLOCK: Disk {disk_index} ({info.get('model')}) is an internal fixed disk, not a removable USB drive."
        )
    return info


def build_diskpart_script(
    disk_index: int,
    partition_scheme: str = "GPT",
    filesystem: str = "NTFS",
    label: str = "BOOTFORGE",
    cluster_size: int = 0,
    quick_format: bool = True,
    target_system: str = "UEFI",
    dual_uefi_ntfs: bool = False,
    persistence_size_mb: int = 0,
) -> str:
    """Build a safe, deterministic diskpart script supporting MBR/GPT, BIOS/UEFI, cluster size,
    dual FAT32-EFI + NTFS bootable Windows layouts, and optional Linux persistence partition.
    """
    scheme = (partition_scheme or "GPT").upper()
    fs = (filesystem or "NTFS").upper()
    if fs not in ("NTFS", "FAT32", "EXFAT", "UDF", "REFS"):
        fs = "NTFS"
    lbl = sanitize_volume_label(label, filesystem=fs)
    unit_clause = f" unit={int(cluster_size)}" if cluster_size and int(cluster_size) >= 512 else ""
    quick_clause = " quick" if quick_format else ""

    lines = [
        f"select disk {int(disk_index)}",
        "clean",
        f"convert {'gpt' if scheme == 'GPT' else 'mbr'}",
    ]

    if dual_uefi_ntfs and fs == "NTFS":
        # Rufus-style dual partition: Main NTFS data/OS partition + 1024 MB FAT32 EFI boot partition
        lines += [
            "create partition primary" if scheme == "MBR" else "create partition primary",
            "shrink desired=1024 minimum=256",
            f'format fs=ntfs label="{lbl}"{unit_clause}{quick_clause}',
            "assign",
        ]
        if scheme == "MBR":
            lines.append("active")
        lines += [
            "create partition primary size=1024",
            'format fs=fat32 label="EFI_BOOT" quick',
            "assign",
        ]
    elif persistence_size_mb and persistence_size_mb >= 64:
        # Reserve space for Linux persistence partition/image
        lines += [
            "create partition primary",
            f"shrink desired={int(persistence_size_mb)} minimum=64",
            f'format fs={fs.lower()} label="{lbl}"{unit_clause}{quick_clause}',
            "assign",
        ]
        if scheme == "MBR" and target_system.upper() in ("BIOS", "BIOS_UEFI"):
            lines.append("active")
        lines += [
            f"create partition primary size={int(persistence_size_mb)}",
            'format fs=fat32 label="PERSIST" quick',
            "assign",
        ]
    else:
        lines += [
            "create partition primary",
            f'format fs={fs.lower()} label="{lbl}"{unit_clause}{quick_clause}',
            "assign",
        ]
        if scheme == "MBR" and target_system.upper() in ("BIOS", "BIOS_UEFI"):
            lines.append("active")

    lines.append("exit")
    return "\r\n".join(lines) + "\r\n"


def _get_disk_drive_letters(disk_index: int) -> List[str]:
    ps = rf"""
$d = Get-CimInstance Win32_DiskDrive -Filter "Index = {int(disk_index)}"
$letters = @()
if ($d) {{
    $parts = Get-CimAssociatedInstance -InputObject $d -Association Win32_DiskDriveToDiskPartition
    foreach ($p in $parts) {{
        $lds = Get-CimAssociatedInstance -InputObject $p -Association Win32_LogicalDiskToPartition
        foreach ($ld in $lds) {{
            if ($ld.DeviceID) {{ $letters += [PSCustomObject]@{{ letter=$ld.DeviceID; fs=$ld.FileSystem; label=$ld.VolumeName; size=[int64]$ld.Size }} }}
        }}
    }}
}}
$letters | ConvertTo-Json -Depth 3 -Compress
"""
    code, out, err = run_powershell(ps, timeout=20)
    if code != 0 or not out.strip():
        return []
    parsed = json.loads(out.strip())
    if isinstance(parsed, dict):
        parsed = [parsed]
    return parsed


def format_and_partition_usb(
    disk_index: int,
    partition_scheme: str = "GPT",
    filesystem: str = "NTFS",
    label: str = "BOOTFORGE",
    cluster_size: int = 0,
    quick_format: bool = True,
    target_system: str = "UEFI",
    dual_uefi_ntfs: bool = False,
    persistence_size_mb: int = 0,
    allow_usb_hdd: bool = False,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Safely partition and format a USB drive via diskpart, returning assigned drive letter(s)."""
    if not is_admin():
        raise PermissionError("Administrator privileges required to partition and format a USB drive.")
    verify_disk_is_safe(disk_index, allow_usb_hdd=allow_usb_hdd)

    script = build_diskpart_script(
        disk_index=disk_index,
        partition_scheme=partition_scheme,
        filesystem=filesystem,
        label=label,
        cluster_size=cluster_size,
        quick_format=quick_format,
        target_system=target_system,
        dual_uefi_ntfs=dual_uefi_ntfs,
        persistence_size_mb=persistence_size_mb,
    )
    if on_log:
        on_log("Executing diskpart script:\n" + script.strip())

    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="ascii") as tf:
        tf.write(script)
        script_path = Path(tf.name)
    try:
        code, out, err = run_cmd(["diskpart.exe", "/s", str(script_path)], on_line=on_log, cancel_event=cancel_event)
        if code != 0:
            raise RuntimeError(f"diskpart failed (code {code}): {err or out}")
    finally:
        try:
            script_path.unlink(missing_ok=True)
        except Exception:
            pass

    time.sleep(1.5)
    parts = _get_disk_drive_letters(disk_index)
    if not parts:
        raise RuntimeError(f"Disk {disk_index} formatted, but no drive letter was mounted.")
    # Primary data partition is the largest one
    parts_sorted = sorted(parts, key=lambda x: int(x.get("size") or 0), reverse=True)
    main_letter = parts_sorted[0]["letter"].rstrip("\\")
    efi_letter = ""
    if len(parts_sorted) > 1:
        efi_letter = parts_sorted[1]["letter"].rstrip("\\")
    return {
        "main_letter": main_letter,
        "main_root": main_letter + "\\",
        "efi_letter": efi_letter,
        "efi_root": (efi_letter + "\\") if efi_letter else "",
        "partitions": parts_sorted,
    }


def apply_bios_bootsector(drive_letter: str, on_log: Optional[Callable[[str], None]] = None) -> bool:
    """Install Windows/compatible NT60 bootsector + MBR bootcode using bootsect.exe."""
    bootsect = shutil.which("bootsect.exe")
    if not bootsect:
        if on_log:
            on_log("bootsect.exe not found; skipping BIOS MBR bootsector update.")
        return False
    lt = drive_letter.rstrip("\\:") + ":"
    code, out, err = run_cmd([bootsect, "/nt60", lt, "/force", "/mbr"], on_line=on_log)
    return code == 0


def _lock_and_dismount_volumes(drive_letters: List[str]):
    """Best-effort Win32 lock & dismount of logical volumes before raw PhysicalDrive writes."""
    handles = []
    if os.name != "nt":
        return handles
    k32 = ctypes.windll.kernel32
    bytes_ret = wintypes.DWORD(0)
    for lt in drive_letters:
        clean = lt.rstrip("\\:")
        if not clean:
            continue
        path = f"\\\\.\\{clean}:"
        h = k32.CreateFileW(path, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, 0, None)
        if h and h != INVALID_HANDLE_VALUE:
            k32.DeviceIoControl(h, FSCTL_LOCK_VOLUME, None, 0, None, 0, ctypes.byref(bytes_ret), None)
            k32.DeviceIoControl(h, FSCTL_DISMOUNT_VOLUME, None, 0, None, 0, ctypes.byref(bytes_ret), None)
            handles.append(h)
    return handles


def _unlock_and_close_handles(handles):
    if os.name != "nt":
        return
    k32 = ctypes.windll.kernel32
    bytes_ret = wintypes.DWORD(0)
    for h in handles:
        try:
            k32.DeviceIoControl(h, FSCTL_UNLOCK_VOLUME, None, 0, None, 0, ctypes.byref(bytes_ret), None)
            k32.CloseHandle(h)
        except Exception:
            pass


def write_raw_image_to_disk(
    image_path: Path,
    disk_index: int,
    allow_usb_hdd: bool = False,
    verify_after: bool = True,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Write raw/hybrid ISO, IMG, DD, RAW, DMG, or compressed image directly to PhysicalDriveN (DD mode)."""
    if not is_admin():
        raise PermissionError("Administrator privileges required for raw DD disk writes.")
    disk_info = verify_disk_is_safe(disk_index, allow_usb_hdd=allow_usb_hdd)
    disk_size = int(disk_info.get("size") or 0)
    letters = list(disk_info.get("drive_letters") or [])

    stream_is_compressed = Path(image_path).suffix.lower() in (".gz", ".bz2", ".xz", ".zip")
    if not stream_is_compressed:
        # High-speed 64-bit native C# double-buffered DD pipeline (overlapped reader + writer + SHA-256)
        try:
            from . import imapi_bridge
            if on_log:
                on_log(f"Using high-speed native 64-bit C# DD engine (8 MB double-buffer) on Disk {disk_index}...")
            res = imapi_bridge.dd_write_native(
                image_path=Path(image_path),
                disk_index=disk_index,
                letters=letters,
                verify=verify_after,
                buf_mb=8,
                on_progress=on_progress,
                on_log=(lambda lvl, m: on_log(m)) if on_log else None,
                cancel_event=cancel_event,
            )
            return {
                "bytes_written": int(res.get("bytes_written", 0)),
                "sha256": res.get("sha256", ""),
                "verified": bool(res.get("verified", False)),
                "avg_mb_s": float(res.get("avg_mb_s", 0.0)),
                "engine": "native-csharp-x64",
            }
        except InterruptedError:
            raise
        except Exception as ex:
            if on_log:
                on_log(f"Native DD engine fallback to Python ({ex})")

    stream, est_size, inner_name, extra_close = open_image_stream(Path(image_path))
    if est_size > disk_size > 0 and Path(image_path).suffix.lower() not in (".gz", ".bz2", ".xz"):
        stream.close()
        extra_close()
        raise ValueError(
            f"Image ({format_bytes(est_size)}) is larger than target USB drive ({format_bytes(disk_size)})."
        )

    dev_path = f"\\\\.\\PhysicalDrive{int(disk_index)}"
    if on_log:
        on_log(f"Locking & dismounting volumes on Disk {disk_index}: {letters}")
    vol_handles = _lock_and_dismount_volumes(letters)
    chunk_size = 1024 * 1024  # 1 MB sector-aligned buffer
    written = 0
    t0 = time.time()
    last_emit = 0.0

    import hashlib
    sha_write = hashlib.sha256()

    try:
        if on_log:
            on_log(f"Opening {dev_path} for raw DD write ({inner_name})...")
        with open(dev_path, "r+b", buffering=0) as dev:
            while True:
                if cancel_event and cancel_event.is_set():
                    raise InterruptedError("Raw DD write cancelled by user.")
                buf = stream.read(chunk_size)
                if not buf:
                    break
                # Pad final partial sector to 512 bytes for raw PhysicalDrive alignment
                rem = len(buf) % 512
                write_buf = buf if rem == 0 else (buf + b"\x00" * (512 - rem))
                if disk_size > 0 and written + len(write_buf) > disk_size:
                    raise ValueError("Decompressed image exceeds target USB drive capacity.")
                dev.write(write_buf)
                sha_write.update(buf)
                written += len(buf)
                now = time.time()
                if on_progress and (now - last_emit >= 0.1):
                    last_emit = now
                    span = max(est_size, written)
                    pct = (90.0 if verify_after else 99.0) * (written / span) if span > 0 else 50.0
                    speed = (written / (1024 * 1024)) / max(0.001, now - t0)
                    on_progress(pct, f"DD writing {inner_name} — {speed:.1f} MB/s", written, span)

        verified = False
        if verify_after and written > 0:
            if on_log:
                on_log("Verifying written sectors (SHA-256 read-back)...")
            sha_read = hashlib.sha256()
            read_done = 0
            with open(dev_path, "rb", buffering=0) as dev:
                while read_done < written:
                    if cancel_event and cancel_event.is_set():
                        raise InterruptedError("Verification cancelled.")
                    to_read = min(chunk_size, written - read_done)
                    pad_read = to_read if to_read % 512 == 0 else (to_read + 512 - (to_read % 512))
                    data = dev.read(pad_read)
                    if not data:
                        raise IOError(f"Unexpected EOF while verifying at byte {read_done}.")
                    sha_read.update(data[:to_read])
                    read_done += to_read
                    if on_progress:
                        pct = 90.0 + 9.5 * (read_done / written)
                        on_progress(pct, f"Verifying written image ({int(100 * read_done / written)}%)...", read_done, written)
            if sha_read.hexdigest() != sha_write.hexdigest():
                raise IOError("CRITICAL: DD read-back SHA-256 mismatch! Media may be corrupted or defective.")
            verified = True
            if on_log:
                on_log(f"SHA-256 read-back verification PASSED: {sha_write.hexdigest()}")

        if on_progress:
            on_progress(100.0, "DD image write complete.", written, written)
        return {"bytes_written": written, "sha256": sha_write.hexdigest(), "verified": verified}
    finally:
        try:
            stream.close()
        except Exception:
            pass
        try:
            extra_close()
        except Exception:
            pass
        _unlock_and_close_handles(vol_handles)


def read_raw_device_to_file(
    device_path: str,
    out_file: Path,
    total_bytes: int = 0,
    compress_gzip: bool = False,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Read raw sectors from PhysicalDriveN or CD/DVD (\\\\.\\E:) to an .iso / .img / .img.gz file."""
    # Prefer high-speed 64-bit native C# 8 MB buffered sector reader
    try:
        from . import imapi_bridge
        res = imapi_bridge.dd_read_native(
            source_device=device_path,
            out_path=Path(out_file),
            total_bytes=total_bytes,
            compress_gzip=compress_gzip,
            buf_mb=8,
            on_progress=on_progress,
            on_log=(lambda lvl, m: on_log(m)) if on_log else None,
            cancel_event=cancel_event,
        )
        return {"out": str(res.get("out", out_file)), "bytes": int(res.get("bytes", 0)), "sha256": res.get("sha256", ""), "engine": "native-csharp-x64"}
    except InterruptedError:
        raise
    except Exception:
        pass

    import hashlib
    out_path = Path(out_file)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    sha = hashlib.sha256()
    chunk = 1024 * 1024
    done = 0
    t0 = time.time()
    last_emit = 0.0

    if on_log:
        on_log(f"Reading raw sectors from {device_path} -> {out_path}...")

    opener = (lambda p: gzip.open(p, "wb", compresslevel=6)) if compress_gzip else (lambda p: open(p, "wb"))
    with open(device_path, "rb", buffering=0) as src, opener(out_path) as dst:
        while True:
            if cancel_event and cancel_event.is_set():
                raise InterruptedError("Raw read cancelled by user.")
            if total_bytes > 0 and done >= total_bytes:
                break
            to_read = min(chunk, total_bytes - done) if total_bytes > 0 else chunk
            if to_read % 2048 != 0 and total_bytes > 0:
                to_read = ((to_read + 2047) // 2048) * 2048
            try:
                buf = src.read(to_read)
            except OSError:
                # Reached end of optical/removable media
                if done > 0:
                    break
                raise
            if not buf:
                break
            if total_bytes > 0 and done + len(buf) > total_bytes:
                buf = buf[: total_bytes - done]
            dst.write(buf)
            sha.update(buf)
            done += len(buf)
            now = time.time()
            if on_progress and (now - last_emit >= 0.1):
                last_emit = now
                pct = min(99.0, 100.0 * done / total_bytes) if total_bytes > 0 else 50.0
                speed = (done / (1024 * 1024)) / max(0.001, now - t0)
                on_progress(pct, f"Reading media — {speed:.1f} MB/s ({format_bytes(done)})", done, total_bytes)

    if on_progress:
        on_progress(100.0, "Media image saved.", done, done)
    return {"out": str(out_path), "bytes": done, "sha256": sha.hexdigest()}


def scan_bad_blocks(
    disk_index: int,
    passes: int = 1,
    destructive_write_test: bool = False,
    allow_usb_hdd: bool = False,
    max_scan_bytes: int = 0,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Rufus-style bad blocks scanner (read-only safe mode OR 1-4 pass write/verify pattern test)."""
    if not is_admin():
        raise PermissionError("Administrator privileges required for raw disk bad-block scanning.")
    disk_info = verify_disk_is_safe(disk_index, allow_usb_hdd=allow_usb_hdd)
    total_size = int(disk_info.get("size") or 0)
    if max_scan_bytes > 0:
        total_size = min(total_size, max_scan_bytes)
    passes = max(1, min(4, int(passes)))

    # Prefer high-speed native 64-bit C# bad-block scanner
    try:
        from . import imapi_bridge
        res = imapi_bridge.bad_blocks_native(
            disk_index=disk_index, passes=passes, destructive=destructive_write_test,
            letters=list(disk_info.get("drive_letters") or []), max_bytes=max_scan_bytes,
            on_progress=on_progress, on_log=(lambda lvl, m: on_log(m)) if on_log else None,
            cancel_event=cancel_event,
        )
        return {
            "disk_index": disk_index, "passes": passes, "destructive": destructive_write_test,
            "bytes_scanned": int(res.get("bytes_scanned", total_size)),
            "bad_blocks_count": int(res.get("bad_blocks_count", 0)),
            "bad_blocks": list(res.get("bad_blocks", [])),
            "healthy": bool(res.get("healthy", True)),
            "engine": "native-csharp-x64",
        }
    except InterruptedError:
        raise
    except Exception:
        pass

    patterns = [b"\xAA", b"\x55", b"\xFF", b"\x00"]
    dev_path = f"\\\\.\\PhysicalDrive{int(disk_index)}"
    chunk_size = 1024 * 1024
    bad_blocks = []
    vol_handles = _lock_and_dismount_volumes(list(disk_info.get("drive_letters") or [])) if destructive_write_test else []

    try:
        mode_lbl = "DESTRUCTIVE write/verify" if destructive_write_test else "non-destructive read-only"
        if on_log:
            on_log(f"Starting {passes}-pass {mode_lbl} bad-block scan on Disk {disk_index} ({format_bytes(total_size)})...")

        total_work = total_size * passes
        done_global = 0
        with open(dev_path, "r+b" if destructive_write_test else "rb", buffering=0) as dev:
            for p in range(passes):
                pat = patterns[p % len(patterns)] * chunk_size
                dev.seek(0)
                pos = 0
                while pos < total_size:
                    if cancel_event and cancel_event.is_set():
                        raise InterruptedError("Bad-block scan cancelled.")
                    n = min(chunk_size, total_size - pos)
                    n_aligned = n - (n % 512)
                    if n_aligned <= 0:
                        break
                    try:
                        if destructive_write_test:
                            dev.seek(pos)
                            dev.write(pat[:n_aligned])
                            dev.seek(pos)
                            rb = dev.read(n_aligned)
                            if rb != pat[:n_aligned]:
                                bad_blocks.append({"pass": p + 1, "offset": pos, "reason": "verify_mismatch"})
                        else:
                            _ = dev.read(n_aligned)
                    except OSError as ex:
                        bad_blocks.append({"pass": p + 1, "offset": pos, "reason": str(ex)})
                    pos += n_aligned
                    done_global += n_aligned
                    if on_progress and total_work > 0:
                        pct = min(99.0, 100.0 * done_global / total_work)
                        on_progress(pct, f"Pass {p + 1}/{passes}: {format_bytes(pos)} / {format_bytes(total_size)} (bad: {len(bad_blocks)})", done_global, total_work)
                    if len(bad_blocks) >= 256:
                        if on_log:
                            on_log("Reached 256 bad-block threshold — stopping scan early.")
                        break
                if len(bad_blocks) >= 256:
                    break

        if on_progress:
            on_progress(100.0, f"Scan complete — {len(bad_blocks)} bad block(s) found.", total_work, total_work)
        return {
            "disk_index": disk_index,
            "passes": passes,
            "destructive": destructive_write_test,
            "bytes_scanned": total_size,
            "bad_blocks_count": len(bad_blocks),
            "bad_blocks": bad_blocks[:50],
            "healthy": len(bad_blocks) == 0,
        }
    finally:
        _unlock_and_close_handles(vol_handles)


def secure_wipe_disk(
    disk_index: int,
    full_zero: bool = False,
    rebuild_fs: str = "EXFAT",
    rebuild_label: str = "USB_DRIVE",
    allow_usb_hdd: bool = False,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Zero MBR/GPT header (or entire drive) and optionally rebuild a clean single partition."""
    if not is_admin():
        raise PermissionError("Administrator privileges required for secure wipe.")
    disk_info = verify_disk_is_safe(disk_index, allow_usb_hdd=allow_usb_hdd)
    total = int(disk_info.get("size") or 0)
    wipe_bytes = total if full_zero else min(total, 16 * 1024 * 1024)
    dev_path = f"\\\\.\\PhysicalDrive{int(disk_index)}"
    vol_handles = _lock_and_dismount_volumes(list(disk_info.get("drive_letters") or []))
    zeros = b"\x00" * (1024 * 1024)
    written = 0
    try:
        if on_log:
            on_log(f"Zero-filling {'entire drive' if full_zero else 'MBR/GPT tables (16 MB)'} on Disk {disk_index}...")
        with open(dev_path, "r+b", buffering=0) as dev:
            while written < wipe_bytes:
                if cancel_event and cancel_event.is_set():
                    raise InterruptedError("Secure wipe cancelled.")
                n = min(len(zeros), wipe_bytes - written)
                n_aligned = n - (n % 512)
                if n_aligned <= 0:
                    break
                dev.write(zeros[:n_aligned])
                written += n_aligned
                if on_progress and wipe_bytes > 0:
                    pct = (85.0 if rebuild_fs else 99.0) * (written / wipe_bytes)
                    on_progress(pct, f"Zero-filling: {format_bytes(written)} / {format_bytes(wipe_bytes)}", written, wipe_bytes)
    finally:
        _unlock_and_close_handles(vol_handles)

    res = {"disk_index": disk_index, "zeroed_bytes": written, "full_zero": full_zero}
    if rebuild_fs:
        fmt = format_and_partition_usb(
            disk_index=disk_index,
            partition_scheme="MBR" if total < 2 * 1024**4 else "GPT",
            filesystem=rebuild_fs,
            label=rebuild_label,
            quick_format=True,
            allow_usb_hdd=allow_usb_hdd,
            on_log=on_log,
            cancel_event=cancel_event,
        )
        res["mounted"] = fmt
    if on_progress:
        on_progress(100.0, "Secure wipe complete.", wipe_bytes, wipe_bytes)
    return res


def mount_iso(iso_path: Path) -> Optional[str]:
    """Mount an ISO using PowerShell Mount-DiskImage and return drive root (e.g. 'G:\\'), or None."""
    p = str(Path(iso_path).resolve()).replace("'", "''")
    ps = rf"""
$ErrorActionPreference = 'Stop'
$img = Mount-DiskImage -ImagePath '{p}' -PassThru
Start-Sleep -Milliseconds 600
$vol = $img | Get-Volume
if ($vol -and $vol.DriveLetter) {{ Write-Output ($vol.DriveLetter + ':\') }}
"""
    code, out, err = run_powershell(ps, timeout=45)
    if code == 0 and out.strip():
        root = out.strip().splitlines()[-1].strip()
        if len(root) >= 2 and root[1] == ":":
            return root
    return None


def dismount_iso(iso_path: Path):
    p = str(Path(iso_path).resolve()).replace("'", "''")
    run_powershell(f"Dismount-DiskImage -ImagePath '{p}' -ErrorAction SilentlyContinue | Out-Null", timeout=30)


def copy_tree_with_progress(
    src_dir: Path,
    dst_dir: Path,
    skip_files: Optional[set] = None,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
    pct_start: float = 0.0,
    pct_end: float = 100.0,
) -> Tuple[int, int]:
    """Copy directory tree preserving hierarchy with smooth byte-accurate progress & cancellation."""
    src_dir = Path(src_dir)
    dst_dir = Path(dst_dir)

    # Prefer high-speed multi-threaded 64-bit native C# copy engine (8 MB double-buffer + parallel small files)
    try:
        from . import imapi_bridge
        res = imapi_bridge.fast_copy_native(
            src_dir=src_dir,
            dst_dir=dst_dir,
            skip_files=skip_files,
            threads=16,
            on_progress=lambda p, s, d, t: on_progress(pct_start + (pct_end - pct_start) * (p / 100.0), s, d, t) if on_progress else None,
            on_log=(lambda lvl, m: on_log(m)) if on_log else None,
            cancel_event=cancel_event,
        )
        if on_log and res.get("avg_mb_s"):
            on_log(f"Native fast-copy completed: {res.get('files')} files at avg {res.get('avg_mb_s')} MB/s")
        return int(res.get("files", 0)), int(res.get("bytes", 0))
    except InterruptedError:
        raise
    except Exception:
        pass

    skip = {s.lower().replace("/", "\\") for s in (skip_files or set())}

    entries = []
    total_bytes = 0
    for dirpath, dirnames, filenames in os.walk(src_dir):
        rel_dir = Path(dirpath).relative_to(src_dir)
        for fn in filenames:
            rel = str(rel_dir / fn).lstrip(".\\")
            if rel.lower().replace("/", "\\") in skip:
                continue
            sp = Path(dirpath) / fn
            try:
                sz = sp.stat().st_size
            except Exception:
                sz = 0
            entries.append((sp, dst_dir / rel, sz, rel))
            total_bytes += sz

    copied_bytes = 0
    file_count = 0
    t0 = time.time()
    last_emit = 0.0
    buf_size = 1024 * 1024

    for sp, dp, sz, rel in entries:
        if cancel_event and cancel_event.is_set():
            raise InterruptedError("File copy cancelled by user.")
        dp.parent.mkdir(parents=True, exist_ok=True)
        try:
            with open(sp, "rb") as fsrc, open(dp, "wb") as fdst:
                while True:
                    if cancel_event and cancel_event.is_set():
                        raise InterruptedError("File copy cancelled by user.")
                    buf = fsrc.read(buf_size)
                    if not buf:
                        break
                    fdst.write(buf)
                    copied_bytes += len(buf)
                    now = time.time()
                    if on_progress and (now - last_emit >= 0.09):
                        last_emit = now
                        frac = (copied_bytes / total_bytes) if total_bytes > 0 else 1.0
                        pct = pct_start + (pct_end - pct_start) * min(1.0, frac)
                        speed = (copied_bytes / (1024 * 1024)) / max(0.001, now - t0)
                        on_progress(pct, f"Copying {Path(rel).name} — {speed:.1f} MB/s", copied_bytes, total_bytes)
            file_count += 1
        except InterruptedError:
            raise
        except Exception as ex:
            if on_log:
                on_log(f"Warning: failed copying {rel}: {ex}")
            raise

    if on_progress:
        on_progress(pct_end, f"Copied {file_count} files ({format_bytes(copied_bytes)}).", copied_bytes, total_bytes)
    return file_count, copied_bytes
