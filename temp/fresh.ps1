# A PC that never had Cyron: checksums, then the setup's own pages with Enter, as a tester would.
. ./temp/common.ps1; Accent; Theme light; $script:n = "light"
Remove-Item $prefs -Recurse -Force -ErrorAction SilentlyContinue
foreach ($line in Get-Content (Get-ChildItem new -Recurse -Filter SHA256SUMS.txt).FullName) { $hash, $name = $line -split "\s+", 2; $file = Get-ChildItem new -Recurse -File | Where-Object { ($_.Name -replace " ", ".") -eq ($name -replace " ", ".") }; Check "checksum $name" ($file -and (Hash $file.FullName) -eq $hash) }
$feed = (Get-ChildItem new -Recurse -Filter latest.json).FullName
Invoke-WebRequest "https://github.com/Ry0x7/cyron-uninstaller/releases/latest/download/latest.json" -OutFile live.json
Check "0.2.x is offered 0.2.10 now" ((Get-Content live.json -Raw | ConvertFrom-Json).version -eq "0.2.10")
Check "the packed feed is the same file" ((Hash live.json) -eq (Hash $feed))
$q = Start-Process $setup -PassThru; Start-Sleep 5; Screen setup-1; Keys "{ENTER}" 2; Screen setup-2; Keys "{ENTER}" 10; Screen setup-3; Keys "{ENTER}" 2; Screen setup-4; Keys "{ENTER}" 2
Check "setup finished" ($q.WaitForExit(20000)) "exit $($q.ExitCode)"
Watch; Check "Cyron opened from the setup" ($script:p.Path -eq "$here\cyron.exe") $script:p.Path
Check "it is the packed program" ((Hash "$here\cyron.exe") -eq (Hash $packed))
$v = (Get-Item "$here\cyron.exe").VersionInfo; "program: $($v.ProductName) $($v.ProductVersion) $($v.CompanyName)"; "listed: $(Versions)"
Check "listed as beta 2" ((Versions) -eq "Cyron Uninstaller GPUI 0.3.0-beta.2")
Check "Start menu shortcut" (Test-Path $start)
Shot overview; Press "Scan my PC" 45; Shot scanned; Keys "^3" 12; Shot apps; Keys "^4" 14; Shot leftovers; Keys "^5" 14; Shot speed; Keys "^6" 3; Shot removed; Keys "^," 2; Shot settings; Wheel 60; Start-Sleep 1; Shot settings-about $false
Press "Check for updates*" 10; Shot settings-update $false
Close-App; Check "closes by itself" (-not (Get-Process cyron -ErrorAction SilentlyContinue))
Start-Process $start; Watch; Check "opens from the Start menu" ($script:p.Path -eq "$here\cyron.exe"); Close-App
Start-Process "$here\uninstall.exe" /S -Wait
Check "removed" (Gone $here); Check "shortcut removed" (-not (Test-Path $start)); Check "not listed any more" ((Entries).Count -eq 0) (Versions)
