@echo off
setlocal
cd /d "%~dp0"
set "EXE=target\release\franka-control.exe"
if not exist "%EXE%" (
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
    cargo build --release --locked
    if errorlevel 1 goto failed
)
if not defined FRANKA_UI_OPEN set "FRANKA_UI_OPEN=1"
if not "%~3"=="" goto usage
if /i "%~1"=="--live" (
    if "%~2"=="" (
        "%EXE%" manual 172.16.0.2
    ) else (
        "%EXE%" manual "%~2"
    )
) else if not "%~2"=="" (
    goto usage
) else if /i "%~1"=="--pad" (
    "%EXE%" manual-demo --pad
) else if "%~1"=="" (
    "%EXE%" manual-demo
) else (
    goto usage
)
if not errorlevel 1 exit /b 0
:failed
pause
exit /b 1
:usage
echo Usage: manual.cmd [--pad ^| --live [robot_ip]]
exit /b 2
