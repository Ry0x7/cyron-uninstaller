./temp/seed.ps1; Accent
foreach ($t in "light", "dark") {
  Start-App $t; Keys "^3" 10
  Press "Uninstall" 3 1; Shot uninstall
  Keys "{ESC}" 1
  Press "Select several" 1; Shot several; Press "Cancel" 1
  if ($t -eq "light") { foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { Open-Route "--force-delete" "$u\$f" 4; Press "Move to Recently removed" 4; Press "Done" 1 } }
  Keys "^6" 3; Shot removed
  $m = Middle (Find "Delete for good")[0]; At $m[0] $m[1]; Start-Sleep 1; Shot removed-hover $false
  Down; Start-Sleep -Milliseconds 300; Shot removed-pressed $false; At ($m[0] - 300) $m[1]; Up; Start-Sleep 1
  Press "Delete for good" 2; Shot delete
  $e = $A::FocusedElement; "focused in dialog: $($e.Current.Name) $($e.Current.ControlType.ProgrammaticName)"
  Keys "{ENTER}" 2; Shot delete-after-enter
  Keys "{ESC}" 1; Press "Delete for good" 2; Keys "{TAB}" 0.5; Shot delete-tab $false; Keys "{TAB}" 0.5; Shot delete-tab2 $false; Keys "{ESC}" 1
  Open-Route "--force-delete" "$u\Pictures\Holiday 2025" 4; Shot remove-dialog; Keys "{ESC}" 1
  Keys "^6" 2; Click 402 141 2; Shot activity; Press "Clear the list" 2; Shot activity-clear; Keys "{ESC}" 1
  Open-Route "--analyze" "$u\Videos" 6; Click 400 183 2; Press "Select several" 1; Shot disk-map; 
  Keys "^2" 20; Shot free-up-space
}
