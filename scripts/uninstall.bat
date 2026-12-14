@echo off
setlocal

set "CLSID={7E4A9D3B-8F2C-4E1A-9B6D-3C5E7F1A2D8E}"

reg delete "HKCR\*\shellex\ContextMenuHandlers\CrustGit" /f >nul 2>&1
reg delete "HKCR\Directory\shellex\ContextMenuHandlers\CrustGit" /f >nul 2>&1
reg delete "HKCR\Directory\Background\shellex\ContextMenuHandlers\CrustGit" /f >nul 2>&1
reg delete "HKCR\CLSID\%CLSID%" /f >nul 2>&1
reg delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved" /v "%CLSID%" /f >nul 2>&1

echo CrustGit Shell Extension unregistered.
pause
exit /b 0
