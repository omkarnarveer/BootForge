# Contributing to BootForge

Thank you for your interest in contributing to **BootForge**!

## Prerequisites (Windows 10/11 x64)

- **Rust** `stable-x86_64-pc-windows-gnu` (`rustc` + `cargo`)
- **MinGW-w64 UCRT x64** (`x86_64-w64-mingw32-g++`, `ar`, `windres` on `PATH`)
- Windows 10 or 11 (64-bit) — required for `IMAPI2`, `DISM`, and Win32 APIs

## Building

```powershell
# Produces dist\BootForge-v1.0.exe (and dist\BootForge-Rust.exe) with requireAdministrator
.\build_rust.bat
```

If your toolchain is not in `D:\DevTools`, ensure `cargo`, `x86_64-w64-mingw32-g++`, `ar`, and `windres` are on your `PATH` and run:

```powershell
cd rust_bootforge
cargo build --release
```

## Running Tests

Set `BOOTFORGE_NO_MANIFEST=1` so the test runner executes without triggering a UAC elevation prompt:

```powershell
$env:BOOTFORGE_NO_MANIFEST = '1'
cd rust_bootforge
cargo test -- --nocapture
```

## Guidelines

- Keep `rust_bootforge/` free of unnecessary external crate dependencies unless clearly justified.
- Never weaken disk safety checks (`verify_disk_safe`) — OS/system and non-USB internal drives must stay strictly blocked from format/write operations.
- Run `cargo test` and verify `cargo build --release` before submitting a Pull Request.
- Never commit compiled executables, `.iso`/`.img`/`.wim`/`.esd` images, or `BootForge.data/` logs.
