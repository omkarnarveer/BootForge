"""Core utilities for BootForge: privilege handling, formatting, subprocesses, and archive streaming."""

import bz2
import ctypes
import gzip
import lzma
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
from pathlib import Path
from typing import Callable, Optional, Tuple


APP_NAME = "BootForge"
APP_VERSION = "1.0.0"

CREATE_NO_WINDOW = 0x08000000 if os.name == "nt" else 0


def app_base_dir() -> Path:
    """Resolve base directory whether running from source or PyInstaller bundle."""
    if getattr(sys, "frozen", False):
        return Path(getattr(sys, "_MEIPASS", Path(sys.executable).parent))
    return Path(__file__).resolve().parent.parent


def is_portable_mode() -> bool:
    """Detect portable execution (single-file portable exe or portable.flag beside executable)."""
    if getattr(sys, "frozen", False):
        exe_dir = Path(sys.executable).parent
        exe_name = Path(sys.executable).name.lower()
        if "portable" in exe_name or (exe_dir / "portable.flag").exists():
            return True
    return (Path(__file__).resolve().parent.parent / "portable.flag").exists()


def data_dir() -> Path:
    """Persistent writable folder for BootForge logs/icons/backups (uses BootForge.data next to exe in portable mode)."""
    if is_portable_mode() and getattr(sys, "frozen", False):
        p = Path(sys.executable).parent / "BootForge.data"
        try:
            p.mkdir(parents=True, exist_ok=True)
            probe = p / ".write_test"
            probe.write_text("ok", encoding="utf-8")
            probe.unlink(missing_ok=True)
            return p
        except Exception:
            pass
    base = Path(os.environ.get("LOCALAPPDATA", tempfile.gettempdir())) / APP_NAME
    base.mkdir(parents=True, exist_ok=True)
    return base


def assets_dir() -> Path:
    return app_base_dir() / "assets"


def icons_dir() -> Path:
    return assets_dir() / "icons"


def native_helper_path() -> Path:
    candidates = [
        app_base_dir() / "native" / "bootforge_engine.exe",
        Path(__file__).resolve().parent.parent / "native" / "bootforge_engine.exe",
        app_base_dir() / "native" / "imapi_helper.exe",
        Path(__file__).resolve().parent.parent / "native" / "imapi_helper.exe",
    ]
    for c in candidates:
        if c.exists():
            return c
    return candidates[0]


def is_admin() -> bool:
    if os.name != "nt":
        return os.geteuid() == 0
    try:
        return bool(ctypes.windll.shell32.IsUserAnAdmin())
    except Exception:
        return False


def relaunch_as_admin() -> bool:
    """Trigger Windows UAC elevation prompt to restart BootForge elevated."""
    if os.name != "nt":
        return False
    try:
        if getattr(sys, "frozen", False):
            exe = sys.executable
            params = " ".join(f'"{a}"' for a in sys.argv[1:])
        else:
            exe = sys.executable
            script = str(app_base_dir() / "main.py")
            rest = " ".join(f'"{a}"' for a in sys.argv[1:])
            params = f'"{script}" {rest}'.strip()
        ret = ctypes.windll.shell32.ShellExecuteW(None, "runas", exe, params, str(app_base_dir()), 1)
        return ret > 32
    except Exception:
        return False


def format_bytes(num_bytes: int) -> str:
    n = float(max(0, num_bytes))
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if n < 1024.0 or unit == "TB":
            return f"{n:.0f} B" if unit == "B" else f"{n:.2f} {unit}"
        n /= 1024.0
    return f"{n:.2f} TB"


def format_duration(seconds: float) -> str:
    if seconds < 0 or seconds > 86400 * 7:
        return "--:--"
    s = int(seconds)
    h, rem = divmod(s, 3600)
    m, sec = divmod(rem, 60)
    if h > 0:
        return f"{h:d}:{m:02d}:{sec:02d}"
    return f"{m:02d}:{sec:02d}"


def sanitize_volume_label(label: str, max_len: int = 32, filesystem: str = "NTFS") -> str:
    fs = (filesystem or "NTFS").upper()
    if fs == "FAT32":
        max_len = min(max_len, 11)
        allowed = set("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-")
        clean = "".join(c if c in allowed else ("_" if c == " " else "") for c in (label or "").upper()).strip("_")
    elif fs == "EXFAT":
        max_len = min(max_len, 11)
        invalid = set('*?/\\|.,;:+=[]<>"')
        clean = "".join(c for c in (label or "").strip() if c not in invalid)
    else:
        max_len = min(max_len, 32)
        invalid = set('*?/\\|.,;:+=[]<>"')
        clean = "".join(c for c in (label or "").strip() if c not in invalid)
    clean = clean[:max_len].strip()
    return clean or "BOOTFORGE"


def run_cmd(
    args,
    timeout: Optional[int] = None,
    input_text: Optional[str] = None,
    on_line: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Tuple[int, str, str]:
    """Run a subprocess hidden on Windows with optional streaming stdout lines & cancel support."""
    kwargs = {
        "stdout": subprocess.PIPE,
        "stderr": subprocess.PIPE,
        "stdin": subprocess.PIPE if input_text is not None else subprocess.DEVNULL,
        "text": True,
        "encoding": "utf-8",
        "errors": "replace",
    }
    if os.name == "nt":
        kwargs["creationflags"] = CREATE_NO_WINDOW

    proc = subprocess.Popen(args, **kwargs)
    if input_text is not None and proc.stdin is not None:
        try:
            proc.stdin.write(input_text)
            proc.stdin.close()
        except Exception:
            pass

    out_lines = []
    err_lines = []

    def read_stream(stream, sink, emit):
        try:
            for line in iter(stream.readline, ""):
                sink.append(line)
                if emit and on_line:
                    on_line(line.rstrip("\r\n"))
        except Exception:
            pass

    t_out = threading.Thread(target=read_stream, args=(proc.stdout, out_lines, True), daemon=True)
    t_err = threading.Thread(target=read_stream, args=(proc.stderr, err_lines, False), daemon=True)
    t_out.start()
    t_err.start()

    start = time.time()
    while proc.poll() is None:
        if cancel_event and cancel_event.is_set():
            try:
                proc.terminate()
                proc.wait(timeout=3)
            except Exception:
                try:
                    proc.kill()
                except Exception:
                    pass
            raise InterruptedError("Operation cancelled by user.")
        if timeout and (time.time() - start) > timeout:
            try:
                proc.kill()
            except Exception:
                pass
            raise TimeoutError(f"Command timed out after {timeout}s: {args}")
        time.sleep(0.05)

    t_out.join(timeout=2)
    t_err.join(timeout=2)
    return proc.returncode, "".join(out_lines), "".join(err_lines)


def run_powershell(script: str, timeout: int = 120) -> Tuple[int, str, str]:
    cmd = [
        "powershell.exe",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ]
    return run_cmd(cmd, timeout=timeout)


def open_image_stream(path: Path):
    """Open raw or compressed (.gz/.bz2/.xz/.zip) disk image as a readable binary stream.
    Returns (file_obj, estimated_size_bytes, inner_name, close_extra_fn).
    """
    ext = path.suffix.lower()
    raw_size = path.stat().st_size
    if ext == ".gz":
        f = gzip.open(path, "rb")
        return f, raw_size * 2, path.stem, lambda: None
    if ext == ".bz2":
        f = bz2.open(path, "rb")
        return f, raw_size * 2, path.stem, lambda: None
    if ext == ".xz":
        f = lzma.open(path, "rb")
        return f, raw_size * 2, path.stem, lambda: None
    if ext == ".zip":
        zf = zipfile.ZipFile(path, "r")
        candidates = [
            zi for zi in zf.infolist()
            if not zi.is_dir() and Path(zi.filename).suffix.lower() in (".iso", ".img", ".dd", ".raw", ".dmg", ".bin", ".vhd")
        ]
        if not candidates:
            candidates = [zi for zi in zf.infolist() if not zi.is_dir()]
        if not candidates:
            zf.close()
            raise ValueError("ZIP archive contains no image files.")
        chosen = max(candidates, key=lambda zi: zi.file_size)
        stream = zf.open(chosen, "r")
        return stream, chosen.file_size, Path(chosen.filename).name, zf.close
    f = open(path, "rb")
    return f, raw_size, path.name, lambda: None


def decompress_if_needed(
    path: Path,
    dest_dir: Path,
    on_progress: Optional[Callable[[float, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Path:
    """If path is .gz/.bz2/.xz/.zip, decompress into dest_dir and return the extracted file path."""
    if path.suffix.lower() not in (".gz", ".bz2", ".xz", ".zip"):
        return path
    dest_dir.mkdir(parents=True, exist_ok=True)
    stream, est_size, inner_name, extra_close = open_image_stream(path)
    out_path = dest_dir / inner_name
    try:
        copied = 0
        with open(out_path, "wb") as out:
            while True:
                if cancel_event and cancel_event.is_set():
                    raise InterruptedError("Decompression cancelled.")
                chunk = stream.read(1024 * 1024)
                if not chunk:
                    break
                out.write(chunk)
                copied += len(chunk)
                if on_progress and est_size > 0:
                    pct = min(99.0, 100.0 * copied / est_size)
                    on_progress(pct, f"Decompressing {inner_name} ({format_bytes(copied)})...")
    finally:
        try:
            stream.close()
        except Exception:
            pass
        try:
            extra_close()
        except Exception:
            pass
    return out_path


def extract_iso_with_bsdtar(
    iso_path: Path,
    dest_dir: Path,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> bool:
    """Extract ISO 9660/UDF contents using Windows 11 built-in bsdtar (tar.exe) when mounting is unavailable."""
    tar_exe = shutil.which("tar.exe") or shutil.which("tar")
    if not tar_exe:
        return False
    dest_dir.mkdir(parents=True, exist_ok=True)
    code, out, err = run_cmd(
        [tar_exe, "-xf", str(iso_path), "-C", str(dest_dir)],
        on_line=on_log,
        cancel_event=cancel_event,
    )
    if code != 0 and on_log:
        on_log(f"bsdtar exited with {code}: {err.strip()}")
    return code == 0


def clear_readonly_tree(root: Path):
    """Strip read-only attributes recursively (useful after extracting/copying from ISO/CD)."""
    if not root.exists():
        return
    for dirpath, dirnames, filenames in os.walk(root):
        for fn in filenames:
            p = os.path.join(dirpath, fn)
            try:
                os.chmod(p, 0o666)
            except Exception:
                pass
        for dn in dirnames:
            p = os.path.join(dirpath, dn)
            try:
                os.chmod(p, 0o777)
            except Exception:
                pass
