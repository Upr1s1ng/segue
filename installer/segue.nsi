; Per-user installer: no admin rights, everything lives in the user's own profile.
; Built by tools\release.ps1, which passes VERSION, EXE, OUT and, if there is a certificate, SIGN.
;   Silent: Segue-Setup.exe /S [/AUTOSTART]      uninstall.exe /S [/PURGE]
Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include Sections.nsh
!include WinVer.nsh
!include x64.nsh

!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVED "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Segue"

Name "Segue"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Segue"
BrandingText "Segue ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Segue"
VIAddVersionKey CompanyName "Segue"
VIAddVersionKey FileDescription "Segue Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "Copyright (C) 2026 Segue"
!ifdef SIGN
  !uninstfinalize '${SIGN} "%1"' = 0
  !finalize '${SIGN} "%1"' = 0
!endif

!define MUI_ICON "..\assets\segue.ico"
!define MUI_UNICON "..\assets\segue.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\segue.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Segue now"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Segue" Main
  SectionIn RO
  ; The new exe closes whatever copy is running, wherever that one was started from.
  InitPluginsDir
  File "/oname=$PLUGINSDIR\segue.exe" "${EXE}"
  ExecWait '"$PLUGINSDIR\segue.exe" --stop' $0
  ${If} $0 <> 0
    DetailPrint "The running Segue could not be closed ($0)."
  ${EndIf}

  SetOutPath "$INSTDIR"
  ; The watchdog process needs a moment longer to let go of the file.
  StrCpy $1 0
  ${Do}
    ClearErrors
    CopyFiles /SILENT "$PLUGINSDIR\segue.exe" "$INSTDIR\segue.exe"
    ${IfNot} ${Errors}
      ${ExitDo}
    ${EndIf}
    IntOp $1 $1 + 1
    ${If} $1 > 20
      SetErrorLevel 3
      MessageBox MB_ICONSTOP "segue.exe is in use and could not be replaced. Quit Segue from its tray icon and try again." /SD IDOK
      Abort
    ${EndIf}
    Sleep 250
  ${Loop}

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Segue.lnk" "$INSTDIR\segue.exe" "--settings"
  WriteRegStr HKCU "${UNINST}" DisplayName "Segue"
  WriteRegStr HKCU "${UNINST}" DisplayVersion "${VERSION}"
  WriteRegStr HKCU "${UNINST}" Publisher "Segue"
  WriteRegStr HKCU "${UNINST}" DisplayIcon "$INSTDIR\segue.exe"
  WriteRegStr HKCU "${UNINST}" InstallLocation "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" UninstallString '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST}" QuietUninstallString '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST}" NoModify 1
  WriteRegDWORD HKCU "${UNINST}" NoRepair 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST}" EstimatedSize $0
SectionEnd

; Same value, same wording as the switch in Segue's own settings.
Section /o "Start Segue with Windows" Autostart
  WriteRegStr HKCU "${RUN}" "Segue" '"$INSTDIR\segue.exe"'
  DeleteRegValue HKCU "${APPROVED}" "Segue"
SectionEnd

Section "-"
  ${IfNot} ${SectionIsSelected} ${Autostart}
    DeleteRegValue HKCU "${RUN}" "Segue"
  ${EndIf}
SectionEnd

Function .onInit
  ${IfNot} ${AtLeastWin10}
  ${OrIfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Segue needs 64-bit Windows 10 or 11." /SD IDOK
    Abort
  ${EndIf}
  ; An update keeps the choice made before.
  ReadRegStr $0 HKCU "${RUN}" "Segue"
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/AUTOSTART" $2
  ${IfNot} ${Errors}
    StrCpy $0 "on"
  ${EndIf}
  ${If} $0 != ""
    !insertmacro SelectSection ${Autostart}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  ; Quits Segue, then puts the user's own lock screen picture and wallpaper back.
  ExecWait '"$INSTDIR\segue.exe" --give-back' $0
  DetailPrint "Original wallpapers: $0"
  ${If} $0 = 2
    MessageBox MB_ICONINFORMATION "Windows never gave Segue a copy of your old lock screen picture (this happens with Windows Spotlight), so it cannot be put back automatically. You can choose it again in Settings > Personalisation > Lock screen." /SD IDOK
  ${ElseIf} $0 <> 0
    MessageBox MB_ICONEXCLAMATION|MB_YESNO "Your original wallpapers could not be put back. Your lock screen picture is kept in $LOCALAPPDATA\Segue as lock-original.img.$\n$\nRemove Segue anyway?" /SD IDYES IDYES +3
    SetErrorLevel 4
    Abort
  ${EndIf}

  StrCpy $1 0
  ${Do}
    ClearErrors
    Delete "$INSTDIR\segue.exe"
    ${IfNot} ${Errors}
    ${OrIf} $1 > 20
      ${ExitDo}
    ${EndIf}
    IntOp $1 $1 + 1
    Sleep 250
  ${Loop}
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Segue.lnk"
  DeleteRegValue HKCU "${RUN}" "Segue"
  DeleteRegValue HKCU "${APPROVED}" "Segue"
  DeleteRegKey HKCU "${UNINST}"

  Delete "$LOCALAPPDATA\Segue\segue.log"
  Delete "$LOCALAPPDATA\Segue\segue.old.log"
  Delete "$LOCALAPPDATA\Segue\pictures\ready-*.bin"
  Delete "$LOCALAPPDATA\Segue\pictures\*.tmp"
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/PURGE" $2
  ${IfNot} ${Errors}
    Goto purge
  ${EndIf}
  MessageBox MB_ICONQUESTION|MB_YESNO|MB_DEFBUTTON2 "Also delete your Segue settings, saved presets and the copies of pictures you chose?" /SD IDNO IDNO keep
  purge:
  Delete "$LOCALAPPDATA\Segue\settings.txt"
  Delete "$LOCALAPPDATA\Segue\presets.txt"
  Delete "$LOCALAPPDATA\Segue\favourites.txt"
  Delete "$LOCALAPPDATA\Segue\safety.txt"
  Delete "$LOCALAPPDATA\Segue\pictures\*.png"
  RMDir "$LOCALAPPDATA\Segue\pictures"
  keep:
  ; Goes only if nothing of the user's is left in it.
  RMDir "$LOCALAPPDATA\Segue"
SectionEnd
