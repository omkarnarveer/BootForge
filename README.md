# BootForge

![Version](https://img.shields.io/badge/version-1.0.0-0969da)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078d4)
![Rust](https://img.shields.io/badge/Rust-zero%20external%20crates-dea584)
![C++](https://img.shields.io/badge/C%2B%2B-17%20IMAPI2%20COM-00599c)
![License](https://img.shields.io/badge/license-MIT-2ea043)

**BootForge** is a lightweight (~2.3 MB), single-file portable Windows application written in **Rust**, **C++17**, and native **Win32 API** (Common Controls v6, `PerMonitorV2` DPI) for creating bootable USB drives, ISOs, CDs, and DVDs — complete with official OS drive icons, Universal BIOS/UEFI/Secure Boot mode, Rufus-style Windows customization, and clean USB restore tools.

> **Elevation:** Release builds embed a `requireAdministrator` UAC manifest (just like Rufus) for direct physical disk access, volume locking, and `IMAPI2` burning, with strict interlocks blocking writes to the Windows OS disk and internal fixed drives.

---

## Features

### Bootable USB Creation (`rust_bootforge/`)
- **Universal Boot Mode (`Universal` 1-click preset):** Configures **`MBR` + `BIOS or UEFI` + `FAT32`** on a single clean partition for legacy BIOS, UEFI-CSM, and modern UEFI Class 3 + **Secure Boot** PCs.
- **Multi-Index WIM/ESD Auto-Split:** Queries every edition/index inside `install.esd` (`DISM /Get-WimInfo`), exports all indexes to `.wim`, and splits into FAT32-safe `install.swm` chunks (`3800 MB`) with live DISM percentage tracking.
- **Windows 7 UEFI x64 Fix:** Extracts `Windows\Boot\EFI\bootmgfw.efi` from `install.wim` to `EFI\BOOT\BOOTX64.EFI` when missing.
- **Pre-Flash Secure Boot & Signature Check:** Inspects `EFI\BOOT\BOOTX64.EFI`, `shimx64.efi`, `BOOTIA32.EFI`, and `BOOTAA64.EFI` via Windows Authenticode (`MS UEFI CA 2023`, `MS PCA 2011`, `Linux Signed Shim`, or `Unsigned`).
- **Live Compatibility Matrix Badge:** Real-time color-coded readiness indicator (`BIOS: ✓  UEFI: ✓  Secure Boot: ✓`) reacting immediately to ISO, scheme, target system, and filesystem changes.
- **Post-Flash Boot Integrity Verifier:** Checks Sector 0 MBR (`0x55AA` + active `0x80` flag) or GPT CRC32, legacy BIOS loader, UEFI bootloader + Authenticode signature, `EFI\Microsoft\Boot\BCD`, split `.swm` files, and `autorun.inf`.
- **MBR with BIOS ID (`0x80`–`0x8F`):** Pure-Rust 90-byte 16-bit x86 real-mode MBR bootstrap patching `DL` to the chosen drive ID while preserving the disk signature, partition table, and `0x55AA` (applied after `bootsect.exe`).
- **VDS-Safe Partitioning & Fallback:** Automatically starts/settles Windows Virtual Disk Service (`vds`), retries `diskpart` on cold-start `0x80042401`, and falls back to a direct pure-Rust Win32 raw MBR/GPT partitioner + `format.com` if `diskpart`/VDS fails.
- **Clean & Restore Normal Single-Partition USB:** Wipes multi-partition bootable drives and restores them to one clean partition for everyday use — lets you choose **MBR / GPT**, **FAT32 / NTFS / exFAT / UDF / ReFS**, and **Volume label**.
- **Rufus Windows User Experience (`autounattend.xml`):** Bypass TPM/Secure Boot/RAM, bypass online Microsoft account (`BypassNRO`), create local account, match regional settings, disable telemetry/BitLocker (preserves existing ISO `autounattend.xml` such as Tiny11 unless override is checked).
- **Windows To Go** (`DISM /Apply-Image` + `bcdboot`) and **Linux Live Persistence** (pure-Rust `ext2` builder generating `casper-rw` or `persistence` with `/ union\n`).
- **High-Speed I/O:** 8 MB double-buffered raw DD flashing with simultaneous SHA-256 readback verification, hybrid 8-thread + 8 MB double-buffered file copy, and 4 MB aligned bad-block scanner (1–4 passes).

### Official OS Icons, Optical Burning & Utilities
- **Official OS Icon Studio:** Automatically extracts icons *from inside* selected ISOs (`[AutoRun.Amd64] > [AutoRun]`, macOS `.VolumeIcon.icns`, `.ico`, PE `.exe/.dll`), embeds **27 multi-resolution OS icons** (`RCDATA 201..227`), converts `.png`/`.jpg`/`.bmp`/`.gif`/`.tif`/`.icns` into 5-frame Explorer-compatible `.ico` files (`16/32/48/64/256`), writes cache-busting `bootforge_<ts>.ico` + `autorun.inf`, updates Explorer `DriveIcons` + `SHChangeNotify` + `ie4uinit.exe -show`, and lets you update or remove icons anytime.
- **CD / DVD / Blu-ray Burner (C++17 `IMAPI2`):** Burn, verify, finalize, quick/full erase, and eject optical discs.
- **Folder / USB → Bootable ISO Builder (C++17 `IMAPI2FS`):** Auto-detects BIOS/UEFI El Torito boot files with automatic 2048-byte sector padding.
- **Hardware CNG Parallel Checksums (`Alt+H`):** Simultaneous MD5, SHA-1, SHA-256, and SHA-512 via `bcrypt.dll` with match verifier.
- **Real OS Drag & Drop (`WM_DROPFILES`) & Native Dialogs:** Drop `.iso`/`.img`/`.dd`/`.dmg`/`.gz`/`.zip`/`.xz`, folders (`→ ISO`), or logos/icons.
- **Shortcuts:** `Ctrl+Alt+F` (toggle USB HDDs), `Ctrl+L` (live log), `Alt+H` (checksums).

---

## Architecture (`rust_bootforge/`)

| Path | Responsibility |
| --- | --- |
| `resources/app.manifest` | `requireAdministrator`, Common Controls v6, `PerMonitorV2` DPI, Win10/11 compat |
| `resources/app.rc` | Embeds manifest, `app.ico`, version `1.0.0.0`, and 27 OS `.ico` icons (`RCDATA 201..227`) |
| `native_shim/imapi_com.cpp` | Static C++17 `IDispatch` COM shim for `IMAPI2` / `IMAPI2FS` |
| `src/win32.rs` / `src/win32_ui.rs` | Zero-dependency Win32 kernel, dialog, GDI, drag-and-drop & volume FFI |
| `src/boot_compat.rs` | Authenticode Secure Boot inspector, Compatibility Matrix & post-flash verifier |
| `src/hardware.rs` | Safety interlocks, DD pipeline, `fast_copy_tree`, bad blocks, MBR BIOS ID, VDS-free fallback |
| `src/orchestrator.rs` | End-to-end USB/ISO pipeline, multi-index ESD/WIM splitting, Win7 EFI fix |
| `src/icons.rs` | 27 embedded icons, ISO icon extraction, multi-res `.ico` converter, `DriveIcons` |
| `src/udf_reader.rs` | Zero-mount pure-Rust ECMA-167 / OSTA UDF 1.02 + ISO 9660 / Joliet direct reader (no virtual DVD drive!) |
| `src/iso_inspector.rs` | ISO 9660 / El Torito / Hybrid MBR / GPT / DMG + direct UDF 1.02 inspector |
| `src/crypto_hash.rs` | Parallel CNG (`bcrypt.dll`) MD5 / SHA-1 / SHA-256 / SHA-512 |
| `src/ext2_builder.rs` | Pure-Rust `ext2` builder for Linux live persistence |
| `src/wue.rs` | Rufus-compatible `autounattend.xml` generator |
| `src/ui_main.rs` / `src/ui_dialogs.rs` | Rufus 4.2-style native Win32 main window and modal studio dialogs |

*Note: `src/`, `bootforge/`, `ui/`, `native/`, and `tests/` are legacy C# WPF / Python prototype implementations kept for historical reference. The primary production codebase is **`rust_bootforge/`**.*

---

## Build From Source

### Prerequisites
- Windows 10 or 11 (x64)
- Rust `stable-x86_64-pc-windows-gnu`
- MinGW-w64 UCRT x64 (`x86_64-w64-mingw32-g++`, `ar`, `windres`)

```powershell
# Build single-file elevated release binary (dist\BootForge-v1.0.exe)
.\build_rust.bat
```

Or run Cargo directly (if `rustc`/`cargo` and MinGW-w64 are on `PATH`):

```powershell
cd rust_bootforge
cargo build --release
```

### Run Unit & Integration Tests

```powershell
$env:BOOTFORGE_NO_MANIFEST = '1'
cd rust_bootforge
cargo test -- --nocapture
```

---

## Security & Safety

See [SECURITY.md](SECURITY.md) for elevation scope, OS-disk protection rules, and vulnerability reporting.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under the [MIT License](LICENSE) — Copyright (c) 2026 Omkar Narveer.
