param($size)
./temp/seed.ps1; Accent
if ($size -eq 0) { $script:exe = $old; $dy = 0; $k = 1.0 } else { $env:CYRON_TEXT = $size; $dy = 4; $k = 1.1 }
function Tab($x, $y, $wait) { Click (296 + ($x - 296) * $k) ($y + $dy) $wait }
foreach ($t in "light", "dark") {
  Start-App $t; Shot overview
  Keys "^3" 10; Shot apps; Press "Select several" 1; Shot apps-several; Press "Cancel" 1
  Press "Uninstall" 3 1; Shot uninstall; Keys "{ESC}" 1
  Click 640 (200 + $dy) 3; Shot details; Keys "{ESC}" 1
  if ($t -eq "light") { foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { Open-Route "--force-delete" "$u\$f" 4; Press "Move to Recently removed" 4; Press "Done" 1 } }
  Keys "^6" 3; Shot removed; Press "Select several" 1; Shot removed-several; Press "Cancel" 1; Press "Delete for good" 2; Shot delete; Keys "{ESC}" 1
  Tab 402 141 2; Shot activity
  Open-Route "--force-delete" "$u\Pictures\Holiday 2025" 4; Shot remove-dialog; Keys "{ESC}" 1
  Keys "^2" 20; Shot free-up-space; Keys "^4" 6; Shot leftovers; Keys "^7" 3; Shot settings; Wheel 30; Start-Sleep 1; Shot settings-2 $false
  Keys "^k" 6; Shot find-file $false; Keys "{ESC}" 1
  Keys "^5" 14; Shot speed; Tab 415 145 3; Shot startup; Tab 498 145 8; Shot monitor; Tab 584 145 4; Shot running
  Open-Route "--analyze" "$u\Videos" 6; Shot disk-map
}
[W]::MoveWindow($h, 200, 60, 400, 300, $true) | Out-Null; Start-Sleep 1
Keys "^1" 2; Shot small-overview; Keys "^2" 4; Shot small-free; Keys "^3" 4; Shot small-apps; Press "Uninstall" 3 1; Shot small-uninstall; Keys "{ESC}" 1
Keys "^4" 3; Shot small-leftovers; Keys "^5" 6; Shot small-speed; Keys "^6" 3; Shot small-removed; Press "Select several" 1; Shot small-removed-several; Press "Cancel" 1; Keys "^7" 2; Shot small-settings
Open-Route "--force-delete" "$u\Pictures\Holiday 2025" 4; Shot small-remove-dialog; Keys "{ESC}" 1
