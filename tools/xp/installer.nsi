; Experimental per-user package. Keep application data outside the install tree.
Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!define APP "tg-rs XP x64 (experimental)"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\tg-rs-xp-x64"
Name "${APP}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\tg-rs-xp-x64"
BrandingText "tg-rs ${VERSION} · Windows XP Professional x64 SP2"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${PAYLOAD}\LICENSE"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\tg-rs.exe"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--mock"
!define MUI_FINISHPAGE_RUN_TEXT "$(OpenDemo)"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

LangString OpenDemo ${LANG_ENGLISH} "Open the offline demo"
LangString OpenDemo ${LANG_RUSSIAN} "Открыть демо без подключения к Telegram"
LangString WrongOS ${LANG_ENGLISH} "This test build requires 64-bit Windows (AMD64)."
LangString WrongOS ${LANG_RUSSIAN} "Для этой тестовой сборки нужна 64-битная Windows (AMD64)."
LangString Occupied ${LANG_ENGLISH} "The destination is not empty. Remove the previous test build first."
LangString Occupied ${LANG_RUSSIAN} "Папка установки занята. Сначала удалите предыдущую тестовую сборку."

Function .onInit
  ; GetNativeSystemInfo reports the host architecture even under WOW64.
  System::Alloc 36
  Pop $0
  System::Call 'kernel32::GetNativeSystemInfo(p r0)'
  System::Call '*$0(&i2.r1)'
  System::Free $0
  ${If} $1 != 9
    MessageBox MB_OK|MB_ICONSTOP "$(WrongOS)" /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  ReadRegStr $0 HKCU "${KEY}" "UninstallString"
  StrCmp $0 "" 0 occupied
  IfFileExists "$SMPROGRAMS\${APP}\*.*" occupied
  IfFileExists "$INSTDIR\*.*" 0 ready
  occupied:
    MessageBox MB_OK|MB_ICONSTOP "$(Occupied)" /SD IDOK
    SetErrorLevel 3
    Abort
  ready:
FunctionEnd

Section "tg-rs"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}\tg-rs.exe"
  File "${PAYLOAD}\tdjson.dll"
  File "${PAYLOAD}\msvcp140.dll"
  File "${PAYLOAD}\ucrtbase.dll"
  File "${PAYLOAD}\LICENSE"
  File "${PAYLOAD}\NOTICE"
  File "${PAYLOAD}\XP-README.txt"
  File "${PAYLOAD}\YY-LICENSE.txt"
  File "${PAYLOAD}\LTL-LICENSE.txt"
  File "${PAYLOAD}\NSIS-COPYING.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\${APP}"
  CreateShortcut "$SMPROGRAMS\${APP}\tg-rs.lnk" "$INSTDIR\tg-rs.exe"
  CreateShortcut "$SMPROGRAMS\${APP}\Demo (offline).lnk" "$INSTDIR\tg-rs.exe" "--mock"
  CreateShortcut "$SMPROGRAMS\${APP}\Readme.lnk" "$INSTDIR\XP-README.txt"
  CreateShortcut "$SMPROGRAMS\${APP}\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\tg-rs.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$INSTDIR\tg-rs.exe"
  Delete "$INSTDIR\tdjson.dll"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\ucrtbase.dll"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\XP-README.txt"
  Delete "$INSTDIR\YY-LICENSE.txt"
  Delete "$INSTDIR\LTL-LICENSE.txt"
  Delete "$INSTDIR\NSIS-COPYING.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}\tg-rs.lnk"
  Delete "$SMPROGRAMS\${APP}\Demo (offline).lnk"
  Delete "$SMPROGRAMS\${APP}\Readme.lnk"
  Delete "$SMPROGRAMS\${APP}\Uninstall.lnk"
  RMDir "$SMPROGRAMS\${APP}"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
