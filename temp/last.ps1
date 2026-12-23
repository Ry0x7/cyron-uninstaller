$codes = @{ 0 = "nowhere"; 1 = "page"; 2 = "title bar"; 8 = "minimize"; 9 = "maximize"; 20 = "close"; 10 = "left edge"; 11 = "right edge"; 12 = "top edge"; 13 = "top left"; 14 = "top right"; 15 = "bottom edge"; 16 = "bottom left"; 17 = "bottom right" }
function Hit($x, $y, $want) { At $x $y; $l = [IntPtr](($y -shl 16) -bor ($x -band 0xffff)); $c = [int][W]::SendMessage($script:h, 0x84, [IntPtr]0, $l); Check "$want at $x,$y" ($codes[$c] -eq $want) "saw $($codes[$c])" }
function Middle-Bar { $o = Origin; @(($o.x + 600), ($o.y + 20)) }
function Buttons-X { $r = Rect; $r.r - 8 }
$s = "C:\FakeSteam"; New-Item -ItemType Directory "$s\steamapps\common\Sample Quest" -Force | Out-Null
New-Item "HKCU:\Software\Valve\Steam" -Force | New-ItemProperty -Name SteamPath -Value "c:/fakesteam" -Force | Out-Null
"`"AppState`"`n{`n`"appid`" `"999001`"`n`"name`" `"Sample Quest`"`n`"installdir`" `"Sample Quest`"`n`"SizeOnDisk`" `"52428800`"`n}" | Set-Content "$s\steamapps\appmanifest_999001.acf"
"`"AppState`"`n{`n`"appid`" `"999002`"`n`"name`" `"Plain Quest`"`n`"installdir`" `"Plain Quest`"`n`"SizeOnDisk`" `"52428800`"`n}" | Set-Content "$s\steamapps\appmanifest_999002.acf"
Copy-Item (Get-ChildItem C:\Windows\System32\*.ico, "C:\Program Files\Git\*\share\git\git-for-windows.ico" | Select-Object -Last 1).FullName "$s\icon.ico"
New-Item "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 999001" -Force | New-ItemProperty -Name DisplayIcon -Value "$s\icon.ico" -Force | Out-Null
New-Item -ItemType Directory "$u\Pictures\Holiday 2025" -Force | Out-Null; "x" | Set-Content "$u\Pictures\Holiday 2025\note.txt"
foreach ($t in "light", "dark") {
  Start-App $t; Keys "^3" 10; Click 1062 139 2; Shot apps-games; Click 862 139 2; Press "Uninstall" 3 3; Shot uninstall; Hit ((Buttons-X) - 17) ((Origin).y + 18) "close"; Keys "{ESC}" 1
  Open-Route "--force-delete" "$u\Pictures\Holiday 2025" 5; Shot bar-dialog
  Hit ((Buttons-X) - 17) ((Origin).y + 18) "close"; Hit ((Buttons-X) - 51) ((Origin).y + 18) "maximize"; Hit ((Buttons-X) - 400) ((Origin).y + 18) "title bar"
  ClickAt ((Buttons-X) - 85) ((Origin).y + 18) 2; Check "minimize over a dialog" ([W]::IsIconic($h)); [W]::ShowWindow($h, 9) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1; Keys "{ESC}" 1
}
At ((Buttons-X) - 51) ((Origin).y + 18); Start-Sleep 3; $r = Rect; Snap snap-hover ($r.r - 520) $r.t 540 300
At ((Buttons-X) - 500) ((Origin).y + 300); Hold @(0x5B, 0x5A); Snap snap-keys ($r.r - 520) $r.t 540 300
