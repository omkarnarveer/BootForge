"""pywebview JS-to-Python API bridge with thread-safe job state, logs, native dialogs, and icon previews."""

import base64
import threading
import time
import webbrowser
from pathlib import Path
from typing import Dict, List, Optional

from . import imapi_bridge
from .disk_manager import list_cdrom_drives_cim, list_storage_devices, mount_iso, dismount_iso
from .engine import JobReporter, build_execution_plan, execute_job
from .hash_utils import compute_hashes, verify_hash
from .iso_icon_extractor import extract_official_icon_from_folder, extract_official_icon_from_iso
from .iso_inspector import inspect_folder, inspect_image_file
from .os_icons import (
    convert_image_to_ico,
    extract_icon_from_pe,
    get_os_catalog_with_paths,
)
from .partition_doctor import (
    backup_disk_partition_table,
    inspect_disk_partition_table,
    list_all_disks_with_health,
    repair_disk_partition_table,
    restore_disk_partition_table,
    run_chkdsk,
    scan_disk_lost_partitions,
)
from .utils import APP_NAME, APP_VERSION, data_dir, is_admin, is_portable_mode, relaunch_as_admin
from .win_customization import generate_autounattend_xml, get_wim_editions


class BootForgeAPI:
    def __init__(self):
        self._window = None
        self._lock = threading.Lock()
        self._active_thread: Optional[threading.Thread] = None
        self._cancel_event = threading.Event()
        self._job_state: Dict = {
            "running": False,
            "job_type": "",
            "status": "idle",  # idle | running | done | error | cancelled
            "percent": 0.0,
            "stage": "Ready",
            "done": 0,
            "total": 0,
            "speed_text": "",
            "elapsed_text": "00:00",
            "eta_text": "--:--",
            "error": "",
            "result": None,
        }
        self._logs: List[Dict] = []
        self._icon_b64_cache: Dict[str, str] = {}

    def attach_window(self, window):
        self._window = window

    # ── System Info & Privileges ──────────────────────────────────────────────
    def get_system_info(self) -> Dict:
        imapi_ok = False
        engine_info = "python"
        is_64 = False
        cores = 0
        try:
            res = imapi_bridge.ping_helper()
            imapi_ok = bool(res.get("imapi"))
            engine_info = str(res.get("engine", "native-csharp"))
            is_64 = bool(res.get("is64bit", False))
            cores = int(res.get("cores", 0))
        except Exception:
            pass
        return {
            "app_name": APP_NAME,
            "version": APP_VERSION,
            "is_admin": is_admin(),
            "is_portable": is_portable_mode(),
            "imapi_ok": imapi_ok,
            "engine": engine_info,
            "is64bit": is_64,
            "cores": cores,
            "data_dir": str(data_dir()),
        }

    def relaunch_admin(self) -> Dict:
        ok = relaunch_as_admin()
        if ok and self._window:
            threading.Timer(0.4, self._window.destroy).start()
        return {"ok": ok}

    def open_url(self, url: str) -> Dict:
        if url and (url.startswith("https://") or url.startswith("http://")):
            webbrowser.open(url)
            return {"ok": True}
        return {"ok": False}

    # ── Drive Enumeration ─────────────────────────────────────────────────────
    def list_devices(self, show_usb_hdd: bool = False) -> Dict:
        usb = list_storage_devices(show_usb_hdd=bool(show_usb_hdd))
        optical_imapi = []
        try:
            optical_imapi = imapi_bridge.list_optical_drives()
        except Exception as ex:
            self._append_log("warn", f"IMAPI2 drive query warning: {ex}")
        optical_cim = list_cdrom_drives_cim()
        return {
            "usb": usb,
            "optical": optical_imapi,
            "optical_cim": optical_cim,
        }

    def eject_optical(self, drive_id: str) -> Dict:
        try:
            res = imapi_bridge.eject_disc(drive_id)
            return {"ok": True, "res": res}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    # ── Native File / Folder Pickers ──────────────────────────────────────────
    def browse_image_file(self) -> Optional[str]:
        if not self._window:
            return None
        import webview
        ftypes = (
            "Bootable & Disk Images (*.iso;*.img;*.dd;*.raw;*.dmg;*.vhd;*.vhdx;*.bin;*.gz;*.bz2;*.xz;*.zip)",
            "All files (*.*)",
        )
        res = self._window.create_file_dialog(webview.OPEN_DIALOG, allow_multiple=False, file_types=ftypes)
        return res[0] if res else None

    def browse_folder(self) -> Optional[str]:
        if not self._window:
            return None
        import webview
        res = self._window.create_file_dialog(webview.FOLDER_DIALOG, allow_multiple=False)
        return res[0] if res else None

    def browse_icon_or_exe(self) -> Optional[str]:
        if not self._window:
            return None
        import webview
        ftypes = (
            "Icons, Images & Executables (*.ico;*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.exe;*.dll)",
            "All files (*.*)",
        )
        res = self._window.create_file_dialog(webview.OPEN_DIALOG, allow_multiple=False, file_types=ftypes)
        return res[0] if res else None

    def browse_save_iso(self, default_name: str = "bootforge_image.iso") -> Optional[str]:
        if not self._window:
            return None
        import webview
        ftypes = ("ISO Image (*.iso)", "Disk Image (*.img;*.dd;*.gz)", "All files (*.*)")
        res = self._window.create_file_dialog(
            webview.SAVE_DIALOG,
            save_filename=default_name,
            file_types=ftypes,
        )
        if isinstance(res, (list, tuple)):
            return res[0] if res else None
        return res or None

    # ── OS Icon Studio ────────────────────────────────────────────────────────
    def get_os_catalog(self) -> List[Dict]:
        items = get_os_catalog_with_paths()
        for item in items:
            oid = item["id"]
            if oid not in self._icon_b64_cache:
                p = Path(item["png_path"])
                if p.exists():
                    self._icon_b64_cache[oid] = "data:image/png;base64," + base64.b64encode(p.read_bytes()).decode("ascii")
            item["preview_data_url"] = self._icon_b64_cache.get(oid, "")
        return items

    def import_custom_icon(self, source_path: str) -> Dict:
        src = Path(source_path)
        if not src.exists():
            return {"ok": False, "error": f"File not found: {source_path}"}
        out_dir = data_dir() / "custom_icons"
        out_dir.mkdir(parents=True, exist_ok=True)
        out_ico = out_dir / f"custom_{int(time.time())}.ico"
        out_png = out_dir / f"custom_{int(time.time())}.png"
        try:
            if src.suffix.lower() in (".exe", ".dll"):
                ok = extract_icon_from_pe(src, out_ico)
                if not ok:
                    return {"ok": False, "error": "No extractable 256px icon found in that executable."}
            else:
                convert_image_to_ico(src, out_ico)
            from PIL import Image
            with Image.open(out_ico) as im:
                im.convert("RGBA").resize((128, 128), Image.LANCZOS).save(str(out_png), format="PNG")
            data_url = "data:image/png;base64," + base64.b64encode(out_png.read_bytes()).decode("ascii")
            return {"ok": True, "ico_path": str(out_ico), "preview_data_url": data_url, "name": src.name}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    # ── Inspector, WIM Editions & WUE Preview ─────────────────────────────────
    def inspect_image(self, path: str) -> Dict:
        try:
            info = inspect_image_file(Path(path))
            # Automatically search for the OFFICIAL icon embedded inside the ISO/image!
            emb = {"found": False}
            try:
                emb = extract_official_icon_from_iso(Path(path))
            except Exception:
                pass
            info["embedded_icon"] = emb
            return {"ok": True, "info": info}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    def inspect_source_folder(self, path: str) -> Dict:
        try:
            info = inspect_folder(Path(path))
            emb = {"found": False}
            try:
                emb = extract_official_icon_from_folder(Path(path))
            except Exception:
                pass
            info["embedded_icon"] = emb
            return {"ok": True, "info": info}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    def extract_icon_from_source(self, path: str) -> Dict:
        try:
            p = Path(path)
            if p.is_dir():
                return extract_official_icon_from_folder(p)
            return extract_official_icon_from_iso(p)
        except Exception as ex:
            return {"found": False, "error": str(ex)}

    # ── Disk & Partition Doctor APIs ──────────────────────────────────────────
    def list_all_disks_health(self) -> Dict:
        try:
            return {"ok": True, "disks": list_all_disks_with_health()}
        except Exception as ex:
            return {"ok": False, "error": str(ex), "disks": []}

    def inspect_partition_table(self, disk_index: int) -> Dict:
        try:
            return {"ok": True, "info": inspect_disk_partition_table(int(disk_index))}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    def start_partition_scan(self, disk_index: int, step_mb: int = 1) -> Dict:
        def runner(reporter: JobReporter, cancel_ev: threading.Event):
            reporter.log("info", f"Starting raw partition signature scan on Disk {disk_index} (step {step_mb} MB)...")
            res = scan_disk_lost_partitions(
                disk_index=int(disk_index), step_mb=int(step_mb),
                on_progress=reporter.progress, cancel_event=cancel_ev,
            )
            reporter.log("info", f"Found {len(res.get('found', []))} partition signature(s).")
            return res

        return self._launch_background("partition_scan", runner)

    def backup_partition_table(self, disk_index: int) -> Dict:
        try:
            return {"ok": True, "res": backup_disk_partition_table(int(disk_index))}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    def browse_backup_file(self) -> Optional[str]:
        if not self._window:
            return None
        import webview
        res = self._window.create_file_dialog(webview.OPEN_DIALOG, allow_multiple=False, file_types=("BootForge Partition Backup (*.bfpt)", "All files (*.*)"))
        return res[0] if res else None

    def restore_partition_table(self, disk_index: int, backup_file: str) -> Dict:
        try:
            return {"ok": True, "res": restore_disk_partition_table(int(disk_index), Path(backup_file))}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    def repair_partition_table(self, disk_index: int, mode: str) -> Dict:
        try:
            res = repair_disk_partition_table(int(disk_index), mode)
            self._append_log("info", f"Partition table repair '{mode}' completed on Disk {disk_index}. Auto-backup: {res.get('auto_backup')}")
            return {"ok": True, "res": res}
        except Exception as ex:
            self._append_log("error", f"Partition table repair failed: {ex}")
            return {"ok": False, "error": str(ex)}

    def start_chkdsk(self, drive_letter: str, fix_errors: bool = False, recover_bad: bool = False) -> Dict:
        def runner(reporter: JobReporter, cancel_ev: threading.Event):
            return run_chkdsk(
                drive_letter=drive_letter, fix_errors=bool(fix_errors), recover_bad_sectors=bool(recover_bad),
                on_log=reporter.log, on_progress=reporter.progress, cancel_event=cancel_ev,
            )

        return self._launch_background("chkdsk", runner)

    def list_windows_editions(self, iso_path: str) -> Dict:
        p = Path(iso_path)
        if not p.exists():
            return {"ok": False, "error": "ISO not found."}
        mounted = mount_iso(p)
        if not mounted:
            return {"ok": False, "error": "Could not mount ISO to inspect install.wim."}
        try:
            root = Path(mounted)
            wim = root / "sources" / "install.wim"
            if not wim.exists():
                wim = root / "sources" / "install.esd"
            if not wim.exists():
                return {"ok": True, "editions": []}
            editions = get_wim_editions(wim)
            return {"ok": True, "editions": editions}
        finally:
            dismount_iso(p)

    def preview_wue_xml(self, options: Dict) -> Dict:
        try:
            return {"ok": True, "xml": generate_autounattend_xml(options or {})}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    def preview_plan(self, job_type: str, config: Dict) -> Dict:
        try:
            return {"ok": True, "plan": build_execution_plan(job_type, config or {})}
        except Exception as ex:
            return {"ok": False, "error": str(ex)}

    # ── Hashing (Async Background Job) ────────────────────────────────────────
    def start_hash(self, file_path: str, expected_hash: str = "") -> Dict:
        def runner(reporter: JobReporter, cancel_ev: threading.Event):
            res = compute_hashes(
                Path(file_path),
                algorithms=["md5", "sha1", "sha256", "sha512"],
                on_progress=reporter.progress,
                cancel_event=cancel_ev,
            )
            res["verification"] = verify_hash(res["hashes"], expected_hash)
            reporter.log("info", f"Computed checksums for {Path(file_path).name} in {res['elapsed_seconds']}s")
            return res

        return self._launch_background("hash", runner)

    # ── Main Job Execution ────────────────────────────────────────────────────
    def start_job(self, job_type: str, config: Dict) -> Dict:
        def runner(reporter: JobReporter, cancel_ev: threading.Event):
            reporter.log("info", f"Starting job: {job_type}")
            return execute_job(job_type, config or {}, reporter, cancel_ev)

        return self._launch_background(job_type, runner)

    def _launch_background(self, job_type: str, fn) -> Dict:
        with self._lock:
            if self._job_state["running"]:
                return {"ok": False, "error": "Another operation is already running."}
            self._cancel_event.clear()
            self._job_state = {
                "running": True,
                "job_type": job_type,
                "status": "running",
                "percent": 0.0,
                "stage": "Initializing...",
                "done": 0,
                "total": 0,
                "speed_text": "",
                "elapsed_text": "00:00",
                "eta_text": "--:--",
                "error": "",
                "result": None,
            }

        def handle_event(ev: Dict):
            etype = ev.get("type")
            if etype == "log":
                self._append_log(ev.get("level", "info"), ev.get("message", ""))
            elif etype == "progress":
                with self._lock:
                    for k in ("percent", "stage", "done", "total", "speed_text", "elapsed_text", "eta_text"):
                        if k in ev:
                            self._job_state[k] = ev[k]

        reporter = JobReporter(on_event=handle_event)

        def worker():
            try:
                result = fn(reporter, self._cancel_event)
                with self._lock:
                    self._job_state["running"] = False
                    self._job_state["status"] = "done"
                    self._job_state["percent"] = 100.0
                    self._job_state["result"] = result
                self._append_log("info", f"Job '{job_type}' completed successfully.")
            except InterruptedError as ex:
                with self._lock:
                    self._job_state["running"] = False
                    self._job_state["status"] = "cancelled"
                    self._job_state["stage"] = "Cancelled"
                    self._job_state["error"] = str(ex)
                self._append_log("warn", str(ex))
            except Exception as ex:
                with self._lock:
                    self._job_state["running"] = False
                    self._job_state["status"] = "error"
                    self._job_state["stage"] = "Failed"
                    self._job_state["error"] = str(ex)
                self._append_log("error", f"Job '{job_type}' failed: {ex}")

        t = threading.Thread(target=worker, daemon=True)
        self._active_thread = t
        t.start()
        return {"ok": True}

    def cancel_job(self) -> Dict:
        self._cancel_event.set()
        self._append_log("warn", "Cancellation requested...")
        return {"ok": True}

    def get_job_status(self, log_cursor: int = 0) -> Dict:
        with self._lock:
            state = dict(self._job_state)
            new_logs = self._logs[log_cursor:]
            next_cursor = len(self._logs)
        return {"state": state, "logs": new_logs, "log_cursor": next_cursor}

    def clear_logs(self) -> Dict:
        with self._lock:
            self._logs.clear()
        return {"ok": True}

    def save_logs(self) -> Dict:
        out_path = data_dir() / f"bootforge_{time.strftime('%Y%m%d_%H%M%S')}.log"
        with self._lock:
            lines = [f"[{l['ts']}] [{l['level'].upper()}] {l['message']}" for l in self._logs]
        out_path.write_text("\n".join(lines), encoding="utf-8")
        return {"ok": True, "path": str(out_path)}

    def _append_log(self, level: str, message: str):
        with self._lock:
            self._logs.append({
                "ts": time.strftime("%H:%M:%S"),
                "level": level,
                "message": str(message),
            })
            if len(self._logs) > 2000:
                self._logs = self._logs[-1500:]
