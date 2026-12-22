$ErrorActionPreference = "Continue"
New-Item -ItemType Directory shots -Force | Out-Null
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out P p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, uint p, IntPtr v, uint f);
  public struct R { public int l, t, r, b; } public struct P { public int x, y; }
}
"@
[W]::SetProcessDPIAware() | Out-Null
"animations on: " + [W]::SystemParametersInfo(0x1043, 0, [IntPtr]1, 3)
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { "resolution: $_" }
$s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; "screen $($s.Width)x$($s.Height)"
Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion | Format-Table | Out-String
$exe = (Resolve-Path target/release/cyron.exe).Path
$prefs = "$env:APPDATA\dev.cyron.uninstaller"; New-Item -ItemType Directory $prefs -Force | Out-Null
function Start-App($theme, $advanced) {
  Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1
  "{`"theme`":`"$theme`",`"showAdvanced`":$advanced}" | Set-Content "$prefs\ui-preferences.json" -Encoding ascii
  $script:p = Start-Process $exe -PassThru -RedirectStandardError "shots\stderr-$theme.txt"
  foreach ($i in 1..40) { Start-Sleep 1; $script:p.Refresh(); if ($script:p.HasExited) { "exited $($script:p.ExitCode)"; return }; if ($script:p.MainWindowHandle -ne 0) { break } }
  $script:h = $script:p.MainWindowHandle; "window $($script:h) after ${i}s"
  [W]::MoveWindow($script:h, 40, 40, 1336, 900, $true) | Out-Null; [W]::SetForegroundWindow($script:h) | Out-Null; Start-Sleep 3
}
function Origin { $o = New-Object W+P; [W]::ClientToScreen($script:h, [ref]$o) | Out-Null; $o }
function Shot($name) {
  Park
  $r = New-Object W+R; [W]::GetClientRect($script:h, [ref]$r) | Out-Null; $o = Origin
  $b = New-Object Drawing.Bitmap ($r.r, $r.b); $g = [Drawing.Graphics]::FromImage($b)
  $g.CopyFromScreen($o.x, $o.y, 0, 0, $b.Size); $b.Save("$PWD\shots\$name.png"); $g.Dispose(); $b.Dispose(); "shot $name"
}
function Click($x, $y, $wait = 1.2) { $o = Origin; [W]::SetCursorPos($o.x + $x, $o.y + $y) | Out-Null; Start-Sleep -Milliseconds 150; [W]::mouse_event(2,0,0,0,0); Start-Sleep -Milliseconds 60; [W]::mouse_event(4,0,0,0,0); Start-Sleep $wait }
function RightClick($x, $y) { $o = Origin; [W]::SetCursorPos($o.x + $x, $o.y + $y) | Out-Null; Start-Sleep -Milliseconds 150; [W]::mouse_event(8,0,0,0,0); Start-Sleep -Milliseconds 60; [W]::mouse_event(16,0,0,0,0); Start-Sleep 1 }
function Answer($title, $button) { $d = [W]::FindWindow("#32770", $title); "answer $title $d"; [W]::SendMessage([W]::GetDlgItem($d, $button), 0xF5, [IntPtr]0, [IntPtr]0) | Out-Null }
function Park { $o = Origin; $c = New-Object W+P; [W]::GetCursorPos([ref]$c) | Out-Null; foreach ($d in 1, 2) { [W]::SetCursorPos($c.x + $d, $c.y) | Out-Null; Start-Sleep -Milliseconds 80 }; foreach ($x in 860, 880, 900) { [W]::SetCursorPos($o.x + $x, $o.y + 8) | Out-Null; Start-Sleep -Milliseconds 60 }; Start-Sleep -Milliseconds 700 }
function Open-Route($flag, $path, $wait = 4) { Start-Process $exe -ArgumentList $flag, "`"$path`"" -Wait; Start-Sleep $wait }
function Keys($k, $wait = 1.5) { [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep $wait }
function Wheel($down) { $o = Origin; [W]::SetCursorPos($o.x + 900, $o.y + 700) | Out-Null; foreach ($i in 1..$down) { [W]::mouse_event(0x0800, 0, 0, -120, 0); Start-Sleep -Milliseconds 40 }; Start-Sleep 1 }
if ($env:STEPS) { . "./temp/$env:STEPS.ps1" } else { ./temp/seed.ps1; . ./temp/steps.ps1 }
Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force
Get-Content shots\stderr-*.txt | Select-Object -First 40

# The picture store isn't reachable from where these are read, so they go in the log.
foreach ($f in Get-ChildItem shots\*.png) {
  $t = [Convert]::ToBase64String([IO.File]::ReadAllBytes($f.FullName)); $n = 0
  for ($i = 0; $i -lt $t.Length; $i += 16000) { "IMG $($f.BaseName) $n " + $t.Substring($i, [Math]::Min(16000, $t.Length - $i)); $n++ }
}
