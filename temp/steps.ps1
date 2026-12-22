Start-App light true
Click 660 215 45; Shot overview-scanned
Keys "^2" 20; Shot free-up-space
Click 1167 190 2; Shot free-up-space-review
Click 840 186 1; Click 1245 833 12; Shot free-up-space-cleaned
Keys "^3" 10; Shot apps
Click 500 135 0.5; Keys "Painter" 1.5; Shot apps-search
Click 1200 193 3; Shot uninstall-review
Click 1271 834 6; Shot uninstall-running
Click 630 450 8; Shot uninstall-leftovers
Click 1290 834 8; Shot uninstall-done
Click 1280 834 2; Shot apps-after
Keys "^4" 14; Shot leftovers
Keys "^5" 15; Shot speed-check
Click 480 131 3; Shot speed-startup
Click 575 131 6; Shot speed-now
Click 675 131 4; Shot speed-running
Click 765 131 6; Shot speed-hardware
Keys "^6" 2; Shot removed
Keys "^k" 2; Shot find-a-file
Keys "{ESC}"; Keys "^," 2; Shot settings
Open-Route "--duplicates" "$env:USERPROFILE\Pictures" 6; Shot duplicates
Open-Route "--storage" "$env:USERPROFILE\Documents\Projects" 8; Shot project-files
Open-Route "--analyze" "$env:USERPROFILE" 15; Shot disk-map
Open-Route "--force-delete" "$env:USERPROFILE\Pictures\Phone backup" 4; Shot remove-dialog
