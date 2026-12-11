; SPEAK2MUCH Server for Windows — installer (NSIS 3)
; Installs the server program and the window that runs it (start, stop, log, ports).
Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef SERVER_EXE
  !define SERVER_EXE "..\target\release\speak2much-server.exe"
!endif
!ifndef MANAGER_EXE
  !define MANAGER_EXE "..\target\release\speak2much-server-manager.exe"
!endif
!define APP "SPEAK2MUCH Server"
!define PUBLISHER "SPEAK2MUCH contributors"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Speak2MuchServer"

Name "${APP} ${VERSION}"
OutFile "SPEAK2MUCH-Server-Setup-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\${APP}"
InstallDirRegKey HKLM "Software\${APP}" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
BrandingText "${APP} — run your own voice chat server"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\speak2much-server-manager.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(RunApp)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Portuguese"

LangString RunApp ${LANG_ENGLISH} "Open ${APP}"
LangString RunApp ${LANG_PORTUGUESE} "Abrir o ${APP}"
LangString SecCoreName ${LANG_ENGLISH} "${APP} (required)"
LangString SecCoreName ${LANG_PORTUGUESE} "${APP} (obrigatório)"
LangString SecFwName ${LANG_ENGLISH} "Allow through the Windows Firewall"
LangString SecFwName ${LANG_PORTUGUESE} "Permitir na Firewall do Windows"
LangString SecDeskName ${LANG_ENGLISH} "Desktop shortcut"
LangString SecDeskName ${LANG_PORTUGUESE} "Atalho no ambiente de trabalho"
LangString SecRunName ${LANG_ENGLISH} "Open with Windows"
LangString SecRunName ${LANG_PORTUGUESE} "Abrir com o Windows"
LangString DescCore ${LANG_ENGLISH} "The server and the window to start, stop and watch your servers."
LangString DescCore ${LANG_PORTUGUESE} "O servidor e a janela para arrancar, parar e acompanhar os teus servidores."
LangString DescFw ${LANG_ENGLISH} "Lets people on the network reach the servers (every port they use). You still forward the ports on your router for people outside."
LangString DescFw ${LANG_PORTUGUESE} "Deixa as pessoas da rede chegarem aos servidores (todas as portas que usam). Para quem está fora, encaminhas as portas no router."
LangString DescDesk ${LANG_ENGLISH} "Creates a desktop shortcut."
LangString DescDesk ${LANG_PORTUGUESE} "Cria um atalho no ambiente de trabalho."
LangString DescRun ${LANG_ENGLISH} "Opens the window minimised when you sign in; servers set to start with it start too."
LangString DescRun ${LANG_PORTUGUESE} "Abre a janela minimizada ao iniciar sessão; os servidores marcados para arrancar com ela arrancam também."
LangString Uninstall ${LANG_ENGLISH} "Uninstall"
LangString Uninstall ${LANG_PORTUGUESE} "Desinstalar"

Function .onInit
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Section "$(SecCoreName)" SecCore
  SectionIn RO
  ; a running copy would lock the files: close the window (it stops its servers)
  nsExec::Exec 'taskkill /IM speak2much-server-manager.exe'
  Sleep 3000
  nsExec::Exec 'taskkill /F /IM speak2much-server-manager.exe'
  nsExec::Exec 'taskkill /F /IM speak2much-server.exe'
  SetOutPath "$INSTDIR"
  File "/oname=speak2much-server.exe" "${SERVER_EXE}"
  File "/oname=speak2much-server-manager.exe" "${MANAGER_EXE}"
  File "icon.ico"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
  CreateDirectory "$SMPROGRAMS\${APP}"
  CreateShortcut "$SMPROGRAMS\${APP}\${APP}.lnk" "$INSTDIR\speak2much-server-manager.exe" "" "$INSTDIR\icon.ico"
  CreateShortcut "$SMPROGRAMS\${APP}\$(Uninstall).lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "$(SecFwName)" SecFw
  ; one allow rule for the server program covers every port of every server
  nsExec::Exec 'netsh advfirewall firewall delete rule name=all dir=in program="$INSTDIR\speak2much-server.exe"'
  nsExec::Exec 'netsh advfirewall firewall add rule name="${APP}" dir=in action=allow program="$INSTDIR\speak2much-server.exe" enable=yes profile=any'
SectionEnd

Section "$(SecDeskName)" SecDesk
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\speak2much-server-manager.exe" "" "$INSTDIR\icon.ico"
SectionEnd

Section /o "$(SecRunName)" SecRun
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}" '"$INSTDIR\speak2much-server-manager.exe" --minimized'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "$(DescCore)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecFw} "$(DescFw)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesk} "$(DescDesk)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecRun} "$(DescRun)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

; the servers' folders (rooms, people, chats) stay in %LOCALAPPDATA%\SPEAK2MUCH Server
Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM speak2much-server-manager.exe'
  nsExec::Exec 'taskkill /F /IM speak2much-server.exe'
  nsExec::Exec 'netsh advfirewall firewall delete rule name=all dir=in program="$INSTDIR\speak2much-server.exe"'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}"
  Delete "$INSTDIR\speak2much-server.exe"
  Delete "$INSTDIR\speak2much-server-manager.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}\*.lnk"
  RMDir "$SMPROGRAMS\${APP}"
  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "Software\${APP}"
SectionEnd
