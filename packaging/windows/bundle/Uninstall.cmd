@echo off
rem Removes Hangar for this user; keeps its configuration and conversations. Same as Desinstalar.cmd.
powershell -NoProfile -ExecutionPolicy Bypass -File "%LOCALAPPDATA%\Programs\Hangar\uninstall.ps1"
