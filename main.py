"""BootForge Desktop Entry Point — Windows Bootable USB, ISO, CD/DVD Suite."""

import os
import sys
from pathlib import Path

# Ensure package imports work when invoked directly or bundled
ROOT_DIR = Path(__file__).resolve().parent
if str(ROOT_DIR) not in sys.path:
    sys.path.insert(0, str(ROOT_DIR))

from bootforge.api import BootForgeAPI
from bootforge.os_icons import ensure_all_os_icons
from bootforge.utils import APP_NAME, app_base_dir


def main():
    ensure_all_os_icons(force=False)
    ui_index = app_base_dir() / "ui" / "index.html"
    if not ui_index.exists():
        raise FileNotFoundError(f"UI assets not found at {ui_index}")

    import webview

    api = BootForgeAPI()
    window = webview.create_window(
        title=f"{APP_NAME} — Bootable Media & Partition Studio",
        url=str(ui_index.resolve().as_uri()),
        js_api=api,
        width=1220,
        height=740,
        min_size=(940, 620),
        background_color="#0c0e14",
    )
    api.attach_window(window)

    app_icon = app_base_dir() / "assets" / "app.ico"
    icon_arg = str(app_icon) if app_icon.exists() else None
    try:
        webview.start(gui="edgechromium", debug=False, icon=icon_arg)
    except TypeError:
        webview.start(gui="edgechromium", debug=False)


if __name__ == "__main__":
    main()
