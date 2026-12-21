@echo off
setlocal EnableDelayedExpansion

for /f "delims=" %%E in ('echo prompt $E^| "%SystemRoot%\System32\cmd.exe" /d') do set "ESC=%%E"
set "C_RED=!ESC![91m"
set "C_GRN=!ESC![92m"
set "C_YEL=!ESC![93m"
set "C_CYN=!ESC![96m"
set "C_RST=!ESC![0m"

echo !C_CYN!===============================================!C_RST!
echo !C_CYN! CrustGit Shell Extension Unregister!C_RST!
echo !C_CYN!===============================================!C_RST!
echo.

"%SystemRoot%\System32\net.exe" session >nul 2>&1
if errorlevel 1 (
    echo !C_RED![ERROR]!C_RST! Administrator privileges are required.
    echo         Right-click unregister.bat and select "Run as administrator".
    echo.
    pause
    exit /b 1
)

set "REG_EXE=%SystemRoot%\System32\reg.exe"
set "CLSID={7E4A9D3B-8F2C-4E1A-9B6D-3C5E7F1A2D8E}"
set "REG_KEY=HKCR\CLSID\%CLSID%\InprocServer32"
set "EXPECTED_DLL=%~dp0crustgit_shell.dll"
set "REGISTERED_DLL="

for /f "tokens=2,*" %%A in ('""%REG_EXE%" query "%REG_KEY%" /ve" 2^>nul') do (
    if /i "%%A"=="REG_SZ" set "REGISTERED_DLL=%%B"
    if /i "%%A"=="REG_EXPAND_SZ" set "REGISTERED_DLL=%%B"
)

if not defined REGISTERED_DLL (
    echo !C_CYN![INFO]!C_RST! CrustGit Shell Extension is not registered.
    echo.
    echo You may safely delete this folder.
    echo.
    pause
    exit /b 0
)

rem Strip surrounding quotes if present
set "REGISTERED_DLL=!REGISTERED_DLL:"=!"

if /i not "!REGISTERED_DLL!"=="!EXPECTED_DLL!" (
    echo !C_YEL![ABORT]!C_RST! Registered DLL path does not match this folder.
    echo         Registry entries were NOT modified.
    echo.
    echo   Registered : !REGISTERED_DLL!
    echo   This folder: !EXPECTED_DLL!
    echo.
    echo - To uninstall the active CrustGit:
    echo   Run unregister.bat in the registered folder.
    echo - If this folder is an old/unused copy:
    echo   You may safely delete this folder.
    echo.
    pause
    exit /b 1
)

"%REG_EXE%" delete "HKCR\*\shellex\ContextMenuHandlers\CrustGit" /f >nul 2>&1
"%REG_EXE%" delete "HKCR\Directory\shellex\ContextMenuHandlers\CrustGit" /f >nul 2>&1
"%REG_EXE%" delete "HKCR\Directory\Background\shellex\ContextMenuHandlers\CrustGit" /f >nul 2>&1
"%REG_EXE%" delete "HKCR\CLSID\%CLSID%" /f >nul 2>&1
"%REG_EXE%" delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved" /v "%CLSID%" /f >nul 2>&1

echo !C_GRN![SUCCESS]!C_RST! CrustGit Shell Extension has been unregistered.
echo.
echo You may now safely delete this folder.
echo (If deletion fails because a file is in use, run
echo  restart_explorer.bat or reboot your PC and try again.)
echo.
pause
exit /b 0
