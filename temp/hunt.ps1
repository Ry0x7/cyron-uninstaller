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
foreach ($i in 1..400) {
  if (((Get-Date) - $begin).TotalMinutes -gt 17) { break }
  $out = & $cdb -hd -g -G -y (Split-Path $exe) -c "g; .echo STACK; .exr -1; k 45; .echo OTHERS; ~*k 16; lm; q" $exe 2>&1
  $text = $out -join "`n"
  if ($text -match "c0000005|Access violation") { $bad++; "RUN $i CRASH"; $at = ($out | Select-String "Access violation" | Select-Object -First 1).LineNumber; $out | Select-Object -Skip ([Math]::Max(0, $at - 40)) -First 330; if ($bad -ge 2) { break } }
  elseif ($i % 20 -eq 1) { "RUN $i $($out | Select-String 'test result' | Select-Object -First 1)" }
}
"hunt finished after $i, $bad crashes"
