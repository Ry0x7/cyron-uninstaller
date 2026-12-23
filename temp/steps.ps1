# Typing in a search box, then moving on with the keyboard only.
$u = $env:USERPROFILE
function S($name) { Shot $name }
Start-App light true
foreach ($f in "Documents\thesis draft.docx") { Open-Route "--force-delete" "$u\$f" 4; Click 846 221 4; Click 895 264 1; Keys "{ESC}" 1 }
Keys "^3" 8; Click 500 135 0.5; Keys "Painter" 1; Keys "^4" 6; S keys-apps-1-leftovers; Keys "^5" 6; S keys-apps-2-speed; Keys "^6" 3; S keys-apps-3-removed
Click 402 131 2; Click 500 180 0.5; Keys "phone" 1; Keys "^2" 6; S keys-activity-1-free-up-space; Keys "^1" 3; S keys-activity-2-overview
Open-Route "--duplicates" "$u\Pictures" 6; Click 500 265 0.5; Keys "beach" 1; S keys-duplicates-0-typed; Keys "^3" 5; S keys-duplicates-1-apps; Keys "^," 3; S keys-duplicates-2-settings
Keys "^4" 6; Click 500 192 0.5; Keys "Painter" 1; S keys-leftovers-0-typed; Keys "^5" 6; S keys-leftovers-1-speed; Keys "^k" 2; S keys-leftovers-2-find
Keys "{ESC}" 1; Keys "^b" 1; S keys-find-closed-sidebar
