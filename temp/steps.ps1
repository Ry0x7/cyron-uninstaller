Start-App light true
$t = Get-Date
Keys "^k" 3; Click 367 208 2; Keys "beach" 1
foreach ($i in 1..9) { Start-Sleep 45; Shot "search-$i-light"; "after $([int]((Get-Date) - $t).TotalSeconds) s"; if (Test-Path "$prefs\search-index*") { "index saved"; Get-ChildItem $prefs | Format-Table Name, Length | Out-String; Start-Sleep 6; break } }
Get-ChildItem $prefs | Format-Table Name, Length | Out-String
Keys "{BACKSPACE}" 1; Keys "h" 3; Shot find-a-file-light
Start-App dark true
Start-Sleep 8; Keys "^k" 3; Keys "beach" 4; Shot find-a-file-dark
