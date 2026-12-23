./temp/seed.ps1; Accent; $exe = $old
foreach ($t in "light", "dark") {
  Start-App $t; Shot old-overview
  Keys "^3" 10; Shot old-apps
  Press "Uninstall" 3 1; Shot old-uninstall; Keys "{ESC}" 1
  Keys "^5" 14; Click 415 135 3; Shot old-startup; Click 584 135 4; Shot old-running
  if ($t -eq "light") { foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { Open-Route "--force-delete" "$u\$f" 4; Press "Move to Recently removed" 4; Press "Done" 1 } }
  Keys "^6" 3; Shot old-removed; Press "Delete for good" 2; Shot old-delete; Keys "{ESC}" 1
  Open-Route "--force-delete" "$u\Pictures\Holiday 2025" 4; Shot old-remove-dialog
}
