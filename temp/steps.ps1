function Tour($theme) {
  $script:n = $theme
  function S($name) { Shot "$name-$script:n" }
  Start-App $theme true
  S overview
  Click 775 205 4; S overview-scanning
  Start-Sleep 25; S overview-scanned
  if ($theme -eq "light") { Keys "^k" 3; S find-a-file-first; Click 367 208 3; S find-a-file-reading; Keys "{ESC}" }
  Keys "^2" 20; S free-up-space
  Click 1167 190 2; S free-up-space-review
  Click 840 186 1; S free-up-space-allowed
  Click 1245 833 12; S free-up-space-cleaned
  Click 700 460 2; S free-up-space-group
  Keys "{ESC}"
  Keys "^3" 10; S apps
  Click 500 135 0.5; Keys "Painter" 1.5; S apps-search
  Click 1200 193 3; S uninstall-review
  Click 1271 834 6; S uninstall-running
  Answer Uninstall 6; Start-Sleep 12; S uninstall-leftovers
  Click 1255 834 10; S uninstall-done
  Click 1280 834 2; S apps-after
  Keys "^4" 14; S leftovers
  Click 700 200 3; S leftovers-entries
  Keys "{ESC}"
  Keys "^5" 15; S speed-check
  Click 415 135 3; S speed-startup
  Click 498 135 62; S speed-now
  Click 584 135 4; S speed-running
  Click 661 135 6; S speed-hardware
  Keys "^6" 2; S removed
  Click 402 131 2; S removed-activity
  Keys "^k" 3; Keys "beach" 4; S find-a-file
  Keys "{ESC}"; Keys "^," 2; S settings
  Open-Route "--duplicates" "$env:USERPROFILE\Pictures" 6; S duplicates
  Click 1034 197 2; S duplicates-picked
  Click 1178 197 3; S duplicates-confirm
  Click 843 169 5; S duplicates-done
  Open-Route "--storage" "$env:USERPROFILE\Documents\Projects" 8; S project-files
  Click 326 339 1; Click 1187 197 3; S project-files-review
  Keys "{ESC}"
  Open-Route "--analyze" "$env:USERPROFILE" 35; S disk-map
  Click 400 173 2; S disk-map-largest
  Open-Route "--force-delete" "$env:USERPROFILE\Pictures\Phone backup" 4; S remove-dialog
  Click 846 221 4; S remove-dialog-done
}
Tour light
./temp/seed.ps1
Tour dark
Keys "{ESC}"; [W]::MoveWindow($script:h, 40, 40, 900, 640, $true) | Out-Null; Keys "^1" 2; Shot small-window-dark; Keys "^3" 5; Shot small-window-apps-dark
