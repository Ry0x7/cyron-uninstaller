$setup = (Get-ChildItem new -Recurse -Filter *setup.exe).FullName; $msi = (Get-ChildItem new -Recurse -Filter *.msi).FullName
$setup1 = (Get-ChildItem old -Filter *setup.exe).FullName; $msi1 = (Get-ChildItem old -Filter *.msi).FullName; $setup210 = (Get-ChildItem old210 -Filter *setup.exe).FullName
$here = "$env:LOCALAPPDATA\Cyron Uninstaller GPUI"; $here210 = "$env:LOCALAPPDATA\Cyron Uninstaller"; $mine = "$env:ProgramFiles\Cyron Uninstaller GPUI"
$start = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Cyron Uninstaller GPUI.lnk"
$packed = (Get-ChildItem new -Recurse -Filter cyron.exe).FullName
function Hash($f) { if (Test-Path $f) { (Get-FileHash $f).Hash } }
function Entries { @(Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*", "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue | Where-Object DisplayName -like "Cyron*") }
function Versions { (Entries | ForEach-Object { "$($_.DisplayName) $($_.DisplayVersion)" }) -join "; " }
function Gone($f) { foreach ($i in 1..20) { if (-not (Test-Path $f)) { return $true }; Start-Sleep 1 }; $false }
function Watch { # takes hold of the Cyron window that is open
  foreach ($i in 1..80) { Start-Sleep -Milliseconds 500; $script:p = Get-Process cyron -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1; if ($script:p) { break } }
  if (-not $script:p) { "NO WINDOW"; return }
  $script:h = $script:p.MainWindowHandle; Start-Sleep 1; [W]::MoveWindow($script:h, 200, 60, 1336, 900, $true) | Out-Null; [W]::SetForegroundWindow($script:h) | Out-Null; Start-Sleep 2
}
function Close-App { $q = $script:p; $q.CloseMainWindow() | Out-Null; if (-not $q.WaitForExit(15000)) { "had to be stopped"; $q.Kill() }; Start-Sleep 1 }
