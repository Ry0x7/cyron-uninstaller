# Tries the packages the way a tester would: beside 0.2.10, then removes them.
$setup = (Get-ChildItem pkg -Recurse -Filter *setup.exe).FullName; $msi = (Get-ChildItem pkg -Recurse -Filter *.msi).FullName; $oldSetup = (Get-ChildItem old -Filter *setup.exe).FullName
$new = "$env:LOCALAPPDATA\Cyron Uninstaller GPUI"; $old = "$env:LOCALAPPDATA\Cyron Uninstaller"; $data = "$env:APPDATA\dev.cyron.uninstaller"
function Entries { Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*", "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue | Where-Object DisplayName -like "Cyron*" | Format-List DisplayName, DisplayVersion, Publisher, InstallLocation, UninstallString | Out-String }
function Say($what, $ok) { if ($ok) { "PASS $what" } else { "FAIL $what" } }
"--- checksums"
$sums = Get-Content (Get-ChildItem pkg -Recurse -Filter SHA256SUMS.txt).FullName
foreach ($line in $sums) { $hash, $name = $line -split "\s+", 2; $file = Get-ChildItem pkg -Recurse -File | Where-Object { ($_.Name -replace " ", ".") -eq $name }; Say "checksum $name" ($file -and (Get-FileHash $file.FullName).Hash -eq $hash) }
"feed for 0.2.x says: " + (Get-Content (Get-ChildItem pkg -Recurse -Filter latest.json).FullName -Raw | ConvertFrom-Json).version
"--- 0.2.10 first, then the beta"
Start-Process $oldSetup /S -Wait; Say "0.2.10 installed" (Test-Path "$old\cyron.exe")
New-Item -ItemType Directory $data -Force | Out-Null; "[]" | Set-Content "$data\history.json"
$oldHash = (Get-FileHash "$old\cyron.exe").Hash
$q = Start-Process $setup /S -Wait -PassThru; "setup exit $($q.ExitCode)"
Say "beta installed" (Test-Path "$new\cyron.exe"); Say "0.2.10 untouched" ((Get-FileHash "$old\cyron.exe").Hash -eq $oldHash)
(Get-Item "$new\cyron.exe").VersionInfo | Format-List ProductName, ProductVersion, FileVersion, CompanyName | Out-String
Entries
Say "start menu shortcut" (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Cyron Uninstaller GPUI.lnk")
$exe = "$new\cyron.exe"
Start-App light false; Start-Sleep 3; Say "opens" (-not $script:p.HasExited); Shot installed-overview
Keys "^3" 12; Shot installed-apps
Keys "^," 2; [W]::SetCursorPos((Origin).x + 900, (Origin).y + 700) | Out-Null; foreach ($i in 1..40) { [W]::mouse_event(0x0800, 0, 0, -120, 0); Start-Sleep -Milliseconds 40 }; Start-Sleep 1
Click 1180 625 8; Shot installed-settings
"--- setup again over the running app (repair, as an update would)"
$q = Start-Process $setup "/P /R /UPDATE" -PassThru; Start-Sleep 1; $script:p.Kill(); $q.WaitForExit(60000) | Out-Null; Start-Sleep 6
Say "passive setup reopened it" ((Get-Process cyron -ErrorAction SilentlyContinue).Path -contains "$new\cyron.exe")
Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
"--- remove the beta"
Start-Process "$new\uninstall.exe" /S -Wait; foreach ($i in 1..20) { if (-not (Test-Path "$new\cyron.exe")) { break }; Start-Sleep 1 }
Say "beta removed" (-not (Test-Path "$new\cyron.exe")); Say "0.2.10 still there" ((Get-FileHash "$old\cyron.exe").Hash -eq $oldHash); Say "history kept" (Test-Path "$data\history.json")
Say "shortcut removed" (-not (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Cyron Uninstaller GPUI.lnk"))
Entries
"--- MSI, as administrator"
$q = Start-Process msiexec "/i `"$msi`" /qn /l*v msi.log" -Wait -PassThru; "msi exit $($q.ExitCode)"
$inst = "C:\Program Files\Cyron Uninstaller GPUI\cyron.exe"; Say "msi installed" (Test-Path $inst); Entries
$exe = $inst; Start-App dark false; Start-Sleep 3; Say "msi copy opens" (-not $script:p.HasExited); Shot installed-msi-dark
Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
$q = Start-Process msiexec "/x `"$msi`" /qn" -Wait -PassThru; "msi remove exit $($q.ExitCode)"; Say "msi removed" (-not (Test-Path $inst))
Say "0.2.10 still there" (Test-Path "$old\cyron.exe")
