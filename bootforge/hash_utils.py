"""Streaming cryptographic checksum calculator and verifier (MD5, SHA-1, SHA-256, SHA-512)."""

import hashlib
import threading
import time
from pathlib import Path
from typing import Callable, Dict, List, Optional

SUPPORTED_ALGOS = ("md5", "sha1", "sha256", "sha512")


def compute_hashes(
    file_path: Path,
    algorithms: Optional[List[str]] = None,
    on_progress: Optional[Callable[[float, str, int, int], None]] = None,
    cancel_event: Optional[threading.Event] = None,
    chunk_size: int = 4 * 1024 * 1024,
) -> Dict:
    """Compute one or more hashes over file_path in a single streaming pass."""
    path = Path(file_path)
    if not path.exists() or not path.is_file():
        raise FileNotFoundError(f"File not found: {path}")

    algos = [a.lower() for a in (algorithms or list(SUPPORTED_ALGOS)) if a.lower() in SUPPORTED_ALGOS]
    if not algos:
        algos = ["sha256"]

    # Prefer high-speed 64-bit native C# parallel hashing (8 MB double-buffered)
    try:
        from . import imapi_bridge
        res = imapi_bridge.hash_parallel_native(path, algos, on_progress=on_progress, cancel_event=cancel_event)
        if res.get("hashes"):
            return {
                "file": str(path),
                "size": int(res.get("size", path.stat().st_size)),
                "elapsed_seconds": round(float(res.get("elapsed_seconds", 0.0)), 3),
                "hashes": {k.lower(): str(v).lower() for k, v in res["hashes"].items()},
                "engine": "native-csharp-x64",
            }
    except InterruptedError:
        raise
    except Exception:
        pass

    hashers = {a: hashlib.new(a) for a in algos}
    total = path.stat().st_size
    done = 0
    t0 = time.time()
    last_emit = 0.0

    with open(path, "rb") as f:
        while True:
            if cancel_event and cancel_event.is_set():
                raise InterruptedError("Checksum calculation cancelled.")
            buf = f.read(chunk_size)
            if not buf:
                break
            for h in hashers.values():
                h.update(buf)
            done += len(buf)
            now = time.time()
            if on_progress and (now - last_emit >= 0.08 or done >= total):
                last_emit = now
                pct = (100.0 * done / total) if total > 0 else 100.0
                elapsed = max(0.001, now - t0)
                speed_mb = (done / (1024 * 1024)) / elapsed
                on_progress(pct, f"Hashing ({', '.join(a.upper() for a in algos)}) — {speed_mb:.1f} MB/s", done, total)

    elapsed = max(0.001, time.time() - t0)
    return {
        "file": str(path),
        "size": total,
        "elapsed_seconds": round(elapsed, 3),
        "hashes": {a: h.hexdigest().lower() for a, h in hashers.items()},
    }


def verify_hash(computed_hashes: Dict[str, str], expected: str) -> Dict:
    """Match an expected hex hash against computed MD5/SHA-1/SHA-256/SHA-512 values."""
    exp = "".join(ch for ch in (expected or "").strip().lower() if ch in "0123456789abcdef")
    if not exp:
        return {"matched": None, "algorithm": None, "expected": "", "actual": ""}
    for algo, val in computed_hashes.items():
        if val.lower() == exp:
            return {"matched": True, "algorithm": algo.upper(), "expected": exp, "actual": val.lower()}
    # Identify expected algorithm by digest length if possible
    len_map = {32: "md5", 40: "sha1", 64: "sha256", 128: "sha512"}
    guess = len_map.get(len(exp))
    return {
        "matched": False,
        "algorithm": guess.upper() if guess else None,
        "expected": exp,
        "actual": computed_hashes.get(guess, "") if guess else "",
    }
