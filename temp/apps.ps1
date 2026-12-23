./temp/seed.ps1; Accent
foreach ($t in "light", "dark") {
  Start-App $t; Keys "^3" 10; Shot apps
  Wheel 6; Start-Sleep -Milliseconds 60; Shot apps-scrolling $false; Start-Sleep 1; Shot apps-2 $false
  Wheel 9; Start-Sleep 1; Shot apps-3 $false
  Wheel 80; Start-Sleep 1; Shot apps-4 $false
  Click 993 139 2; Shot apps-store; Click 1121 139 2; Shot apps-broken; Click 862 139 2
  Click 565 139 1; Keys "Chrome" 1.5; Click 640 198 3; Shot details; Keys "{ESC}" 1
  Keys "^5" 14; Click 415 145 3; Shot startup; Click 498 145 8; Shot monitor; Click 584 145 4; Shot running; Wheel 10; Start-Sleep 1; Shot running-2 $false
}
