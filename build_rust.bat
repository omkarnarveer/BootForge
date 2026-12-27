@echo off
setlocal
if exist "D:\DevTools\cargo\bin\cargo.exe" (
    set "ROOT=D:\DevTools"
    set "RUSTUP_HOME=%ROOT%\rustup"
    set "CARGO_HOME=%ROOT%\cargo"
    set "PATH=%ROOT%\cargo\bin;%ROOT%\mingw64\bin;%PATH%"
)

pushd "%~dp0rust_bootforge"
echo [BootForge 1.0] Building Rust + C++ IMAPI2 + Win32 x64 (requireAdministrator)...
cargo build --release
if errorlevel 1 (
    echo [ERROR] Build failed!
    popd
    exit /b 1
)
popd

if not exist "%~dp0dist" mkdir "%~dp0dist"
copy /Y "%~dp0rust_bootforge\target\release\bootforge.exe" "%~dp0dist\BootForge-Rust.exe" >nul
copy /Y "%~dp0rust_bootforge\target\release\bootforge.exe" "%~dp0dist\BootForge-v1.0.exe" >nul
echo [OK] Built portable executables: dist\BootForge-v1.0.exe and dist\BootForge-Rust.exe
dir "%~dp0dist\BootForge-v1.0.exe" | findstr /I "BootForge-v1.0.exe"
endlocal
