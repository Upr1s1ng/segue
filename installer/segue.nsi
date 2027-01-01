; Per-user installer: no admin rights, everything lives in the user's own profile.
; Built by tools\release.ps1, which passes VERSION, EXE, OUT and, if there is a certificate, SIGN.
;   Silent: Segue-Setup.exe /S [/AUTOSTART]      uninstall.exe /S [/PURGE]
;   From Segue's own settings: Segue-Setup.exe /S /UPDATE starts Segue again afterwards, and
;   uninstall.exe /INAPP /PURGE or /KEEP asks nothing twice but still says when something goes wrong.
; APP is another name only in tools\test-setup.ps1, so that the test never meets the real Segue.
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

!ifndef APP
  !define APP "Segue"
!endif
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVED "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"

Name "Segue"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "${UNINST}" "InstallLocation"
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
!define MUI_PAGE_CUSTOMFUNCTION_PRE un.Asked
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var Update  ; 1 = started by Segue itself
Var Ran     ; the tray program was running
Var InApp   ; 1 = Segue has already asked

; Back to where the user pressed the button.
!macro Back
  ${If} $Ran = 1
    Exec '"$INSTDIR\segue.exe"'
  ${EndIf}
  Exec '"$INSTDIR\segue.exe" --settings about'
!macroend

Section "Segue" Main
  SectionIn RO
  ; The new exe closes whatever copy is running, wherever that one was started from.
  InitPluginsDir
  File "/oname=$PLUGINSDIR\segue.exe" "${EXE}"
  StrCpy $Ran 0
  FindWindow $0 "${APP}Main"
  ${If} $0 <> 0
    StrCpy $Ran 1
  ${EndIf}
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
      ${If} $Update = 1
        !insertmacro Back
      ${EndIf}
      Abort
    ${EndIf}
    Sleep 250
  ${Loop}

  ; What finds the things in the user's own pictures. Segue also works without it, so it is no reason to give up.
  SetOverwrite try
  File "..\assets\model\u2netp.onnx"
  File "..\assets\model\u2netp-license.txt"
  SetOverwrite on

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\segue.exe" "--settings"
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
  WriteRegStr HKCU "${RUN}" "${APP}" '"$INSTDIR\segue.exe"'
  DeleteRegValue HKCU "${APPROVED}" "${APP}"
SectionEnd

Section "-"
  ${IfNot} ${SectionIsSelected} ${Autostart}
    DeleteRegValue HKCU "${RUN}" "${APP}"
  ${EndIf}
SectionEnd

Section "-"
  ${If} $Update = 1
    !insertmacro Back
  ${EndIf}
SectionEnd

Function .onInit
  ${IfNot} ${AtLeastWin10}
  ${OrIfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Segue needs 64-bit Windows 10 or 11." /SD IDOK
    Abort
  ${EndIf}
  ; An update keeps the choice made before.
  ReadRegStr $0 HKCU "${RUN}" "${APP}"
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/AUTOSTART" $2
  ${IfNot} ${Errors}
    StrCpy $0 "on"
  ${EndIf}
  ClearErrors
  ${GetOptions} $1 "/UPDATE" $2
  ${IfNot} ${Errors}
    StrCpy $Update 1
  ${EndIf}
  ${If} $0 != ""
    !insertmacro SelectSection ${Autostart}
  ${EndIf}
FunctionEnd

Function un.onInit
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/INAPP" $2
  ${IfNot} ${Errors}
    StrCpy $InApp 1
  ${EndIf}
FunctionEnd

Function un.Asked
  ${If} $InApp = 1
    Abort
  ${EndIf}
FunctionEnd

Section "Uninstall"
  ${If} $InApp = 1
    SetAutoClose true
  ${EndIf}
  ; Quits Segue, then puts the user's own lock screen picture and wallpaper back.
  ExecWait '"$INSTDIR\segue.exe" --give-back' $0
  DetailPrint "Original wallpapers: $0"
  ${If} $0 = 2
    MessageBox MB_ICONINFORMATION "Windows never gave Segue a copy of your old lock screen picture (this happens with Windows Spotlight), so it cannot be put back automatically. You can choose it again in Settings > Personalisation > Lock screen." /SD IDOK
  ${ElseIf} $0 <> 0
    MessageBox MB_ICONEXCLAMATION|MB_YESNO "Your original wallpapers could not be put back. Your lock screen picture is kept in $LOCALAPPDATA\${APP} as lock-original.img.$\n$\nRemove Segue anyway?" /SD IDYES IDYES anyway
    SetErrorLevel 4
    ${If} $InApp = 1
      StrCpy $Ran 1
      !insertmacro Back
      Quit
    ${EndIf}
    Abort
    anyway:
  ${EndIf}

  StrCpy $1 0
  ${Do}
    ClearErrors
    Delete "$INSTDIR\u2netp.onnx"
    Delete "$INSTDIR\segue.exe"
    ${IfNot} ${Errors}
    ${OrIf} $1 > 20
      ${ExitDo}
    ${EndIf}
    IntOp $1 $1 + 1
    Sleep 250
  ${Loop}
  Delete "$INSTDIR\u2netp-license.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegValue HKCU "${RUN}" "${APP}"
  DeleteRegValue HKCU "${APPROVED}" "${APP}"
  DeleteRegKey HKCU "${UNINST}"

  Delete "$LOCALAPPDATA\${APP}\segue.log"
  Delete "$LOCALAPPDATA\${APP}\segue.old.log"
  Delete "$LOCALAPPDATA\${APP}\update.txt"
  Delete "$LOCALAPPDATA\${APP}\Segue-*-Setup.exe"
  Delete "$LOCALAPPDATA\${APP}\depth.onnx"
  Delete "$LOCALAPPDATA\${APP}\depth.tmp"
  Delete "$LOCALAPPDATA\${APP}\pictures\ready-*.bin"
  Delete "$LOCALAPPDATA\${APP}\pictures\*.tmp"
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/PURGE" $2
  ${IfNot} ${Errors}
    Goto purge
  ${EndIf}
  ClearErrors
  ${GetOptions} $1 "/KEEP" $2
  ${IfNot} ${Errors}
    Goto keep
  ${EndIf}
  MessageBox MB_ICONQUESTION|MB_YESNO|MB_DEFBUTTON2 "Also delete your Segue settings, saved presets and the copies of pictures you chose?" /SD IDNO IDNO keep
  purge:
  Delete "$LOCALAPPDATA\${APP}\settings.txt"
  Delete "$LOCALAPPDATA\${APP}\presets.txt"
  Delete "$LOCALAPPDATA\${APP}\favourites.txt"
  Delete "$LOCALAPPDATA\${APP}\safety.txt"
  Delete "$LOCALAPPDATA\${APP}\pictures\*.png"
!if "${APP}" == "Segue" ; the test must not reach the real folder
  RMDir "$LOCALAPPDATA\Segue\pictures"
!endif
  keep:
!if "${APP}" == "Segue"
  ; Goes only if nothing of the user's is left in it.
  RMDir "$LOCALAPPDATA\Segue"
!endif
  ${If} $InApp = 1
    MessageBox MB_ICONINFORMATION "Segue is uninstalled." /SD IDOK
  ${EndIf}
SectionEnd
