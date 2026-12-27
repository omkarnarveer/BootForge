"""Rufus-style Windows User Experience (WUE) customization:
- Generates valid Microsoft autounattend.xml (Windows 11/10)
  * Bypass TPM 2.0, Secure Boot, 4GB+ RAM, CPU, and Storage checks (LabConfig)
  * Remove Microsoft online account requirement (BypassNRO + HideOnlineAccountScreens)
  * Create local Administrator account with custom username
  * Disable data collection / privacy telemetry prompts
  * Disable automatic BitLocker device encryption (PreventDeviceEncryption)
  * Mirror host PC regional locale/timezone/keyboard settings
  * Skip EULA & Wireless prompts
- DISM helpers: get WIM/ESD editions, split >4GB install.wim for FAT32, apply Windows To Go image + bcdboot.
"""

import locale
import os
import re
import shutil
import threading
import xml.sax.saxutils as sax
from pathlib import Path
from typing import Callable, Dict, List, Optional

from .utils import run_cmd, run_powershell


def detect_host_regional() -> Dict[str, str]:
    """Read current Windows UI culture and timezone for WUE regional mirroring."""
    culture = "en-US"
    tz = "UTC"
    if os.name == "nt":
        code, out, _ = run_powershell("(Get-Culture).Name + '|' + (Get-TimeZone).Id", timeout=10)
        if code == 0 and "|" in out:
            parts = out.strip().splitlines()[-1].split("|", 1)
            if parts[0].strip():
                culture = parts[0].strip()
            if len(parts) > 1 and parts[1].strip():
                tz = parts[1].strip()
    else:
        loc = locale.getdefaultlocale()[0]
        if loc:
            culture = loc.replace("_", "-")
    return {"culture": culture, "timezone": tz}


def generate_autounattend_xml(options: Dict) -> str:
    """Build a clean, valid Windows 10/11 autounattend.xml implementing Rufus WUE options."""
    bypass_hw = bool(options.get("bypass_tpm_ram_sb", False))
    bypass_nro = bool(options.get("bypass_online_account", False))
    create_local = bool(options.get("create_local_account", False))
    username = re.sub(r'[\\/:*?"<>|+=;,[\]]', "", str(options.get("local_username", "User") or "User")).strip()[:20] or "User"
    disable_telemetry = bool(options.get("disable_telemetry", False))
    disable_bitlocker = bool(options.get("disable_bitlocker", False))
    regional_host = bool(options.get("regional_from_host", False))
    skip_eula = bool(options.get("skip_eula", False))
    skip_dual_part = bool(options.get("skip_privacy_wireless", False)) or disable_telemetry

    esc_user = sax.escape(username)
    host_reg = detect_host_regional() if regional_host else {"culture": "en-US", "timezone": "UTC"}
    esc_culture = sax.escape(host_reg["culture"])
    esc_tz = sax.escape(host_reg["timezone"])

    # Collect windowsPE RunSynchronous commands
    pe_cmds = []
    order = 1
    if bypass_hw:
        for key in ("BypassTPMCheck", "BypassSecureBootCheck", "BypassRAMCheck", "BypassCPUCheck", "BypassStorageCheck"):
            pe_cmds.append(
                f"""        <RunSynchronousCommand wcm:action="add">
          <Order>{order}</Order>
          <Path>reg add HKLM\\SYSTEM\\Setup\\LabConfig /v {key} /t REG_DWORD /d 1 /f</Path>
        </RunSynchronousCommand>"""
            )
            order += 1

    pe_block = ""
    if pe_cmds or skip_eula or regional_host:
        reg_pe = ""
        if regional_host:
            reg_pe = f"""      <SetupUILanguage>
        <UILanguage>{esc_culture}</UILanguage>
      </SetupUILanguage>
      <InputLocale>{esc_culture}</InputLocale>
      <SystemLocale>{esc_culture}</SystemLocale>
      <UILanguage>{esc_culture}</UILanguage>
      <UserLocale>{esc_culture}</UserLocale>
"""
        eula_pe = ""
        if skip_eula:
            eula_pe = """      <UserData>
        <AcceptEula>true</AcceptEula>
      </UserData>
"""
        run_sync_pe = ""
        if pe_cmds:
            run_sync_pe = "      <RunSynchronous>\n" + "\n".join(pe_cmds) + "\n      </RunSynchronous>\n"
        default_ui_lang = "      <SetupUILanguage><UILanguage>en-US</UILanguage></SetupUILanguage>\n"
        pe_block = f"""  <settings pass="windowsPE">
    <component name="Microsoft-Windows-International-Core-WinPE" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
{reg_pe if reg_pe else default_ui_lang}    </component>
    <component name="Microsoft-Windows-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
{eula_pe}{run_sync_pe}    </component>
  </settings>
"""

    # Collect specialize commands (BypassNRO, BitLocker disable, telemetry policy)
    spec_cmds = []
    s_order = 1
    if bypass_nro or create_local:
        spec_cmds.append(
            f"""        <RunSynchronousCommand wcm:action="add">
          <Order>{s_order}</Order>
          <Path>reg add HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OOBE /v BypassNRO /t REG_DWORD /d 1 /f</Path>
        </RunSynchronousCommand>"""
        )
        s_order += 1
    if disable_bitlocker:
        spec_cmds.append(
            f"""        <RunSynchronousCommand wcm:action="add">
          <Order>{s_order}</Order>
          <Path>reg add HKLM\\SYSTEM\\CurrentControlSet\\Control\\BitLocker /v PreventDeviceEncryption /t REG_DWORD /d 1 /f</Path>
        </RunSynchronousCommand>"""
        )
        s_order += 1
    if disable_telemetry:
        spec_cmds.append(
            f"""        <RunSynchronousCommand wcm:action="add">
          <Order>{s_order}</Order>
          <Path>reg add HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection /v AllowTelemetry /t REG_DWORD /d 0 /f</Path>
        </RunSynchronousCommand>"""
        )
        s_order += 1

    spec_block = ""
    if spec_cmds or regional_host:
        deploy_comp = ""
        if spec_cmds:
            deploy_comp = f"""    <component name="Microsoft-Windows-Deployment" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <RunSynchronous>
{chr(10).join(spec_cmds)}
      </RunSynchronous>
    </component>
"""
        tz_comp = ""
        if regional_host:
            tz_comp = f"""    <component name="Microsoft-Windows-Shell-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <TimeZone>{esc_tz}</TimeZone>
    </component>
"""
        spec_block = f"""  <settings pass="specialize">
{deploy_comp}{tz_comp}  </settings>
"""

    # oobeSystem pass
    oobe_flags = []
    if skip_eula:
        oobe_flags.append("        <HideEULAPage>true</HideEULAPage>")
    if bypass_nro or create_local:
        oobe_flags.append("        <HideOnlineAccountScreens>true</HideOnlineAccountScreens>")
    if skip_dual_part:
        oobe_flags.append("        <HideWirelessSetupInOOBE>true</HideWirelessSetupInOOBE>")
        oobe_flags.append("        <ProtectYourPC>3</ProtectYourPC>")

    accounts_xml = ""
    if create_local:
        accounts_xml = f"""      <UserAccounts>
        <LocalAccounts>
          <LocalAccount wcm:action="add">
            <Name>{esc_user}</Name>
            <Group>Administrators</Group>
            <Password>
              <Value></Value>
              <PlainText>true</PlainText>
            </Password>
          </LocalAccount>
        </LocalAccounts>
      </UserAccounts>
"""

    oobe_xml = ""
    if oobe_flags:
        oobe_xml = "      <OOBE>\n" + "\n".join(oobe_flags) + "\n      </OOBE>\n"

    oobe_block = ""
    if oobe_xml or accounts_xml:
        oobe_block = f"""  <settings pass="oobeSystem">
    <component name="Microsoft-Windows-Shell-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
{oobe_xml}{accounts_xml}    </component>
  </settings>
"""

    xml = f"""<?xml version="1.0" encoding="utf-8"?>
<unattend xmlns="urn:schemas-microsoft-com:unattend" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State">
{pe_block}{spec_block}{oobe_block}</unattend>
"""
    return xml


def apply_wue_to_usb(usb_root: Path, options: Dict, on_log: Optional[Callable[[str], None]] = None) -> Optional[Path]:
    """Write autounattend.xml to USB root and sources/$OEM$/$$/Panther/unattend.xml."""
    any_enabled = any(
        bool(options.get(k))
        for k in (
            "bypass_tpm_ram_sb",
            "bypass_online_account",
            "create_local_account",
            "disable_telemetry",
            "disable_bitlocker",
            "regional_from_host",
            "skip_eula",
        )
    )
    if not any_enabled:
        return None
    xml = generate_autounattend_xml(options)
    root = Path(usb_root)
    out_root = root / "autounattend.xml"
    out_root.write_text(xml, encoding="utf-8")
    panther = root / "sources" / "$OEM$" / "$$" / "Panther"
    try:
        panther.mkdir(parents=True, exist_ok=True)
        (panther / "unattend.xml").write_text(xml, encoding="utf-8")
    except Exception:
        pass
    if on_log:
        on_log(f"Applied Windows User Experience customization -> {out_root}")
    return out_root


def get_wim_editions(wim_path: Path) -> List[Dict]:
    """List Windows editions inside install.wim / install.esd using DISM."""
    dism = shutil.which("dism.exe") or shutil.which("Dism.exe")
    if not dism or not Path(wim_path).exists():
        return []
    code, out, err = run_cmd([dism, "/Get-WimInfo", f"/WimFile:{wim_path}"], timeout=60)
    if code != 0:
        return []
    editions = []
    cur = {}
    for line in out.splitlines():
        m_idx = re.match(r"^\s*Index\s*:\s*(\d+)", line, re.IGNORECASE)
        m_name = re.match(r"^\s*Name\s*:\s*(.+)", line, re.IGNORECASE)
        m_desc = re.match(r"^\s*Description\s*:\s*(.+)", line, re.IGNORECASE)
        m_sz = re.match(r"^\s*Size\s*:\s*(.+)", line, re.IGNORECASE)
        if m_idx:
            if cur:
                editions.append(cur)
            cur = {"index": int(m_idx.group(1)), "name": "", "description": "", "size": ""}
        elif m_name and cur:
            cur["name"] = m_name.group(1).strip()
        elif m_desc and cur:
            cur["description"] = m_desc.group(1).strip()
        elif m_sz and cur:
            cur["size"] = m_sz.group(1).strip()
    if cur:
        editions.append(cur)
    return editions


def split_install_wim_for_fat32(
    src_wim: Path,
    dest_dir: Path,
    chunk_mb: int = 3800,
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Path:
    """Split >4 GB install.wim into FAT32-safe install.swm chunks via DISM /Split-Image."""
    dism = shutil.which("dism.exe") or shutil.which("Dism.exe")
    if not dism:
        raise RuntimeError("DISM.exe not available to split install.wim.")
    dest_dir = Path(dest_dir)
    dest_dir.mkdir(parents=True, exist_ok=True)
    swm_path = dest_dir / "install.swm"
    if on_log:
        on_log(f"Splitting {src_wim.name} into {chunk_mb} MB .swm chunks for FAT32 UEFI compatibility...")
    code, out, err = run_cmd(
        [dism, "/Split-Image", f"/ImageFile:{src_wim}", f"/SWMFile:{swm_path}", f"/FileSize:{int(chunk_mb)}"],
        on_line=on_log,
        cancel_event=cancel_event,
        timeout=3600,
    )
    if code != 0:
        raise RuntimeError(f"DISM /Split-Image failed (code {code}): {err or out}")
    return swm_path


def deploy_windows_to_go(
    wim_path: Path,
    image_index: int,
    target_root: Path,
    efi_root: Optional[Path] = None,
    firmware: str = "ALL",
    on_log: Optional[Callable[[str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> Dict:
    """Apply a portable Windows To Go installation to a USB drive using DISM + BCDBoot."""
    dism = shutil.which("dism.exe") or shutil.which("Dism.exe")
    bcdboot = shutil.which("bcdboot.exe")
    if not dism or not bcdboot:
        raise RuntimeError("DISM and bcdboot.exe are required for Windows To Go deployment.")

    target = str(Path(target_root)).rstrip("\\")
    if on_log:
        on_log(f"Applying Windows image index {image_index} from {wim_path} to {target}\\ (this can take several minutes)...")
    code, out, err = run_cmd(
        [dism, "/Apply-Image", f"/ImageFile:{wim_path}", f"/Index:{int(image_index)}", f"/ApplyDir:{target}\\"],
        on_line=on_log,
        cancel_event=cancel_event,
        timeout=7200,
    )
    if code != 0:
        raise RuntimeError(f"DISM /Apply-Image failed (code {code}): {err or out}")

    boot_target = (str(efi_root).rstrip("\\") if efi_root else target)
    fw = firmware.upper() if firmware.upper() in ("BIOS", "UEFI", "ALL") else "ALL"
    if on_log:
        on_log(f"Installing boot files via bcdboot ({fw}) to {boot_target}...")
    bcode, bout, berr = run_cmd(
        [bcdboot, f"{target}\\Windows", "/s", boot_target, "/f", fw],
        on_line=on_log,
        cancel_event=cancel_event,
        timeout=180,
    )
    if bcode != 0:
        raise RuntimeError(f"bcdboot failed (code {bcode}): {berr or bout}")
    return {"applied_to": target + "\\", "boot_target": boot_target, "firmware": fw, "index": image_index}
