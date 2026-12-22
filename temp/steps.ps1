function TourAll($theme) {
  $script:n = $theme
  function S($name) { Shot "$name-$script:n" }
  Start-App $theme true
  S overview
  Click 775 205 4; S overview-scanning
  Start-Sleep 45; S overview-scanned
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
  Keys "^k" 2; Click 367 208 2; S find-a-file-reading
  Start-Sleep 40; Click 600 138 0.5; Keys "beach" 3; S find-a-file
  Keys "{ESC}"; Keys "^," 2; S settings
  Open-Route "--duplicates" "$env:USERPROFILE\Pictures" 6; S duplicates
  Click 1034 197 2; S duplicates-picked
  Click 1178 197 3; S duplicates-confirm
  Click 843 169 5; S duplicates-done
  Open-Route "--storage" "$env:USERPROFILE\Documents\Projects" 8; S project-files
  Click 326 339 1; Click 1187 197 3; S project-files-review
  Keys "{ESC}"
  Open-Route "--analyze" "$env:USERPROFILE" 15; S disk-map
  Click 400 173 2; S disk-map-largest
  Open-Route "--force-delete" "$env:USERPROFILE\Pictures\Phone backup" 4; S remove-dialog
  Click 846 221 4; S remove-dialog-done
}
$u = $env:USERPROFILE
function Tour($theme) {
  $script:n = $theme
  function S($name) { Shot "$name-$script:n" }
  Start-App $theme true
  foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { Open-Route "--force-delete" "$u\$f" 4; Click 846 221 4; Click 895 264 1; Keys "{ESC}" 1 }
  Keys "^6" 3; S removed
  Click 1215 187 1; Click 500 240 0.7; Click 500 300 1; S removed-several
  Click 1220 187 5; S removed-several-back
  "back: $(Test-Path "$u\Documents\thesis draft.docx") $(Test-Path "$u\Pictures\Phone backup\IMG_0412.jpg")"
  Click 402 131 2; S removed-activity; Click 500 180 0.5; Keys "phone" 1; S removed-activity-search
  Keys "^5" 15; S speed-check
  Click 885 180 1.5; S speed-symptom
  Click 420 135 3; S speed-startup; Click 1210 178 1; Click 500 230 0.7; Click 500 342 1; S speed-startup-several
  Click 1210 178 3; S speed-startup-several-off
  Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" | Out-String
  Open-Route "--duplicates" "$u\Pictures" 6; S duplicates
  Click 1034 197 2; S duplicates-picked; Click 500 265 0.5; Keys "beach" 1; S duplicates-search
  Click 1178 197 3; S duplicates-confirm
  Click 843 169 5; S duplicates-done
  Open-Route "--analyze" "$u" 15; S disk-map
  Click 1072 123 3; Keys "$u\map-$theme.csv{ENTER}" 3; S disk-map-saved
  Get-Content "$u\map-$theme.csv" -TotalCount 4; (Get-Content "$u\map-$theme.csv").Count
  Keys "^2" 2; Open-Route "--analyze" "$u\Videos" 6
  Click 400 173 2; S disk-map-largest
  Click 1220 215 1; Click 500 277 0.7; Click 500 330 1; S disk-map-several
  Click 1170 215 4; S disk-map-several-confirm
  Click 833 170 6; S disk-map-several-done
  "videos left: $((Get-ChildItem "$u\Videos" -Recurse -File).Count)"
  Keys "^k" 3
  if ($theme -eq "light") { Click 367 208 6; S find-a-file-reading; Start-Sleep 60; Click 350 233 6; Click 350 237 1; Click 600 138 0.5 }
  Keys "beach" 5; Click 445 210 2; S find-a-file
  Keys "{ESC}" 1; Keys "^," 2; S settings; Wheel 40; S settings-about
  Click 1180 625 8; S settings-update-page
  Click 1215 795 2; S settings-reset
  Click 833 203 3; S settings-after-reset; Get-Content "$prefs\ui-preferences.json"
}
TourAll light
./temp/seed.ps1
Tour dark
