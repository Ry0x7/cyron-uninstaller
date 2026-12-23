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
    foreach ($f in "Documents\thesis draft.docx", "Pictures\Phone backup") { Open-Route "--force-delete" "$u\$f" 4; Click 846 221 4; Click 895 264 1; Keys "{ESC}" 1 }
    Keys "^k" 2; Click 367 208 3; Keys "{ESC}" 1
  }
  Keys "^1" 2; Click 775 205 45; S home
  Keys "^2" 20; S clean
  Keys "^3" 10; S apps; Click 500 135 0.5; Keys "Painter" 1.5; Click 1200 193 3; S uninstall; Keys "{ESC}" 1
  Keys "^4" 14; S leftovers
  Keys "^5" 15; S speed; Click 415 135 3; S startup; Click 498 135 20; S monitor
  Keys "^6" 3; S removed
  Keys "^," 2; S settings
  Open-Route "--analyze" "$u" 15; S disk-map
  Open-Route "--duplicates" "$u\Pictures" 6; S duplicates
  Keys "^k" 3; Keys "sunset" 4; S search; Keys "{ESC}" 1
}
function Old-Tour($t) {
  $script:n = "old-$t"; $script:exe = $oldExe; Start-App $t false; Start-Sleep 25; S home; if ($t -eq "light") { Dump home }
  Press "Search" 4; Press "*index*" 3; S search-start; if ($t -eq "light") { Dump search }
  Press "Applications" 8; S apps; if ($t -eq "light") { Dump apps }
  Press "Sample Painter*" 3; S app-details; if ($t -eq "light") { Dump details }
  Press "Uninstall*" 4; S uninstall; if ($t -eq "light") { Dump uninstall }; Keys "{ESC}" 1; Keys "{ESC}" 1
  Press "Storage & Cleanup" 25; S clean; if ($t -eq "light") { Dump clean }
  Press "System health" 3; Press "Scan registry" 8; S broken; if ($t -eq "light") { Dump health }
  Press "Disk space" 5; S disk-start; if ($t -eq "light") { Dump disk }
  Press "Performance" 20; S monitor; if ($t -eq "light") { Dump performance }
  Press "Startup" 6; S startup; Press "Diagnose" 5; S speed; if ($t -eq "light") { Dump diagnose }
  Press "History & Recovery" 4; S activity; Press "Recovery" 4; S removed; if ($t -eq "light") { Dump recovery }
  Press "Settings" 4; S settings; if ($t -eq "light") { Dump settings }
  Start-Process $oldExe -ArgumentList "--analyze", "`"$u`"" -Wait; Start-Sleep 20; S disk-map; if ($t -eq "light") { Dump map }
  Start-Process $oldExe -ArgumentList "--duplicates", "`"$u\Pictures`"" -Wait; Start-Sleep 10; S duplicates; if ($t -eq "light") { Dump duplicates }
  Press "Search" 3; Press "Search indexed*" 1; Keys "sunset" 4; S search; if ($t -eq "light") { Dump search2 }
}
./temp/seed.ps1
Start-Process (Get-ChildItem old -Filter *setup.exe).FullName /S -Wait; "old installed $(Test-Path $oldExe)"
foreach ($t in "light", "dark") { Theme $t; New-Tour $t; Old-Tour $t }
