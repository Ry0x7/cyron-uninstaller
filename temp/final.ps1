./temp/seed.ps1; Accent
function See($what, $name) { Check "$what" ((Find $name).Count -gt 0) }
foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { if ($f -like "Doc*") { Start-App light }; Open-Route "--force-delete" "$u\$f" 4; Press "Move to Recently removed" 4; Press "Done" 1 }
foreach ($e in "old", "new") {
  $exe = if ($e -eq "old") { $old } else { $new }
  Start-App light; Keys "^3" 10; Click 565 150 1; Keys "Chrome" 1; Keys "^6" 2; See "$e after typing in Apps, 1st shortcut" "Select several"
  Keys "^3" 2; See "$e after typing in Apps, 2nd shortcut" "Refresh the list"; Keys "^," 2; See "$e after typing in Apps, 3rd shortcut" "Reset"; Keys "^1" 2; See "$e after typing in Apps, 4th shortcut" "Scan my PC"
}
Keys "^6" 2; Click 415 153 2; Click 640 210 1; Keys "thesis" 1; Keys "^3" 2; See "after typing in Activity, 1st shortcut" "Refresh the list"; Keys "^," 2; See "after typing in Activity, 2nd shortcut" "Reset"
Keys "^k" 2; Keys "abc" 1; Keys "{ESC}" 1; Keys "^3" 2; See "after Find a file" "Refresh the list"; Keys "{TAB}" 0.5; Keys "{TAB}" 0.5; Shot focus $false
foreach ($t in "light", "dark") {
  Start-App $t; Keys "^3" 10; Shot apps; Keys "^6" 3; Shot removed; Press "Select several" 1; Shot removed-several; Press "Cancel" 1; Press "Delete for good" 2; Shot delete; Keys "{ESC}" 1
  Check "no 'kept for' on $t" (@(Find "*kept for*" "Text").Count -eq 0)
  Keys "^5" 14; [W]::MoveWindow($h, 200, 60, 400, 300, $true) | Out-Null; Start-Sleep 1; Shot small-check-up
}
