"""Extract the OFFICIAL embedded icon directly from inside an ISO / IMG / folder.

Strategy (in priority order):
  1. Parse `autorun.inf` inside the ISO (e.g. `icon=setup.exe,0` or `icon=bootforge_os.ico` or `icon=sources\\icon.ico`)
  2. Extract macOS `.VolumeIcon.icns` (decodes PNG payloads ic10/ic09/ic08/ic07/ic14/ic13/ic12)
  3. Look for `.ico` files in root / `boot/` / `isolinux/` / `sources/` / `.disk/`
  4. Look for `setup.exe` / `autorun.exe` / `bootmgr.exe` / `install.exe` and extract embedded PE icon via Win32
  5. Look for high-res distro logo `.png` in `.disk/` / `isolinux/` / `EFI/BOOT/` / root
"""

import base64
import io
import os
import re
import shutil
import struct
import tempfile
import time
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from PIL import Image

from .disk_manager import dismount_iso, mount_iso
from .os_icons import convert_image_to_ico, extract_icon_from_pe, save_multi_res_ico
from .utils import data_dir, run_cmd


def parse_icns_to_image(icns_path: Path) -> Optional[Image.Image]:
    """Pure-Python Apple .icns parser extracting the largest embedded PNG/JPEG2000-compatible icon frame."""
    data = Path(icns_path).read_bytes()
    if len(data) < 8 or data[:4] != b"icns":
        return None
    total_len = struct.unpack_from(">I", data, 4)[0]
    pos = 8
    best_img = None
    best_area = 0
    # Preferred modern PNG-encoded ICNS element types
    png_types = {b"ic10", b"ic09", b"ic08", b"ic07", b"ic14", b"ic13", b"ic12", b"ic11", b"ic04", b"ic05"}
    while pos + 8 <= min(len(data), total_len):
        ostype = data[pos: pos + 4]
        elem_len = struct.unpack_from(">I", data, pos + 4)[0]
        if elem_len < 8 or pos + elem_len > len(data):
            break
        payload = data[pos + 8: pos + elem_len]
        pos += elem_len
        if ostype in png_types or payload.startswith(b"\x89PNG\r\n\x1a\n"):
            try:
                im = Image.open(io.BytesIO(payload)).convert("RGBA")
                area = im.width * im.height
                if area > best_area:
                    best_area = area
                    best_img = im
            except Exception:
                pass
    return best_img


def _parse_autorun_icon_ref(autorun_text: str) -> Optional[str]:
    """Extract the icon path referenced in autorun.inf (stripping trailing ',index')."""
    in_autorun = False
    for raw in autorun_text.splitlines():
        line = raw.strip()
        if not line or line.startswith(";"):
            continue
        if line.startswith("[") and line.endswith("]"):
            in_autorun = line[1:-1].strip().lower() == "autorun"
            continue
        if in_autorun and line.lower().startswith("icon="):
            val = line.split("=", 1)[1].strip().strip('"')
            # Strip trailing ",0" resource index
            val = re.sub(r",\s*-?\d+$", "", val).strip()
            val = val.lstrip(".\\/").replace("/", "\\")
            if val:
                return val
    return None


def _list_iso_files_bsdtar(iso_path: Path) -> List[str]:
    tar = shutil.which("tar.exe") or shutil.which("tar")
    if not tar:
        return []
    code, out, _ = run_cmd([tar, "-tf", str(iso_path)], timeout=25)
    if code != 0:
        return []
    return [line.strip() for line in out.splitlines() if line.strip()]


def _extract_single_bsdtar(iso_path: Path, member: str, out_dir: Path) -> Optional[Path]:
    tar = shutil.which("tar.exe") or shutil.which("tar")
    if not tar:
        return None
    out_dir.mkdir(parents=True, exist_ok=True)
    code, _, _ = run_cmd([tar, "-xf", str(iso_path), "-C", str(out_dir), member], timeout=30)
    if code != 0:
        return None
    cand = out_dir / member.replace("/", os.sep)
    if cand.exists() and cand.is_file():
        return cand
    # Case-insensitive fallback scan
    for p in out_dir.rglob("*"):
        if p.is_file() and p.name.lower() == Path(member).name.lower():
            return p
    return None


def _try_convert_candidate(src_file: Path, out_ico: Path) -> bool:
    ext = src_file.suffix.lower()
    try:
        if ext == ".ico":
            convert_image_to_ico(src_file, out_ico)
            return out_ico.exists() and out_ico.stat().st_size > 100
        if ext == ".icns":
            im = parse_icns_to_image(src_file)
            if im is None:
                return False
            save_multi_res_ico(im, out_ico)
            return out_ico.exists() and out_ico.stat().st_size > 100
        if ext in (".exe", ".dll"):
            return extract_icon_from_pe(src_file, out_ico)
        if ext in (".png", ".jpg", ".jpeg", ".bmp", ".webp"):
            convert_image_to_ico(src_file, out_ico)
            return out_ico.exists() and out_ico.stat().st_size > 100
    except Exception:
        return False
    return False


def _save_result(out_ico: Path, source_label: str, origin_file: str) -> Dict:
    out_png = out_ico.with_suffix(".png")
    with Image.open(out_ico) as im:
        im.convert("RGBA").resize((128, 128), Image.LANCZOS).save(str(out_png), format="PNG")
    data_url = "data:image/png;base64," + base64.b64encode(out_png.read_bytes()).decode("ascii")
    return {
        "found": True,
        "ico_path": str(out_ico),
        "png_path": str(out_png),
        "preview_data_url": data_url,
        "source_label": source_label,
        "origin_file": origin_file,
    }


def extract_official_icon_from_folder(folder_path: Path) -> Dict:
    """Find & extract official embedded icon from a folder / mounted ISO root."""
    root = Path(folder_path)
    if not root.exists():
        return {"found": False}
    out_dir = data_dir() / "iso_icons"
    out_dir.mkdir(parents=True, exist_ok=True)
    stamp = int(time.time() * 1000)
    out_ico = out_dir / f"iso_{stamp}.ico"

    # 1. autorun.inf reference
    for ar in root.iterdir():
        if ar.is_file() and ar.name.lower() == "autorun.inf":
            try:
                txt = ar.read_text(encoding="utf-8", errors="ignore")
                ref = _parse_autorun_icon_ref(txt)
                if ref:
                    cand = root / ref
                    if not cand.exists():
                        # Case-insensitive lookup
                        parts = ref.lower().split("\\")
                        cur = root
                        for pt in parts:
                            hit = next((c for c in cur.iterdir() if c.name.lower() == pt), None) if cur.is_dir() else None
                            if not hit:
                                cur = None
                                break
                            cur = hit
                        cand = cur
                    if cand and cand.is_file() and _try_convert_candidate(cand, out_ico):
                        return _save_result(out_ico, f"autorun.inf → {cand.name}", ref)
            except Exception:
                pass

    # 2. macOS .VolumeIcon.icns
    for icns_name in (".VolumeIcon.icns", "VolumeIcon.icns"):
        p = root / icns_name
        if p.exists() and _try_convert_candidate(p, out_ico):
            return _save_result(out_ico, f"macOS {p.name}", str(p.name))

    # 3. Direct .ico / .icns files near root
    preferred_icos: List[Path] = []
    for p in root.iterdir():
        if p.is_file() and p.suffix.lower() in (".ico", ".icns"):
            preferred_icos.append(p)
    for sub in ("boot", "sources", "isolinux", "EFI/BOOT", ".disk"):
        sp = root / sub
        if sp.exists():
            for p in sp.iterdir():
                if p.is_file() and p.suffix.lower() in (".ico", ".icns"):
                    preferred_icos.append(p)
    # Prioritize names containing os/logo/icon/bootforge/autorun/setup
    preferred_icos.sort(key=lambda x: (0 if any(k in x.name.lower() for k in ("bootforge", "autorun", "logo", "icon", "setup", "win", "ubuntu", "linux", "mac")) else 1, -x.stat().st_size))
    for cand in preferred_icos:
        if _try_convert_candidate(cand, out_ico):
            return _save_result(out_ico, f"ISO icon ({cand.name})", str(cand.relative_to(root)))

    # 4. Windows executables (setup.exe, autorun.exe, bootmgr.exe)
    for rel_exe in ("setup.exe", "sources/setup.exe", "sources/SetupPrep.exe", "autorun.exe", "install.exe"):
        ep = root / rel_exe
        if ep.exists() and _try_convert_candidate(ep, out_ico):
            return _save_result(out_ico, f"Extracted from {ep.name}", rel_exe)

    # 5. High-res logo PNGs in root / .disk / isolinux
    for rel_png_dir in (".", ".disk", "isolinux", "boot", "EFI/BOOT"):
        dp = root / rel_png_dir
        if not dp.exists():
            continue
        for p in dp.iterdir():
            if p.is_file() and p.suffix.lower() == ".png" and any(k in p.name.lower() for k in ("logo", "icon", "badge", "distro")):
                if _try_convert_candidate(p, out_ico):
                    return _save_result(out_ico, f"ISO graphic ({p.name})", str(p.relative_to(root)))

    return {"found": False}


def extract_official_icon_from_iso(iso_path: Path) -> Dict:
    """Extract the official embedded icon directly from inside an ISO image without full extraction!
    Uses fast selective bsdtar extraction first; falls back to Mount-DiskImage.
    """
    path = Path(iso_path)
    if not path.exists() or path.suffix.lower() in (".gz", ".bz2", ".xz", ".zip", ".dmg"):
        return {"found": False}

    out_dir = data_dir() / "iso_icons"
    out_dir.mkdir(parents=True, exist_ok=True)
    stamp = int(time.time() * 1000)
    out_ico = out_dir / f"iso_{stamp}.ico"

    # Fast path: selective bsdtar lookup + single-file extraction (zero mounting needed!)
    members = _list_iso_files_bsdtar(path)
    if members:
        lower_map = {m.lstrip("./").replace("\\", "/").lower(): m for m in members}
        with tempfile.TemporaryDirectory(prefix="bf_ico_") as tmp:
            tp = Path(tmp)
            # 1. Check autorun.inf inside ISO
            ar_member = lower_map.get("autorun.inf")
            if ar_member:
                ar_file = _extract_single_bsdtar(path, ar_member, tp)
                if ar_file:
                    ref = _parse_autorun_icon_ref(ar_file.read_text(encoding="utf-8", errors="ignore"))
                    if ref:
                        ref_key = ref.replace("\\", "/").lower()
                        target_m = lower_map.get(ref_key)
                        if target_m:
                            extracted = _extract_single_bsdtar(path, target_m, tp)
                            if extracted and _try_convert_candidate(extracted, out_ico):
                                return _save_result(out_ico, f"autorun.inf → {extracted.name}", ref)

            # 2. Check .VolumeIcon.icns / .ico / .icns / setup.exe / logo.png
            candidates = []
            for key in (".volumeicon.icns", "volumeicon.icns"):
                if key in lower_map:
                    candidates.append((0, lower_map[key], "macOS .VolumeIcon.icns"))
            for key, orig in lower_map.items():
                if key.endswith((".ico", ".icns")) and key.count("/") <= 2:
                    prio = 1 if any(k in key for k in ("autorun", "bootforge", "logo", "icon", "setup")) else 2
                    candidates.append((prio, orig, f"Embedded {Path(orig).name}"))
            for key in ("setup.exe", "sources/setup.exe", "sources/setupprep.exe", "autorun.exe"):
                if key in lower_map:
                    candidates.append((3, lower_map[key], f"Extracted from {Path(lower_map[key]).name}"))
            for key, orig in lower_map.items():
                if key.endswith(".png") and key.count("/") <= 2 and any(k in key for k in ("logo", "icon", "badge")):
                    candidates.append((4, orig, f"ISO image ({Path(orig).name})"))

            candidates.sort(key=lambda x: x[0])
            for _, member, desc in candidates[:8]:
                extracted = _extract_single_bsdtar(path, member, tp)
                if extracted and _try_convert_candidate(extracted, out_ico):
                    return _save_result(out_ico, desc, member)

    # Fallback: mount ISO and inspect directly
    mounted = mount_iso(path)
    if mounted:
        try:
            return extract_official_icon_from_folder(Path(mounted))
        finally:
            dismount_iso(path)

    return {"found": False}
