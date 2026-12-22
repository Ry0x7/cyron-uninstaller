# Proves the download, the check and the install with the last public setup, which the update key really signed.
$here = Split-Path $exe
New-Item "HKCU:\Software\Chryypt\Cyron Uninstaller GPUI" -Force | Out-Null; Set-Item "HKCU:\Software\Chryypt\Cyron Uninstaller GPUI" $here
function About { Keys "^," 2; Wheel 40 }
function Processes { Get-Process | Where-Object { $_.Path -like "*yron*" } | Format-Table Id, Path | Out-String -Width 300 }
"--- genuine setup of the older product: has to be refused"
Start-App light false; About; Click 1180 625 8; Shot update-ready-light; Click 1210 625 2; Shot update-confirm-light; Click 833 190 25; Shot update-refused-light; Processes
Get-ChildItem "$prefs\update" -ErrorAction SilentlyContinue | Format-Table Name, Length | Out-String
Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force
"--- the same setup under its own name: has to install and open"
(Get-Content crates/cyron-core/src/updates.rs -Raw).Replace("file:Cyron Uninstaller GPUI_{}", "file:Cyron Uninstaller_{}") | Set-Content crates/cyron-core/src/updates.rs -NoNewline
cargo build -p cyron --release --locked 2>&1 | Select-Object -Last 2
Start-App dark false; About; Click 1180 625 8; Shot update-ready-dark; Click 1210 625 2; Shot update-confirm-dark; Click 833 190 0.4
foreach ($i in 1..6) { if (-not $script:p.HasExited) { Shot "update-downloading-$i-dark" } }
foreach ($i in 1..12) { Start-Sleep 5; "exited $($script:p.HasExited)"; if ($script:p.HasExited -and (Get-Process cyron* -ErrorAction SilentlyContinue)) { break } }
Start-Sleep 8; Processes
Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*" | Where-Object DisplayName -like "Cyron*" | Format-List DisplayName, DisplayVersion, InstallLocation | Out-String
Get-Process | Where-Object { $_.Path -like "*yron*" } | Stop-Process -Force
