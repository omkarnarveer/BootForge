@echo off
cd /d "%~dp0"
if exist "dist\BootForge-Rust.exe" (
    start "" "dist\BootForge-Rust.exe"
) else if exist "dist\BootForge-Native.exe" (
    start "" "dist\BootForge-Native.exe"
) else if exist "dist\BootForge-Portable.exe" (
    start "" "dist\BootForge-Portable.exe"
) else (
    pythonw main.py 2>nul || python main.py
)
