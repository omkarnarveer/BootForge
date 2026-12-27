"""BootForge Unified Job Engine:
Handles every bidirectional workflow:
  1. create_bootable_usb  (ISO/IMG/DMG/FreeDOS/Non-bootable -> USB pendrive)
  2. burn_optical_disc    (ISO or Folder -> Bootable CD/DVD/BD with El Torito & OS icon)
  3. erase_optical_disc   (Quick / Full RW erase)
  4. folder_to_iso        (Folder -> Bootable ISO via IMAPI2FS + El Torito + OS icon)
  5. usb_to_iso           (USB -> Bootable ISO mastering OR raw DD .img/.img.gz clone)
  6. disc_to_iso          (CD/DVD -> exact raw .iso OR remastered .iso with custom OS icon)
  7. usb_to_disc          (USB -> Bootable CD/DVD directly)
  8. disc_to_usb          (CD/DVD -> Bootable USB directly)
  9. apply_icon_only      (Non-destructive official OS icon + label switcher)
 10. scan_bad_blocks      (Rufus-style 1-4 pass bad block scanner)
 11. secure_wipe_usb      (Zero-fill & rebuild clean partition)
Plus dry-run execution plan preview!
"""

import shutil
import tempfile
import threading
import time
from pathlib import Path
from typing import Callable, Dict, List, Optional

from . import imapi_bridge
from .disk_manager import (
    apply_bios_bootsector,
    copy_tree_with_progress,
    dismount_iso,
    format_and_partition_usb,
    mount_iso,
    read_raw_device_to_file,
    scan_bad_blocks,
    secure_wipe_disk,
    verify_disk_is_safe,
    write_raw_image_to_disk,
)
from .ext2_builder import create_ext2_image
from .iso_inspector import inspect_folder, inspect_image_file
from .os_icons import (
    apply_drive_registry_icon,
    apply_icon_to_directory,
    set_volume_label_win32,
)
from .utils import (
    clear_readonly_tree,
    decompress_if_needed,
    extract_iso_with_bsdtar,
    format_bytes,
    format_duration,
    is_admin,
    sanitize_volume_label,
)
from .win_customization import (
    apply_wue_to_usb,
    deploy_windows_to_go,
    split_install_wim_for_fat32,
)


class JobReporter:
    """Thread-safe progress + log sink with ETA calculation."""

    def __init__(self, on_event: Optional[Callable[[Dict], None]] = None):
        self.on_event = on_event
        self.t0 = time.time()

    def log(self, level: str, message: str):
        if self.on_event:
            self.on_event({"type": "log", "level": level, "message": str(message), "ts": time.strftime("%H:%M:%S")})

    def progress(self, percent: float, stage: str, done_bytes: int = 0, total_bytes: int = 0):
        pct = max(0.0, min(100.0, float(percent)))
        elapsed = max(0.001, time.time() - self.t0)
        speed_bps = (done_bytes / elapsed) if done_bytes > 0 else 0.0
        eta_sec = -1.0
        if 1.0 < pct < 99.5:
            eta_sec = elapsed * (100.0 - pct) / pct
        if self.on_event:
            self.on_event({
                "type": "progress",
                "percent": round(pct, 2),
                "stage": stage,
                "done": int(done_bytes),
                "total": int(total_bytes),
                "speed_text": f"{speed_bps / (1024 * 1024):.1f} MB/s" if speed_bps > 10240 else "",
                "elapsed_text": format_duration(elapsed),
                "eta_text": format_duration(eta_sec) if eta_sec >= 0 else "--:--",
            })


def build_execution_plan(job_type: str, cfg: Dict) -> Dict:
    """Generate a human-readable step-by-step dry-run plan before executing destructive ops."""
    steps: List[str] = []
    warnings: List[str] = []
    needs_admin = False

    if job_type == "create_bootable_usb":
        needs_admin = True
        boot_sel = (cfg.get("boot_selection") or "iso").lower()
        write_mode = (cfg.get("write_mode") or "ISO").upper()
        scheme = (cfg.get("partition_scheme") or "GPT").upper()
        target_sys = (cfg.get("target_system") or "UEFI").upper()
        fs = (cfg.get("filesystem") or "NTFS").upper()
        label = sanitize_volume_label(cfg.get("volume_label") or "BOOTFORGE", filesystem=fs)
        disk_idx = cfg.get("disk_index", "?")
        os_id = cfg.get("os_id") or "bootforge"
        persist_mb = int(cfg.get("persistence_mb") or 0)
        bad_blocks = bool(cfg.get("check_bad_blocks", False))
        wtg = bool(cfg.get("windows_to_go", False))
        dual_efi = bool(cfg.get("dual_uefi_ntfs", False))

        steps.append(f"Safety check: verify Disk {disk_idx} is removable USB and does NOT contain Windows system drive.")
        if bad_blocks:
            passes = int(cfg.get("bad_block_passes") or 1)
            steps.append(f"Bad-block surface check ({passes} pass{'es' if passes > 1 else ''}).")
        if boot_sel == "iso" and write_mode == "DD":
            steps.append(f"Lock & dismount all volumes on Disk {disk_idx}.")
            steps.append(f"Write raw image '{Path(cfg.get('image_path', '')).name}' sector-by-sector to \\\\.\\PhysicalDrive{disk_idx} (DD mode).")
            if cfg.get("verify_after", True):
                steps.append("Read back written sectors and verify SHA-256 checksum matches.")
            warnings.append("DD mode overwrites the entire USB partition table verbatim; custom autorun.inf icons cannot be injected onto read-only raw/APFS images.")
        else:
            steps.append(f"Wipe Disk {disk_idx}, convert to {scheme}, create primary {fs} partition labeled '{label}'" + (" (Quick format)." if cfg.get("quick_format", True) else " (Full format)."))
            if dual_efi and fs == "NTFS":
                steps.append("Create secondary 1 GB FAT32 EFI_BOOT partition for Dual UEFI:NTFS boot compatibility.")
            if persist_mb >= 64:
                steps.append(f"Allocate {persist_mb} MB ext2 persistence image (casper-rw / persistence with '/ union').")
            if boot_sel == "iso":
                if wtg:
                    steps.append(f"Deploy portable Windows To Go (DISM /Apply-Image index {cfg.get('wim_index', 1)}) + bcdboot ({target_sys}).")
                else:
                    steps.append(f"Mount/extract '{Path(cfg.get('image_path', '')).name}' and copy all boot & OS files to USB.")
                    if fs == "FAT32":
                        steps.append("If sources/install.wim exceeds 4 GB, auto-split into 3800 MB install.swm chunks via DISM.")
                wue = cfg.get("wue") or {}
                if any(wue.values()):
                    steps.append("Generate & inject Rufus-style autounattend.xml (Windows User Experience customizations).")
            elif boot_sel == "freedos":
                steps.append("Create DOS-ready boot layout with FreeDOS AUTOEXEC.BAT & CONFIG.SYS starter files.")
                warnings.append("For full legacy FreeDOS kernel binaries (KERNEL.SYS/COMMAND.COM), provide a FreeDOS ISO or image — starter scripts & bootsector will be written.")
            if scheme == "MBR" and target_sys in ("BIOS", "BIOS_UEFI"):
                steps.append("Install BIOS bootsector & MBR bootcode (bootsect /nt60 /mbr) and mark partition Active.")
            if cfg.get("create_icon", True):
                steps.append(f"Inject official '{os_id}' multi-resolution icon (bootforge_os.ico) + autorun.inf (label: '{label}').")
                if cfg.get("apply_registry_icon", False):
                    steps.append("Register local Windows Explorer DriveIcons key for guaranteed icon display on this PC.")
        warnings.append(f"ALL EXISTING DATA ON DISK {disk_idx} WILL BE PERMANENTLY ERASED.")

    elif job_type == "burn_optical_disc":
        src_kind = cfg.get("source_kind", "iso")
        drive = cfg.get("optical_drive", "?")
        if src_kind == "iso":
            steps.append(f"Verify ISO image '{Path(cfg.get('image_path', '')).name}' and optical drive {drive}.")
            steps.append("Burn ISO verbatim to optical disc via Windows IMAPI2.")
        else:
            steps.append(f"Stage folder '{cfg.get('source_folder', '')}' and inject OS icon '{cfg.get('os_id', 'bootforge')}' + autorun.inf.")
            steps.append("Auto-detect El Torito BIOS/UEFI boot image and master ISO 9660 + Joliet + UDF 1.02 image.")
            steps.append(f"Stream-burn bootable image to optical drive {drive} via Windows IMAPI2.")
        if cfg.get("verify_after", True):
            steps.append("Verify every burned sector against source image stream.")
        if cfg.get("eject_after", True):
            steps.append("Eject disc upon completion.")

    elif job_type == "folder_to_iso":
        steps.append(f"Scan source folder '{cfg.get('source_folder', '')}' and auto-detect El Torito boot images.")
        if cfg.get("create_icon", True):
            steps.append(f"Stage temporary overlay injecting '{cfg.get('os_id', 'bootforge')}' icon (bootforge_os.ico) + autorun.inf.")
        steps.append(f"Master bootable ISO ({cfg.get('fs_mode', 'hybrid').upper()}) via Windows IMAPI2FS -> '{cfg.get('out_iso', '')}'.")
        steps.append("Validate resulting ISO's Primary Volume Descriptor and El Torito Boot Record.")

    elif job_type == "usb_to_iso":
        mode = (cfg.get("mode") or "iso").upper()
        if mode == "DD":
            needs_admin = True
            steps.append(f"Read raw sectors from \\\\.\\PhysicalDrive{cfg.get('disk_index', '?')} -> '{cfg.get('out_path', '')}'.")
            if cfg.get("compress_gzip"):
                steps.append("Compress output stream with gzip (.gz).")
        else:
            steps.append(f"Stage files from USB volume {cfg.get('source_root', '')} and auto-detect boot files (etfsboot.com / efisys.bin / isolinux).")
            if cfg.get("create_icon", True):
                steps.append(f"Inject OS icon '{cfg.get('os_id', 'bootforge')}' + autorun.inf.")
            steps.append(f"Master bootable ISO via IMAPI2FS -> '{cfg.get('out_path', '')}'.")

    elif job_type == "disc_to_iso":
        if cfg.get("remaster_with_icon", False):
            steps.append(f"Copy files from optical drive {cfg.get('optical_drive', '')} to staging area.")
            steps.append(f"Inject OS icon '{cfg.get('os_id', 'bootforge')}' + autorun.inf.")
            steps.append(f"Master bootable ISO via IMAPI2FS -> '{cfg.get('out_path', '')}'.")
        else:
            needs_admin = True
            steps.append(f"Read raw 2048-byte sectors from \\\\.\\{str(cfg.get('optical_drive', '')).rstrip(chr(92))} -> '{cfg.get('out_path', '')}' (preserves exact El Torito boot catalog).")

    elif job_type == "apply_icon_only":
        steps.append(f"Write multi-resolution '{cfg.get('os_id', 'bootforge')}' bootforge_os.ico & autorun.inf to {cfg.get('target_root', '')} (non-destructive).")
        if cfg.get("volume_label"):
            steps.append(f"Update volume label to '{cfg.get('volume_label')}'.")
        if cfg.get("apply_registry_icon", False):
            needs_admin = True
            steps.append("Update HKLM Explorer DriveIcons entry for instant Windows Explorer refresh.")

    elif job_type == "scan_bad_blocks":
        needs_admin = True
        steps.append(f"Run {cfg.get('passes', 1)}-pass {'DESTRUCTIVE write/verify' if cfg.get('destructive') else 'non-destructive read-only'} surface scan on Disk {cfg.get('disk_index', '?')}.")
        if cfg.get("destructive"):
            warnings.append("DESTRUCTIVE test overwrites data on the selected USB drive!")

    elif job_type == "secure_wipe_usb":
        needs_admin = True
        steps.append(f"Zero-fill {'ENTIRE DRIVE' if cfg.get('full_zero') else 'MBR/GPT header tables (16 MB)'} on Disk {cfg.get('disk_index', '?')}.")
        if cfg.get("rebuild_fs"):
            steps.append(f"Rebuild clean {cfg.get('rebuild_fs')} partition labeled '{cfg.get('rebuild_label', 'USB_DRIVE')}'.")
        warnings.append("ALL DATA ON THE SELECTED USB DRIVE WILL BE PERMANENTLY WIPED.")

    return {
        "job_type": job_type,
        "needs_admin": needs_admin,
        "is_admin_now": is_admin(),
        "steps": steps,
        "warnings": warnings,
    }


def _stage_folder_with_icon(
    source_dir: Path,
    temp_root: Path,
    os_id: str,
    label: str,
    custom_icon_path: Optional[Path],
    create_icon: bool,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
    pct_start: float = 0.0,
    pct_end: float = 35.0,
) -> Path:
    """If icon injection is enabled, copy source_dir into temp staging folder and inject icon + autorun.inf.
    Avoids mutating the user's original source folder!
    """
    if not create_icon:
        return Path(source_dir)
    stage = temp_root / "iso_stage"
    stage.mkdir(parents=True, exist_ok=True)
    if on_log:
        on_log(f"Staging folder into temporary build tree to inject '{os_id}' icon without altering source files...")
    copy_tree_with_progress(
        Path(source_dir),
        stage,
        on_progress=on_progress,
        on_log=on_log,
        cancel_event=cancel_event,
        pct_start=pct_start,
        pct_end=pct_end,
    )
    clear_readonly_tree(stage)
    apply_icon_to_directory(
        stage,
        os_id=os_id,
        label=label,
        custom_icon_path=custom_icon_path,
        hide_files=False,  # Keep readable across ISO 9660/Joliet/UDF/Linux/Windows
    )
    return stage


def _find_best_boot_files(folder: Path, explicit_bios: str = "", explicit_uefi: str = ""):
    info = inspect_folder(folder)
    bios = Path(explicit_bios) if explicit_bios and Path(explicit_bios).exists() else (Path(info["boot_bios"]) if info.get("boot_bios") else None)
    uefi = Path(explicit_uefi) if explicit_uefi and Path(explicit_uefi).exists() else (Path(info["boot_uefi"]) if info.get("boot_uefi") else None)
    return bios, uefi, info


def execute_folder_to_iso(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    src = Path(cfg["source_folder"])
    out_iso = Path(cfg["out_iso"])
    os_id = cfg.get("os_id") or "bootforge"
    label = cfg.get("volume_label") or "BOOTFORGE"
    fs_mode = cfg.get("fs_mode") or "hybrid"
    create_icon = bool(cfg.get("create_icon", True))
    custom_icon = Path(cfg["custom_icon_path"]) if cfg.get("custom_icon_path") else None
    boot_bios_arg = cfg.get("boot_bios") or ""
    boot_uefi_arg = cfg.get("boot_uefi") or ""
    emulation = cfg.get("emulation") or "none"
    platform = cfg.get("platform") or ""

    if not src.exists():
        raise FileNotFoundError(f"Source folder does not exist: {src}")

    # Check relative paths of boot files before staging
    rel_bios = ""
    rel_uefi = ""
    orig_bios, orig_uefi, finfo = _find_best_boot_files(src, boot_bios_arg, boot_uefi_arg)
    if orig_bios:
        try:
            rel_bios = str(orig_bios.relative_to(src))
        except ValueError:
            rel_bios = ""
    if orig_uefi:
        try:
            rel_uefi = str(orig_uefi.relative_to(src))
        except ValueError:
            rel_uefi = ""

    reporter.log("info", f"Inspecting source folder: {finfo['file_count']} files ({format_bytes(finfo['total_size'])}), OS guess: {finfo['os_name']}")
    if orig_bios:
        reporter.log("info", f"Detected BIOS El Torito boot image: {orig_bios}")
    if orig_uefi:
        reporter.log("info", f"Detected UEFI boot image: {orig_uefi}")

    with tempfile.TemporaryDirectory(prefix="bootforge_iso_") as tmp:
        stage_dir = _stage_folder_with_icon(
            src,
            Path(tmp),
            os_id=os_id,
            label=label,
            custom_icon_path=custom_icon,
            create_icon=create_icon,
            on_progress=reporter.progress,
            on_log=lambda m: reporter.log("info", m),
            cancel_event=cancel_event,
            pct_start=2.0,
            pct_end=35.0,
        )
        eff_bios = (stage_dir / rel_bios) if rel_bios else orig_bios
        eff_uefi = (stage_dir / rel_uefi) if rel_uefi else orig_uefi

        def on_imapi_prog(pct, stage, done, total):
            scaled = (35.0 + 0.60 * pct) if create_icon else (0.95 * pct)
            reporter.progress(scaled, stage, done, total)

        res = imapi_bridge.create_bootable_iso(
            source_dir=stage_dir,
            out_iso=out_iso,
            label=label,
            fs_mode=fs_mode,
            boot_bios=eff_bios,
            boot_uefi=eff_uefi,
            emulation=emulation,
            platform=platform,
            on_progress=on_imapi_prog,
            on_log=reporter.log,
            cancel_event=cancel_event,
        )

    # Self-verify generated ISO via our own parser!
    verified = inspect_image_file(out_iso)
    reporter.progress(100.0, "Bootable ISO created & verified.", res.get("bytes", 0), res.get("bytes", 0))
    reporter.log(
        "info",
        f"Verified ISO: ISO9660={verified['is_iso9660']}, ElTorito={verified['has_el_torito']}, "
        f"BIOS={verified['boot_bios']}, UEFI={verified['boot_uefi']}, AutorunIcon={verified['has_autorun_icon']}",
    )
    return {"iso": res, "inspection": verified}


def execute_create_bootable_usb(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    disk_index = int(cfg["disk_index"])
    allow_usb_hdd = bool(cfg.get("allow_usb_hdd", False))
    boot_sel = (cfg.get("boot_selection") or "iso").lower()
    write_mode = (cfg.get("write_mode") or "ISO").upper()
    scheme = (cfg.get("partition_scheme") or "GPT").upper()
    target_sys = (cfg.get("target_system") or "UEFI").upper()
    fs = (cfg.get("filesystem") or "NTFS").upper()
    label = cfg.get("volume_label") or "BOOTFORGE"
    cluster_size = int(cfg.get("cluster_size") or 0)
    quick_format = bool(cfg.get("quick_format", True))
    os_id = cfg.get("os_id") or "bootforge"
    custom_icon = Path(cfg["custom_icon_path"]) if cfg.get("custom_icon_path") else None
    create_icon = bool(cfg.get("create_icon", True))
    apply_reg_icon = bool(cfg.get("apply_registry_icon", False))
    persist_mb = int(cfg.get("persistence_mb") or 0)
    dual_uefi_ntfs = bool(cfg.get("dual_uefi_ntfs", False))
    check_bad = bool(cfg.get("check_bad_blocks", False))
    bad_passes = int(cfg.get("bad_block_passes") or 1)
    wtg = bool(cfg.get("windows_to_go", False))
    wim_index = int(cfg.get("wim_index") or 1)
    wue_opts = cfg.get("wue") or {}

    if not is_admin():
        raise PermissionError("Administrator privileges required. Click 'Run as Admin' in the top bar.")

    verify_disk_is_safe(disk_index, allow_usb_hdd=allow_usb_hdd)

    if check_bad:
        reporter.log("info", f"Running {bad_passes}-pass bad-block check before writing...")
        bb = scan_bad_blocks(
            disk_index=disk_index,
            passes=bad_passes,
            destructive_write_test=False,
            allow_usb_hdd=allow_usb_hdd,
            on_progress=lambda p, s, d, t: reporter.progress(p * 0.15, s, d, t),
            on_log=lambda m: reporter.log("info", m),
            cancel_event=cancel_event,
        )
        if not bb["healthy"]:
            raise RuntimeError(f"Drive failed bad-block scan ({bb['bad_blocks_count']} bad block(s) detected). Aborting write.")

    # DD raw sector write mode
    if boot_sel == "iso" and write_mode == "DD":
        img_path = Path(cfg["image_path"])
        return write_raw_image_to_disk(
            image_path=img_path,
            disk_index=disk_index,
            allow_usb_hdd=allow_usb_hdd,
            verify_after=bool(cfg.get("verify_after", True)),
            on_progress=reporter.progress,
            on_log=lambda m: reporter.log("info", m),
            cancel_event=cancel_event,
        )

    # ISO / FreeDOS / Non-bootable filesystem mode
    base_pct = 15.0 if check_bad else 0.0
    reporter.progress(base_pct + 3.0, f"Partitioning & formatting Disk {disk_index} ({scheme} / {fs})...")
    fmt = format_and_partition_usb(
        disk_index=disk_index,
        partition_scheme=scheme,
        filesystem=fs,
        label=label,
        cluster_size=cluster_size,
        quick_format=quick_format,
        target_system=target_sys,
        dual_uefi_ntfs=dual_uefi_ntfs,
        persistence_size_mb=persist_mb if boot_sel == "iso" else 0,
        allow_usb_hdd=allow_usb_hdd,
        on_log=lambda m: reporter.log("info", m),
        cancel_event=cancel_event,
    )
    usb_root = Path(fmt["main_root"])
    efi_root = Path(fmt["efi_root"]) if fmt.get("efi_root") else None
    reporter.log("info", f"USB mounted at {usb_root}" + (f" (EFI/Persistence partition: {efi_root})" if efi_root else ""))

    with tempfile.TemporaryDirectory(prefix="bootforge_usb_") as tmp:
        if boot_sel == "iso":
            img_path = Path(cfg["image_path"])
            if img_path.suffix.lower() in (".gz", ".bz2", ".xz", ".zip"):
                img_path = decompress_if_needed(
                    img_path,
                    Path(tmp) / "unpacked",
                    on_progress=lambda p, s: reporter.progress(base_pct + 5.0 + p * 0.15, s),
                    cancel_event=cancel_event,
                )

            mounted_root = mount_iso(img_path)
            extract_dir = None
            try:
                if mounted_root:
                    src_root = Path(mounted_root)
                    reporter.log("info", f"Mounted ISO at {src_root}")
                else:
                    reporter.log("warn", "Mount-DiskImage unavailable; extracting ISO with Windows bsdtar...")
                    extract_dir = Path(tmp) / "iso_extracted"
                    ok = extract_iso_with_bsdtar(
                        img_path,
                        extract_dir,
                        on_log=lambda m: reporter.log("info", m),
                        cancel_event=cancel_event,
                    )
                    if not ok:
                        raise RuntimeError("Could not mount or extract ISO image.")
                    src_root = extract_dir

                if wtg:
                    wim = src_root / "sources" / "install.wim"
                    if not wim.exists():
                        wim = src_root / "sources" / "install.esd"
                    if not wim.exists():
                        raise FileNotFoundError("Could not find sources\\install.wim or install.esd for Windows To Go.")
                    reporter.progress(base_pct + 20.0, "Deploying Windows To Go image (DISM)...")
                    deploy_windows_to_go(
                        wim_path=wim,
                        image_index=wim_index,
                        target_root=usb_root,
                        efi_root=efi_root,
                        firmware="UEFI" if target_sys == "UEFI" else ("BIOS" if target_sys == "BIOS" else "ALL"),
                        on_log=lambda m: reporter.log("info", m),
                        cancel_event=cancel_event,
                    )
                else:
                    # Check >4GB install.wim when formatting as FAT32
                    skip = set()
                    split_src = None
                    if fs == "FAT32":
                        for candidate in ("sources/install.wim", "sources/install.esd"):
                            cp = src_root / candidate
                            if cp.exists() and cp.stat().st_size >= (4 * 1024**3 - 1024):
                                skip.add(candidate.replace("/", "\\"))
                                split_src = cp
                                break

                    copy_tree_with_progress(
                        src_root,
                        usb_root,
                        skip_files=skip,
                        on_progress=reporter.progress,
                        on_log=lambda m: reporter.log("info", m),
                        cancel_event=cancel_event,
                        pct_start=base_pct + 15.0,
                        pct_end=82.0,
                    )
                    if split_src:
                        reporter.progress(83.0, "Splitting >4 GB install.wim for FAT32 UEFI...")
                        split_install_wim_for_fat32(
                            src_wim=split_src,
                            dest_dir=usb_root / "sources",
                            chunk_mb=3800,
                            on_log=lambda m: reporter.log("info", m),
                            cancel_event=cancel_event,
                        )
                    # If Dual UEFI:NTFS partition exists, mirror EFI boot directory to FAT32 partition
                    if dual_uefi_ntfs and efi_root:
                        reporter.log("info", f"Populating FAT32 UEFI boot partition at {efi_root}...")
                        if (src_root / "efi").exists():
                            copy_tree_with_progress(src_root / "efi", efi_root / "efi", cancel_event=cancel_event)
                        if (src_root / "boot").exists():
                            copy_tree_with_progress(src_root / "boot", efi_root / "boot", cancel_event=cancel_event)

                # Apply Rufus-style Windows User Experience customization
                apply_wue_to_usb(usb_root, wue_opts, on_log=lambda m: reporter.log("info", m))

                # Create Linux persistence ext2 file if requested
                if persist_mb >= 64:
                    p_target_dir = efi_root if (efi_root and not dual_uefi_ntfs) else usb_root
                    max_file_mb = 4000 if (not efi_root and fs == "FAT32") else persist_mb
                    actual_mb = min(persist_mb, max_file_mb)
                    p_name = "persistence" if os_id in ("debian", "kali") else "casper-rw"
                    p_label = "persistence" if os_id in ("debian", "kali") else "casper-rw"
                    reporter.log("info", f"Building {actual_mb} MB ext2 persistence image ({p_name})...")
                    create_ext2_image(
                        out_path=p_target_dir / p_name,
                        size_mb=actual_mb,
                        volume_label=p_label,
                        include_persistence_conf=True,
                        on_progress=lambda p, s: reporter.progress(88.0 + p * 0.08, s),
                        cancel_event=cancel_event,
                    )
            finally:
                if mounted_root:
                    dismount_iso(img_path)

        elif boot_sel == "freedos":
            (usb_root / "AUTOEXEC.BAT").write_text("@echo off\r\necho BootForge FreeDOS Media Ready\r\n", encoding="ascii")
            (usb_root / "CONFIG.SYS").write_text("DOS=HIGH,UMB\r\nFILES=40\r\n", encoding="ascii")
            (usb_root / "LOCALE").mkdir(exist_ok=True)
            reporter.log("info", "Created FreeDOS starter files (AUTOEXEC.BAT, CONFIG.SYS).")

        # BIOS bootsector for MBR targets
        if scheme == "MBR" and target_sys in ("BIOS", "BIOS_UEFI"):
            reporter.progress(95.0, "Installing BIOS MBR bootsector (bootsect /nt60)...")
            apply_bios_bootsector(fmt["main_letter"], on_log=lambda m: reporter.log("info", m))

        # Apply official OS icon + autorun.inf + volume label
        if create_icon:
            reporter.progress(97.0, f"Applying official '{os_id}' icon & autorun.inf...")
            ico_path, inf_path = apply_icon_to_directory(
                usb_root,
                os_id=os_id,
                label=label,
                custom_icon_path=custom_icon,
                hide_files=True,
            )
            reporter.log("info", f"Wrote OS icon ({ico_path.name}) and {inf_path.name} to {usb_root}")
            if apply_reg_icon:
                ok, msg = apply_drive_registry_icon(fmt["main_letter"], ico_path, label=label)
                reporter.log("info" if ok else "warn", msg)

        set_volume_label_win32(fmt["main_letter"], label, filesystem=fs)

    reporter.progress(100.0, f"Bootable USB ready at {usb_root}!")
    return {"mounted": fmt, "os_id": os_id, "label": label}


def execute_burn_optical_disc(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    drive = cfg["optical_drive"]
    src_kind = cfg.get("source_kind", "iso")
    speed = int(cfg.get("speed_kbps") or 0)
    verify = bool(cfg.get("verify_after", True))
    eject = bool(cfg.get("eject_after", True))
    finalize = bool(cfg.get("finalize", True))

    if src_kind == "iso":
        return imapi_bridge.burn_iso_to_disc(
            drive_id_or_letter=drive,
            iso_path=Path(cfg["image_path"]),
            speed_kbps=speed,
            verify=verify,
            eject=eject,
            finalize=finalize,
            on_progress=reporter.progress,
            on_log=reporter.log,
            cancel_event=cancel_event,
        )

    src = Path(cfg["source_folder"])
    os_id = cfg.get("os_id") or "bootforge"
    label = cfg.get("volume_label") or "BOOTFORGE"
    fs_mode = cfg.get("fs_mode") or "hybrid"
    create_icon = bool(cfg.get("create_icon", True))
    custom_icon = Path(cfg["custom_icon_path"]) if cfg.get("custom_icon_path") else None
    orig_bios, orig_uefi, _ = _find_best_boot_files(src, cfg.get("boot_bios") or "", cfg.get("boot_uefi") or "")
    rel_bios = str(orig_bios.relative_to(src)) if (orig_bios and str(orig_bios).startswith(str(src))) else ""
    rel_uefi = str(orig_uefi.relative_to(src)) if (orig_uefi and str(orig_uefi).startswith(str(src))) else ""

    with tempfile.TemporaryDirectory(prefix="bootforge_burn_") as tmp:
        stage = _stage_folder_with_icon(
            src,
            Path(tmp),
            os_id=os_id,
            label=label,
            custom_icon_path=custom_icon,
            create_icon=create_icon,
            on_progress=reporter.progress,
            on_log=lambda m: reporter.log("info", m),
            cancel_event=cancel_event,
            pct_start=0.0,
            pct_end=25.0,
        )
        return imapi_bridge.burn_folder_to_disc(
            drive_id_or_letter=drive,
            source_dir=stage,
            label=label,
            fs_mode=fs_mode,
            boot_bios=(stage / rel_bios) if rel_bios else orig_bios,
            boot_uefi=(stage / rel_uefi) if rel_uefi else orig_uefi,
            speed_kbps=speed,
            verify=verify,
            eject=eject,
            finalize=finalize,
            on_progress=lambda p, s, d, t: reporter.progress(25.0 + 0.75 * p, s, d, t),
            on_log=reporter.log,
            cancel_event=cancel_event,
        )


def execute_usb_to_iso(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    mode = (cfg.get("mode") or "iso").upper()
    out_path = Path(cfg["out_path"])
    if mode == "DD":
        if not is_admin():
            raise PermissionError("Administrator privileges required to clone raw USB sectors.")
        disk_index = int(cfg["disk_index"])
        info = verify_disk_is_safe(disk_index, allow_usb_hdd=bool(cfg.get("allow_usb_hdd", False)))
        return read_raw_device_to_file(
            device_path=f"\\\\.\\PhysicalDrive{disk_index}",
            out_file=out_path,
            total_bytes=int(info.get("size") or 0),
            compress_gzip=bool(cfg.get("compress_gzip", False)),
            on_progress=reporter.progress,
            on_log=lambda m: reporter.log("info", m),
            cancel_event=cancel_event,
        )
    # Filesystem-to-Bootable-ISO mastering mode
    sub_cfg = dict(cfg)
    sub_cfg["source_folder"] = cfg["source_root"]
    sub_cfg["out_iso"] = str(out_path)
    return execute_folder_to_iso(sub_cfg, reporter, cancel_event)


def execute_disc_to_iso(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    optical_drive = str(cfg["optical_drive"]).rstrip("\\")
    out_path = Path(cfg["out_path"])
    if cfg.get("remaster_with_icon", False):
        sub_cfg = dict(cfg)
        sub_cfg["source_folder"] = optical_drive + "\\"
        sub_cfg["out_iso"] = str(out_path)
        return execute_folder_to_iso(sub_cfg, reporter, cancel_event)
    # Direct sector-by-sector optical rip (preserves exact El Torito boot catalog!)
    if not is_admin():
        reporter.log("warn", "Raw optical read may require Administrator privileges on some Windows policies.")
    return read_raw_device_to_file(
        device_path=f"\\\\.\\{optical_drive[:2]}",
        out_file=out_path,
        total_bytes=int(cfg.get("disc_size_bytes") or 0),
        compress_gzip=False,
        on_progress=reporter.progress,
        on_log=lambda m: reporter.log("info", m),
        cancel_event=cancel_event,
    )


def execute_usb_to_disc(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    sub_cfg = dict(cfg)
    sub_cfg["source_kind"] = "folder"
    sub_cfg["source_folder"] = cfg["source_root"]
    return execute_burn_optical_disc(sub_cfg, reporter, cancel_event)


def execute_disc_to_usb(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    """Direct CD/DVD -> Bootable USB by staging ISO from disc then writing to USB."""
    with tempfile.TemporaryDirectory(prefix="bootforge_d2u_") as tmp:
        temp_iso = Path(tmp) / "disc_capture.iso"
        reporter.log("info", "Step 1/2: Capturing bootable ISO image from optical disc...")
        execute_disc_to_iso(
            {"optical_drive": cfg["optical_drive"], "out_path": str(temp_iso), "remaster_with_icon": False},
            reporter,
            cancel_event,
        )
        reporter.log("info", "Step 2/2: Writing captured ISO to bootable USB pendrive...")
        sub_cfg = dict(cfg)
        sub_cfg["boot_selection"] = "iso"
        sub_cfg["image_path"] = str(temp_iso)
        return execute_create_bootable_usb(sub_cfg, reporter, cancel_event)


def execute_apply_icon_only(cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    target = Path(cfg["target_root"])
    os_id = cfg.get("os_id") or "bootforge"
    label = cfg.get("volume_label") or ""
    custom_icon = Path(cfg["custom_icon_path"]) if cfg.get("custom_icon_path") else None
    apply_reg = bool(cfg.get("apply_registry_icon", False))

    reporter.progress(25.0, f"Generating & writing '{os_id}' icon files...")
    ico_path, inf_path = apply_icon_to_directory(
        target,
        os_id=os_id,
        label=label,
        custom_icon_path=custom_icon,
        hide_files=bool(cfg.get("hide_files", True)),
    )
    reporter.log("info", f"Wrote {ico_path} and {inf_path}")

    # Update volume label if target looks like a drive root
    s = str(target).strip()
    if len(s) >= 2 and s[1] == ":" and label:
        ok, msg = set_volume_label_win32(s[:2], label)
        reporter.log("info" if ok else "warn", msg)
        if apply_reg:
            rok, rmsg = apply_drive_registry_icon(s[:2], ico_path, label=label)
            reporter.log("info" if rok else "warn", rmsg)

    reporter.progress(100.0, "Official OS icon applied successfully!")
    return {"ico_path": str(ico_path), "autorun_path": str(inf_path)}


def execute_job(job_type: str, cfg: Dict, reporter: JobReporter, cancel_event: threading.Event) -> Dict:
    dispatch = {
        "create_bootable_usb": execute_create_bootable_usb,
        "burn_optical_disc": execute_burn_optical_disc,
        "erase_optical_disc": lambda c, r, e: imapi_bridge.erase_disc(
            c["optical_drive"], full=bool(c.get("full_erase", False)), eject=bool(c.get("eject_after", False)),
            on_progress=r.progress, on_log=r.log, cancel_event=e,
        ),
        "folder_to_iso": execute_folder_to_iso,
        "usb_to_iso": execute_usb_to_iso,
        "disc_to_iso": execute_disc_to_iso,
        "usb_to_disc": execute_usb_to_disc,
        "disc_to_usb": execute_disc_to_usb,
        "apply_icon_only": execute_apply_icon_only,
        "scan_bad_blocks": lambda c, r, e: scan_bad_blocks(
            disk_index=int(c["disk_index"]), passes=int(c.get("passes") or 1),
            destructive_write_test=bool(c.get("destructive", False)),
            allow_usb_hdd=bool(c.get("allow_usb_hdd", False)),
            on_progress=r.progress, on_log=lambda m: r.log("info", m), cancel_event=e,
        ),
        "secure_wipe_usb": lambda c, r, e: secure_wipe_disk(
            disk_index=int(c["disk_index"]), full_zero=bool(c.get("full_zero", False)),
            rebuild_fs=c.get("rebuild_fs", "EXFAT"), rebuild_label=c.get("rebuild_label", "USB_DRIVE"),
            allow_usb_hdd=bool(c.get("allow_usb_hdd", False)),
            on_progress=r.progress, on_log=lambda m: r.log("info", m), cancel_event=e,
        ),
    }
    fn = dispatch.get(job_type)
    if not fn:
        raise ValueError(f"Unknown job type: {job_type}")
    return fn(cfg, reporter, cancel_event)
