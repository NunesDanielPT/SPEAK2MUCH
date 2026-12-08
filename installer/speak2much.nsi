; SPEAK2MUCH — instalador Windows (NSIS 3)
Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef EXE
  !define EXE "..\target\release\speak2much.exe"
!endif
!define APP "SPEAK2MUCH"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Speak2Much"

Name "${APP} ${VERSION}"
OutFile "SPEAK2MUCH-Setup-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\${APP}"
InstallDirRegKey HKLM "Software\${APP}" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
BrandingText "${APP} — voz leve e partilha de ecrã P2P"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "Instalador ${APP}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "NunesDanielPT"
VIAddVersionKey "LegalCopyright" "MIT"

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\speak2much.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir o ${APP}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Portuguese"

Section "${APP} (obrigatório)" SecCore
  SectionIn RO
  ; fechar instância aberta
  nsExec::Exec 'taskkill /F /IM speak2much.exe'
  SetOutPath "$INSTDIR"
  File "/oname=speak2much.exe" "${EXE}"
  File "icon.ico"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "NunesDanielPT"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
  CreateDirectory "$SMPROGRAMS\${APP}"
  CreateShortcut "$SMPROGRAMS\${APP}\${APP}.lnk" "$INSTDIR\speak2much.exe" "" "$INSTDIR\icon.ico"
  CreateShortcut "$SMPROGRAMS\${APP}\Desinstalar.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Permitir na Firewall (necessário para P2P)" SecFw
  nsExec::Exec 'netsh advfirewall firewall delete rule name="${APP}"'
  nsExec::Exec 'netsh advfirewall firewall add rule name="${APP}" dir=in action=allow program="$INSTDIR\speak2much.exe" enable=yes profile=any'
SectionEnd

Section "Atalho no ambiente de trabalho" SecDesk
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\speak2much.exe" "" "$INSTDIR\icon.ico"
SectionEnd

Section /o "Iniciar com o Windows" SecRun
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Speak2Much" '"$INSTDIR\speak2much.exe" --minimized'
SectionEnd

; atualização automática: o cliente corre o instalador com /S e espera ser reaberto
Function .onInstSuccess
  IfSilent 0 +2
    Exec '"$INSTDIR\speak2much.exe"'
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "O cliente ${APP}."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecFw} "Cria uma regra na Firewall do Windows para as ligações P2P de partilha de ecrã."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesk} "Cria um atalho no ambiente de trabalho."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecRun} "Abre o ${APP} minimizado ao iniciar sessão."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM speak2much.exe'
  nsExec::Exec 'netsh advfirewall firewall delete rule name="${APP}"'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Speak2Much"
  Delete "$INSTDIR\speak2much.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}\Desinstalar.lnk"
  RMDir "$SMPROGRAMS\${APP}"
  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "Software\${APP}"
SectionEnd
