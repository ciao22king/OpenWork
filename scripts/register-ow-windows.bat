@echo off
REM Run as Administrator to register .ow files with the bundled ow.exe
assoc .ow=OpenWorkFile
ftype OpenWorkFile="%~dp0ow.exe" run "%%1" "%%*"
echo Registered .ow files. You may need to restart Explorer.
pause
