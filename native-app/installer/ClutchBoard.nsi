Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "StrFunc.nsh"
${StrStr}

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef APP_EXE
  !error "APP_EXE must point to the release clutchboard.exe"
!endif
!ifndef LEGACY_EXPORTER_EXE
  !error "LEGACY_EXPORTER_EXE must point to the Tauri compatibility executable"
!endif
!ifndef WEBVIEW2_LOADER
  !error "WEBVIEW2_LOADER must point to WebView2Loader.dll"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "ClutchBoard-Setup.exe"
!endif
!ifndef ICON_FILE
  !error "ICON_FILE must point to the ClutchBoard icon.ico"
!endif
!ifndef HEADER_IMAGE
  !error "HEADER_IMAGE must point to the branded NSIS header bitmap"
!endif
!ifndef SIDEBAR_IMAGE
  !error "SIDEBAR_IMAGE must point to the branded NSIS sidebar bitmap"
!endif

Name "ClutchBoard"
OutFile "${OUT_FILE}"
Icon "${ICON_FILE}"
UninstallIcon "${ICON_FILE}"
InstallDir "$LOCALAPPDATA\Programs\ClutchBoard"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClutchBoard" "InstallLocation"
RequestExecutionLevel user
ShowInstDetails hide
ShowUnInstDetails hide

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClutchBoard"
!define APP_EXE_NAME "clutchboard.exe"
!define APP_LINK "$SMPROGRAMS\ClutchBoard.lnk"

Var RestartApp

!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${HEADER_IMAGE}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDEBAR_IMAGE}"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${SIDEBAR_IMAGE}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

Function .onInit
  ${GetParameters} $0
  ${StrStr} $RestartApp $0 "/R"
  ${StrStr} $1 $0 "/UPDATE"
  ${If} $1 == ""
    StrCpy $RestartApp "1"
  ${EndIf}
FunctionEnd

Section "Install"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  ; The update is launched while ClutchBoard is still closing itself. Wait for Windows to end it
  ; before replacing the running image. There is no user data under this installation directory.
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /T /IM ${APP_EXE_NAME}'
  Pop $0
  ; If WebView localStorage exists and no snapshot has been exported yet, use the old app's
  ; own WebView2 runtime once. On failure abort before replacing the installed executable.
  IfFileExists "$APPDATA\ClutchBoard\native-migration.json" migration_ready
  IfFileExists "$APPDATA\ClutchBoard\native-imported.json" migration_ready
  IfFileExists "$LOCALAPPDATA\ClutchBoard\WebView\EBWebView\Default\Local Storage\leveldb\*.*" 0 migration_ready
  SetOutPath "$PLUGINSDIR"
  File /oname=legacy-exporter.exe "${LEGACY_EXPORTER_EXE}"
  File /oname=WebView2Loader.dll "${WEBVIEW2_LOADER}"
  ExecWait '"$PLUGINSDIR\legacy-exporter.exe" --clutchboard-export' $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP|MB_OK "Could not preserve existing ClutchBoard preferences. The installed app was left in place."
    Abort
  ${EndIf}
  IfFileExists "$APPDATA\ClutchBoard\native-migration.json" migration_ready
  MessageBox MB_ICONSTOP|MB_OK "The previous ClutchBoard preferences could not be exported. The installed app was left in place."
  Abort
  migration_ready:
  Delete "$INSTDIR\${APP_EXE_NAME}"
  Delete "$INSTDIR\WebView2Loader.dll"
  File /oname=${APP_EXE_NAME} "${APP_EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS"
  CreateShortcut "${APP_LINK}" "$INSTDIR\${APP_EXE_NAME}"
  CreateShortcut "$DESKTOP\ClutchBoard.lnk" "$INSTDIR\${APP_EXE_NAME}"

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "ClutchBoard"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Gürkan Karadağ"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  ${If} $RestartApp != ""
    ExecShell "open" "$INSTDIR\${APP_EXE_NAME}"
  ${EndIf}
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /T /IM ${APP_EXE_NAME}'
  Pop $0
  Delete "${APP_LINK}"
  Delete "$DESKTOP\ClutchBoard.lnk"
  Delete "$INSTDIR\${APP_EXE_NAME}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
