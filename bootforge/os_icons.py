"""OS Icon Studio: crisp multi-resolution .ico generator, catalog, custom image converter,
EXE/PE icon extractor, autorun.inf writer, and optional Windows DriveIcons registry applicator.
"""

import ctypes
import io
import json
import math
import os
import struct
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from PIL import Image, ImageDraw, ImageFilter, ImageFont

from .utils import data_dir, icons_dir, is_admin, sanitize_volume_label

ICON_SIZES = [256, 128, 64, 48, 32, 16]

# Catalog of OS icon profiles + auto-detect metadata + official download URLs
OS_CATALOG: List[Dict] = [
    {
        "id": "windows11",
        "name": "Windows 11",
        "family": "Windows",
        "label": "WIN11_BOOT",
        "accent": "#0078D4",
        "secondary": "#4CC2FF",
        "description": "Official-style Windows 11 4-pane glass emblem",
        "download_url": "https://www.microsoft.com/software-download/windows11",
    },
    {
        "id": "windows10",
        "name": "Windows 10",
        "family": "Windows",
        "label": "WIN10_BOOT",
        "accent": "#00A4EF",
        "secondary": "#0078D4",
        "description": "Perspective cyan 4-pane Windows 10 emblem",
        "download_url": "https://www.microsoft.com/software-download/windows10",
    },
    {
        "id": "windows8",
        "name": "Windows 8 / 8.1",
        "family": "Windows",
        "label": "WIN81_BOOT",
        "accent": "#00B294",
        "secondary": "#008272",
        "description": "Teal Metro Windows 8 emblem",
        "download_url": "https://www.microsoft.com/software-download/",
    },
    {
        "id": "windows7",
        "name": "Windows 7",
        "family": "Windows",
        "label": "WIN7_BOOT",
        "accent": "#F25022",
        "secondary": "#00A4EF",
        "description": "Classic 4-color Windows 7 flag emblem",
        "download_url": "https://www.microsoft.com/software-download/",
    },
    {
        "id": "windows_server",
        "name": "Windows Server",
        "family": "Windows",
        "label": "WIN_SERVER",
        "accent": "#106EBE",
        "secondary": "#2B88D8",
        "description": "Enterprise Windows Server badge",
        "download_url": "https://www.microsoft.com/evalcenter/",
    },
    {
        "id": "windows_pe",
        "name": "Windows PE / Recovery",
        "family": "Windows",
        "label": "WINPE_REC",
        "accent": "#5C2D91",
        "secondary": "#8764B8",
        "description": "Windows Preinstallation / Repair Environment",
        "download_url": "https://learn.microsoft.com/windows-hardware/manufacture/desktop/winpe-intro",
    },
    {
        "id": "ubuntu",
        "name": "Ubuntu Linux",
        "family": "Linux",
        "label": "UBUNTU",
        "accent": "#E95420",
        "secondary": "#77216F",
        "description": "Ubuntu circle-of-friends emblem",
        "download_url": "https://ubuntu.com/download/desktop",
    },
    {
        "id": "fedora",
        "name": "Fedora Linux",
        "family": "Linux",
        "label": "FEDORA",
        "accent": "#3C6EB4",
        "secondary": "#51A2DA",
        "description": "Fedora blue infinity-f emblem",
        "download_url": "https://fedoraproject.org/workstation/download",
    },
    {
        "id": "debian",
        "name": "Debian GNU/Linux",
        "family": "Linux",
        "label": "DEBIAN",
        "accent": "#D70A53",
        "secondary": "#A80030",
        "description": "Debian crimson swirl emblem",
        "download_url": "https://www.debian.org/distrib/",
    },
    {
        "id": "linuxmint",
        "name": "Linux Mint",
        "family": "Linux",
        "label": "LINUX_MINT",
        "accent": "#69B53F",
        "secondary": "#87CF3E",
        "description": "Linux Mint emerald leaf badge",
        "download_url": "https://linuxmint.com/download.php",
    },
    {
        "id": "arch",
        "name": "Arch Linux",
        "family": "Linux",
        "label": "ARCH_LINUX",
        "accent": "#1793D1",
        "secondary": "#33AADD",
        "description": "Arch Linux cyan peak emblem",
        "download_url": "https://archlinux.org/download/",
    },
    {
        "id": "kali",
        "name": "Kali Linux",
        "family": "Linux",
        "label": "KALI_LINUX",
        "accent": "#367BF0",
        "secondary": "#1A1F2B",
        "description": "Kali Linux security crest emblem",
        "download_url": "https://www.kali.org/get-kali/",
    },
    {
        "id": "manjaro",
        "name": "Manjaro Linux",
        "family": "Linux",
        "label": "MANJARO",
        "accent": "#35BF5C",
        "secondary": "#16A085",
        "description": "Manjaro green geometric bars",
        "download_url": "https://manjaro.org/download/",
    },
    {
        "id": "opensuse",
        "name": "openSUSE",
        "family": "Linux",
        "label": "OPENSUSE",
        "accent": "#73BA25",
        "secondary": "#173F4F",
        "description": "openSUSE chameleon badge",
        "download_url": "https://get.opensuse.org/",
    },
    {
        "id": "popos",
        "name": "Pop!_OS",
        "family": "Linux",
        "label": "POP_OS",
        "accent": "#48B9C7",
        "secondary": "#FAA41A",
        "description": "Pop!_OS teal & amber emblem",
        "download_url": "https://pop.system76.com/",
    },
    {
        "id": "rocky",
        "name": "Rocky / CentOS / RHEL",
        "family": "Linux",
        "label": "ROCKY_LINUX",
        "accent": "#10B981",
        "secondary": "#065F46",
        "description": "Enterprise Linux green mountain badge",
        "download_url": "https://rockylinux.org/download",
    },
    {
        "id": "linux",
        "name": "Linux (Generic)",
        "family": "Linux",
        "label": "LINUX_LIVE",
        "accent": "#FCC624",
        "secondary": "#2D3748",
        "description": "Generic penguin-style Linux badge",
        "download_url": "https://www.kernel.org/",
    },
    {
        "id": "macos",
        "name": "macOS",
        "family": "macOS",
        "label": "MACOS_INST",
        "accent": "#E5E7EB",
        "secondary": "#64748B",
        "description": "macOS metallic Finder / installer squircle",
        "download_url": "https://support.apple.com/102662",
    },
    {
        "id": "macos_sequoia",
        "name": "macOS Recovery",
        "family": "macOS",
        "label": "MAC_RECOV",
        "accent": "#3B82F6",
        "secondary": "#A855F7",
        "description": "macOS Recovery vibrant gradient squircle",
        "download_url": "https://support.apple.com/102662",
    },
    {
        "id": "chromeos",
        "name": "ChromeOS Flex",
        "family": "Other",
        "label": "CHROMEOS",
        "accent": "#4285F4",
        "secondary": "#34A853",
        "description": "ChromeOS Flex tri-color ring emblem",
        "download_url": "https://chromeenterprise.google/os/chromeosflex/",
    },
    {
        "id": "freebsd",
        "name": "FreeBSD / pfSense",
        "family": "Other",
        "label": "FREEBSD",
        "accent": "#AB2B28",
        "secondary": "#DC2626",
        "description": "BSD crimson orb emblem",
        "download_url": "https://www.freebsd.org/where/",
    },
    {
        "id": "proxmox",
        "name": "Proxmox VE",
        "family": "Other",
        "label": "PROXMOX_VE",
        "accent": "#E57000",
        "secondary": "#374151",
        "description": "Proxmox virtualization X emblem",
        "download_url": "https://www.proxmox.com/en/downloads",
    },
    {
        "id": "freedos",
        "name": "FreeDOS / MS-DOS",
        "family": "Utility",
        "label": "FREEDOS",
        "accent": "#1E3A8A",
        "secondary": "#60A5FA",
        "description": "Retro FreeDOS terminal badge",
        "download_url": "https://www.freedos.org/download/",
    },
    {
        "id": "rescue",
        "name": "Rescue / GParted / Clonezilla",
        "family": "Utility",
        "label": "RESCUE_DISK",
        "accent": "#F59E0B",
        "secondary": "#1F2937",
        "description": "System rescue & disk utility shield",
        "download_url": "https://gparted.org/download.php",
    },
    {
        "id": "android",
        "name": "Android-x86 / Bliss OS",
        "family": "Other",
        "label": "ANDROID_X86",
        "accent": "#3DDC84",
        "secondary": "#073042",
        "description": "Android bot emblem",
        "download_url": "https://www.android-x86.org/",
    },
    {
        "id": "steamos",
        "name": "SteamOS / Gaming",
        "family": "Other",
        "label": "STEAMOS",
        "accent": "#1B2838",
        "secondary": "#66C0F4",
        "description": "SteamOS gaming recovery badge",
        "download_url": "https://store.steampowered.com/steamos",
    },
    {
        "id": "bootforge",
        "name": "BootForge Default",
        "family": "Utility",
        "label": "BOOTFORGE",
        "accent": "#0EA5E9",
        "secondary": "#6366F1",
        "description": "BootForge anvil-disc emblem",
        "download_url": "",
    },
]


def _hex_rgb(h: str) -> Tuple[int, int, int]:
    h = h.lstrip("#")
    return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)


def _lerp_color(c1: Tuple[int, int, int], c2: Tuple[int, int, int], t: float) -> Tuple[int, int, int, int]:
    t = max(0.0, min(1.0, t))
    return (
        int(c1[0] + (c2[0] - c1[0]) * t),
        int(c1[1] + (c2[1] - c1[1]) * t),
        int(c1[2] + (c2[2] - c1[2]) * t),
        255,
    )


def _make_rounded_gradient_base(size: int, c1_hex: str, c2_hex: str, radius_ratio: float = 0.23, border_alpha: int = 75) -> Image.Image:
    """Create a super-sampled crisp rounded-squircle gradient canvas."""
    scale = 2
    s = size * scale
    grad = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    c1 = _hex_rgb(c1_hex)
    c2 = _hex_rgb(c2_hex)
    px = grad.load()
    for y in range(s):
        ty = y / max(1, s - 1)
        for x in range(s):
            tx = x / max(1, s - 1)
            t = 0.55 * ty + 0.45 * tx
            px[x, y] = _lerp_color(c1, c2, t)

    # Subtle top glossy highlight
    shine = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shine)
    sd.ellipse([-int(s * 0.15), -int(s * 0.45), int(s * 1.15), int(s * 0.52)], fill=(255, 255, 255, 42))
    grad = Image.alpha_composite(grad, shine)

    # Mask to rounded square with margin
    pad = int(s * 0.05)
    r = int((s - 2 * pad) * radius_ratio)
    mask = Image.new("L", (s, s), 0)
    md = ImageDraw.Draw(mask)
    md.rounded_rectangle([pad, pad, s - pad - 1, s - pad - 1], radius=r, fill=255)

    out = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    out.paste(grad, (0, 0), mask)

    # Soft inner rim
    rim = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    rd = ImageDraw.Draw(rim)
    rd.rounded_rectangle(
        [pad + 2, pad + 2, s - pad - 3, s - pad - 3],
        radius=r,
        outline=(255, 255, 255, border_alpha),
        width=max(2, s // 96),
    )
    out = Image.alpha_composite(out, rim)
    return out


def _load_font(size: int, bold: bool = True) -> ImageFont.ImageFont:
    candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf" if bold else r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arialbd.ttf" if bold else r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\consolab.ttf",
    ]
    for path in candidates:
        if os.path.exists(path):
            try:
                return ImageFont.truetype(path, size)
            except Exception:
                pass
    return ImageFont.load_default()


def _render_os_icon(os_id: str, size: int = 256) -> Image.Image:
    """Render a crisp 2x supersampled icon for the given OS ID, then downsample with LANCZOS."""
    s = size * 2
    img = None

    if os_id == "windows11":
        img = _make_rounded_gradient_base(size, "#0E1A2B", "#10325B", 0.24, 90)
        d = ImageDraw.Draw(img)
        cx, cy = s // 2, s // 2
        tile = int(s * 0.215)
        gap = int(s * 0.032)
        cr = int(s * 0.022)
        panes = [
            (cx - tile - gap // 2, cy - tile - gap // 2, "#57C7FF"),
            (cx + gap // 2, cy - tile - gap // 2, "#35A8FF"),
            (cx - tile - gap // 2, cy + gap // 2, "#2196F3"),
            (cx + gap // 2, cy + gap // 2, "#0078D4"),
        ]
        for x0, y0, col in panes:
            d.rounded_rectangle([x0, y0, x0 + tile, y0 + tile], radius=cr, fill=col)

    elif os_id == "windows10":
        img = _make_rounded_gradient_base(size, "#0A2540", "#0067B8", 0.22, 80)
        d = ImageDraw.Draw(img)
        # Perspective trapezoid 4-pane window
        left_top = [(0.23, 0.30), (0.47, 0.265), (0.47, 0.48), (0.23, 0.48)]
        right_top = [(0.505, 0.26), (0.79, 0.215), (0.79, 0.48), (0.505, 0.48)]
        left_bot = [(0.23, 0.52), (0.47, 0.52), (0.47, 0.735), (0.23, 0.70)]
        right_bot = [(0.505, 0.52), (0.79, 0.52), (0.79, 0.785), (0.505, 0.74)]
        for poly, col in [
            (left_top, "#67E8F9"),
            (right_top, "#38BDF8"),
            (left_bot, "#22D3EE"),
            (right_bot, "#E0F2FE"),
        ]:
            d.polygon([(int(x * s), int(y * s)) for x, y in poly], fill=col)

    elif os_id == "windows8":
        img = _make_rounded_gradient_base(size, "#006E5B", "#00B294", 0.14, 70)
        d = ImageDraw.Draw(img)
        left_top = [(0.24, 0.31), (0.47, 0.275), (0.47, 0.48), (0.24, 0.48)]
        right_top = [(0.51, 0.27), (0.78, 0.225), (0.78, 0.48), (0.51, 0.48)]
        left_bot = [(0.24, 0.52), (0.47, 0.52), (0.47, 0.725), (0.24, 0.69)]
        right_bot = [(0.51, 0.52), (0.78, 0.52), (0.78, 0.775), (0.51, 0.73)]
        for poly in (left_top, right_top, left_bot, right_bot):
            d.polygon([(int(x * s), int(y * s)) for x, y in poly], fill="#FFFFFF")

    elif os_id == "windows7":
        img = _make_rounded_gradient_base(size, "#16243A", "#2C4C78", 0.25, 95)
        d = ImageDraw.Draw(img)
        d.rounded_rectangle([int(s * 0.21), int(s * 0.22), int(s * 0.48), int(s * 0.48)], radius=int(s * 0.04), fill="#F25022")
        d.rounded_rectangle([int(s * 0.52), int(s * 0.22), int(s * 0.79), int(s * 0.48)], radius=int(s * 0.04), fill="#7FBA00")
        d.rounded_rectangle([int(s * 0.21), int(s * 0.52), int(s * 0.48), int(s * 0.78)], radius=int(s * 0.04), fill="#00A4EF")
        d.rounded_rectangle([int(s * 0.52), int(s * 0.52), int(s * 0.79), int(s * 0.78)], radius=int(s * 0.04), fill="#FFB900")
        # Crisp glossy highlight arc
        d.ellipse([int(s * 0.22), int(s * 0.14), int(s * 0.78), int(s * 0.48)], outline=(255, 255, 255, 70), width=int(s * 0.02))

    elif os_id == "windows_server":
        img = _make_rounded_gradient_base(size, "#0B192C", "#1E4E8C", 0.22, 85)
        d = ImageDraw.Draw(img)
        for i in range(3):
            y0 = int(s * (0.24 + i * 0.185))
            d.rounded_rectangle([int(s * 0.19), y0, int(s * 0.81), y0 + int(s * 0.135)], radius=int(s * 0.03), fill="#1D64B0", outline="#60A5FA", width=int(s * 0.012))
            d.ellipse([int(s * 0.24), y0 + int(s * 0.042), int(s * 0.295), y0 + int(s * 0.097)], fill="#38BDF8")
            d.ellipse([int(s * 0.325), y0 + int(s * 0.042), int(s * 0.38), y0 + int(s * 0.097)], fill="#4ADE80")
            for k in range(3):
                lx = int(s * (0.52 + k * 0.08))
                d.rounded_rectangle([lx, y0 + int(s * 0.048), lx + int(s * 0.045), y0 + int(s * 0.088)], radius=4, fill="#93C5FD")

    elif os_id == "windows_pe":
        img = _make_rounded_gradient_base(size, "#3B1D5E", "#6D28D9", 0.24, 85)
        d = ImageDraw.Draw(img)
        cx, cy = s // 2, s // 2
        tile = int(s * 0.175)
        gap = int(s * 0.026)
        for dx, dy in [(-tile - gap // 2, -tile - gap // 2), (gap // 2, -tile - gap // 2), (-tile - gap // 2, gap // 2), (gap // 2, gap // 2)]:
            d.rounded_rectangle([cx + dx, cy + dy - int(s * 0.03), cx + dx + tile, cy + dy + tile - int(s * 0.03)], radius=int(s * 0.022), fill="#DDD6FE")
        f = _load_font(int(s * 0.13), bold=True)
        d.text((cx, int(s * 0.78)), "PE", font=f, fill="#FFFFFF", anchor="mm")

    elif os_id == "ubuntu":
        img = _make_rounded_gradient_base(size, "#D94616", "#F1672A", 0.50, 95)
        d = ImageDraw.Draw(img)
        cx, cy = s // 2, s // 2
        r_out = int(s * 0.27)
        d.ellipse([cx - r_out, cy - r_out, cx + r_out, cy + r_out], outline="#FFFFFF", width=int(s * 0.068))
        # Gaps separating 3 arcs + 3 dots
        for deg in (0, 120, 240):
            rad = math.radians(deg)
            gx = cx + math.cos(rad) * r_out
            gy = cy + math.sin(rad) * r_out
            dot_r = int(s * 0.062)
            # Clear notch
            nx = cx + math.cos(rad + math.radians(60)) * r_out
            ny = cy + math.sin(rad + math.radians(60)) * r_out
            d.ellipse([nx - int(s * 0.042), ny - int(s * 0.042), nx + int(s * 0.042), ny + int(s * 0.042)], fill="#E3551E")
            # Outer dot with orange halo
            dx = cx + math.cos(rad) * (r_out + int(s * 0.015))
            dy = cy + math.sin(rad) * (r_out + int(s * 0.015))
            d.ellipse([dx - dot_r - 12, dy - dot_r - 12, dx + dot_r + 12, dy + dot_r + 12], fill="#E3551E")
            d.ellipse([dx - dot_r, dy - dot_r, dx + dot_r, dy + dot_r], fill="#FFFFFF")

    elif os_id == "fedora":
        img = _make_rounded_gradient_base(size, "#294172", "#3C6EB4", 0.50, 95)
        d = ImageDraw.Draw(img)
        d.ellipse([int(s * 0.17), int(s * 0.17), int(s * 0.83), int(s * 0.83)], fill="#51A2DA")
        d.rounded_rectangle([int(s * 0.17), int(s * 0.50), int(s * 0.50), int(s * 0.83)], radius=int(s * 0.06), fill="#51A2DA")
        f = _load_font(int(s * 0.54), bold=True)
        d.text((int(s * 0.53), int(s * 0.49)), "f", font=f, fill="#FFFFFF", anchor="mm")
        d.arc([int(s * 0.29), int(s * 0.45), int(s * 0.52), int(s * 0.68)], start=0, end=300, fill="#FFFFFF", width=int(s * 0.045))

    elif os_id == "debian":
        img = _make_rounded_gradient_base(size, "#8E0038", "#D70A53", 0.44, 90)
        d = ImageDraw.Draw(img)
        cx, cy = int(s * 0.50), int(s * 0.49)
        pts = []
        for i in range(180):
            t = i / 180.0
            angle = t * 4.5 * math.pi + 0.5
            rad = s * (0.04 + 0.28 * t)
            pts.append((cx + math.cos(angle) * rad, cy + math.sin(angle) * rad))
        for i in range(len(pts) - 1):
            w = int(s * (0.02 + 0.045 * (i / len(pts))))
            d.line([pts[i], pts[i + 1]], fill="#FFFFFF", width=w)
            x, y = pts[i]
            d.ellipse([x - w // 2, y - w // 2, x + w // 2, y + w // 2], fill="#FFFFFF")

    elif os_id == "linuxmint":
        img = _make_rounded_gradient_base(size, "#3F7D20", "#87CF3E", 0.28, 95)
        d = ImageDraw.Draw(img)
        d.rounded_rectangle([int(s * 0.20), int(s * 0.24), int(s * 0.80), int(s * 0.78)], radius=int(s * 0.14), outline="#FFFFFF", width=int(s * 0.055))
        f = _load_font(int(s * 0.36), bold=True)
        d.text((s // 2, int(s * 0.52)), "lm", font=f, fill="#FFFFFF", anchor="mm")

    elif os_id == "arch":
        img = _make_rounded_gradient_base(size, "#0B1D2A", "#1793D1", 0.24, 90)
        d = ImageDraw.Draw(img)
        peak = [(int(s * 0.50), int(s * 0.17)), (int(s * 0.79), int(s * 0.79)), (int(s * 0.21), int(s * 0.79))]
        d.polygon(peak, fill="#E0F2FE")
        # Arch doorway cutout
        d.pieslice([int(s * 0.40), int(s * 0.56), int(s * 0.60), int(s * 0.96)], start=180, end=360, fill="#115E8A")
        # Side notch
        d.polygon([(int(s * 0.44), int(s * 0.36)), (int(s * 0.50), int(s * 0.41)), (int(s * 0.42), int(s * 0.43))], fill="#115E8A")

    elif os_id == "kali":
        img = _make_rounded_gradient_base(size, "#0B1220", "#1D4ED8", 0.24, 95)
        d = ImageDraw.Draw(img)
        # Sleek Kali security shield emblem with sharp K monogram
        shield = [
            (int(s * 0.50), int(s * 0.16)),
            (int(s * 0.78), int(s * 0.27)),
            (int(s * 0.75), int(s * 0.58)),
            (int(s * 0.50), int(s * 0.84)),
            (int(s * 0.25), int(s * 0.58)),
            (int(s * 0.22), int(s * 0.27)),
        ]
        d.polygon(shield, fill="#0F172A", outline="#60A5FA", width=int(s * 0.025))
        # Sharp white 'K' + dragon-fin slash
        d.line([(int(s * 0.40), int(s * 0.34)), (int(s * 0.40), int(s * 0.66))], fill="#F8FAFC", width=int(s * 0.068))
        d.line([(int(s * 0.62), int(s * 0.34)), (int(s * 0.42), int(s * 0.50))], fill="#93C5FD", width=int(s * 0.062))
        d.line([(int(s * 0.42), int(s * 0.50)), (int(s * 0.64), int(s * 0.66))], fill="#F8FAFC", width=int(s * 0.062))

    elif os_id == "manjaro":
        img = _make_rounded_gradient_base(size, "#14532D", "#35BF5C", 0.22, 85)
        d = ImageDraw.Draw(img)
        d.rounded_rectangle([int(s * 0.22), int(s * 0.22), int(s * 0.57), int(s * 0.39)], radius=int(s * 0.02), fill="#FFFFFF")
        d.rounded_rectangle([int(s * 0.22), int(s * 0.42), int(s * 0.39), int(s * 0.78)], radius=int(s * 0.02), fill="#FFFFFF")
        d.rounded_rectangle([int(s * 0.42), int(s * 0.42), int(s * 0.58), int(s * 0.78)], radius=int(s * 0.02), fill="#FFFFFF")
        d.rounded_rectangle([int(s * 0.61), int(s * 0.22), int(s * 0.78), int(s * 0.78)], radius=int(s * 0.02), fill="#FFFFFF")

    elif os_id == "opensuse":
        img = _make_rounded_gradient_base(size, "#173F4F", "#73BA25", 0.42, 90)
        d = ImageDraw.Draw(img)
        d.ellipse([int(s * 0.22), int(s * 0.22), int(s * 0.78), int(s * 0.78)], outline="#FFFFFF", width=int(s * 0.055))
        d.arc([int(s * 0.32), int(s * 0.32), int(s * 0.68), int(s * 0.68)], start=20, end=270, fill="#FFFFFF", width=int(s * 0.05))
        d.ellipse([int(s * 0.55), int(s * 0.38), int(s * 0.66), int(s * 0.49)], fill="#FFFFFF")
        d.ellipse([int(s * 0.58), int(s * 0.41), int(s * 0.63), int(s * 0.46)], fill="#173F4F")

    elif os_id == "popos":
        img = _make_rounded_gradient_base(size, "#0E7490", "#48B9C7", 0.46, 95)
        d = ImageDraw.Draw(img)
        f = _load_font(int(s * 0.44), bold=True)
        d.text((int(s * 0.49), int(s * 0.45)), "P!", font=f, fill="#FFFFFF", anchor="mm")
        d.rounded_rectangle([int(s * 0.28), int(s * 0.70), int(s * 0.72), int(s * 0.76)], radius=int(s * 0.03), fill="#FAA41A")

    elif os_id == "rocky":
        img = _make_rounded_gradient_base(size, "#064E3B", "#10B981", 0.44, 90)
        d = ImageDraw.Draw(img)
        d.ellipse([int(s * 0.19), int(s * 0.19), int(s * 0.81), int(s * 0.81)], outline="#FFFFFF", width=int(s * 0.05))
        d.polygon([
            (int(s * 0.24), int(s * 0.66)),
            (int(s * 0.50), int(s * 0.34)),
            (int(s * 0.76), int(s * 0.66)),
            (int(s * 0.62), int(s * 0.73)),
            (int(s * 0.50), int(s * 0.52)),
            (int(s * 0.38), int(s * 0.73)),
        ], fill="#FFFFFF")

    elif os_id == "linux":
        img = _make_rounded_gradient_base(size, "#1E293B", "#475569", 0.30, 85)
        d = ImageDraw.Draw(img)
        # Clean stylized penguin emblem
        d.ellipse([int(s * 0.29), int(s * 0.25), int(s * 0.71), int(s * 0.79)], fill="#0F172A")
        d.ellipse([int(s * 0.35), int(s * 0.40), int(s * 0.65), int(s * 0.76)], fill="#F8FAFC")
        d.ellipse([int(s * 0.37), int(s * 0.19), int(s * 0.63), int(s * 0.45)], fill="#0F172A")
        # Eyes
        d.ellipse([int(s * 0.42), int(s * 0.28), int(s * 0.49), int(s * 0.36)], fill="#FFFFFF")
        d.ellipse([int(s * 0.51), int(s * 0.28), int(s * 0.58), int(s * 0.36)], fill="#FFFFFF")
        d.ellipse([int(s * 0.45), int(s * 0.30), int(s * 0.48), int(s * 0.34)], fill="#0F172A")
        d.ellipse([int(s * 0.52), int(s * 0.30), int(s * 0.55), int(s * 0.34)], fill="#0F172A")
        # Beak & feet
        d.polygon([(int(s * 0.45), int(s * 0.36)), (int(s * 0.55), int(s * 0.36)), (int(s * 0.50), int(s * 0.43))], fill="#FCC624")
        d.ellipse([int(s * 0.28), int(s * 0.72), int(s * 0.48), int(s * 0.82)], fill="#F59E0B")
        d.ellipse([int(s * 0.52), int(s * 0.72), int(s * 0.72), int(s * 0.82)], fill="#F59E0B")

    elif os_id == "macos":
        img = _make_rounded_gradient_base(size, "#1E293B", "#64748B", 0.24, 110)
        d = ImageDraw.Draw(img)
        # Modern metallic Finder-inspired dual-tone macOS squircle badge
        left_half = _make_rounded_gradient_base(int(size * 0.82), "#38BDF8", "#0284C7", 0.22, 60)
        pad = (s - left_half.width) // 2
        right_mask = Image.new("L", left_half.size, 0)
        rmd = ImageDraw.Draw(right_mask)
        rmd.rectangle([0, 0, left_half.width // 2, left_half.height], fill=255)
        img.paste(left_half, (pad, pad), Image.composite(left_half.split()[3], Image.new("L", left_half.size, 0), right_mask))
        # Right half light silver
        r_half = _make_rounded_gradient_base(int(size * 0.82), "#F1F5F9", "#CBD5E1", 0.22, 60)
        r_mask = Image.new("L", r_half.size, 0)
        ImageDraw.Draw(r_mask).rectangle([r_half.width // 2, 0, r_half.width, r_half.height], fill=255)
        img.paste(r_half, (pad, pad), Image.composite(r_half.split()[3], Image.new("L", r_half.size, 0), r_mask))
        # Crisp Finder smile & eyes
        d.rounded_rectangle([int(s * 0.34), int(s * 0.32), int(s * 0.39), int(s * 0.45)], radius=8, fill="#0F172A")
        d.rounded_rectangle([int(s * 0.61), int(s * 0.32), int(s * 0.66), int(s * 0.45)], radius=8, fill="#0F172A")
        d.arc([int(s * 0.28), int(s * 0.38), int(s * 0.72), int(s * 0.72)], start=18, end=162, fill="#0F172A", width=int(s * 0.036))

    elif os_id == "macos_sequoia":
        img = _make_rounded_gradient_base(size, "#3B82F6", "#9333EA", 0.24, 110)
        d = ImageDraw.Draw(img)
        # Clean macOS installer drive + arrow emblem
        d.rounded_rectangle([int(s * 0.22), int(s * 0.20), int(s * 0.78), int(s * 0.76)], radius=int(s * 0.09), outline="#FFFFFF", width=int(s * 0.04))
        d.line([(int(s * 0.50), int(s * 0.31)), (int(s * 0.50), int(s * 0.60))], fill="#FFFFFF", width=int(s * 0.055))
        d.polygon([(int(s * 0.36), int(s * 0.52)), (int(s * 0.64), int(s * 0.52)), (int(s * 0.50), int(s * 0.67))], fill="#FFFFFF")

    elif os_id == "chromeos":
        img = _make_rounded_gradient_base(size, "#FFFFFF", "#E2E8F0", 0.50, 90)
        d = ImageDraw.Draw(img)
        box = [int(s * 0.14), int(s * 0.14), int(s * 0.86), int(s * 0.86)]
        d.pieslice(box, start=210, end=330, fill="#EA4335")
        d.pieslice(box, start=330, end=90, fill="#FBBC05")
        d.pieslice(box, start=90, end=210, fill="#34A853")
        d.ellipse([int(s * 0.32), int(s * 0.32), int(s * 0.68), int(s * 0.68)], fill="#FFFFFF")
        d.ellipse([int(s * 0.37), int(s * 0.37), int(s * 0.63), int(s * 0.63)], fill="#4285F4")

    elif os_id == "freebsd":
        img = _make_rounded_gradient_base(size, "#7F1D1D", "#DC2626", 0.50, 95)
        d = ImageDraw.Draw(img)
        d.ellipse([int(s * 0.23), int(s * 0.28), int(s * 0.77), int(s * 0.82)], fill="#FFFFFF")
        d.polygon([(int(s * 0.22), int(s * 0.35)), (int(s * 0.38), int(s * 0.29)), (int(s * 0.20), int(s * 0.16))], fill="#FFFFFF")
        d.polygon([(int(s * 0.78), int(s * 0.35)), (int(s * 0.62), int(s * 0.29)), (int(s * 0.80), int(s * 0.16))], fill="#FFFFFF")
        f = _load_font(int(s * 0.24), bold=True)
        d.text((s // 2, int(s * 0.55)), "BSD", font=f, fill="#991B1B", anchor="mm")

    elif os_id == "proxmox":
        img = _make_rounded_gradient_base(size, "#1F2937", "#374151", 0.24, 90)
        d = ImageDraw.Draw(img)
        d.line([(int(s * 0.26), int(s * 0.28)), (int(s * 0.50), int(s * 0.50)), (int(s * 0.74), int(s * 0.28))], fill="#E57000", width=int(s * 0.085))
        d.line([(int(s * 0.26), int(s * 0.72)), (int(s * 0.50), int(s * 0.50)), (int(s * 0.74), int(s * 0.72))], fill="#E57000", width=int(s * 0.085))
        d.line([(int(s * 0.24), int(s * 0.50)), (int(s * 0.44), int(s * 0.50))], fill="#FFFFFF", width=int(s * 0.05))
        d.line([(int(s * 0.56), int(s * 0.50)), (int(s * 0.76), int(s * 0.50))], fill="#FFFFFF", width=int(s * 0.05))

    elif os_id == "freedos":
        img = _make_rounded_gradient_base(size, "#1E3A8A", "#2563EB", 0.18, 85)
        d = ImageDraw.Draw(img)
        f = _load_font(int(s * 0.29), bold=True)
        d.text((s // 2, int(s * 0.42)), "C:\\>", font=f, fill="#93C5FD", anchor="mm")
        f2 = _load_font(int(s * 0.15), bold=True)
        d.text((s // 2, int(s * 0.72)), "FreeDOS", font=f2, fill="#FFFFFF", anchor="mm")

    elif os_id == "rescue":
        img = _make_rounded_gradient_base(size, "#B45309", "#F59E0B", 0.25, 95)
        d = ImageDraw.Draw(img)
        d.rounded_rectangle([int(s * 0.42), int(s * 0.20), int(s * 0.58), int(s * 0.80)], radius=int(s * 0.03), fill="#FFFFFF")
        d.rounded_rectangle([int(s * 0.20), int(s * 0.42), int(s * 0.80), int(s * 0.58)], radius=int(s * 0.03), fill="#FFFFFF")

    elif os_id == "android":
        img = _make_rounded_gradient_base(size, "#073042", "#0F5132", 0.24, 85)
        d = ImageDraw.Draw(img)
        d.pieslice([int(s * 0.24), int(s * 0.30), int(s * 0.76), int(s * 0.82)], start=180, end=360, fill="#3DDC84")
        d.line([(int(s * 0.35), int(s * 0.36)), (int(s * 0.26), int(s * 0.22))], fill="#3DDC84", width=int(s * 0.04))
        d.line([(int(s * 0.65), int(s * 0.36)), (int(s * 0.74), int(s * 0.22))], fill="#3DDC84", width=int(s * 0.04))
        d.ellipse([int(s * 0.36), int(s * 0.41), int(s * 0.42), int(s * 0.47)], fill="#073042")
        d.ellipse([int(s * 0.58), int(s * 0.41), int(s * 0.64), int(s * 0.47)], fill="#073042")
        d.rounded_rectangle([int(s * 0.24), int(s * 0.58), int(s * 0.76), int(s * 0.76)], radius=int(s * 0.04), fill="#3DDC84")

    elif os_id == "steamos":
        img = _make_rounded_gradient_base(size, "#0F172A", "#1E3A5F", 0.46, 95)
        d = ImageDraw.Draw(img)
        d.ellipse([int(s * 0.50), int(s * 0.24), int(s * 0.78), int(s * 0.52)], outline="#66C0F4", width=int(s * 0.055))
        d.ellipse([int(s * 0.24), int(s * 0.52), int(s * 0.44), int(s * 0.72)], outline="#66C0F4", width=int(s * 0.048))
        d.line([(int(s * 0.39), int(s * 0.57)), (int(s * 0.56), int(s * 0.43))], fill="#E0F2FE", width=int(s * 0.075))
        d.ellipse([int(s * 0.58), int(s * 0.32), int(s * 0.70), int(s * 0.44)], fill="#E0F2FE")

    else:  # bootforge default emblem
        img = _make_rounded_gradient_base(size, "#0284C7", "#4F46E5", 0.24, 100)
        d = ImageDraw.Draw(img)
        # Optical disc + lightning bolt / boot arrow
        d.ellipse([int(s * 0.19), int(s * 0.19), int(s * 0.81), int(s * 0.81)], outline="#E0F2FE", width=int(s * 0.05))
        d.ellipse([int(s * 0.41), int(s * 0.41), int(s * 0.59), int(s * 0.59)], outline="#BAE6FD", width=int(s * 0.032))
        d.polygon([
            (int(s * 0.55), int(s * 0.19)),
            (int(s * 0.35), int(s * 0.53)),
            (int(s * 0.50), int(s * 0.53)),
            (int(s * 0.44), int(s * 0.82)),
            (int(s * 0.67), int(s * 0.46)),
            (int(s * 0.52), int(s * 0.46)),
        ], fill="#FFFFFF")

    return img.resize((size, size), Image.LANCZOS)


def save_multi_res_ico(img: Image.Image, out_ico: Path):
    """Save a Pillow RGBA image as a crisp multi-resolution Windows .ico (256..16 px)."""
    out_ico.parent.mkdir(parents=True, exist_ok=True)
    rgba = img.convert("RGBA")
    # Center-crop or pad into square
    w, h = rgba.size
    if w != h:
        side = max(w, h)
        sq = Image.new("RGBA", (side, side), (0, 0, 0, 0))
        sq.paste(rgba, ((side - w) // 2, (side - h) // 2))
        rgba = sq
    base = rgba.resize((256, 256), Image.LANCZOS)
    sizes = [(sz, sz) for sz in ICON_SIZES]
    base.save(str(out_ico), format="ICO", sizes=sizes)


def ensure_all_os_icons(force: bool = False) -> Path:
    """Ensure all catalog OS .ico and .png preview files plus app.ico exist."""
    idir = icons_dir()
    idir.mkdir(parents=True, exist_ok=True)
    for item in OS_CATALOG:
        oid = item["id"]
        ico_path = idir / f"{oid}.ico"
        png_path = idir / f"{oid}.png"
        if force or not ico_path.exists() or not png_path.exists():
            rendered = _render_os_icon(oid, 256)
            save_multi_res_ico(rendered, ico_path)
            rendered.resize((128, 128), Image.LANCZOS).save(str(png_path), format="PNG")

    app_ico = idir.parent / "app.ico"
    if force or not app_ico.exists():
        save_multi_res_ico(_render_os_icon("bootforge", 256), app_ico)

    catalog_path = idir / "catalog.json"
    catalog_path.write_text(json.dumps(OS_CATALOG, indent=2), encoding="utf-8")
    return idir


def get_os_catalog_with_paths() -> List[Dict]:
    ensure_all_os_icons(force=False)
    idir = icons_dir()
    result = []
    for item in OS_CATALOG:
        entry = dict(item)
        entry["ico_path"] = str(idir / f"{item['id']}.ico")
        entry["png_path"] = str(idir / f"{item['id']}.png")
        result.append(entry)
    return result


def get_icon_path(os_id: str) -> Path:
    ensure_all_os_icons(force=False)
    p = icons_dir() / f"{os_id}.ico"
    if p.exists():
        return p
    return icons_dir() / "bootforge.ico"


def convert_image_to_ico(src_image: Path, out_ico: Path) -> Path:
    """Convert PNG/JPG/BMP/WEBP/ICO file to a valid multi-resolution Windows .ico."""
    src_image = Path(src_image)
    out_ico = Path(out_ico)
    out_ico.parent.mkdir(parents=True, exist_ok=True)
    if src_image.suffix.lower() == ".ico":
        # Validate and copy (or re-save cleanly if Pillow can read it)
        try:
            with Image.open(src_image) as im:
                save_multi_res_ico(im, out_ico)
            return out_ico
        except Exception:
            out_ico.write_bytes(src_image.read_bytes())
            return out_ico
    with Image.open(src_image) as im:
        save_multi_res_ico(im, out_ico)
    return out_ico


def extract_icon_from_pe(pe_path: Path, out_ico: Path) -> bool:
    """Extract the highest-resolution icon embedded in a Windows .exe / .dll using PrivateExtractIconsW."""
    if os.name != "nt" or not Path(pe_path).exists():
        return False
    try:
        from ctypes import wintypes
        user32 = ctypes.windll.user32
        gdi32 = ctypes.windll.gdi32

        user32.PrivateExtractIconsW.argtypes = [
            wintypes.LPCWSTR, ctypes.c_int, ctypes.c_int, ctypes.c_int,
            ctypes.POINTER(wintypes.HICON), ctypes.POINTER(wintypes.UINT),
            wintypes.UINT, wintypes.UINT,
        ]
        user32.PrivateExtractIconsW.restype = wintypes.UINT
        user32.GetIconInfo.argtypes = [wintypes.HICON, ctypes.c_void_p]
        user32.GetIconInfo.restype = wintypes.BOOL
        user32.GetDC.argtypes = [wintypes.HWND]
        user32.GetDC.restype = wintypes.HDC
        user32.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
        user32.DestroyIcon.argtypes = [wintypes.HICON]
        gdi32.DeleteObject.argtypes = [wintypes.HGDIOBJ]
        gdi32.GetObjectW.argtypes = [wintypes.HGDIOBJ, ctypes.c_int, ctypes.c_void_p]
        gdi32.GetObjectW.restype = ctypes.c_int
        gdi32.GetDIBits.argtypes = [
            wintypes.HDC, wintypes.HBITMAP, wintypes.UINT, wintypes.UINT,
            ctypes.c_void_p, ctypes.c_void_p, wintypes.UINT,
        ]
        gdi32.GetDIBits.restype = ctypes.c_int

        phicon = (wintypes.HICON * 1)()
        piconid = (wintypes.UINT * 1)()
        n = user32.PrivateExtractIconsW(str(pe_path), 0, 256, 256, phicon, piconid, 1, 0)
        if n <= 0 or not phicon[0]:
            return False
        hicon = phicon[0]
        try:
            class ICONINFO(ctypes.Structure):
                _fields_ = [
                    ("fIcon", wintypes.BOOL),
                    ("xHotspot", wintypes.DWORD),
                    ("yHotspot", wintypes.DWORD),
                    ("hbmMask", wintypes.HBITMAP),
                    ("hbmColor", wintypes.HBITMAP),
                ]

            class BITMAP(ctypes.Structure):
                _fields_ = [
                    ("bmType", wintypes.LONG),
                    ("bmWidth", wintypes.LONG),
                    ("bmHeight", wintypes.LONG),
                    ("bmWidthBytes", wintypes.LONG),
                    ("bmPlanes", wintypes.WORD),
                    ("bmBitsPixel", wintypes.WORD),
                    ("bmBits", ctypes.c_void_p),
                ]

            class BITMAPINFOHEADER(ctypes.Structure):
                _fields_ = [
                    ("biSize", ctypes.c_uint32),
                    ("biWidth", ctypes.c_int32),
                    ("biHeight", ctypes.c_int32),
                    ("biPlanes", ctypes.c_uint16),
                    ("biBitCount", ctypes.c_uint16),
                    ("biCompression", ctypes.c_uint32),
                    ("biSizeImage", ctypes.c_uint32),
                    ("biXPelsPerMeter", ctypes.c_int32),
                    ("biYPelsPerMeter", ctypes.c_int32),
                    ("biClrUsed", ctypes.c_uint32),
                    ("biClrImportant", ctypes.c_uint32),
                ]

            info = ICONINFO()
            if not user32.GetIconInfo(hicon, ctypes.byref(info)):
                return False
            if not info.hbmColor:
                if info.hbmMask:
                    gdi32.DeleteObject(info.hbmMask)
                return False
            bm = BITMAP()
            gdi32.GetObjectW(info.hbmColor, ctypes.sizeof(BITMAP), ctypes.byref(bm))
            w, h = int(bm.bmWidth) or 256, int(bm.bmHeight) or 256
            hdc = user32.GetDC(None)
            bih = BITMAPINFOHEADER()
            bih.biSize = ctypes.sizeof(BITMAPINFOHEADER)
            bih.biWidth = w
            bih.biHeight = -h  # top-down
            bih.biPlanes = 1
            bih.biBitCount = 32
            bih.biCompression = 0
            buf = ctypes.create_string_buffer(w * h * 4)
            got = gdi32.GetDIBits(hdc, info.hbmColor, 0, h, buf, ctypes.byref(bih), 0)
            user32.ReleaseDC(None, hdc)
            gdi32.DeleteObject(info.hbmColor)
            if info.hbmMask:
                gdi32.DeleteObject(info.hbmMask)
            if got == 0:
                return False
            img = Image.frombuffer("RGBA", (w, h), buf.raw, "raw", "BGRA", 0, 1).copy()
            # If alpha channel is entirely zero (legacy 24-bit icon), make opaque
            if img.getextrema()[3][1] == 0:
                img.putalpha(255)
            save_multi_res_ico(img, Path(out_ico))
            return True
        finally:
            user32.DestroyIcon(hicon)
    except Exception:
        return False


def build_autorun_inf(label: str, icon_filename: str = "bootforge_os.ico", open_exe: str = "") -> str:
    """Build standard Windows autorun.inf content for USB/CD/DVD/ISO icons & labels."""
    clean_label = (label or "BOOTFORGE").strip()
    lines = [
        "[autorun]",
        f"icon={icon_filename}",
        f"label={clean_label}",
    ]
    if open_exe:
        lines.append(f"open={open_exe}")
    lines.append("")
    return "\r\n".join(lines)


def _set_windows_file_attrs(path: Path, hidden: bool = True, system: bool = False, readonly: bool = False):
    if os.name != "nt":
        return
    FILE_ATTRIBUTE_READONLY = 0x01
    FILE_ATTRIBUTE_HIDDEN = 0x02
    FILE_ATTRIBUTE_SYSTEM = 0x04
    FILE_ATTRIBUTE_NORMAL = 0x80
    attrs = 0
    if readonly:
        attrs |= FILE_ATTRIBUTE_READONLY
    if hidden:
        attrs |= FILE_ATTRIBUTE_HIDDEN
    if system:
        attrs |= FILE_ATTRIBUTE_SYSTEM
    if attrs == 0:
        attrs = FILE_ATTRIBUTE_NORMAL
    try:
        ctypes.windll.kernel32.SetFileAttributesW(str(path), attrs)
    except Exception:
        pass


def apply_icon_to_directory(
    target_dir: Path,
    os_id: str,
    label: str = "",
    custom_icon_path: Optional[Path] = None,
    open_exe: str = "",
    hide_files: bool = True,
) -> Tuple[Path, Path]:
    """Copy OS icon (.ico) and write autorun.inf into a USB drive root or ISO staging directory."""
    target_dir = Path(target_dir)
    target_dir.mkdir(parents=True, exist_ok=True)
    icon_name = "bootforge_os.ico"
    ico_dest = target_dir / icon_name
    autorun_dest = target_dir / "autorun.inf"

    # Remove old hidden/read-only flags before overwriting
    for existing in (ico_dest, autorun_dest):
        if existing.exists():
            _set_windows_file_attrs(existing, hidden=False, system=False, readonly=False)

    if custom_icon_path and Path(custom_icon_path).exists():
        convert_image_to_ico(Path(custom_icon_path), ico_dest)
    else:
        src_ico = get_icon_path(os_id)
        ico_dest.write_bytes(src_ico.read_bytes())

    eff_label = label.strip() if label else next((x["name"] for x in OS_CATALOG if x["id"] == os_id), "Bootable Media")
    autorun_text = build_autorun_inf(eff_label, icon_filename=icon_name, open_exe=open_exe)
    autorun_dest.write_bytes(autorun_text.encode("utf-8"))

    if hide_files:
        _set_windows_file_attrs(ico_dest, hidden=True, system=False, readonly=True)
        _set_windows_file_attrs(autorun_dest, hidden=True, system=False, readonly=True)

    return ico_dest, autorun_dest


def apply_drive_registry_icon(drive_letter: str, ico_path: Path, label: str = "") -> Tuple[bool, str]:
    """Optionally register a drive icon & label under HKLM Explorer DriveIcons (requires Admin)."""
    if os.name != "nt":
        return False, "Windows only"
    if not is_admin():
        return False, "Administrator privileges required for local DriveIcons registry entry."
    letter = drive_letter.strip().rstrip("\\:").upper()[:1]
    if not letter or not letter.isalpha():
        return False, f"Invalid drive letter: {drive_letter}"
    import winreg
    base = rf"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\DriveIcons\{letter}"
    try:
        with winreg.CreateKeyEx(winreg.HKEY_LOCAL_MACHINE, base + r"\DefaultIcon", 0, winreg.KEY_SET_VALUE) as k:
            winreg.SetValueEx(k, "", 0, winreg.REG_SZ, f"{ico_path},0")
        if label:
            with winreg.CreateKeyEx(winreg.HKEY_LOCAL_MACHINE, base + r"\DefaultLabel", 0, winreg.KEY_SET_VALUE) as k:
                winreg.SetValueEx(k, "", 0, winreg.REG_SZ, label)
        # Notify Windows Shell to refresh icons
        ctypes.windll.shell32.SHChangeNotify(0x08000000, 0x0000, None, None)
        return True, f"Registered Windows Explorer icon for {letter}:"
    except Exception as ex:
        return False, str(ex)


def set_volume_label_win32(drive_letter: str, label: str, filesystem: str = "NTFS") -> Tuple[bool, str]:
    """Set volume label using Win32 SetVolumeLabelW."""
    if os.name != "nt":
        return False, "Windows only"
    letter = drive_letter.strip().rstrip("\\:").upper()[:1]
    if not letter:
        return False, "Missing drive letter"
    clean = sanitize_volume_label(label, filesystem=filesystem)
    try:
        ok = ctypes.windll.kernel32.SetVolumeLabelW(f"{letter}:\\", clean)
        if ok:
            return True, f"Volume label set to '{clean}'."
        err = ctypes.GetLastError()
        return False, f"SetVolumeLabelW failed (WinError {err})."
    except Exception as ex:
        return False, str(ex)
