$cdb = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe" -ErrorAction SilentlyContinue
"debugger: $cdb"
cargo test -p cyron-core --test leftover_cleanup --locked --no-run 2>&1 | Tee-Object -Variable built | Select-Object -Last 3
$exe = [regex]::Match(($built -join "`n"), "\((target\\[^)]*leftover_cleanup[^)]*\.exe)\)").Groups[1].Value
$exe = (Resolve-Path $exe).Path; "exe $exe"; Set-Location crates/cyron-core
$bad = 0
foreach ($i in 1..70) {
  if ($cdb) { $out = & $cdb.FullName -g -G -y (Split-Path $exe) -c "sxd -c `".echo CRASHED; .exr -1; .ecxr; kp 40; ~*kp 14; q`" av; g; q" $exe 2>&1 } else { $out = & $exe 2>&1; if ($LASTEXITCODE -lt 0) { $out += "CRASHED $LASTEXITCODE" } }
  $text = $out -join "`n"
  $line = ($out | Select-String "test result" | Select-Object -First 1)
  if ($text -match "CRASHED|c0000005|Access violation") { $bad++; "RUN $i CRASH"; $out | Select-Object -Last 220; if ($bad -ge 2) { break } } elseif ($text -match "FAILED") { "RUN $i FAILED"; $out | Select-String "FAILED|panicked" -Context 0, 3 } elseif ($i % 10 -eq 1) { "RUN $i $line" }
}
"hunt finished, $bad crashes"
