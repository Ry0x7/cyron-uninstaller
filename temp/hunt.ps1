$cdb = "C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe"
$k = "HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps"; $dumps = "D:\dumps"
New-Item -ItemType Directory $dumps -Force | Out-Null; New-Item $k -Force | Out-Null
New-ItemProperty $k DumpFolder -Value $dumps -PropertyType ExpandString -Force | Out-Null; New-ItemProperty $k DumpType -Value 2 -PropertyType DWord -Force | Out-Null
Set-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting" Disabled 0 -ErrorAction SilentlyContinue
Set-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting" DontShowUI 1 -ErrorAction SilentlyContinue
cargo build -p cyron-core --examples --locked 2>&1 | Select-Object -Last 1
cargo test -p cyron-core --test leftover_cleanup --locked --no-run 2>&1 | Tee-Object -Variable built | Select-Object -Last 1
$exe = [regex]::Match(($built -join "`n"), "\((target\\[^)]*leftover_cleanup[^)]*\.exe)\)").Groups[1].Value
$exe = (Resolve-Path $exe).Path; Set-Location crates/cyron-core

$bad = 0; $begin = Get-Date
foreach ($i in 1..500) {
  if (((Get-Date) - $begin).TotalMinutes -gt 15) { break }
  $out = & $exe 2>&1; $code = $LASTEXITCODE
  if ($code -ne 0) { $bad++; "RUN $i CODE $('{0:x}' -f $code)"; $out | Select-Object -Last 25; if ($bad -ge 5) { break } }
  elseif ($i % 50 -eq 1) { "RUN $i $($out | Select-String 'test result' | Select-Object -First 1)" }
}
"hunt finished after $i, $bad bad"
if ($bad) { exit 1 }
