# Beta 1 in use beside 0.2.10, then beta 2 over it.
. ./temp/common.ps1; ./temp/seed.ps1; Accent
Start-Process $setup210 /S -Wait; $was210 = Hash "$here210\cyron.exe"; Check "0.2.10 installed" ([bool]$was210)
Start-Process $setup1 /S -Wait; Check "beta 1 installed" ((Hash "$here\cyron.exe") -eq (Hash $old)); "listed: $(Versions)"
$script:exe = "$here\cyron.exe"; Start-App dark
$doc = "$u\Documents\thesis draft.docx"; $pic = "$u\Pictures\Phone backup\IMG_0412.jpg"; $docHash = Hash $doc; $picHash = Hash $pic
foreach ($f in $doc, "$u\Pictures\Phone backup") { Open-Route "--force-delete" $f 4; Click 846 221 4; Click 895 264 1; Keys "{ESC}" 1 }
Check "beta 1 moved both to Recently removed" (-not (Test-Path $doc) -and -not (Test-Path $pic))
Click 116 85 1; Keys "^1" 1; Click 775 205 50; Shot beta1-overview; Keys "^6" 3; Shot beta1-removed
"--- setup while beta 1 is open"
$q = Start-Process $setup /S -PassThru; $q.WaitForExit(60000) | Out-Null; Check "setup stops and beta 1 is unharmed" ($q.ExitCode -eq 2 -and (Hash "$here\cyron.exe") -eq (Hash $old) -and (Get-Process cyron -ErrorAction SilentlyContinue)) "exit $($q.ExitCode)"
Close-App
function State { Get-ChildItem $prefs -Recurse -File | ForEach-Object { "$($_.FullName.Substring($prefs.Length)) $(Hash $_.FullName)" } }
$before = State; "files kept by beta 1: $($before.Count)"; Get-ChildItem $prefs | Format-Table Name, Length | Out-String
"--- setup after beta 1 is closed"
$q = Start-Process $setup /S -Wait -PassThru; "setup exit $($q.ExitCode)"
Check "beta 2 is in its place" ((Hash "$here\cyron.exe") -eq (Hash $packed)); "listed: $(Versions)"
Check "one beta listed, beside 0.2.10" ((Versions) -match "GPUI 0\.3\.0-beta\.2" -and (Entries).Count -eq 2)
Check "settings, history and removed files unchanged" (-not (Compare-Object $before (State)))
Start-Process $start; Watch; Check "beta 2 opens" ($script:p.Path -eq "$here\cyron.exe"); $script:n = "dark"
Shot beta2-overview; Keys "^6" 3; Shot beta2-removed; Check "both can be put back" ((Find "Put back").Count -eq 2) "$((Find 'Put back').Count)"
Press "Put back" 5; Press "Put back" 5; Shot beta2-put-back
Check "both came back as they were" ((Hash $doc) -eq $docHash -and (Hash $pic) -eq $picHash)
Keys "^3" 10; Shot beta2-apps; Keys "^," 2; Shot beta2-settings; Get-Content "$prefs\ui-preferences.json"; Close-App
"--- update as the app would start it, with beta 2 open"
Start-Process $start; Watch; $q = Start-Process $setup "/P /R /UPDATE" -PassThru; Start-Sleep 1; $script:p.CloseMainWindow() | Out-Null; $q.WaitForExit(60000) | Out-Null; Watch
Check "it reopened" ($script:p.Path -eq "$here\cyron.exe"); Close-App
"--- remove beta 2"
Start-Process "$here\uninstall.exe" /S -Wait
Check "beta 2 removed" (Gone $here); Check "0.2.10 untouched" ((Hash "$here210\cyron.exe") -eq $was210); Check "history kept" (Test-Path "$prefs\cleanup-log.json"); "listed: $(Versions)"
$old210 = Start-Process "$here210\cyron.exe" -PassThru; Start-Sleep 8; Check "0.2.10 still opens" (-not $old210.HasExited); $old210.Kill(); Start-Sleep 2
"--- the MSI over beta 1's MSI, as administrator"
$q = Start-Process msiexec "/i `"$msi1`" /qn" -Wait -PassThru; "beta 1 exit $($q.ExitCode)"; Check "beta 1 MSI installed" ((Hash "$mine\cyron.exe") -eq (Hash $old))
$q = Start-Process msiexec "/i `"$msi`" /qn /l*v msi.log" -Wait -PassThru; "beta 2 exit $($q.ExitCode)"; "listed: $(Versions)"
Check "beta 2 MSI took its place" ((Hash "$mine\cyron.exe") -eq (Hash $packed)); Check "listed once" ((Entries).Count -eq 2)
$script:exe = "$mine\cyron.exe"; Start-App light; Check "MSI copy opens" (-not $script:p.HasExited); Shot msi; Close-App
$q = Start-Process msiexec "/x `"$msi`" /qn" -Wait -PassThru; "remove exit $($q.ExitCode)"; Check "MSI copy removed" (-not (Test-Path "$mine\cyron.exe")); "listed: $(Versions)"
