$u = $env:USERPROFILE
foreach ($t in "light", "dark") {
  if ($t -eq "dark") { ./temp/seed.ps1 }
  Start-App $t true
  Open-Route "--duplicates" "$u\Pictures" 6; Shot "duplicates-$t"
  Click 1034 197 2; Shot "duplicates-picked-$t"; Click 500 265 0.5; Keys "beach" 1; Shot "duplicates-search-$t"
  Click 1178 197 3; Shot "duplicates-confirm-$t"
  Click 843 169 5; Keys "^a{BACKSPACE}" 1; Shot "duplicates-done-$t"
}
