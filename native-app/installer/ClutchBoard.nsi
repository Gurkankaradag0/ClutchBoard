; ClutchBoard per-user installer (no admin). Built by tools/release.ts.
; Flags: /S silent, /R restart the app, /UPDATE, /P (old passive updater), /D=<dir>.
; Test builds: /DTEST_MODE /DTEST_ROOT=<dir> use separate registry keys and folders.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"

!ifndef VERSION
  !error "VERSION (x.y.z) is required"
!endif
!ifndef APP_EXE
  !error "APP_EXE must point to the release clutchboard.exe"
!endif
!ifndef OUT_FILE
  !error "OUT_FILE is required"
!endif
!ifndef ASSETS
  !error "ASSETS must point to native-app/assets"
!endif

!define EXE "clutchboard.exe"
!define PUBLISHER "Gürkan Karadağ"

!ifdef TEST_MODE
  !ifndef TEST_ROOT
    !error "TEST_MODE needs TEST_ROOT"
  !endif
  !define PRODUCT "ClutchBoardTest"
  !define OLD_PRODUCT "Valo Tracker Test"
  !define UNINST_ROOT "Software\ClutchBoardTest\Uninstall"
  !define RUN_KEY "Software\ClutchBoardTest\Run"
  !define MANU_ROOT "Software\ClutchBoardTest\Publisher"
  !define ROAMING_DIR "${TEST_ROOT}\Roaming"
  !define LOCAL_DIR "${TEST_ROOT}\Local"
  !define MENU_DIR "${TEST_ROOT}\StartMenu"
  !define DESK_DIR "${TEST_ROOT}\Desktop"
!else
  !define PRODUCT "ClutchBoard"
  !define OLD_PRODUCT "Valo Tracker"
  !define UNINST_ROOT "Software\Microsoft\Windows\CurrentVersion\Uninstall"
  !define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
  !define MANU_ROOT "Software\${PUBLISHER}"
  !define ROAMING_DIR "$APPDATA"
  !define LOCAL_DIR "$LOCALAPPDATA"
  !define MENU_DIR "$SMPROGRAMS"
  !define DESK_DIR "$DESKTOP"
!endif

!define UNINST_KEY "${UNINST_ROOT}\${PRODUCT}"
!define OLD_UNINST_KEY "${UNINST_ROOT}\${OLD_PRODUCT}"
!define MENU_LINK "${MENU_DIR}\${PRODUCT}.lnk"
!define DESK_LINK "${DESK_DIR}\${PRODUCT}.lnk"
!define PIN_LINK "${ROAMING_DIR}\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\${PRODUCT}.lnk"

Name "${PRODUCT}"
OutFile "${OUT_FILE}"
BrandingText "${PRODUCT} ${VERSION}"
ShowInstDetails nevershow
ShowUninstDetails nevershow

!define MUI_ICON "${ASSETS}\icons\icon.ico"
!define MUI_UNICON "${ASSETS}\icons\icon.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${ASSETS}\windows\nsis-header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "${ASSETS}\windows\nsis-header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${ASSETS}\windows\nsis-sidebar.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${ASSETS}\windows\nsis-sidebar.bmp"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
UninstPage custom un.DataPage un.DataLeave
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

LangString InstallFailed ${LANG_ENGLISH} "${PRODUCT} could not be updated because its program file is in use. The installed version was left as it was."
LangString InstallFailed ${LANG_TURKISH} "Program dosyası kullanımda olduğu için ${PRODUCT} güncellenemedi. Kurulu sürüm olduğu gibi bırakıldı."
LangString DataTitle ${LANG_ENGLISH} "App data"
LangString DataTitle ${LANG_TURKISH} "Uygulama verileri"
LangString DataText ${LANG_ENGLISH} "Your settings, match archive and cache are kept unless you choose to delete them."
LangString DataText ${LANG_TURKISH} "Silmeyi seçmezseniz ayarlarınız, maç arşiviniz ve önbellek korunur."
LangString DataCheck ${LANG_ENGLISH} "Delete app data"
LangString DataCheck ${LANG_TURKISH} "Uygulama verilerini sil"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductName" "${PRODUCT}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "CompanyName" "${PUBLISHER}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileDescription" "${PRODUCT} Setup"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "LegalCopyright" "${PUBLISHER}"

Var RestartApp
Var IsUpdate
Var PreviousDir
Var WantDesktop
Var DeleteData
Var DataCheckbox

; Removes the quotes Tauri stored around InstallLocation. In and out: $0.
!macro Unquote
  StrCpy $1 $0 1
  ${If} $1 == '"'
    StrCpy $0 $0 -1 1
  ${EndIf}
!macroend

; Ends the processes running exactly the file $R0 (with $R1 = 1). $R2 counts the matches.
; Matching by full path leaves every other copy alone.
!macro DefineFindApp un
Function ${un}FindApp
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $9
  StrCpy $R2 0
  System::Alloc 16384
  Pop $0
  System::Call 'psapi::EnumProcesses(p r0, i 16384, *i .r1) i .r2'
  ${If} $2 <> 0
    IntOp $1 $1 / 4
    IntOp $1 $1 - 1
    ${For} $3 0 $1
      IntOp $4 $3 * 4
      IntOp $4 $0 + $4
      System::Call '*$4(i .r5)'
      ; QUERY_LIMITED_INFORMATION | TERMINATE | SYNCHRONIZE
      System::Call 'kernel32::OpenProcess(i 0x101001, i 0, i r5) p .r6'
      ${If} $6 <> 0
        System::Call 'kernel32::QueryFullProcessImageNameW(p r6, i 0, w .r7, *i ${NSIS_MAX_STRLEN}) i .r9'
        ${If} $9 <> 0
        ${AndIf} $7 == $R0
          IntOp $R2 $R2 + 1
          ${If} $R1 = 1
            System::Call 'kernel32::TerminateProcess(p r6, i 1)'
            System::Call 'kernel32::WaitForSingleObject(p r6, i 5000)'
          ${EndIf}
        ${EndIf}
        System::Call 'kernel32::CloseHandle(p r6)'
      ${EndIf}
    ${Next}
  ${EndIf}
  System::Free $0
  Pop $9
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Waits up to 15 s for the app at $R0 to exit, then ends it. A running exe cannot be opened
; for writing, which is far cheaper to poll than listing every process.
Function ${un}CloseApp
  Push $0
  Push $1
  ${IfNot} ${FileExists} "$R0"
    Goto done
  ${EndIf}
  System::Call 'kernel32::GetTickCount() i .r1'
  ${Do}
    ClearErrors
    FileOpen $0 "$R0" a
    ${IfNot} ${Errors}
      FileClose $0
      Goto done
    ${EndIf}
    System::Call 'kernel32::GetTickCount() i .r0'
    IntOp $0 $0 - $1
    ${If} $0 >= $R3
      ${ExitDo}
    ${EndIf}
    Sleep 250
  ${Loop}
  StrCpy $R1 1
  Call ${un}FindApp
  done:
  ClearErrors
  Pop $1
  Pop $0
FunctionEnd
!macroend
!insertmacro DefineFindApp ""
!insertmacro DefineFindApp "un."

; Tells Explorer to redraw cached (possibly blank) icons.
!macro RefreshLink LINK
  ${If} ${FileExists} "${LINK}"
    System::Call 'shell32::SHChangeNotify(i 0x2000, i 0x1005, w "${LINK}", p 0)'
  ${EndIf}
!macroend
!macro RefreshShell
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
!macroend

!macro Link PATH
  CreateShortcut "${PATH}" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
!macroend

Function .onInit
  SetShellVarContext current
  ${GetParameters} $R9
  ClearErrors
  ${GetOptions} $R9 "/R" $0
  ${IfNot} ${Errors}
    StrCpy $RestartApp 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R9 "/UPDATE" $0
  ${IfNot} ${Errors}
    StrCpy $IsUpdate 1
  ${EndIf}
  ; Tauri's passive mode (old updaters): no pages, no questions.
  ClearErrors
  ${GetOptions} $R9 "/P" $0
  ${IfNot} ${Errors}
    SetSilent silent
  ${EndIf}

  ReadRegStr $0 HKCU "${UNINST_KEY}" "InstallLocation"
  !insertmacro Unquote
  StrCpy $PreviousDir $0

  ; $INSTDIR is already set only by /D=.
  ${If} $INSTDIR == ""
    ${If} $PreviousDir != ""
      StrCpy $INSTDIR $PreviousDir
    ${ElseIf} ${FileExists} "${LOCAL_DIR}\${PRODUCT}\uninstall.exe"
      ; The Tauri default. It also holds the app's cache folders.
      StrCpy $INSTDIR "${LOCAL_DIR}\${PRODUCT}"
    ${Else}
      StrCpy $INSTDIR "${LOCAL_DIR}\Programs\${PRODUCT}"
    ${EndIf}
    ; Before 0.3.0 the app was "Valo Tracker": install next to it and take over.
    ReadRegStr $0 HKCU "${OLD_UNINST_KEY}" "InstallLocation"
    ${If} $0 != ""
      !insertmacro Unquote
      ${GetParent} $0 $1
      StrCpy $INSTDIR "$1\${PRODUCT}"
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install"
  SetShellVarContext current
  ${If} $PreviousDir != ""
  ${OrIf} ${FileExists} "$INSTDIR\${EXE}"
  ${OrIf} ${FileExists} "$INSTDIR\uninstall.exe"
    StrCpy $IsUpdate 1
  ${EndIf}
  ${If} $IsUpdate != 1
  ${OrIf} ${FileExists} "${DESK_LINK}"
  ${OrIf} ${FileExists} "${DESK_DIR}\${OLD_PRODUCT}.lnk"
    StrCpy $WantDesktop 1
  ${EndIf}

  ; The updater starts this while the app is still closing: CloseApp waits for it.
  StrCpy $R0 "$INSTDIR\${EXE}"
  StrCpy $R3 15000
  Call CloseApp
  ${If} $PreviousDir != ""
  ${AndIf} $PreviousDir != $INSTDIR
    StrCpy $R0 "$PreviousDir\${EXE}"
    StrCpy $R3 15000
    Call CloseApp
  ${EndIf}

  ; The new exe lands beside the old one and is swapped in by rename, so there is always
  ; an app to start.
  SetOutPath "$INSTDIR"
  Delete "$INSTDIR\${EXE}.new"
  Delete "$INSTDIR\${EXE}.old"
  SetOverwrite try
  ClearErrors
  File "/oname=${EXE}.new" "${APP_EXE}"
  ${If} ${Errors}
    Goto failed
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    Rename "$INSTDIR\${EXE}" "$INSTDIR\${EXE}.old"
    ${If} ${Errors}
      Goto failed
    ${EndIf}
  ${EndIf}
  ClearErrors
  Rename "$INSTDIR\${EXE}.new" "$INSTDIR\${EXE}"
  ${If} ${Errors}
    Rename "$INSTDIR\${EXE}.old" "$INSTDIR\${EXE}"
    Goto failed
  ${EndIf}
  Delete "$INSTDIR\${EXE}.old"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Left by the Tauri app and the 0.6.2 installer.
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\legacy-exporter.exe"

  ; A previous copy in another folder.
  ${If} $PreviousDir != ""
  ${AndIf} $PreviousDir != $INSTDIR
    Delete "$PreviousDir\${EXE}"
    Delete "$PreviousDir\uninstall.exe"
    Delete "$PreviousDir\WebView2Loader.dll"
    RMDir "$PreviousDir"
  ${EndIf}

  CreateDirectory "${MENU_DIR}"
  !insertmacro Link "${MENU_LINK}"
  ${If} $WantDesktop == 1
    CreateDirectory "${DESK_DIR}"
    !insertmacro Link "${DESK_LINK}"
  ${EndIf}
  ${If} ${FileExists} "${PIN_LINK}"
    !insertmacro Link "${PIN_LINK}"
  ${EndIf}

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  ; The program files only: $INSTDIR may also hold cache folders.
  ${GetSize} "$INSTDIR" "/M=*.exe /S=0K /G=0" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  ; The silent uninstaller of "Valo Tracker" keeps the app data.
  ReadRegStr $0 HKCU "${OLD_UNINST_KEY}" "UninstallString"
  ${If} $0 != ""
    Exec '$0 /S'
  ${EndIf}

  !insertmacro RefreshLink "${MENU_LINK}"
  !insertmacro RefreshLink "${DESK_LINK}"
  !insertmacro RefreshLink "${PIN_LINK}"
  !insertmacro RefreshShell

  ; Silent runs have no finish page to start the app from.
  ${If} ${Silent}
  ${AndIf} $RestartApp == 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
  Goto done

  failed:
  Delete "$INSTDIR\${EXE}.new"
  SetErrorLevel 2
  MessageBox MB_ICONSTOP|MB_OK "$(InstallFailed)" /SD IDOK
  ; An update must not leave the user without a running app.
  ${If} $RestartApp == 1
  ${AndIf} ${FileExists} "$INSTDIR\${EXE}"
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
  Abort
  done:
SectionEnd

Function un.onInit
  SetShellVarContext current
  StrCpy $DeleteData 0
FunctionEnd

Function un.DataPage
  !insertmacro MUI_HEADER_TEXT "$(DataTitle)" ""
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 24u "$(DataText)"
  Pop $0
  ${NSD_CreateCheckbox} 0 32u 100% 12u "$(DataCheck)"
  Pop $DataCheckbox
  nsDialogs::Show
FunctionEnd

Function un.DataLeave
  ${NSD_GetState} $DataCheckbox $DeleteData
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  StrCpy $R0 "$INSTDIR\${EXE}"
  StrCpy $R3 2000
  Call un.CloseApp

  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\${EXE}.new"
  Delete "$INSTDIR\${EXE}.old"
  Delete "$INSTDIR\uninstall.exe"
  Delete "${MENU_LINK}"
  Delete "${DESK_LINK}"
  DeleteRegValue HKCU "${RUN_KEY}" "${PRODUCT}"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${MANU_ROOT}\${PRODUCT}"
  DeleteRegKey /ifempty HKCU "${MANU_ROOT}"

  ; Never in silent mode: the page is not shown, so the box stays unchecked.
  ${If} $DeleteData = ${BST_CHECKED}
    RMDir /r "${ROAMING_DIR}\${PRODUCT}"
    RMDir /r "${LOCAL_DIR}\${PRODUCT}\WebView"
    RMDir /r "${LOCAL_DIR}\${PRODUCT}\Cache"
    RMDir /r "${LOCAL_DIR}\${PRODUCT}\Logs"
    RMDir /r "${LOCAL_DIR}\${PRODUCT}\instance"
    RMDir "${LOCAL_DIR}\${PRODUCT}"
  ${EndIf}
  RMDir "$INSTDIR"
  !insertmacro RefreshShell
SectionEnd
