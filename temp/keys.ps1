foreach ($e in "old", "new") {
  $exe = if ($e -eq "old") { $old } else { $new }
  Start-App light; Keys "^3" 10; Click 565 150 1; Keys "Chrome" 1; $i = 0
  foreach ($k in "^6", "^3", "^,", "^1") { $i++; Keys $k 2.5; Shot "$e-$i" }
}
