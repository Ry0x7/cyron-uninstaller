param($part)
$ErrorActionPreference = "Continue"
New-Item -ItemType Directory shots -Force | Out-Null
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, string l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, uint p, IntPtr v, uint f);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int s);
  public struct R { public int l, t, r, b; } public struct P { public int x, y; }
}
"@
[W]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
[W]::SystemParametersInfo(0x1043, 0, [IntPtr]1, 3) | Out-Null
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { "resolution: $_" }
$A = [System.Windows.Automation.AutomationElement]; $Tree = [System.Windows.Automation.TreeScope]::Descendants
$new = (Get-ChildItem new -Recurse -Filter cyron.exe).FullName; $old = (Resolve-Path old/cyron.exe).Path; $exe = $new
$prefs = "$env:APPDATA\dev.cyron.uninstaller"; New-Item -ItemType Directory $prefs -Force | Out-Null
$u = $env:USERPROFILE
function Check($what, $ok, $saw = "") { "CHECK $(if ($ok) { 'ok  ' } else { 'FAIL' }) $what $saw" }
function Theme($t) {
  $k = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"; New-Item $k -Force -ErrorAction SilentlyContinue | Out-Null
  foreach ($n in "AppsUseLightTheme", "SystemUsesLightTheme") { New-ItemProperty $k $n -Value ([int]($t -eq "light")) -PropertyType DWord -Force | Out-Null }
}
# The person's PC has "Show accent colour on title bars" on, with Windows blue.
function Wheel($n) { $o = Origin; At ($o.x + 700) ($o.y + 600); foreach ($i in 1..$n) { [W]::mouse_event(0x0800, 0, 0, -120, 0); Start-Sleep -Milliseconds 30 } }
function Accent {
  $k = "HKCU:\Software\Microsoft\Windows\DWM"; New-Item $k -Force -ErrorAction SilentlyContinue | Out-Null
  New-ItemProperty $k ColorPrevalence -Value 1 -PropertyType DWord -Force | Out-Null
  foreach ($n in "AccentColor") { New-ItemProperty $k $n -Value ([int]0xffd47800) -PropertyType DWord -Force | Out-Null }
  foreach ($n in "ColorizationColor", "ColorizationAfterglow") { New-ItemProperty $k $n -Value ([int]0xc40078d4) -PropertyType DWord -Force | Out-Null }
  $r = [IntPtr]0; [W]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [IntPtr]0, "ImmersiveColorSet", 2, 2000, [ref]$r) | Out-Null
  Start-Sleep 1
}
function Start-App($theme, $advanced = "true") {
  Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1
  Theme $theme; $script:n = $theme
  "{`"theme`":`"$theme`",`"showAdvanced`":$advanced}" | Set-Content "$prefs\ui-preferences.json" -Encoding ascii
  $script:p = Start-Process $exe -PassThru -RedirectStandardError "shots\stderr.txt"
  foreach ($i in 1..80) { Start-Sleep -Milliseconds 500; $script:p.Refresh(); if ($script:p.HasExited) { "exited $($script:p.ExitCode)"; return }; if ($script:p.MainWindowHandle -ne 0) { break } }
  $script:h = $script:p.MainWindowHandle
  [W]::MoveWindow($script:h, 200, 60, 1336, 900, $true) | Out-Null; [W]::SetForegroundWindow($script:h) | Out-Null; Start-Sleep 2
}
function Origin { $o = New-Object W+P; [W]::ClientToScreen($script:h, [ref]$o) | Out-Null; $o }
function Rect { $r = New-Object W+R; [W]::GetWindowRect($script:h, [ref]$r) | Out-Null; $r }
function Frame { $r = New-Object W+R; [W]::DwmGetWindowAttribute($script:h, 9, [ref]$r, 16) | Out-Null; $r }
function Snap($name, $l, $t, $w, $h2) { $b = New-Object Drawing.Bitmap ($w, $h2); $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($l, $t, 0, 0, $b.Size); $b.Save("$PWD\shots\$name.png"); $g.Dispose(); $b.Dispose(); "shot $name" }
function Shot($name, $park = $true) { if ($park) { Park }; $r = Frame; Snap "$name-$script:n" $r.l $r.t ($r.r - $r.l) ($r.b - $r.t) }
function Screen($name) { Snap "$name-$script:n" 0 0 1700 1000 }
function At($x, $y) { foreach ($d in 3, 1, 0) { [W]::SetCursorPos($x + $d, $y) | Out-Null; Start-Sleep -Milliseconds 60 }; Start-Sleep -Milliseconds 200 }
function Down { [W]::mouse_event(2,0,0,0,0) } function Up { [W]::mouse_event(4,0,0,0,0) }
function ClickAt($x, $y, $wait = 1.2) { At $x $y; Down; Start-Sleep -Milliseconds 60; Up; Start-Sleep $wait }
function Click($x, $y, $wait = 1.2) { $o = Origin; ClickAt ($o.x + $x) ($o.y + $y) $wait }
function Park { $o = Origin; At ($o.x + 700) ($o.y + 12); Start-Sleep -Milliseconds 600 }
function Keys($k, $wait = 1.5) { [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep $wait }
function Hold($keys) { foreach ($k in $keys) { [W]::keybd_event($k, 0, 0, [IntPtr]0) }; Start-Sleep -Milliseconds 80; [array]::Reverse($keys); foreach ($k in $keys) { [W]::keybd_event($k, 0, 2, [IntPtr]0) }; Start-Sleep 1.5 }
function Open-Route($flag, $path, $wait = 4) { Start-Process $exe -ArgumentList $flag, "`"$path`"" -Wait; Start-Sleep $wait }
function Find($name, $type = "Button") { @($A::FromHandle($script:h).FindAll($Tree, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like $name -and $_.Current.ControlType.ProgrammaticName -eq "ControlType.$type" -and $_.Current.BoundingRectangle.Width -gt 0 }) }
function Middle($e) { $r = $e.Current.BoundingRectangle; @([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) }
function Press($name, $wait = 2, $nth = 0, $type = "Button") { $f = Find $name $type; if ($f.Count -le $nth) { "NOT FOUND $name"; return }; $m = Middle $f[$nth]; ClickAt $m[0] $m[1] $wait; "pressed $name" }
. ./temp/$part.ps1
Get-Process cyron -ErrorAction SilentlyContinue | Stop-Process -Force
Get-Content shots\stderr.txt -ErrorAction SilentlyContinue | Select-Object -First 30
foreach ($f in Get-ChildItem shots\*.png) {
  $t = [Convert]::ToBase64String([IO.File]::ReadAllBytes($f.FullName)); $c = 0
  for ($i = 0; $i -lt $t.Length; $i += 16000) { "IMG $($f.BaseName) $c " + $t.Substring($i, [Math]::Min(16000, $t.Length - $i)); $c++ }
}
exit 0
