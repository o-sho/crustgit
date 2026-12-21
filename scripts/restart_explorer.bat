@echo off
setlocal EnableDelayedExpansion

for /f "delims=" %%E in ('echo prompt $E^| "%SystemRoot%\System32\cmd.exe" /d') do set "ESC=%%E"
set "C_RED=!ESC![91m"
set "C_GRN=!ESC![92m"
set "C_YEL=!ESC![93m"
set "C_CYN=!ESC![96m"
set "C_RST=!ESC![0m"

echo !C_CYN!===============================================!C_RST!
echo !C_CYN! CrustGit - Restart Windows Explorer!C_RST!
echo !C_CYN!===============================================!C_RST!
echo.
echo !C_YEL![WARN]!C_RST! All open File Explorer windows will be closed.
echo        The taskbar will briefly disappear and restart.
echo.

"%SystemRoot%\System32\choice.exe" /c YN /n /m "Restart Windows Explorer now? [Y/N]: "
if errorlevel 2 (
    echo.
    echo !C_CYN![INFO]!C_RST! Cancelled.
    echo.
    pause
    exit /b 0
)

echo.
echo Restarting Windows Explorer...
"%SystemRoot%\System32\taskkill.exe" /f /im explorer.exe >nul 2>&1
"%SystemRoot%\System32\timeout.exe" /t 1 /nobreak >nul
start "" "%SystemRoot%\explorer.exe"

echo.
echo !C_GRN![OK]!C_RST! Windows Explorer has been restarted.
echo.
pause
exit /b 0
