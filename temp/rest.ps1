./temp/seed.ps1; Accent
foreach ($t in "light", "dark") {
  Start-App $t; Shot overview; Keys "^3" 10; Shot apps; Keys "^,"; Shot settings; Wheel 60; Start-Sleep 1; Shot settings-2 $false
  if ($t -eq "light") { foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { Open-Route "--force-delete" "$u\$f" 4; if ($f -like "Doc*") { Shot remove-dialog }; Press "Move to Recently removed" 4; Press "Done" 1 } }
  Keys "^6" 3; Shot removed; Press "Select several" 1; Shot removed-several; Press "Cancel" 1; Press "Delete for good" 2; Shot delete; Keys "{ESC}" 1
  Keys "^5" 14; Shot speed; Click 430 150 3; Shot startup; Click 520 150 8; Shot monitor
  if ($t -eq "light") { Keys "^3" 6; Press "Select several" 1; Shot apps-several; Press "Cancel" 1; Click 640 205 3; Press "Show details" 1; Shot details; Keys "{ESC}" 1 }
}
Start-Process (Resolve-Path "C:\Program Files\Sample Painter\app.exe"); Start-Sleep 2
Open-Route "--force-delete" "C:\Program Files\Sample Painter" 5; Shot in-use; Keys "{ESC}" 1
[W]::MoveWindow($h, 200, 60, 400, 300, $true) | Out-Null; Start-Sleep 1
Keys "^6" 3; Shot small-removed; Press "Select several" 1; Shot small-removed-several; Press "Cancel" 1; Keys "^," 2; Shot small-settings; Keys "^5" 5; Click 380 150 3; Shot small-startup
foreach ($z in 1, 2) { [W]::SystemParametersInfo(0x9F, $z, [IntPtr]0, 1) | Out-Null; Start-Sleep 4
  foreach ($t in "light", "dark") { Start-App $t; $s = [W]::GetDpiForWindow($h) / 96; [W]::MoveWindow($h, 20, 20, 200, 200, $true) | Out-Null; Start-Sleep 1; "scale $s"
    Keys "^3" 8; Shot "scale$z-apps"; Press "Uninstall" 3 1; Shot "scale$z-uninstall"; Keys "{ESC}" 1; Keys "^6" 3; Shot "scale$z-removed"; Press "Delete for good" 2; Shot "scale$z-delete"; Keys "{ESC}" 1 } }
