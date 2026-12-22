; Cyron Uninstaller GPUI per-user NSIS setup.
;
; Built by scripts/package-windows.mjs, which passes these defines:
;   VERSION            0.2.10              (workspace version)
;   VERSIONWITHBUILD   0.2.10.0            (numeric four-part version)
;   MAINBINARYSRCPATH  ..\..\target\release\cyron.exe
;   OUTFILE            ..\..\target\release\bundle\nsis\Cyron Uninstaller GPUI_0.2.10_x64-setup.exe
;
; The GPUI app is a separate product from the Tauri-era "Cyron Uninstaller"
; and installs beside it. Its name, install folder, uninstall entry,
; shortcuts and HKCU keys all use PRODUCTNAME below, so installing,
; updating or uninstalling one never touches the other. The old app's
; in-app updater is not pointed at this setup.
;
; The /P (passive), /S (silent), /UPDATE, /R and /ARGS flags work as they
; did in the Tauri template.
;
; App data in %APPDATA%\dev.cyron.uninstaller (history, cleanup log,
; quarantine) is shared with the old app on purpose and is never touched
; by install, update or uninstall.

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
  !error "VERSION is not defined. Build with scripts/package-windows.mjs."
!endif
!ifndef VERSIONWITHBUILD
  !error "VERSIONWITHBUILD is not defined."
!endif
!ifndef MAINBINARYSRCPATH
  !error "MAINBINARYSRCPATH is not defined."
!endif
!ifndef OUTFILE
  !error "OUTFILE is not defined."
!endif

!define PRODUCTNAME "Cyron Uninstaller GPUI"
!define MANUFACTURER "Chryypt"
!define HOMEPAGE "https://github.com/Ry0x7/cyron-uninstaller"
!define COPYRIGHT "Copyright © 2026 Chryypt"
!define DESCRIPTION "Windows Application Uninstaller, Disk Analyzer & Cleaner"
!define MAINBINARYNAME "cyron"
!define ICONPATH "..\..\assets\icons\icon.ico"

; Same layout of keys the Tauri template wrote for installMode "currentUser"
; (HKCU), under this product's own name.
!define WINDOWSUNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define UNINSTKEY "${WINDOWSUNINSTKEY}\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"

Name "${PRODUCTNAME}"
BrandingText "${PRODUCTNAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\${PRODUCTNAME}"

; Version resource of the setup executable. scripts/verify-windows-metadata.ps1
; checks these values on every release build.
VIProductVersion "${VERSIONWITHBUILD}"
VIFileVersion "${VERSIONWITHBUILD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${DESCRIPTION}"
VIAddVersionKey "LegalCopyright" "${COPYRIGHT}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"
VIAddVersionKey "InternalName" "CyronUninstallerGPUISetup"
VIAddVersionKey "OriginalFilename" "CyronUninstallerGPUISetup.exe"

Var PassiveMode     ; /P
Var UpdateMode      ; /UPDATE
Var NoShortcutMode  ; /NS
Var LaunchArgs      ; /ARGS, forwarded to the app when /R restarts it
Var InstalledSize
Var InstalledFileCount
Var InstalledDirCount

; ---------------------------------------------------------------------------
; Pages
; ---------------------------------------------------------------------------

!define MUI_ICON "${ICONPATH}"
!define MUI_UNICON "${ICONPATH}"
!define MUI_ABORTWARNING

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_NOAUTOCLOSE
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunMainBinary
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Create a desktop shortcut"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateOrUpdateDesktopShortcut
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_FINISH

!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; ---------------------------------------------------------------------------
; Helpers
; ---------------------------------------------------------------------------

; Waits until the running app releases its executable. The 0.2.x updater exits
; the app right after it starts this setup, so a short wait normally suffices.
; Cyron is never force-closed: a cleanup or quarantine move may be in progress.
!macro EnsureAppClosed UN
Function ${UN}EnsureAppClosed
  StrCpy $R0 0
  retry:
    IfFileExists "$INSTDIR\${MAINBINARYNAME}.exe" 0 done
    ClearErrors
    Delete "$INSTDIR\${MAINBINARYNAME}.exe"
    IfErrors 0 done
    IntOp $R0 $R0 + 1
    ${If} $R0 < 20
      Sleep 500
      Goto retry
    ${EndIf}
    ${If} ${Silent}
      SetErrorLevel 2
      Quit
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${PRODUCTNAME} is still running. Close it, including any AI agent that uses it through --mcp, then choose Retry." /SD IDCANCEL IDRETRY reset
    SetErrorLevel 2
    Quit
  reset:
    StrCpy $R0 0
    Goto retry
  done:
FunctionEnd
!macroend
!insertmacro EnsureAppClosed ""
!insertmacro EnsureAppClosed "un."

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

Function RunMainBinary
  Exec '"$INSTDIR\${MAINBINARYNAME}.exe"'
FunctionEnd

; An update only refreshes shortcuts that the person kept.
Function CreateOrUpdateStartMenuShortcut
  ${If} $NoShortcutMode = 1
    Return
  ${EndIf}
  ${If} $UpdateMode = 1
    IfFileExists "$SMPROGRAMS\${PRODUCTNAME}.lnk" 0 skip
  ${EndIf}
  CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\${MAINBINARYNAME}.exe" 0
  skip:
FunctionEnd

Function CreateOrUpdateDesktopShortcut
  ${If} $NoShortcutMode = 1
    Return
  ${EndIf}
  ${If} $UpdateMode = 1
    IfFileExists "$DESKTOP\${PRODUCTNAME}.lnk" 0 skip
  ${EndIf}
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\${MAINBINARYNAME}.exe" 0
  skip:
FunctionEnd

; ---------------------------------------------------------------------------
; Install
; ---------------------------------------------------------------------------

Function .onInit
  SetShellVarContext current

  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${PRODUCTNAME} needs 64-bit Windows." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}

  StrCpy $PassiveMode 0
  StrCpy $UpdateMode 0
  StrCpy $NoShortcutMode 0
  ${GetParameters} $R1
  ClearErrors
  ${GetOptions} $R1 "/P" $R2
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R1 "/UPDATE" $R2
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R1 "/NS" $R2
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 1
  ${EndIf}

  ; A /D= path wins. Otherwise reuse the folder an earlier install of this
  ; product recorded.
  ${If} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
    ReadRegStr $R3 HKCU "${MANUPRODUCTKEY}" ""
    ${If} $R3 != ""
      StrCpy $INSTDIR $R3
    ${EndIf}
  ${EndIf}
FunctionEnd

Section Install
  SetOutPath "$INSTDIR"

  Call EnsureAppClosed

  File "/oname=${MAINBINARYNAME}.exe" "${MAINBINARYSRCPATH}"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Remembered for the next install or update.
  WriteRegStr HKCU "${MANUPRODUCTKEY}" "" "$INSTDIR"

  ; Remove a differently named main binary left by an older setup.
  ReadRegStr $R4 HKCU "${UNINSTKEY}" "MainBinaryName"
  ${If} $R4 != ""
  ${AndIf} $R4 != "${MAINBINARYNAME}.exe"
    Delete "$INSTDIR\$R4"
  ${EndIf}
  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"

  ; Add/Remove Programs entry.
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "${HOMEPAGE}"
  WriteRegStr HKCU "${UNINSTKEY}" "URLUpdateInfo" "${HOMEPAGE}"
  WriteRegStr HKCU "${UNINSTKEY}" "HelpLink" "${HOMEPAGE}"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K /G=0" $InstalledSize $InstalledFileCount $InstalledDirCount
  IntFmt $InstalledSize "0x%08X" $InstalledSize
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$InstalledSize"

  Call CreateOrUpdateStartMenuShortcut

  ; The finish page offers the desktop shortcut; silent and passive runs skip it.
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Call CreateOrUpdateDesktopShortcut
  ${EndIf}

  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

; /R restarts the app after a silent or passive install, as the updater asks.
Function .onInstSuccess
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${GetParameters} $R1
    ClearErrors
    ${GetOptions} $R1 "/R" $R2
    ${IfNot} ${Errors}
      StrCpy $LaunchArgs ""
      ClearErrors
      ${GetOptions} $R1 "/ARGS" $LaunchArgs
      Exec '"$INSTDIR\${MAINBINARYNAME}.exe" $LaunchArgs'
    ${EndIf}
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------------------
; Uninstall
; ---------------------------------------------------------------------------

Function un.onInit
  SetShellVarContext current
  StrCpy $PassiveMode 0
  StrCpy $UpdateMode 0
  ${GetParameters} $R1
  ClearErrors
  ${GetOptions} $R1 "/P" $R2
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R1 "/UPDATE" $R2
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

Section Uninstall
  Call un.EnsureAppClosed

  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  ${If} $UpdateMode <> 1
    Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
  ${EndIf}

  DeleteRegKey HKCU "${UNINSTKEY}"

  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd
