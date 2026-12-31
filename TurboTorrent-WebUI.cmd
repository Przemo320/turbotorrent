@echo off
setlocal
cd /d "%~dp0"
for /f "delims=" %%i in ('powershell.exe -NoProfile -Command "$b=New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b); [BitConverter]::ToString($b).Replace('-','')"') do set "TT_AUTH_TOKEN=%%i"
if not defined TT_AUTH_TOKEN exit /b 1
echo http://127.0.0.1:17891
echo Token: %TT_AUTH_TOKEN%
start "" "%~dp0turbotorrent.exe"
pause
