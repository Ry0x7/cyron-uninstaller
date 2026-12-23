Accent
$codes = @{ 0 = "nowhere"; 1 = "page"; 2 = "title bar"; 8 = "minimize"; 9 = "maximize"; 20 = "close"; 10 = "left edge"; 11 = "right edge"; 12 = "top edge"; 13 = "top left"; 14 = "top right"; 15 = "bottom edge"; 16 = "bottom left"; 17 = "bottom right" }
function Hit($x, $y, $want) { At $x $y; $l = [IntPtr](($y -shl 16) -bor ($x -band 0xffff)); $c = [int][W]::SendMessage($script:h, 0x84, [IntPtr]0, $l); Check "$want at $x,$y" ($codes[$c] -eq $want) "saw $($codes[$c])" }
function Edge($what) {
  $r = Rect; $o = Origin; $s = [W]::GetDpiForWindow($script:h) / 96
  "$what window $($r.l),$($r.t),$($r.r),$($r.b) client $($o.x),$($o.y) scale $s"
  $right = $r.r - ($o.x - $r.l)
  foreach ($b in @(17, "close"), @(51, "maximize"), @(85, "minimize")) { Hit ([int]($right - $b[0] * $s)) ([int]($o.y + 20 * $s)) $b[1] }
  Hit ([int]($o.x + 600 * $s)) ([int]($o.y + 20 * $s)) "title bar"; Hit ([int]($o.x + 60 * $s)) ([int]($o.y + 30 * $s)) "title bar"
  Hit ([int]($o.x + 205 * $s)) ([int]($o.y + 32 * $s)) "page"; Hit ([int]($o.x + 600 * $s)) ([int]($o.y + 300 * $s)) "page"
}
function Middle-Bar { $o = Origin; @(($o.x + 600), ($o.y + 20)) }
foreach ($t in "light", "dark") {
  Start-App $t; Shot bar; Edge "$t normal"
  $right = (Rect).r - 8; $top = (Origin).y + 18
  At ($right - 17) $top; Start-Sleep 1; Shot bar-close-hover $false
  At ($right - 85) $top; Start-Sleep 1; Shot bar-min-hover $false
}
$r = Rect; $my = [int](($r.t + $r.b) / 2); $mx = [int](($r.l + $r.r) / 2)
Hit ($r.l + 4) $my "left edge"; Hit ($r.r - 4) $my "right edge"; Hit $mx ($r.b - 4) "bottom edge"; Hit $mx ($r.t + 2) "top edge"
Hit ($r.l + 4) ($r.t + 2) "top left"; Hit ($r.r - 6) ($r.t + 2) "top right"; Hit ($r.l + 4) ($r.b - 4) "bottom left"; Hit ($r.r - 4) ($r.b - 4) "bottom right"
# Resize from the top and the right.
At $mx ($r.t + 2); Down; foreach ($d in 10, 20, 40) { [W]::SetCursorPos($mx, $r.t + 2 + $d) | Out-Null; Start-Sleep -Milliseconds 80 }; Up; Start-Sleep 1; $q = Rect; Check "resize from the top" ($q.t -gt $r.t + 20 -and $q.b -eq $r.b) "$($r.t) to $($q.t)"
# Drag by the bar and by the sidebar's top.
foreach ($grab in @(600, 20), @(60, 30)) {
  $r = Rect; $o = Origin; $x = $o.x + $grab[0]; $y = $o.y + $grab[1]; At $x $y; Down; foreach ($d in 10, 25, 50) { [W]::SetCursorPos($x - $d, $y + $d) | Out-Null; Start-Sleep -Milliseconds 80 }; Up; Start-Sleep 1
  $q = Rect; Check "drag from $grab" ($q.l -lt $r.l -and $q.t -gt $r.t) "$($r.l),$($r.t) to $($q.l),$($q.t)"
}
# A press on the sidebar toggle works and moves nothing.
$r = Rect; Click 205 32 1.5; Shot bar-collapsed; Hold @(0x11, 0x42); $q = Rect; Check "toggle leaves the window" ($q.l -eq $r.l)
$m = Middle-Bar; At $m[0] $m[1]; foreach ($i in 1, 2) { Down; Start-Sleep -Milliseconds 40; Up; Start-Sleep -Milliseconds 60 }; Start-Sleep 2
Check "double-click maximizes" ([W]::IsZoomed($h)); Shot bar-maximized; Edge "maximized"
$o = Origin; $s = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea; $c = New-Object W+R; [W]::GetClientRect($h, [ref]$c) | Out-Null
Check "maximized fits the screen" ($o.x -eq $s.X -and $o.y -eq $s.Y -and $c.r -eq $s.Width -and $c.b -eq $s.Height) "client $($o.x),$($o.y) $($c.r)x$($c.b), screen $($s.Width)x$($s.Height)"
Hit ($s.Width - 1) 0 "close"
$m = Middle-Bar; At $m[0] $m[1]; foreach ($i in 1, 2) { Down; Start-Sleep -Milliseconds 40; Up; Start-Sleep -Milliseconds 60 }; Start-Sleep 2; Check "double-click restores" (-not [W]::IsZoomed($h))
function Buttons-X { $r = Rect; $r.r - 8 }
ClickAt ((Buttons-X) - 51) ((Origin).y + 18) 2; Check "maximize button" ([W]::IsZoomed($h))
ClickAt ((Rect).r - 8 - 51) ((Origin).y + 18) 2; Check "restore button" (-not [W]::IsZoomed($h))
ClickAt ((Buttons-X) - 85) ((Origin).y + 18) 2; Check "minimize button" ([W]::IsIconic($h)); [W]::ShowWindow($h, 9) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 2
At ((Buttons-X) - 51) ((Origin).y + 18); Start-Sleep 3; Screen snap-hover
$r = Rect; At ($r.l + 500) ($r.t + 400); Hold @(0x5B, 0x25); Start-Sleep 1; $q = Rect; Check "Win+Left snaps" ($q.l -lt 5 -and ($q.r - $q.l) -lt 1100) "$($q.l),$($q.t),$($q.r),$($q.b)"; Screen snapped; Keys "{ESC}" 1
[W]::MoveWindow($h, 200, 60, 1336, 900, $true) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1
Hold @(0x12, 0x20); $menu = [W]::FindWindow("#32768", $null); Check "Alt+Space opens the window menu" ($menu -ne [IntPtr]0); Screen window-menu; Keys "{ESC}" 1; Keys "{ESC}" 1
$m = Middle-Bar; At $m[0] $m[1]; [W]::mouse_event(8,0,0,0,0); Start-Sleep -Milliseconds 60; [W]::mouse_event(16,0,0,0,0); Start-Sleep 1; $menu = [W]::FindWindow("#32768", $null); Check "right-click opens the window menu" ($menu -ne [IntPtr]0); Screen window-menu-right; Keys "{ESC}" 1
# What a screen reader finds.
$A::FromHandle($h).FindAll($Tree, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -match "inimize|aximize|lose|estore|sidebar" } | ForEach-Object { $c = $_.Current; $i = $null; "UIA $($c.ControlType.ProgrammaticName) '$($c.Name)' $($c.BoundingRectangle) press=$($_.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$i))" }
# Over a sheet and a dialog.
Open-Route "--force-delete" "$u\nothing" 4; Shot bar-dialog; Hit ((Buttons-X) - 17) ((Origin).y + 18) "close"; Hit ((Buttons-X) - 400) ((Origin).y + 18) "title bar"
ClickAt ((Buttons-X) - 85) ((Origin).y + 18) 2; Check "minimize over a dialog" ([W]::IsIconic($h)); [W]::ShowWindow($h, 9) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1; Keys "{ESC}" 1
Keys "^3" 10; Click 640 290 3; Shot bar-sheet; Hit ((Buttons-X) - 17) ((Origin).y + 18) "close"; Keys "{ESC}" 1
# Not the window in use.
$np = Start-Process notepad -PassThru; Start-Sleep 3; $hn = $np.MainWindowHandle; [W]::MoveWindow($hn, 0, 850, 400, 200, $true) | Out-Null; $o = Origin; At ($o.x + 700) ($o.y + 300); [W]::SetForegroundWindow($hn) | Out-Null; Start-Sleep 1; Shot bar-inactive $false; Stop-Process $np -Force -ErrorAction SilentlyContinue; Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
[W]::SetForegroundWindow($h) | Out-Null; [W]::MoveWindow($h, 200, 60, 400, 300, $true) | Out-Null; Start-Sleep 1; $c = New-Object W+R; [W]::GetClientRect($h, [ref]$c) | Out-Null; Check "smallest size" ($c.r -eq 1000 -and $c.b -eq 680) "$($c.r)x$($c.b)"; Keys "^1" 1; Shot bar-small; Keys "^3" 3; Shot bar-small-apps
# Scaling.
foreach ($z in 1, 2) { $ok = [W]::SystemParametersInfo(0x9F, $z, [IntPtr]0, 1); Start-Sleep 4; "scaling $z $ok dpi $([W]::GetDpiForWindow($h))"; Start-App dark; "dpi $([W]::GetDpiForWindow($h))"; [W]::MoveWindow($h, 20, 20, 1600, 1000, $true) | Out-Null; Start-Sleep 1; Shot "bar-scale$z"; Edge "scaled"; Keys "^3" 8; Shot "bar-scale$z-apps" }
[W]::SystemParametersInfo(0x9F, 0, [IntPtr]0, 1) | Out-Null; Start-Sleep 3
Start-App light; ClickAt ((Buttons-X) - 17) ((Origin).y + 18) 3; $p.Refresh(); Check "close button ends Cyron" $p.HasExited
Start-App light; Hold @(0x12, 0x73); Start-Sleep 2; $p.Refresh(); Check "Alt+F4 ends Cyron" $p.HasExited
