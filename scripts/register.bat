@echo off
setlocal EnableDelayedExpansion

for /f "delims=" %%E in ('echo prompt $E^| "%SystemRoot%\System32\cmd.exe" /d') do set "ESC=%%E"
set "C_RED=!ESC![91m"
set "C_GRN=!ESC![92m"
set "C_YEL=!ESC![93m"
set "C_CYN=!ESC![96m"
set "C_RST=!ESC![0m"

echo !C_CYN!===============================================!C_RST!
echo !C_CYN! CrustGit Shell Extension Register!C_RST!
echo !C_CYN!===============================================!C_RST!
echo.

"%SystemRoot%\System32\net.exe" session >nul 2>&1
if errorlevel 1 (
    echo !C_RED![ERROR]!C_RST! Administrator privileges are required.
    echo         Right-click register.bat and select "Run as administrator".
    echo.
    pause
    exit /b 1
)

set "REG_EXE=%SystemRoot%\System32\reg.exe"
set "SCRIPT_DIR=%~dp0"
set "DLL_PATH=%~dp0crustgit_shell.dll"
set "EXE_PATH=%~dp0crustgit.exe"
set "CLSID={7E4A9D3B-8F2C-4E1A-9B6D-3C5E7F1A2D8E}"

if not exist "!DLL_PATH!" (
    echo !C_RED![ERROR]!C_RST! crustgit_shell.dll not found in:
    echo         !SCRIPT_DIR!
    echo.
    pause
    exit /b 1
)
if not exist "!EXE_PATH!" (
    echo !C_RED![ERROR]!C_RST! crustgit.exe not found in:
    echo         !SCRIPT_DIR!
    echo.
    pause
    exit /b 1
)

"%REG_EXE%" add "HKCR\CLSID\%CLSID%\InprocServer32" /ve /t REG_SZ /d "!DLL_PATH!" /f >nul
if errorlevel 1 goto :err
"%REG_EXE%" add "HKCR\CLSID\%CLSID%\InprocServer32" /v "ThreadingModel" /t REG_SZ /d "Apartment" /f >nul
if errorlevel 1 goto :err

"%REG_EXE%" add "HKCR\*\shellex\ContextMenuHandlers\CrustGit" /ve /t REG_SZ /d "%CLSID%" /f >nul
if errorlevel 1 goto :err
"%REG_EXE%" add "HKCR\Directory\shellex\ContextMenuHandlers\CrustGit" /ve /t REG_SZ /d "%CLSID%" /f >nul
if errorlevel 1 goto :err
"%REG_EXE%" add "HKCR\Directory\Background\shellex\ContextMenuHandlers\CrustGit" /ve /t REG_SZ /d "%CLSID%" /f >nul
if errorlevel 1 goto :err
"%REG_EXE%" add "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved" /v "%CLSID%" /t REG_SZ /d "CrustGit" /f >nul
if errorlevel 1 goto :err

echo !C_GRN![SUCCESS]!C_RST! CrustGit Shell Extension has been registered.
echo.
echo   Registered : !DLL_PATH!
echo.
echo - Keep this folder in place until you run unregister.bat.
echo - On Windows 11, open "Show more options" (Shift + F10)
echo   from the right-click menu.
echo - If you moved or updated CrustGit from another folder,
echo   run restart_explorer.bat or reboot your PC to apply changes.
echo.
pause
exit /b 0

:err
echo.
echo !C_RED![ERROR]!C_RST! Failed to register CrustGit Shell Extension.
echo.
pause
exit /b 1
