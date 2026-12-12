@echo off
setlocal
if exist "%LOCALAPPDATA%\Programs\Carrio\carrio.exe" (
    "%LOCALAPPDATA%\Programs\Carrio\carrio.exe" --uninstall
    exit /b %errorlevel%
)
if exist "%~dp0target\release\carrio.exe" (
    "%~dp0target\release\carrio.exe" --uninstall
    exit /b %errorlevel%
)
echo Carrio executable not found.
exit /b 1
