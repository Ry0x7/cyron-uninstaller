./temp/seed.ps1; Accent
foreach ($t in "light", "dark") {
  Start-App $t
  $w = [Diagnostics.Stopwatch]::StartNew(); Keys "^3" 10; Shot apps
  $o = Origin; At ($o.x + 700) ($o.y + 600)
  foreach ($i in 1..6) { [W]::mouse_event(0x0800, 0, 0, -120, 0); Start-Sleep -Milliseconds 30 }; Start-Sleep -Milliseconds 100; Shot apps-scrolling $false; Start-Sleep 1; Shot apps-2
  foreach ($i in 1..8) { [W]::mouse_event(0x0800, 0, 0, -120, 0); Start-Sleep -Milliseconds 30 }; Start-Sleep 1; Shot apps-3
  foreach ($i in 1..60) { [W]::mouse_event(0x0800, 0, 0, -120, 0); Start-Sleep -Milliseconds 20 }; Start-Sleep 1; Shot apps-4
  Press "Store apps" 2 0 "RadioButton"; Click 640 230 3; Shot apps-store
  Keys "^1" 1; Keys "^3" 3
  if ($t -eq "light") { Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*, HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\* | Where-Object DisplayName | Select-Object -First 60 | ForEach-Object { "APP $($_.DisplayName) | $($_.DisplayIcon) | $($_.InstallLocation)" }
    Get-AppxPackage | Where-Object { -not $_.IsFramework } | ForEach-Object { "STORE $($_.Name) $($_.SignatureKind)" } }
  Keys "^5" 14; Click 415 145 3; Shot startup; Click 498 145 8; Shot monitor; Click 584 145 4; Shot running
}
