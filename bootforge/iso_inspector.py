"""Pure-Python ISO 9660 / Joliet / El Torito / Hybrid MBR / GPT / DMG / OS Inspector.

Inspects ISO, IMG, DD, RAW, DMG, VHD, or extracted folders to detect:
- Bootability (El Torito BIOS x86, EFI x86_64/ARM64, hybrid MBR 0x55AA, GPT 'EFI PART')
- OS family & exact distro/edition (Windows 11/10/8/7/Server/PE, Ubuntu, Fedora, Debian,
  Linux Mint, Arch, Kali, Manjaro, openSUSE, Pop!_OS, Rocky/CentOS, macOS, ChromeOS Flex,
  FreeBSD/pfSense, Proxmox, FreeDOS, Android-x86, SteamOS, Rescue tools)
- Large install.wim / install.esd detection (> 4 GB FAT32 split warning)
- Embedded autorun.inf icon detection
- Recommended Rufus-style defaults (partition scheme, target system, filesystem, label, icon)
"""

import os
import re
import struct
from pathlib import Path
from typing import Dict, List, Optional, Tuple

SECTOR_SIZE = 2048


def _parse_iso_entries(f, max_depth: int = 4, max_entries: int = 600) -> Dict:
    """Parse ISO 9660 Primary Volume Descriptor, El Torito Boot Record, and directory tree."""
    info = {
        "is_iso9660": False,
        "volume_id": "",
        "system_id": "",
        "publisher_id": "",
        "application_id": "",
        "has_el_torito": False,
        "el_torito_catalog_lba": None,
        "boot_bios": False,
        "boot_uefi": False,
        "boot_entries": [],
        "files": [],
        "file_sizes": {},
        "root_lba": None,
        "root_size": 0,
    }

    f.seek(0, os.SEEK_END)
    file_size = f.tell()
    if file_size < 17 * SECTOR_SIZE:
        return info

    # Scan Volume Descriptors starting at sector 16
    for sec in range(16, min(64, file_size // SECTOR_SIZE)):
        f.seek(sec * SECTOR_SIZE)
        vd = f.read(SECTOR_SIZE)
        if len(vd) < SECTOR_SIZE:
            break
        vtype = vd[0]
        ident = vd[1:6]
        if ident != b"CD001":
            break
        if vtype == 255:  # Terminator
            break
        if vtype == 1:  # Primary Volume Descriptor
            info["is_iso9660"] = True
            info["system_id"] = vd[8:40].decode("ascii", errors="ignore").strip()
            info["volume_id"] = vd[40:72].decode("ascii", errors="ignore").strip()
            info["publisher_id"] = vd[318:446].decode("ascii", errors="ignore").strip()
            info["application_id"] = vd[574:702].decode("ascii", errors="ignore").strip()
            root_rec = vd[156:190]
            info["root_lba"] = struct.unpack_from("<I", root_rec, 2)[0]
            info["root_size"] = struct.unpack_from("<I", root_rec, 10)[0]
        elif vtype == 0:  # Boot Record (El Torito)
            boot_sys = vd[7:39].rstrip(b"\x00 ").decode("ascii", errors="ignore")
            if "EL TORITO" in boot_sys.upper():
                info["has_el_torito"] = True
                cat_lba = struct.unpack_from("<I", vd, 71)[0]
                info["el_torito_catalog_lba"] = cat_lba
                _parse_el_torito_catalog(f, cat_lba, file_size, info)

    # Walk ISO 9660 root directory tree (bounded)
    if info["is_iso9660"] and info["root_lba"] and info["root_size"]:
        _walk_iso_dir(f, info["root_lba"], info["root_size"], "", 0, max_depth, max_entries, file_size, info)

    return info


def _parse_el_torito_catalog(f, cat_lba: int, file_size: int, info: Dict):
    offset = cat_lba * SECTOR_SIZE
    if offset + 64 > file_size:
        return
    f.seek(offset)
    cat = f.read(SECTOR_SIZE)
    if len(cat) < 64:
        return
    # Validation Entry (bytes 0..31)
    header_id = cat[0]
    platform_id = cat[1]
    key55 = cat[30]
    keyaa = cat[31]
    if header_id != 0x01 or key55 != 0x55 or keyaa != 0xAA:
        return

    def record_entry(entry_bytes: bytes, cur_platform: int):
        boot_ind = entry_bytes[0]
        if boot_ind != 0x88:
            return
        media_type = entry_bytes[1]
        load_rba = struct.unpack_from("<I", entry_bytes, 8)[0]
        sec_cnt = struct.unpack_from("<H", entry_bytes, 6)[0]
        plat_name = "EFI" if cur_platform == 0xEF else ("PPC" if cur_platform == 1 else ("Mac" if cur_platform == 2 else "BIOS-x86"))
        if cur_platform == 0xEF:
            info["boot_uefi"] = True
        else:
            info["boot_bios"] = True
        info["boot_entries"].append({
            "platform": plat_name,
            "media_type": media_type,
            "load_rba": load_rba,
            "sectors": sec_cnt,
        })

    # Initial / Default Entry at offset 32
    record_entry(cat[32:64], platform_id)

    # Subsequent Section Headers / Section Entries
    cur_plat = platform_id
    for pos in range(64, len(cat) - 31, 32):
        ent = cat[pos: pos + 32]
        hdr = ent[0]
        if hdr in (0x90, 0x91):
            cur_plat = ent[1]
        elif hdr == 0x88:
            record_entry(ent, cur_plat)
        elif hdr == 0x00 and ent == b"\x00" * 32:
            break


def _walk_iso_dir(f, lba: int, size: int, prefix: str, depth: int, max_depth: int, max_entries: int, file_size: int, info: Dict):
    if depth > max_depth or len(info["files"]) >= max_entries:
        return
    offset = lba * SECTOR_SIZE
    if offset >= file_size:
        return
    read_len = min(size, 256 * 1024, file_size - offset)
    f.seek(offset)
    data = f.read(read_len)
    pos = 0
    while pos < len(data) and len(info["files"]) < max_entries:
        rec_len = data[pos]
        if rec_len == 0:
            next_sec = ((pos // SECTOR_SIZE) + 1) * SECTOR_SIZE
            if next_sec <= pos:
                break
            pos = next_sec
            continue
        if pos + rec_len > len(data) or rec_len < 34:
            break
        rec = data[pos: pos + rec_len]
        ext_lba = struct.unpack_from("<I", rec, 2)[0]
        ext_size = struct.unpack_from("<I", rec, 10)[0]
        flags = rec[25]
        name_len = rec[32]
        raw_name = rec[33: 33 + name_len]
        pos += rec_len
        if raw_name in (b"\x00", b"\x01"):
            continue
        name = raw_name.decode("ascii", errors="ignore").split(";")[0].rstrip(".")
        rel = f"{prefix}/{name}".lstrip("/")
        is_dir = bool(flags & 0x02)
        if is_dir:
            _walk_iso_dir(f, ext_lba, ext_size, rel, depth + 1, max_depth, max_entries, file_size, info)
        else:
            info["files"].append(rel.lower())
            info["file_sizes"][rel.lower()] = ext_size


def _check_mbr_gpt_dmg(f, file_size: int) -> Dict:
    res = {"has_mbr": False, "has_gpt": False, "is_dmg": False, "is_hybrid": False}
    if file_size >= 512:
        f.seek(0)
        mbr = f.read(512)
        if mbr[510:512] == b"\x55\xAA":
            # Confirm there is non-zero boot code or partition entry
            if any(b != 0 for b in mbr[446:510]) or any(b != 0 for b in mbr[:440]):
                res["has_mbr"] = True
    if file_size >= 1024:
        f.seek(512)
        gpt = f.read(8)
        if gpt == b"EFI PART":
            res["has_gpt"] = True
    # Check Apple UDIF DMG trailer 'koly' at EOF-512
    if file_size >= 512:
        f.seek(file_size - 512)
        tail = f.read(512)
        if tail[:4] == b"koly":
            res["is_dmg"] = True
    return res


def detect_os_profile(volume_id: str, filename: str, files_lower: List[str], is_dmg: bool = False) -> Tuple[str, str, str]:
    """Return (os_id, display_name, recommended_label) from filename, volume ID, and file tree."""
    hay = f"{volume_id} {filename}".lower()
    fset = set(files_lower)
    fjoined = "\n".join(files_lower)

    # macOS detection
    if is_dmg or "macos" in hay or "osx" in hay or "sequoia" in hay or "sonoma" in hay or "ventura" in hay or "monterey" in hay or "basesystem.dmg" in fjoined or "systemversion.plist" in fjoined:
        if "recov" in hay or "basesystem" in fjoined:
            return "macos_sequoia", "macOS Recovery", "MAC_RECOV"
        return "macos", "macOS Installer", "MACOS_INST"

    # Windows detection
    is_windows = (
        "sources/install.wim" in fset
        or "sources/install.esd" in fset
        or "sources/install.swm" in fset
        or "sources/boot.wim" in fset
        or ("bootmgr" in fset and "efi/microsoft/boot/efisys.bin" in fset)
        or any(k in hay for k in ("win11", "win10", "windows", "w2k", "winpe", "cccmoa", "ccc_x64", "cccoma"))
    )
    if is_windows:
        if "win11" in hay or "windows11" in hay or "windows 11" in hay or "22000" in hay or "22621" in hay or "22631" in hay or "26100" in hay:
            return "windows11", "Windows 11", "WIN11_BOOT"
        if "server" in hay or "srv" in hay or "w2k" in hay:
            return "windows_server", "Windows Server", "WIN_SERVER"
        if "winpe" in hay or ("sources/boot.wim" in fset and "sources/install.wim" not in fset and "sources/install.esd" not in fset):
            return "windows_pe", "Windows PE / Recovery", "WINPE_REC"
        if "win7" in hay or "windows 7" in hay or "grmc" in hay:
            return "windows7", "Windows 7", "WIN7_BOOT"
        if "win8" in hay or "windows 8" in hay or "ir3_" in hay or "ir5_" in hay:
            return "windows8", "Windows 8 / 8.1", "WIN81_BOOT"
        return "windows10", "Windows 10 / 11", "WIN10_BOOT"

    # Linux distributions
    if "ubuntu" in hay or "casper/vmlinuz" in fjoined or "ubuntu" in fjoined:
        if "pop" in hay or "pop_os" in hay:
            return "popos", "Pop!_OS", "POP_OS"
        if "mint" in hay or "linuxmint" in hay:
            return "linuxmint", "Linux Mint", "LINUX_MINT"
        return "ubuntu", "Ubuntu Linux", "UBUNTU"
    if "linuxmint" in hay or "linux mint" in hay or "lmde" in hay:
        return "linuxmint", "Linux Mint", "LINUX_MINT"
    if "pop-os" in hay or "popos" in hay or "pop_os" in hay:
        return "popos", "Pop!_OS", "POP_OS"
    if "kali" in hay:
        return "kali", "Kali Linux", "KALI_LINUX"
    if "fedora" in hay or "fedora" in fjoined:
        return "fedora", "Fedora Linux", "FEDORA"
    if "arch" in hay or "archiso" in fjoined:
        return "arch", "Arch Linux", "ARCH_LINUX"
    if "manjaro" in hay:
        return "manjaro", "Manjaro Linux", "MANJARO"
    if "opensuse" in hay or "tumbleweed" in hay or "suse" in hay:
        return "opensuse", "openSUSE", "OPENSUSE"
    if "rocky" in hay or "centos" in hay or "almalinux" in hay or "rhel" in hay:
        return "rocky", "Rocky / Enterprise Linux", "ROCKY_LINUX"
    if "debian" in hay or "live/filesystem.squashfs" in fset or ".disk/info" in fset:
        return "debian", "Debian GNU/Linux", "DEBIAN"

    # Other OS & utilities
    if "proxmox" in hay or "pve" in hay:
        return "proxmox", "Proxmox VE", "PROXMOX_VE"
    if "chromeos" in hay or "reven" in hay:
        return "chromeos", "ChromeOS Flex", "CHROMEOS"
    if "freebsd" in hay or "pfsense" in hay or "opnsense" in hay or "truenas" in hay:
        return "freebsd", "FreeBSD / pfSense", "FREEBSD"
    if "freedos" in hay or "fd13" in hay or "fd14" in hay or "kernel.sys" in fset:
        return "freedos", "FreeDOS", "FREEDOS"
    if "gparted" in hay or "clonezilla" in hay or "rescue" in hay or "hiren" in hay or "memtest" in hay or "ventoy" in hay:
        return "rescue", "Rescue / Utility Disk", "RESCUE_DISK"
    if "android" in hay or "bliss" in hay or "lineage" in hay:
        return "android", "Android-x86", "ANDROID_X86"
    if "steamos" in hay or "steamdeck" in hay or "holoiso" in hay:
        return "steamos", "SteamOS", "STEAMOS"
    if "isolinux" in fjoined or "vmlinuz" in fjoined or "squashfs" in fjoined or "grub" in fjoined:
        return "linux", "Linux Live OS", "LINUX_LIVE"

    return "bootforge", "Custom Bootable Media", re.sub(r"[^A-Z0-9_-]", "_", (volume_id or Path(filename).stem).upper())[:16].strip("_") or "BOOTFORGE"


def inspect_image_file(image_path: Path) -> Dict:
    """Inspect a disk/ISO/IMG/DMG/compressed image file and return full boot metadata & smart defaults."""
    path = Path(image_path)
    if not path.exists() or not path.is_file():
        raise FileNotFoundError(f"Image file not found: {path}")

    size = path.stat().st_size
    ext = path.suffix.lower()
    is_compressed = ext in (".gz", ".bz2", ".xz", ".zip")

    result = {
        "path": str(path),
        "name": path.name,
        "size": size,
        "extension": ext,
        "is_compressed": is_compressed,
        "is_iso9660": False,
        "is_dmg": False,
        "has_mbr": False,
        "has_gpt": False,
        "is_hybrid": False,
        "has_el_torito": False,
        "boot_bios": False,
        "boot_uefi": False,
        "boot_entries": [],
        "volume_id": "",
        "os_id": "bootforge",
        "os_name": "Unknown Image",
        "recommended_label": "BOOTFORGE",
        "recommended_partition_scheme": "GPT",
        "recommended_target_system": "UEFI",
        "recommended_fs": "NTFS",
        "recommended_write_mode": "ISO",
        "supports_persistence": False,
        "supports_wue": False,
        "has_large_wim": False,
        "install_wim_size": 0,
        "has_autorun_icon": False,
        "sample_files": [],
        "file_count": 0,
        "is_bootable": False,
        "warnings": [],
    }

    if not is_compressed:
        with open(path, "rb") as f:
            iso = _parse_iso_entries(f)
            raw = _check_mbr_gpt_dmg(f, size)
        result["is_iso9660"] = iso["is_iso9660"]
        result["volume_id"] = iso["volume_id"]
        result["has_el_torito"] = iso["has_el_torito"]
        result["boot_bios"] = iso["boot_bios"]
        result["boot_uefi"] = iso["boot_uefi"]
        result["boot_entries"] = iso["boot_entries"]
        result["has_mbr"] = raw["has_mbr"]
        result["has_gpt"] = raw["has_gpt"]
        result["is_dmg"] = raw["is_dmg"]
        result["is_hybrid"] = iso["is_iso9660"] and (raw["has_mbr"] or raw["has_gpt"])
        result["file_count"] = len(iso["files"])
        result["sample_files"] = iso["files"][:40]

        # Check EFI boot files inside ISO tree even if El Torito only had x86
        if any(p.startswith("efi/boot/") and p.endswith(".efi") for p in iso["files"]):
            result["boot_uefi"] = True
        if any(p in iso["files"] for p in ("boot/etfsboot.com", "isolinux/isolinux.bin", "boot/isolinux/isolinux.bin")):
            result["boot_bios"] = True

        # Check for large Windows install.wim / install.esd
        for wkey in ("sources/install.wim", "sources/install.esd"):
            wsz = iso["file_sizes"].get(wkey, 0)
            if wsz > 0:
                result["install_wim_size"] = max(result["install_wim_size"], wsz)
                if wsz >= 4 * 1024 * 1024 * 1024 - 1024:
                    result["has_large_wim"] = True

        result["has_autorun_icon"] = "autorun.inf" in iso["files"]
        os_id, os_name, rec_label = detect_os_profile(iso["volume_id"], path.name, iso["files"], is_dmg=raw["is_dmg"])
    else:
        os_id, os_name, rec_label = detect_os_profile("", path.stem, [], is_dmg=False)
        result["warnings"].append("Compressed image detected — BootForge will stream-decompress automatically.")

    result["os_id"] = os_id
    result["os_name"] = os_name
    result["recommended_label"] = rec_label
    result["is_bootable"] = bool(result["has_el_torito"] or result["boot_bios"] or result["boot_uefi"] or result["has_mbr"] or result["has_gpt"] or result["is_dmg"])

    # Rufus-grade smart recommendations
    if os_id.startswith("windows"):
        result["supports_wue"] = True
        result["recommended_partition_scheme"] = "GPT"
        result["recommended_target_system"] = "UEFI"
        result["recommended_fs"] = "NTFS" if result["has_large_wim"] or size > 3.8 * 1024**3 else "NTFS"
        result["recommended_write_mode"] = "ISO"
        if result["has_large_wim"]:
            result["warnings"].append(
                "install.wim/esd exceeds 4 GB (FAT32 limit). BootForge will either use NTFS + Dual-UEFI or automatically split install.wim into .swm files for FAT32."
            )
    elif os_id in ("ubuntu", "debian", "linuxmint", "kali", "popos"):
        result["supports_persistence"] = True
        result["recommended_partition_scheme"] = "MBR" if result["boot_bios"] and not result["boot_uefi"] else "GPT"
        result["recommended_target_system"] = "BIOS_UEFI"
        result["recommended_fs"] = "FAT32"
        result["recommended_write_mode"] = "ISO"
    elif os_id.startswith("macos") or result["is_dmg"] or ext in (".img", ".dd", ".raw", ".dmg"):
        result["recommended_partition_scheme"] = "GPT"
        result["recommended_target_system"] = "UEFI"
        result["recommended_fs"] = "FAT32"
        result["recommended_write_mode"] = "DD"
        if os_id.startswith("macos"):
            result["warnings"].append(
                "macOS disk/DMG images use raw DD Write Mode. Note: proprietary APFS/HFS+ Apple installers may require raw restore or OpenCore EFI for non-Mac hardware."
            )
    elif os_id == "freedos":
        result["recommended_partition_scheme"] = "MBR"
        result["recommended_target_system"] = "BIOS"
        result["recommended_fs"] = "FAT32"
        result["recommended_write_mode"] = "ISO"
    else:
        result["recommended_partition_scheme"] = "GPT"
        result["recommended_target_system"] = "BIOS_UEFI"
        result["recommended_fs"] = "FAT32" if size < 4 * 1024**3 else "NTFS"
        result["recommended_write_mode"] = "ISO" if result["is_iso9660"] else "DD"

    return result


def inspect_folder(folder_path: Path) -> Dict:
    """Inspect a folder (or mounted USB/CD/DVD root) to auto-detect OS, icon, and El Torito boot files."""
    root = Path(folder_path)
    if not root.exists() or not root.is_dir():
        raise FileNotFoundError(f"Folder not found: {root}")

    files_lower = []
    total_size = 0
    boot_bios = None
    boot_uefi = None
    has_autorun = False
    file_count = 0

    for dirpath, dirnames, filenames in os.walk(root):
        rel_dir = Path(dirpath).relative_to(root)
        depth = len(rel_dir.parts)
        if depth > 5:
            dirnames[:] = []
            continue
        for fn in filenames:
            full = Path(dirpath) / fn
            file_count += 1
            try:
                total_size += full.stat().st_size
            except Exception:
                pass
            rel = str(rel_dir / fn).replace("\\", "/").lstrip("./")
            rl = rel.lower()
            if len(files_lower) < 800:
                files_lower.append(rl)
            if rl == "autorun.inf":
                has_autorun = True
            if rl in ("boot/etfsboot.com", "isolinux/isolinux.bin", "boot/isolinux/isolinux.bin", "boot/grub/i386-pc/eltorito.img"):
                boot_bios = str(full)
            if rl in ("efi/microsoft/boot/efisys.bin", "efi/microsoft/boot/efisys_noprompt.bin", "boot/grub/efi.img", "efi/boot/efiboot.img"):
                boot_uefi = str(full)

    os_id, os_name, rec_label = detect_os_profile(root.name, root.name, files_lower)
    return {
        "path": str(root),
        "total_size": total_size,
        "file_count": file_count,
        "os_id": os_id,
        "os_name": os_name,
        "recommended_label": rec_label,
        "boot_bios": boot_bios,
        "boot_uefi": boot_uefi,
        "has_autorun_icon": has_autorun,
        "is_bootable": bool(boot_bios or boot_uefi),
    }
