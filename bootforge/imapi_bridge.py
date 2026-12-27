"""Python bridge to the high-speed 64-bit native C# engine (bootforge_engine.exe)."""

import json
import os
import subprocess
import threading
import time
from pathlib import Path
from typing import Callable, Dict, List, Optional

from .utils import CREATE_NO_WINDOW, native_helper_path


def _run_helper(
    args: List[str],
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
    timeout: int = 7200,
) -> Dict:
    exe = native_helper_path()
    if not exe.exists():
        raise FileNotFoundError(
            f"Native engine not found at {exe}. Run build.bat to compile bootforge_engine.exe."
        )

    kwargs = {
        "stdout": subprocess.PIPE,
        "stderr": subprocess.PIPE,
        "stdin": subprocess.DEVNULL,
        "text": True,
        "encoding": "utf-8",
        "errors": "replace",
    }
    if os.name == "nt":
        kwargs["creationflags"] = CREATE_NO_WINDOW

    proc = subprocess.Popen([str(exe)] + args, **kwargs)
    last_done: Dict = {}
    errors: List[str] = []

    def reader():
        assert proc.stdout is not None
        for line in iter(proc.stdout.readline, ""):
            raw = line.strip()
            if not raw:
                continue
            try:
                msg = json.loads(raw)
            except json.JSONDecodeError:
                if on_log:
                    on_log("info", raw)
                continue
            mtype = msg.get("type")
            if mtype == "progress":
                if on_progress:
                    on_progress(
                        float(msg.get("percent", 0)),
                        str(msg.get("stage", "")),
                        int(msg.get("done", 0)),
                        int(msg.get("total", 0)),
                    )
            elif mtype == "log":
                if on_log:
                    on_log(str(msg.get("level", "info")), str(msg.get("message", "")))
            elif mtype == "error":
                errors.append(str(msg.get("message", "Unknown native engine error")))
            elif mtype == "done":
                last_done.update(msg)

    t = threading.Thread(target=reader, daemon=True)
    t.start()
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
        if (time.time() - start) > timeout:
            try:
                proc.kill()
            except Exception:
                pass
            raise TimeoutError(f"Native engine timed out after {timeout}s.")
        time.sleep(0.04)

    t.join(timeout=3)
    stderr_txt = ""
    if proc.stderr:
        try:
            stderr_txt = proc.stderr.read().strip()
        except Exception:
            pass

    if proc.returncode != 0 or errors:
        detail = "; ".join(errors) if errors else (stderr_txt or f"Exit code {proc.returncode}")
        raise RuntimeError(f"Native engine error: {detail}")

    return last_done


# ── Engine Info ──────────────────────────────────────────────────────────────
def ping_helper() -> Dict:
    return _run_helper(["ping"], timeout=10)


# ── High-Speed Native Memory/Hardware I/O ────────────────────────────────────
def hash_parallel_native(
    file_path: Path,
    algorithms: List[str],
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    return _run_helper(
        ["hash", "--file", str(file_path), "--algos", ",".join(algorithms)],
        on_progress=on_progress,
        cancel_event=cancel_event,
    )


def fast_copy_native(
    src_dir: Path,
    dst_dir: Path,
    skip_files: Optional[set] = None,
    threads: int = 16,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    args = ["fast-copy", "--src", str(src_dir), "--dst", str(dst_dir), "--threads", str(threads)]
    if skip_files:
        args += ["--skip", ";".join(str(x) for x in skip_files)]
    return _run_helper(args, on_progress=on_progress, on_log=on_log, cancel_event=cancel_event)


def dd_write_native(
    image_path: Path,
    disk_index: int,
    letters: List[str],
    verify: bool = True,
    buf_mb: int = 8,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    return _run_helper(
        [
            "dd-write", "--image", str(image_path), "--disk", str(disk_index),
            "--letters", ",".join(letters or []),
            "--verify", "true" if verify else "false",
            "--buf-mb", str(buf_mb),
        ],
        on_progress=on_progress, on_log=on_log, cancel_event=cancel_event,
    )


def dd_read_native(
    source_device: str,
    out_path: Path,
    total_bytes: int = 0,
    compress_gzip: bool = False,
    buf_mb: int = 8,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    return _run_helper(
        [
            "dd-read", "--source", str(source_device), "--out", str(out_path),
            "--bytes", str(int(total_bytes or 0)),
            "--gzip", "true" if compress_gzip else "false",
            "--buf-mb", str(buf_mb),
        ],
        on_progress=on_progress, on_log=on_log, cancel_event=cancel_event,
    )


def bad_blocks_native(
    disk_index: int,
    passes: int = 1,
    destructive: bool = False,
    letters: Optional[List[str]] = None,
    max_bytes: int = 0,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    return _run_helper(
        [
            "bad-blocks", "--disk", str(disk_index), "--passes", str(passes),
            "--destructive", "true" if destructive else "false",
            "--letters", ",".join(letters or []),
            "--max-bytes", str(int(max_bytes or 0)),
        ],
        on_progress=on_progress, on_log=on_log, cancel_event=cancel_event,
    )


# ── Partition Table Inspector / Scanner / Backup / Repair ────────────────────
def partition_info(disk_index: Optional[int] = None, file_path: Optional[Path] = None) -> Dict:
    if file_path is not None:
        return _run_helper(["partition-info", "--file", str(file_path)], timeout=30)
    return _run_helper(["partition-info", "--disk", str(int(disk_index))], timeout=30)


def partition_scan(
    disk_index: Optional[int] = None,
    file_path: Optional[Path] = None,
    step_mb: int = 1,
    max_bytes: int = 0,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    args = ["partition-scan", "--step-mb", str(max(1, int(step_mb))), "--max-bytes", str(int(max_bytes or 0))]
    if file_path is not None:
        args += ["--file", str(file_path)]
    else:
        args += ["--disk", str(int(disk_index))]
    return _run_helper(args, on_progress=on_progress, cancel_event=cancel_event)


def partition_backup(disk_index: int, out_file: Path) -> Dict:
    return _run_helper(["partition-backup", "--disk", str(disk_index), "--out", str(out_file)], timeout=60)


def partition_restore(disk_index: int, backup_file: Path, letters: Optional[List[str]] = None) -> Dict:
    return _run_helper(
        ["partition-restore", "--disk", str(disk_index), "--file", str(backup_file), "--letters", ",".join(letters or [])],
        timeout=60,
    )


def partition_repair(disk_index: int, mode: str, letters: Optional[List[str]] = None, backup_out: Optional[Path] = None) -> Dict:
    args = ["partition-repair", "--disk", str(disk_index), "--mode", str(mode), "--letters", ",".join(letters or [])]
    if backup_out:
        args += ["--backup-out", str(backup_out)]
    return _run_helper(args, timeout=60)


# ── Native Optical IMAPI2 / IMAPI2FS ─────────────────────────────────────────
def list_optical_drives() -> List[Dict]:
    res = _run_helper(["list-drives"], timeout=20)
    return list(res.get("drives", []))


def create_bootable_iso(
    source_dir: Path,
    out_iso: Path,
    label: str = "BOOTFORGE",
    fs_mode: str = "hybrid",
    boot_bios: Optional[Path] = None,
    boot_uefi: Optional[Path] = None,
    emulation: str = "none",
    platform: str = "",
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    args = [
        "create-iso", "--source", str(source_dir), "--out", str(out_iso),
        "--label", str(label or "BOOTFORGE"), "--fs", str(fs_mode or "hybrid"),
        "--emulation", str(emulation or "none"),
    ]
    if boot_bios and Path(boot_bios).exists():
        args += ["--boot-bios", str(boot_bios)]
    if boot_uefi and Path(boot_uefi).exists():
        args += ["--boot-uefi", str(boot_uefi)]
    if platform:
        args += ["--platform", str(platform)]
    return _run_helper(args, on_progress=on_progress, on_log=on_log, cancel_event=cancel_event)


def burn_iso_to_disc(
    drive_id_or_letter: str,
    iso_path: Path,
    speed_kbps: int = 0,
    verify: bool = True,
    eject: bool = True,
    finalize: bool = True,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    args = [
        "burn-iso", "--drive", str(drive_id_or_letter), "--iso", str(iso_path),
        "--speed", str(int(speed_kbps or 0)),
        "--verify", "true" if verify else "false",
        "--eject", "true" if eject else "false",
        "--finalize", "true" if finalize else "false",
    ]
    return _run_helper(args, on_progress=on_progress, on_log=on_log, cancel_event=cancel_event)


def burn_folder_to_disc(
    drive_id_or_letter: str,
    source_dir: Path,
    label: str = "BOOTFORGE",
    fs_mode: str = "hybrid",
    boot_bios: Optional[Path] = None,
    boot_uefi: Optional[Path] = None,
    emulation: str = "none",
    platform: str = "",
    speed_kbps: int = 0,
    verify: bool = True,
    eject: bool = True,
    finalize: bool = True,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    args = [
        "burn-folder", "--drive", str(drive_id_or_letter), "--source", str(source_dir),
        "--label", str(label or "BOOTFORGE"), "--fs", str(fs_mode or "hybrid"),
        "--emulation", str(emulation or "none"), "--speed", str(int(speed_kbps or 0)),
        "--verify", "true" if verify else "false",
        "--eject", "true" if eject else "false",
        "--finalize", "true" if finalize else "false",
    ]
    if boot_bios and Path(boot_bios).exists():
        args += ["--boot-bios", str(boot_bios)]
    if boot_uefi and Path(boot_uefi).exists():
        args += ["--boot-uefi", str(boot_uefi)]
    if platform:
        args += ["--platform", str(platform)]
    return _run_helper(args, on_progress=on_progress, on_log=on_log, cancel_event=cancel_event)


def erase_disc(
    drive_id_or_letter: str,
    full: bool = False,
    eject: bool = False,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    on_log: Optional[Callable[[str, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    return _run_helper(
        ["erase", "--drive", str(drive_id_or_letter), "--full", "true" if full else "false", "--eject", "true" if eject else "false"],
        on_progress=on_progress, on_log=on_log, cancel_event=cancel_event,
    )


def eject_disc(drive_id_or_letter: str) -> Dict:
    return _run_helper(["eject", "--drive", str(drive_id_or_letter)], timeout=20)
