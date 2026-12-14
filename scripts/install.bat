@echo off
setlocal
cd /d "%~dp0"

set "DLL_PATH=%~dp0crustgit_shell.dll"
set "EXE_PATH=%~dp0crustgit.exe"
set "CLSID={7E4A9D3B-8F2C-4E1A-9B6D-3C5E7F1A2D8E}"

if not exist "%DLL_PATH%" (
    echo [Error] crustgit_shell.dll not found in "%~dp0"
    pause
    exit /b 1
)
if not exist "%EXE_PATH%" (
    echo [Error] crustgit.exe not found in "%~dp0"
    pause
    exit /b 1
)

reg add "HKCR\CLSID\%CLSID%\InprocServer32" /ve /t REG_SZ /d "%DLL_PATH%" /f
if errorlevel 1 goto :err
reg add "HKCR\CLSID\%CLSID%\InprocServer32" /v "ThreadingModel" /t REG_SZ /d "Apartment" /f
if errorlevel 1 goto :err

reg add "HKCR\*\shellex\ContextMenuHandlers\CrustGit" /ve /t REG_SZ /d "%CLSID%" /f
if errorlevel 1 goto :err
reg add "HKCR\Directory\shellex\ContextMenuHandlers\CrustGit" /ve /t REG_SZ /d "%CLSID%" /f
if errorlevel 1 goto :err
reg add "HKCR\Directory\Background\shellex\ContextMenuHandlers\CrustGit" /ve /t REG_SZ /d "%CLSID%" /f
if errorlevel 1 goto :err
reg add "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved" /v "%CLSID%" /t REG_SZ /d "CrustGit" /f
if errorlevel 1 goto :err

echo CrustGit Shell Extension registered successfully.
pause
exit /b 0

:err
echo [Error] Failed to register. Please run as Administrator.
pause
exit /b 1
