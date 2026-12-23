Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced" | Select-Object EnableSnapAssistFlyout, EnableSnapBar | Out-String
New-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced" EnableSnapAssistFlyout -Value 1 -PropertyType DWord -Force | Out-Null
function Hover($name, $x) {
  $r = Rect; $o = Origin; $y = $r.t + 18
  foreach ($d in 60, 40, 20, 10, 5, 3, 2, 1, 0) { [W]::SetCursorPos($x - $d, $y + $d) | Out-Null; [W]::mouse_event(1, 0, 0, 0, [IntPtr]0); Start-Sleep -Milliseconds 40 }
  foreach ($i in 1..12) { [W]::mouse_event(1, ($i % 2) * 2 - 1, 0, 0, [IntPtr]0); Start-Sleep -Milliseconds 150 }
  Start-Sleep 1; Snap $name ($r.r - 520) $r.t 540 300
}
$script:n = "dark"
$exe = $old; Start-App dark; Hover hover-old ((Rect).r - 8 - 69); Keys "{ESC}" 1
$exe = $new; Start-App dark; Hover hover-new ((Rect).r - 8 - 51); Keys "{ESC}" 1
$np = Start-Process notepad -PassThru; Start-Sleep 3; $h = $np.MainWindowHandle; $script:h = $h; [W]::MoveWindow($h, 200, 60, 1336, 900, $true) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1; Hover hover-notepad ((Rect).r - 8 - 69)
