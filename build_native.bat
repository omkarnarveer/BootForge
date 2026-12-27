@echo off
setlocal enabledelayedexpansion
cd /d "%~dp0"

set FX=C:\Windows\Microsoft.NET\Framework64\v4.0.30319
set CSC=%FX%\csc.exe
set OUTDIR=%~dp0dist
if not exist "%OUTDIR%" mkdir "%OUTDIR%"

set RES_ARGS=
for %%F in ("%~dp0assets\icons\*.ico") do (
    set "NAME=%%~nxF"
    set RES_ARGS=!RES_ARGS! /resource:"%%F",BootForge.ico.!NAME!
)

echo Compiling 100%% Pure Native 64-bit C# WPF BootForge (Single-File Portable)...
"%CSC%" /nologo /target:winexe /platform:x64 /optimize+ /win32icon:"%~dp0assets\app.ico" ^
  /out:"%OUTDIR%\BootForge-Native.exe" ^
  /r:"%FX%\WPF\PresentationFramework.dll" ^
  /r:"%FX%\WPF\PresentationCore.dll" ^
  /r:"%FX%\WPF\WindowsBase.dll" ^
  /r:"%FX%\System.Xaml.dll" ^
  /r:"%FX%\System.Core.dll" ^
  /r:"%FX%\System.Drawing.dll" ^
  /r:"%FX%\System.Windows.Forms.dll" ^
  /r:"%FX%\System.Management.dll" ^
  /r:"%FX%\System.Xml.dll" ^
  /r:"%FX%\System.Xml.Linq.dll" ^
  /r:"%FX%\System.IO.Compression.dll" ^
  /r:"%FX%\System.IO.Compression.FileSystem.dll" ^
  /r:"%FX%\Microsoft.CSharp.dll" ^
  !RES_ARGS! ^
  "%~dp0src\NativeWin32.cs" ^
  "%~dp0src\Models.cs" ^
  "%~dp0src\IsoInspector.cs" ^
  "%~dp0src\IconEngine.cs" ^
  "%~dp0src\HardwareEngine.cs" ^
  "%~dp0src\OpticalEngine.cs" ^
  "%~dp0src\PartitionDoctor.cs" ^
  "%~dp0src\Orchestrator.cs" ^
  "%~dp0src\ToolDialogs.cs" ^
  "%~dp0src\MainWindow.cs" ^
  "%~dp0src\Program.cs"

if errorlevel 1 (
    echo ERROR: Compilation failed!
    exit /b 1
)
echo.
echo SUCCESS: "%OUTDIR%\BootForge-Native.exe"
for %%A in ("%OUTDIR%\BootForge-Native.exe") do echo Size: %%~zA bytes
endlocal
