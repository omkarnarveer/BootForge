"""Comprehensive end-to-end verification tests for BootForge v2 (Native x64 C# engine, ISO icon extraction, Partition Doctor)."""

import gzip
import hashlib
import io
import lzma
import struct
import sys
import tempfile
import threading
import xml.etree.ElementTree as ET
import zipfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from PIL import Image

from bootforge import imapi_bridge
from bootforge.disk_manager import build_diskpart_script, copy_tree_with_progress, list_storage_devices, verify_disk_is_safe
from bootforge.engine import JobReporter, build_execution_plan, execute_folder_to_iso
from bootforge.ext2_builder import EXT2_BLOCK_SIZE, EXT2_INODE_SIZE, EXT2_SUPER_MAGIC, create_ext2_image
from bootforge.hash_utils import compute_hashes, verify_hash
from bootforge.iso_icon_extractor import extract_official_icon_from_iso, parse_icns_to_image
from bootforge.iso_inspector import inspect_folder, inspect_image_file
from bootforge.os_icons import (
    OS_CATALOG,
    apply_icon_to_directory,
    convert_image_to_ico,
    ensure_all_os_icons,
    extract_icon_from_pe,
)
from bootforge.utils import decompress_if_needed, extract_iso_with_bsdtar
from bootforge.win_customization import generate_autounattend_xml


def _make_icns_bytes(png_bytes: bytes) -> bytes:
    elem = b"ic08" + struct.pack(">I", len(png_bytes) + 8) + png_bytes
    return b"icns" + struct.pack(">I", len(elem) + 8) + elem


def _make_synthetic_gpt_image(path: Path, corrupt_primary: bool = False):
    sec = 512
    total_lbas = 20480  # 10 MB
    buf = bytearray(total_lbas * sec)

    # Protective MBR (LBA 0)
    struct.pack_into("<I", buf, 440, 0x12345678)
    buf[446 + 4] = 0xEE
    struct.pack_into("<I", buf, 446 + 8, 1)
    struct.pack_into("<I", buf, 446 + 12, total_lbas - 1)
    buf[510] = 0x55
    buf[511] = 0xAA

    # GPT Partition Entries (128 x 128 B = 16 KB = 32 LBAs)
    entries = bytearray(128 * 128)
    # Microsoft Basic Data GUID (little-endian mixed): EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
    type_guid = bytes.fromhex("a2a0d0ebe5b9334487c068b6b72699c7")
    uniq_guid = bytes.fromhex("0102030405060708090a0b0c0d0e0f10")
    entries[0:16] = type_guid
    entries[16:32] = uniq_guid
    struct.pack_into("<QQ", entries, 32, 2048, 18431)
    name_utf16 = "BOOT_DATA".encode("utf-16-le")
    entries[56: 56 + len(name_utf16)] = name_utf16
    ent_crc = zlib.crc32(entries) & 0xFFFFFFFF

    def build_hdr(my_lba: int, alt_lba: int, ent_lba: int) -> bytes:
        h = bytearray(512)
        h[0:8] = b"EFI PART"
        struct.pack_into("<I", h, 8, 0x00010000)  # Revision 1.0
        struct.pack_into("<I", h, 12, 92)          # HeaderSize
        struct.pack_into("<I", h, 16, 0)           # CRC32 placeholder
        struct.pack_into("<QQ", h, 24, my_lba, alt_lba)
        struct.pack_into("<QQ", h, 40, 34, total_lbas - 34)
        h[56:72] = b"\xAA" * 16                    # DiskGUID
        struct.pack_into("<Q", h, 72, ent_lba)
        struct.pack_into("<II", h, 80, 128, 128)
        struct.pack_into("<I", h, 88, ent_crc)
        hcrc = zlib.crc32(h[:92]) & 0xFFFFFFFF
        struct.pack_into("<I", h, 16, hcrc)
        return bytes(h)

    p_hdr = build_hdr(1, total_lbas - 1, 2)
    b_hdr = build_hdr(total_lbas - 1, 1, total_lbas - 33)
    buf[sec: 2 * sec] = b"CORRUPT!" + p_hdr[8:] if corrupt_primary else p_hdr
    buf[2 * sec: 34 * sec] = entries
    buf[(total_lbas - 33) * sec: (total_lbas - 1) * sec] = entries
    buf[(total_lbas - 1) * sec: total_lbas * sec] = b_hdr

    # Place NTFS signature at 1 MB (LBA 2048) & FAT32 signature at 4 MB
    ntfs_off = 2048 * sec
    buf[ntfs_off + 3: ntfs_off + 11] = b"NTFS    "
    struct.pack_into("<H", buf, ntfs_off + 11, 512)
    struct.pack_into("<Q", buf, ntfs_off + 40, 4096)
    buf[ntfs_off + 510] = 0x55
    buf[ntfs_off + 511] = 0xAA

    fat_off = 4 * 1024 * 1024
    struct.pack_into("<H", buf, fat_off + 11, 512)
    struct.pack_into("<I", buf, fat_off + 32, 8192)
    buf[fat_off + 71: fat_off + 82] = b"USB_RESCUE "
    buf[fat_off + 82: fat_off + 90] = b"FAT32   "
    buf[fat_off + 510] = 0x55
    buf[fat_off + 511] = 0xAA

    path.write_bytes(buf)


def test_native_engine_and_fast_copy():
    ping = imapi_bridge.ping_helper()
    assert ping.get("imapi") is True
    assert ping.get("is64bit") is True
    assert ping.get("engine") == "native-csharp-x64"

    with tempfile.TemporaryDirectory() as tmp:
        tp = Path(tmp)
        src = tp / "src"
        dst = tp / "dst"
        src.mkdir()
        (src / "sub").mkdir()
        # Mix small files and a 10 MB file
        for i in range(15):
            (src / "sub" / f"small_{i}.bin").write_bytes(bytes([i]) * 4096)
        big_data = b"BOOTFORGE_SPEED_" * (1024 * 640)  # 10 MB
        (src / "big.bin").write_bytes(big_data)

        cnt, nbytes = copy_tree_with_progress(src, dst)
        assert cnt == 16
        assert (dst / "big.bin").read_bytes() == big_data

        # Parallel native hash vs hashlib
        hres = compute_hashes(src / "big.bin")
        assert hres.get("engine") == "native-csharp-x64"
        assert hres["hashes"]["sha256"] == hashlib.sha256(big_data).hexdigest()
        assert hres["hashes"]["md5"] == hashlib.md5(big_data).hexdigest()
        assert hres["hashes"]["sha1"] == hashlib.sha1(big_data).hexdigest()
        assert hres["hashes"]["sha512"] == hashlib.sha512(big_data).hexdigest()
    print("[PASS] test_native_engine_and_fast_copy")


def test_partition_doctor_raw_gpt_and_scan():
    with tempfile.TemporaryDirectory() as tmp:
        tp = Path(tmp)
        # 1. Healthy GPT image
        good_img = tp / "good_gpt.img"
        _make_synthetic_gpt_image(good_img, corrupt_primary=False)
        info = imapi_bridge.partition_info(file_path=good_img)
        assert info["scheme"] == "GPT", f"Expected GPT, got {info['scheme']}"
        assert info["mbr"]["signature_ok"] is True
        assert info["gpt_primary"]["header_crc_ok"] is True
        assert info["gpt_primary"]["entries_crc_ok"] is True
        assert info["gpt_backup"]["header_crc_ok"] is True
        assert len(info["partitions"]) == 1
        assert info["partitions"][0]["name"] == "BOOT_DATA"
        assert info["partitions"][0]["aligned_4k"] is True
        assert info["issues"][0]["severity"] == "ok"

        # 2. Corrupt Primary GPT with Intact Backup GPT -> detects PRIMARY_GPT_CORRUPT + repair action!
        bad_img = tp / "bad_primary.img"
        _make_synthetic_gpt_image(bad_img, corrupt_primary=True)
        binfo = imapi_bridge.partition_info(file_path=bad_img)
        assert binfo["gpt_primary"]["present"] is False
        assert binfo["gpt_backup"]["header_crc_ok"] is True
        assert "primary-from-backup" in binfo["repair_actions"]
        assert any(i["code"] == "PRIMARY_GPT_CORRUPT" for i in binfo["issues"])

        # 3. Lost Partition Signature Scan detects BOTH NTFS (1 MB) and FAT32 (4 MB)!
        scan = imapi_bridge.partition_scan(file_path=good_img, step_mb=1)
        fs_found = {f["filesystem"] for f in scan["found"]}
        assert "NTFS" in fs_found and "FAT32" in fs_found, f"Missing expected signatures: {scan['found']}"
    print("[PASS] test_partition_doctor_raw_gpt_and_scan")


def test_iso_embedded_icon_extraction():
    with tempfile.TemporaryDirectory() as tmp:
        tp = Path(tmp)
        # 1. Test Apple .icns parser
        png_buf = io.BytesIO()
        Image.new("RGBA", (128, 128), (56, 189, 248, 255)).save(png_buf, format="PNG")
        icns_file = tp / ".VolumeIcon.icns"
        icns_file.write_bytes(_make_icns_bytes(png_buf.getvalue()))
        parsed_im = parse_icns_to_image(icns_file)
        assert parsed_im is not None and parsed_im.size == (128, 128)

        # 2. Build ISO with embedded official autorun.inf -> custom.ico
        src_ar = tp / "iso_ar"
        (src_ar / "sources").mkdir(parents=True)
        (src_ar / "autorun.inf").write_text("[autorun]\r\nicon=sources\\official.ico\r\nlabel=OFFICIAL_OS\r\n", encoding="utf-8")
        convert_image_to_ico(Image.open(io.BytesIO(png_buf.getvalue())).filename if False else (tp / "tmp_src.png") if (tp / "tmp_src.png").write_bytes(png_buf.getvalue()) else (tp / "tmp_src.png"), src_ar / "sources" / "official.ico")
        iso_ar = tp / "with_ar.iso"
        imapi_bridge.create_bootable_iso(src_ar, iso_ar, label="OFFICIAL_AR")
        ext1 = extract_official_icon_from_iso(iso_ar)
        assert ext1.get("found") is True, f"Failed autorun.inf ISO icon extraction: {ext1}"
        assert "official.ico" in ext1["source_label"].lower()

        # 3. Build ISO with macOS .VolumeIcon.icns
        src_mac = tp / "iso_mac"
        src_mac.mkdir()
        (src_mac / ".VolumeIcon.icns").write_bytes(_make_icns_bytes(png_buf.getvalue()))
        iso_mac = tp / "with_icns.iso"
        imapi_bridge.create_bootable_iso(src_mac, iso_mac, label="MAC_TEST")
        ext2 = extract_official_icon_from_iso(iso_mac)
        assert ext2.get("found") is True, f"Failed macOS .VolumeIcon.icns extraction: {ext2}"
        assert "icns" in ext2["source_label"].lower()

        # 4. Build ISO with setup.exe (copy of notepad.exe) -> extracts embedded PE icon!
        notepad = Path(r"C:\Windows\System32\notepad.exe")
        if notepad.exists():
            src_pe = tp / "iso_pe"
            src_pe.mkdir()
            (src_pe / "setup.exe").write_bytes(notepad.read_bytes())
            iso_pe = tp / "with_setup.iso"
            imapi_bridge.create_bootable_iso(src_pe, iso_pe, label="WIN_SETUP")
            ext3 = extract_official_icon_from_iso(iso_pe)
            assert ext3.get("found") is True, f"Failed setup.exe PE icon extraction: {ext3}"
            assert "setup.exe" in ext3["source_label"].lower()
    print("[PASS] test_iso_embedded_icon_extraction")


def test_core_suite():
    idir = ensure_all_os_icons(force=False)
    for item in OS_CATALOG:
        assert (idir / f"{item['id']}.ico").exists()
    with tempfile.TemporaryDirectory() as tmp:
        tp = Path(tmp)
        win_src = tp / "win11_src"
        (win_src / "sources").mkdir(parents=True)
        (win_src / "boot").mkdir(parents=True)
        (win_src / "efi" / "boot").mkdir(parents=True)
        (win_src / "bootmgr").write_bytes(b"WIN_BOOTMGR_MOCK" * 64)
        (win_src / "sources" / "boot.wim").write_bytes(b"MOCK_BOOT_WIM" * 128)
        (win_src / "boot" / "etfsboot.com").write_bytes(b"\xEB\x3C\x90BOOT" + b"\x00" * (4096 - 7))
        (win_src / "efi" / "boot" / "bootx64.efi").write_bytes(b"MZ_MOCK_EFI" * 64)
        out_iso = tp / "win11_test.iso"
        res = execute_folder_to_iso(
            {"source_folder": str(win_src), "out_iso": str(out_iso), "os_id": "windows11", "volume_label": "WIN11_TEST", "create_icon": True},
            JobReporter(), threading.Event(),
        )
        assert not (win_src / "autorun.inf").exists()
        assert res["inspection"]["has_el_torito"] is True
        assert res["inspection"]["os_id"] == "windows11"
        assert extract_iso_with_bsdtar(out_iso, tp / "ext")

        # ext2 persistence builder
        pimg = tp / "persistence"
        create_ext2_image(pimg, size_mb=32, volume_label="persistence", include_persistence_conf=True)
        with open(pimg, "rb") as f:
            f.seek(1080)
            assert struct.unpack("<H", f.read(2))[0] == EXT2_SUPER_MAGIC

        # WUE XML
        xml = generate_autounattend_xml({"bypass_tpm_ram_sb": True, "bypass_online_account": True, "create_local_account": True, "local_username": "Omkar", "disable_telemetry": True, "disable_bitlocker": True, "regional_from_host": True, "skip_eula": True})
        assert ET.fromstring(xml).tag.endswith("unattend")

        # System disk safety block
        blocked = False
        try:
            verify_disk_is_safe(0, allow_usb_hdd=True)
        except PermissionError:
            blocked = True
        assert blocked
    print("[PASS] test_core_suite")


if __name__ == "__main__":
    test_native_engine_and_fast_copy()
    test_partition_doctor_raw_gpt_and_scan()
    test_iso_embedded_icon_extraction()
    test_core_suite()
    print("\nALL BOOTFORGE v2 TESTS PASSED SUCCESSFULLY!")
