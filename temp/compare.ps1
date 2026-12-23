# Pictures of the published 0.2.10 beside the published beta, on the same throwaway machine and files.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]; $D = [System.Windows.Automation.TreeScope]::Descendants
$u = $env:USERPROFILE; $newExe = $exe; $oldExe = "$env:LOCALAPPDATA\Cyron Uninstaller\cyron.exe"
function Theme($t) { $k = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"; New-Item $k -Force -ErrorAction SilentlyContinue | Out-Null; foreach ($n in "AppsUseLightTheme", "SystemUsesLightTheme") { New-ItemProperty $k $n -Value ([int]($t -eq "light")) -PropertyType DWord -Force | Out-Null } }
function Everything { $A::FromHandle($script:h).FindAll($D, [System.Windows.Automation.Condition]::TrueCondition) }
function Dump($what) { "=== $what"; foreach ($e in Everything) { $c = $e.Current; $t = $c.ControlType.ProgrammaticName -replace "ControlType\.", ""; if ($c.Name -and -not $c.IsOffscreen -and $t -in "Button", "Tab", "TabItem", "Edit", "Hyperlink", "RadioButton", "CheckBox", "ComboBox", "DataItem", "ListItem", "Header") { $r = $c.BoundingRectangle; "$t | $($c.Name.Substring(0, [Math]::Min(70, $c.Name.Length))) | $([int]$r.X),$([int]$r.Y),$([int]$r.Width)x$([int]$r.Height)" } } }
function Press($name, $wait = 2, $nth = 0) {
  $found = @(Everything | Where-Object { $_.Current.Name -like $name -and $_.Current.BoundingRectangle.Width -gt 0 -and $_.Current.ControlType.ProgrammaticName -notin "ControlType.Group", "ControlType.Pane", "ControlType.Document", "ControlType.Window" })
  if ($found.Count -le $nth) { "NOT FOUND $name"; return }
  $r = $found[$nth].Current.BoundingRectangle
  [W]::SetCursorPos([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) | Out-Null; Start-Sleep -Milliseconds 200; [W]::mouse_event(2,0,0,0,0); Start-Sleep -Milliseconds 60; [W]::mouse_event(4,0,0,0,0); "pressed $name"; Start-Sleep $wait
}
function S($name) { Shot "$name-$script:n" }
function New-Tour($t) {
  $script:n = "new-$t"; $script:exe = $newExe; Start-App $t false
  if ($t -eq "light") {
    Keys "^3" 8; Click 500 135 0.5; Keys "Painter" 1; Keys "^4" 5; Keys "^5" 5; S keys-after-search; Keys "^2" 3; S keys-after-search-2; Click 700 60 1; Keys "^5" 5; S keys-after-click
  }
  Click 116 190 1; Keys "^5" 15; S speed; Click 415 135 4; S startup
  Start-App $t true; Keys "^2" 20; S clean-advanced; Keys "^5" 12; Click 498 135 25; S monitor
  Open-Route "--duplicates" "$u\Pictures" 6; S duplicates
}
function Old-Tour($t) {
  $script:n = "old-$t"; $script:exe = $oldExe; Start-App $t false; Start-Sleep 12
  Press "Applications" 8; Press "Search name*" 1; Keys "Painter" 3; S apps-search; Press "Uninstall" 4; S uninstall; if ($t -eq "light") { Dump uninstall }; Keys "{ESC}" 1; Keys "{ESC}" 1
  Start-Process $oldExe -ArgumentList "--analyze", "`"$u`"" -Wait; Start-Sleep 20; Wheel 7; S disk-map
  Start-Process $oldExe -ArgumentList "--duplicates", "`"$u\Pictures`"" -Wait; Start-Sleep 8; Press "Duplicates" 3; if ($t -eq "light") { Dump duplicates }; Press "Find duplicates*" 8; Wheel 5; S duplicates
}
function New-Search($t) { $script:n = "new-$t"; $script:exe = $newExe; Start-App $t false; Keys "^k" 3; if ($t -eq "light") { Click 367 208 1 }; foreach ($i in 1..($t -eq "light" ? 12 : 1)) { Start-Sleep 25; Shot "searching-$t"; if (Test-Path "$env:APPDATA\dev.cyron.uninstaller\*index*") { break } }; Get-ChildItem "$env:APPDATA\dev.cyron.uninstaller", "$env:LOCALAPPDATA\dev.cyron.uninstaller" -ErrorAction SilentlyContinue | Format-Table Name, Length | Out-String; Start-Sleep 5; Click 600 138 0.5; Keys "sunset" 5; S search }
function Old-Search($t) { $script:n = "old-$t"; $script:exe = $oldExe; Start-App $t false; Start-Sleep 10; Press "Search" 6; if ($t -eq "light") { Dump search }; Press "Build index" 60 1; Press "Search indexed*" 1; Keys "sunset" 5; S search }
$index = "$env:APPDATA\dev.cyron.uninstaller\search-index.bin"
function Read-All($which, $what) {
  Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1; Get-ChildItem $env:APPDATA, $env:LOCALAPPDATA -Filter search-index.bin* -Recurse -ErrorAction SilentlyContinue | Remove-Item -Force
  if ($which -eq "old") { $script:exe = $oldExe; Start-App light false; Start-Sleep 10; Press "Search" 5; Press "Build index" 0 1 } else { $script:exe = $newExe; Start-App light false; Keys "^k" 3; Click 367 208 0 }
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while ($clock.Elapsed.TotalSeconds -lt 420 -and -not (Get-ChildItem $env:APPDATA, $env:LOCALAPPDATA -Filter search-index.bin -Recurse -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500 }
  "TIME $what $([int]$clock.Elapsed.TotalSeconds) s"; Start-Sleep 3
}
./temp/seed.ps1
Start-Process (Get-ChildItem old -Filter *setup.exe).FullName /S -Wait
Read-All old "old, first time"
Read-All new "beta, second"
$script:n = "new-light"; Click 600 138 0.5; Keys "sunset" 5; S search
Read-All old "old, third"
Press "Search indexed*" 1; Keys "sunset" 5; $script:n = "old-light"; S search
Read-All new "beta, fourth"
foreach ($t in "dark") { Theme $t; $script:n = "new-$t"; $script:exe = $newExe; Start-App $t false; Start-Sleep 8; Keys "^k" 3; Keys "sunset" 5; S search }
