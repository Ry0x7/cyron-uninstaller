# The main jobs, once each, in the packaged beta 2: scan, clean, uninstall with its leftovers, delete for good, find a file.
./temp/seed.ps1; Accent; Start-App light
Click 777 235 45; Shot walk-1-scanned
Keys "^2" 20; Shot walk-2-free; Press "Review and clean" 3; Press "Allow cleaning" 2; Shot walk-3-review
$t = "$env:TEMP\setup-cache"; $n = @(Get-ChildItem $t -ErrorAction SilentlyContinue).Count; Press "Clean *" 15; Shot walk-4-cleaned
Check "old temporary files moved" ($n -gt 0 -and @(Get-ChildItem $t -ErrorAction SilentlyContinue).Count -eq 0) "$n before"
Keys "^3" 10; Click 565 150 1; Keys "Painter" 2; Press "Uninstall" 4; Shot walk-5-uninstall; Press "Uninstall" 6 1; Shot walk-6-running; Keys "{ENTER}" 14; Shot walk-7-leftovers
Press "Remove *" 10; Shot walk-8-done; Press "Done" 2
Check "Sample Painter is gone from Windows' list" (-not (Test-Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Sample Painter"))
Check "its settings folder is gone" (-not (Test-Path "$env:APPDATA\Sample Painter"))
Keys "^6" 3; $q = @(Get-ChildItem "$prefs\quarantine" -Directory).Count; Shot walk-9-removed; Press "Delete for good" 2; Shot walk-a-delete; Press "Delete for good" 6 ((Find "Delete for good").Count - 1); Shot walk-b-deleted
Check "deleted one for good" (@(Get-ChildItem "$prefs\quarantine" -Directory).Count -lt $q) "$q before"
Keys "^k" 2; Press "Read file lists" 60; Keys "beach" 5; Shot walk-c-find; Keys "{ESC}" 1; Keys "^5" 12; Shot walk-d-speed
Check "still running" (-not $script:p.HasExited)
