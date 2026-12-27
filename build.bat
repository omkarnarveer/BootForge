@echo off
setlocal
cd /d "%~dp0"

echo [1/4] Compiling 64-bit native C# hardware/IMAPI2/partition engine...
"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:exe /optimize+ /platform:x64 /r:Microsoft.CSharp.dll /out:"native\bootforge_engine.exe" "native\bootforge_engine.cs"
if errorlevel 1 (
    echo ERROR: Failed to compile native\bootforge_engine.exe
    exit /b 1
)
copy /y "native\bootforge_engine.exe" "native\imapi_helper.exe" >nul

echo [2/4] Ensuring official OS icon library (27 multi-res .ico icons)...
python -c "from bootforge.os_icons import ensure_all_os_icons; ensure_all_os_icons(False)"
if errorlevel 1 (
    echo ERROR: Failed to generate OS icons
    exit /b 1
)

echo [3/4] Packaging folder build: dist\BootForge\BootForge.exe...
python -m PyInstaller --noconfirm --clean --onedir --windowed --name BootForge --icon "assets\app.ico" ^
  --add-data "ui;ui" ^
  --add-data "assets;assets" ^
  --add-data "native\bootforge_engine.exe;native" ^
  --hidden-import=webview ^
  --hidden-import=PIL ^
  main.py
if errorlevel 1 (
    echo ERROR: Folder PyInstaller build failed
    exit /b 1
)

echo [4/4] Packaging single-file portable build: dist\BootForge-Portable.exe...
python -m PyInstaller --noconfirm --clean --onefile --windowed --name BootForge-Portable --icon "assets\app.ico" ^
  --add-data "ui;ui" ^
  --add-data "assets;assets" ^
  --add-data "native\bootforge_engine.exe;native" ^
  --hidden-import=webview ^
  --hidden-import=PIL ^
  main.py
if errorlevel 1 (
    echo ERROR: Portable PyInstaller build failed
    exit /b 1
)

echo.
echo ============================================================
echo   BUILD COMPLETE!
echo   Folder build:   dist\BootForge\BootForge.exe
echo   Portable build: dist\BootForge-Portable.exe
echo ============================================================
endlocal
