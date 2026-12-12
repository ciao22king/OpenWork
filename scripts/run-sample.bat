@echo off
REM OpenWork portable bundle launcher (Windows)
cd /d "%~dp0"
if not exist "sample.ow" (
  echo sample.ow not found
  pause
  exit /b 1
)
ow.exe run sample.ow
echo.
pause
