"""Disk & Partition Doctor:
Lists ALL drives (USB pendrive, external SSD/HDD, internal NVMe/SATA SSD/HDD) with SMART health,
inspects raw MBR + Primary/Backup GPT partition tables & CRC32 via native C# engine,
scans for lost partitions, backs up/restores .bfpt partition tables, repairs corrupt GPT/MBR headers,
and runs Windows chkdsk filesystem health scan/repair.
"""

import json
import os
import shutil
import threading
import time
from pathlib import Path
from typing import Callable, Dict, List, Optional

from . import imapi_bridge
from .utils import data_dir, format_bytes, is_admin, run_cmd, run_powershell


def list_all_disks_with_health() -> List[Dict]:
    """Enumerate ALL physical drives (USB, SSD, HDD) with partitions, drive letters & SMART health."""
    ps = r"""
$ErrorActionPreference = 'SilentlyContinue'
$sysDrive = ($env:SystemDrive).TrimEnd('\')
$physMap = @{}
Get-PhysicalDisk | ForEach-Object {
    $rel = $_ | Get-StorageReliabilityCounter
    $physMap[[int]$_.DeviceId] = [PSCustomObject]@{
        media_kind = [string]$_.MediaType
        bus = [string]$_.BusType
        health = [string]$_.HealthStatus
        op_status = [string]$_.OperationalStatus
        temp = if ($rel) { $rel.Temperature } else { $null }
        wear = if ($rel) { $rel.Wear } else { $null }
        read_errors = if ($rel) { $rel.ReadErrorsTotal } else { $null }
        power_hours = if ($rel) { $rel.PowerOnHours } else { $null }
    }
}
$out = @()
Get-CimInstance Win32_DiskDrive | Sort-Object Index | ForEach-Object {
    $d = $_
    $idx = [int]$d.Index
    $letters = @()
    $vols = @()
    $parts = Get-CimAssociatedInstance -InputObject $d -Association Win32_DiskDriveToDiskPartition
    foreach ($p in $parts) {
        $lds = Get-CimAssociatedInstance -InputObject $p -Association Win32_LogicalDiskToPartition
        foreach ($ld in $lds) {
            if ($ld.DeviceID) {
                $letters += [string]$ld.DeviceID
                $vols += [PSCustomObject]@{
                    letter = [string]$ld.DeviceID
                    label = [string]$ld.VolumeName
                    fs = [string]$ld.FileSystem
                    size = [int64]$ld.Size
                    free = [int64]$ld.FreeSpace
                }
            }
        }
    }
    $ph = $physMap[$idx]
    $out += [PSCustomObject]@{
        index = $idx
        model = [string]$d.Model
        interface = [string]$d.InterfaceType
        media_type = [string]$d.MediaType
        size = [int64]$d.Size
        serial = ([string]$d.SerialNumber).Trim()
        pnp_id = [string]$d.PNPDeviceID
        drive_letters = @($letters)
        volumes = @($vols)
        is_system = ($letters -contains $sysDrive)
        bus_type = if ($ph -and $ph.bus) { $ph.bus } else { [string]$d.InterfaceType }
        media_kind = if ($ph -and $ph.media_kind) { $ph.media_kind } else { "Disk" }
        health = if ($ph -and $ph.health) { $ph.health } else { "Healthy" }
        temperature = if ($ph) { $ph.temp } else { $null }
        wear = if ($ph) { $ph.wear } else { $null }
        power_hours = if ($ph) { $ph.power_hours } else { $null }
        read_errors = if ($ph) { $ph.read_errors } else { $null }
    }
}
$out | ConvertTo-Json -Depth 5 -Compress
"""
    code, out, err = run_powershell(ps, timeout=30)
    if code != 0 or not out.strip():
        return []
    try:
        data = json.loads(out.strip())
    except json.JSONDecodeError:
        return []
    if isinstance(data, dict):
        data = [data]

    for d in data:
        sz = int(d.get("size") or 0)
        d["size_text"] = format_bytes(sz)
        kind = d.get("media_kind") or "Disk"
        if kind == "Unspecified":
            kind = "USB" if "USB" in str(d.get("bus_type", "")).upper() else "Disk"
        d["media_kind"] = kind
        letters = d.get("drive_letters") or []
        d["display_name"] = f"Disk {d['index']}: {d['model'].strip()} [{', '.join(letters) if letters else 'Unmounted'}] ({d['size_text']} • {kind})"
    return data


def _disk_letters(disk_index: int) -> List[str]:
    for d in list_all_disks_with_health():
        if int(d.get("index", -1)) == int(disk_index):
            return list(d.get("drive_letters") or [])
    return []


def inspect_disk_partition_table(disk_index: int) -> Dict:
    """Read raw MBR + Primary/Backup GPT table via native C# engine (read-only)."""
    info = imapi_bridge.partition_info(disk_index=disk_index)
    for p in info.get("partitions", []):
        p["size_text"] = format_bytes(int(p.get("size_bytes") or 0))
    info["total_text"] = format_bytes(int(info.get("total_bytes") or 0))
    return info


def scan_disk_lost_partitions(
    disk_index: int,
    step_mb: int = 1,
    max_bytes: int = 0,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    res = imapi_bridge.partition_scan(
        disk_index=disk_index, step_mb=step_mb, max_bytes=max_bytes,
        on_progress=on_progress, cancel_event=cancel_event,
    )
    for item in res.get("found", []):
        item["size_text"] = format_bytes(int(item.get("estimated_bytes") or 0))
    return res


def backup_disk_partition_table(disk_index: int, out_path: Optional[Path] = None) -> Dict:
    if out_path is None:
        bk_dir = data_dir() / "partition_backups"
        bk_dir.mkdir(parents=True, exist_ok=True)
        out_path = bk_dir / f"disk{disk_index}_{time.strftime('%Y%m%d_%H%M%S')}.bfpt"
    return imapi_bridge.partition_backup(disk_index=disk_index, out_file=Path(out_path))


def restore_disk_partition_table(disk_index: int, backup_file: Path) -> Dict:
    if not is_admin():
        raise PermissionError("Administrator privileges required to restore a partition table.")
    all_disks = list_all_disks_with_health()
    target = next((d for d in all_disks if int(d["index"]) == int(disk_index)), None)
    if target and target.get("is_system"):
        raise PermissionError("SAFETY BLOCK: Refusing raw partition table overwrite on the active Windows OS disk!")
    return imapi_bridge.partition_restore(disk_index=disk_index, backup_file=Path(backup_file), letters=target.get("drive_letters") if target else [])


def repair_disk_partition_table(disk_index: int, mode: str) -> Dict:
    """Repair Primary GPT from Backup, Backup GPT from Primary, or MBR 0x55AA signature.
    Always creates an automatic .bfpt backup first!
    """
    if not is_admin():
        raise PermissionError("Administrator privileges required to repair a partition table.")
    all_disks = list_all_disks_with_health()
    target = next((d for d in all_disks if int(d["index"]) == int(disk_index)), None)
    if target and target.get("is_system"):
        raise PermissionError("SAFETY BLOCK: Raw GPT/MBR repair on the active OS disk requires WinRE / offline boot. Use chkdsk /scan for safe online checking.")
    bk_dir = data_dir() / "partition_backups"
    bk_dir.mkdir(parents=True, exist_ok=True)
    bk_path = bk_dir / f"auto_disk{disk_index}_{time.strftime('%Y%m%d_%H%M%S')}.bfpt"
    res = imapi_bridge.partition_repair(
        disk_index=disk_index, mode=mode,
        letters=target.get("drive_letters") if target else [],
        backup_out=bk_path,
    )
    res["auto_backup"] = str(bk_path)
    return res


def run_chkdsk(
    drive_letter: str,
    fix_errors: bool = False,
    recover_bad_sectors: bool = False,
    on_log: Optional[Callable[[str, str], None]] = None,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Run Windows chkdsk to scan or repair NTFS/FAT32/exFAT filesystem corruption."""
    chkdsk = shutil.which("chkdsk.exe")
    if not chkdsk:
        raise RuntimeError("chkdsk.exe not available.")
    lt = drive_letter.strip().rstrip("\\:").upper()[:1]
    if not lt or not lt.isalpha():
        raise ValueError(f"Invalid drive letter: {drive_letter}")

    args = [chkdsk, f"{lt}:"]
    if fix_errors:
        args.append("/f")
        if recover_bad_sectors:
            args.append("/r")
    else:
        args.append("/scan")

    if on_progress:
        on_progress(10.0, f"Running chkdsk on {lt}: ({'repair' if fix_errors else 'read-only scan'})...", 0, 100)
    if on_log:
        on_log("info", f"Executing: {' '.join(args)}")

    lines = []

    def handle_line(ln: str):
        lines.append(ln)
        if on_log:
            on_log("info", ln)
        if on_progress and "%" in ln:
            import re
            m = re.search(r"(\d+)\s*percent", ln, re.IGNORECASE)
            if m:
                on_progress(min(98.0, float(m.group(1))), f"chkdsk {lt}: — {m.group(1)}%", int(m.group(1)), 100)

    code, out, err = run_cmd(args, on_line=handle_line, cancel_event=cancel_event, timeout=3600)
    # chkdsk exit codes: 0=clean, 1=errors fixed, 2=cleanup performed, 3=errors found (scan) or couldn't lock
    status_map = {
        0: "No errors found — filesystem is healthy.",
        1: "Errors found and fixed successfully.",
        2: "Disk cleanup performed.",
        3: "Errors detected or volume locked (schedule repair on reboot for OS drive).",
    }
    if on_progress:
        on_progress(100.0, status_map.get(code, f"chkdsk finished (code {code})."), 100, 100)
    return {
        "drive": f"{lt}:",
        "exit_code": code,
        "summary": status_map.get(code, f"Exit code {code}"),
        "output_tail": "\n".join(lines[-25:]),
        "healthy": code in (0, 1, 2),
    }
