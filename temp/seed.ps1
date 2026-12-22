# Throwaway programs and files for the pictures. Only for a disposable machine.
$fx = "$PWD\temp\fx"; $un = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
function Blob($path, $size) { New-Item -ItemType Directory (Split-Path $path) -Force | Out-Null; $f = [IO.File]::Create($path); $b = New-Object byte[] 1048576; $r = New-Object Random; while ($size -gt 0) { $r.NextBytes($b); $n = [Math]::Min($size, 1048576); $f.Write($b, 0, $n); $size -= $n }; $f.Close() }
function Add($name, $exe, $unins, $size, $version, $publisher, $date, $quiet) {
  $d = "C:\Program Files\$name"; New-Item -ItemType Directory $d, "$env:APPDATA\$name", "$env:LOCALAPPDATA\$name\Cache" -Force | Out-Null
  Copy-Item "$fx\$exe" "$d\app.exe"; Copy-Item "$fx\$unins" "$d\uninstall.exe"; Blob "$d\data.bin" $size
  "theme=dark" | Set-Content "$env:APPDATA\$name\settings.ini"; Blob "$env:LOCALAPPDATA\$name\Cache\blob" 3000000
  $k = "$un\$name"; New-Item $k -Force | Out-Null
  $v = @{ DisplayName = $name; DisplayVersion = $version; Publisher = $publisher; InstallLocation = $d; InstallDate = $date; UninstallString = "`"$d\uninstall.exe`""; DisplayIcon = "$d\app.exe" }
  if ($quiet) { $v.QuietUninstallString = "`"$d\uninstall.exe`" /S" }
  $v.GetEnumerator() | ForEach-Object { New-ItemProperty $k $_.Key -Value $_.Value -Force | Out-Null }
  New-ItemProperty $k EstimatedSize -Value ([int]($size / 1024)) -PropertyType DWord -Force | Out-Null
  New-Item "HKCU:\Software\$name" -Force | New-ItemProperty -Name Last -Value file -Force | Out-Null
}
Add "Throwaway Notes" notes.exe u_help.exe 4000000 "2.1" "Fixture Works" "20261102" $true
Add "Sample Painter" painter.exe u_ok.exe 9000000 "11.0.4" "Fixture Works" "20261215" $true
Add "Dummy Player" notes.exe u_ok.exe 700000 "1.0" "Placeholder Media" "20250607" $false
Add "Stubborn Sync" notes.exe u_stay.exe 1200000 "5.2" "Placeholder Media" "20260101" $true
$run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
New-Item $run -Force -ErrorAction SilentlyContinue | Out-Null
New-ItemProperty $run "Sample Painter Updater" -Value '"C:\Program Files\Sample Painter\app.exe" /update' -Force | Out-Null
New-ItemProperty $run "Throwaway Notes" -Value '"C:\Program Files\Throwaway Notes\app.exe" /tray' -Force | Out-Null
New-ItemProperty $run "Old Toolbar" -Value '"C:\Program Files\Old Toolbar\bar.exe"' -Force | Out-Null
New-Item "$un\Old Toolbar" -Force | Out-Null
New-ItemProperty "$un\Old Toolbar" DisplayName -Value "Old Toolbar" -Force | Out-Null
New-ItemProperty "$un\Old Toolbar" UninstallString -Value "C:\Program Files\Old Toolbar\unins.exe" -Force | Out-Null
New-ItemProperty "$un\Old Toolbar" InstallLocation -Value "C:\Program Files\Old Toolbar" -Force | Out-Null
$u = $env:USERPROFILE
Blob "$u\Pictures\Holiday 2025\beach.jpg" 9000000; Blob "$u\Pictures\Holiday 2025\sunset.jpg" 7000000; Blob "$u\Pictures\Holiday 2025\family dinner.jpg" 5200000
New-Item -ItemType Directory "$u\Pictures\Phone backup" -Force | Out-Null
Copy-Item "$u\Pictures\Holiday 2025\beach.jpg" "$u\Pictures\Phone backup\IMG_0412.jpg"; Copy-Item "$u\Pictures\Holiday 2025\sunset.jpg" "$u\Pictures\Phone backup\IMG_0455.jpg"
Blob "$u\Videos\Clips\birthday party.mp4" 48000000; Blob "$u\Videos\Clips\screen recording.mp4" 31000000; Blob "$u\Documents\thesis draft.docx" 6000000
$w = "$u\Documents\Projects\weather-app"; New-Item -ItemType Directory "$w\src" -Force | Out-Null
"[package]`nname=`"weather-app`"`nversion=`"0.1.0`"" | Set-Content "$w\Cargo.toml"; "fn main(){}" | Set-Content "$w\src\main.rs"
Blob "$w\target\debug\weather.exe" 41000000; "Signature: 8a477f597d28d172789f06886806bc55" | Set-Content "$w\target\CACHEDIR.TAG"
$s = "$u\Documents\Projects\shop-website"; New-Item -ItemType Directory "$s\src" -Force | Out-Null
'{"name":"shop-website","version":"1.0.0"}' | Set-Content "$s\package.json"; '{}' | Set-Content "$s\package-lock.json"; Blob "$s\node_modules\react\index.js" 26000000
# Old temporary files for the cleanup, so each run through the app has some.
foreach ($i in 1..40) { $f = "$env:TEMP\setup-cache\part$i.tmp"; Blob $f (6000000 + $i * 90000); (Get-Item $f).LastWriteTime = (Get-Date).AddDays(-40); (Get-Item $f).CreationTime = (Get-Date).AddDays(-40) }
(Get-Item "$env:TEMP\setup-cache").LastWriteTime = (Get-Date).AddDays(-40)
"seeded"
