; SPEAK2MUCH — Windows installer (NSIS 3)
Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef EXE
  !define EXE "..\target\release\speak2much.exe"
!endif
!define APP "SPEAK2MUCH"
!define PUBLISHER "SPEAK2MUCH contributors"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Speak2Much"

Name "${APP} ${VERSION}"
OutFile "SPEAK2MUCH-Setup-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\${APP}"
InstallDirRegKey HKLM "Software\${APP}" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
BrandingText "${APP} — lightweight voice chat with P2P screen sharing"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_ABORTWARNING
!define MUI_LANGDLL_ALLLANGUAGES
!define MUI_FINISHPAGE_RUN "$INSTDIR\speak2much.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(RunApp)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Languages (add more with MUI_LANGUAGE + LangString below)
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Portuguese"

LangString RunApp ${LANG_ENGLISH} "Open ${APP}"
LangString RunApp ${LANG_PORTUGUESE} "Abrir o ${APP}"
LangString SecCoreName ${LANG_ENGLISH} "${APP} (required)"
LangString SecCoreName ${LANG_PORTUGUESE} "${APP} (obrigatório)"
LangString SecFwName ${LANG_ENGLISH} "Allow through the firewall (needed for P2P)"
LangString SecFwName ${LANG_PORTUGUESE} "Permitir na Firewall (necessário para P2P)"
LangString SecDeskName ${LANG_ENGLISH} "Desktop shortcut"
LangString SecDeskName ${LANG_PORTUGUESE} "Atalho no ambiente de trabalho"
LangString SecRunName ${LANG_ENGLISH} "Start with Windows"
LangString SecRunName ${LANG_PORTUGUESE} "Iniciar com o Windows"
LangString SecFpsName ${LANG_ENGLISH} "Measure FPS in games (performance overlay)"
LangString SecFpsName ${LANG_PORTUGUESE} "Medir FPS nos jogos (overlay de desempenho)"
LangString DescFps ${LANG_ENGLISH} "Adds your Windows user to Performance Log Users, so SPEAK2MUCH can count the frames of the game in front without running as administrator. Takes effect after you sign out and in."
LangString DescFps ${LANG_PORTUGUESE} "Junta o teu utilizador do Windows ao grupo Performance Log Users, para o SPEAK2MUCH contar os frames do jogo sem correr como administrador. Funciona depois de terminares sessão e voltares a entrar."
LangString DescCore ${LANG_ENGLISH} "The ${APP} client."
LangString DescCore ${LANG_PORTUGUESE} "O cliente ${APP}."
LangString DescFw ${LANG_ENGLISH} "Adds a Windows Firewall rule for the P2P screen-sharing connections."
LangString DescFw ${LANG_PORTUGUESE} "Cria uma regra na Firewall do Windows para as ligações P2P de partilha de ecrã."
LangString DescDesk ${LANG_ENGLISH} "Creates a desktop shortcut."
LangString DescDesk ${LANG_PORTUGUESE} "Cria um atalho no ambiente de trabalho."
LangString DescRun ${LANG_ENGLISH} "Opens ${APP} minimised when you sign in."
LangString DescRun ${LANG_PORTUGUESE} "Abre o ${APP} minimizado ao iniciar sessão."
LangString FwFailed ${LANG_ENGLISH} "The Windows Firewall rule could not be added. Direct screen sharing may not reach you; you can fix it later in Options → System."
LangString FwFailed ${LANG_PORTUGUESE} "Não foi possível criar a regra na Firewall do Windows. A partilha de ecrã direta pode não te chegar; podes corrigir depois em Opções → Sistema."
LangString Uninstall ${LANG_ENGLISH} "Uninstall"
LangString Uninstall ${LANG_PORTUGUESE} "Desinstalar"

Function .onInit
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Section "$(SecCoreName)" SecCore
  SectionIn RO
  ; close a running instance
  nsExec::Exec 'taskkill /F /IM speak2much.exe'
  SetOutPath "$INSTDIR"
  File "/oname=speak2much.exe" "${EXE}"
  File "icon.ico"
  ; NVIDIA: OpenGL "present method: native" for speak2much.exe (no black flicker while live)
  nsExec::Exec '"$INSTDIR\speak2much.exe" --nvidia-profile'
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ; let normal users write here, so the app can update itself without asking for admin
  nsExec::Exec 'icacls "$INSTDIR" /grant *S-1-5-32-545:(OI)(CI)M /T /Q'
  Delete "$INSTDIR\speak2much.old.exe"
  WriteRegStr HKLM "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
  CreateDirectory "$SMPROGRAMS\${APP}"
  CreateShortcut "$SMPROGRAMS\${APP}\${APP}.lnk" "$INSTDIR\speak2much.exe" "" "$INSTDIR\icon.ico"
  CreateShortcut "$SMPROGRAMS\${APP}\$(Uninstall).lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "$(SecFwName)" SecFw
  ; Remove EVERY inbound rule for this exe first, including the "block" rules Windows
  ; creates when someone clicks Cancel on its "allow access?" prompt (block beats allow).
  nsExec::Exec 'netsh advfirewall firewall delete rule name=all dir=in program="$INSTDIR\speak2much.exe"'
  nsExec::Exec 'netsh advfirewall firewall delete rule name="${APP}"'
  ; one allow rule, all profiles (home, work and public networks), TCP and UDP
  nsExec::ExecToStack 'netsh advfirewall firewall add rule name="${APP}" dir=in action=allow program="$INSTDIR\speak2much.exe" enable=yes profile=any'
  Pop $0
  Pop $1
  StrCmp $0 "0" fw_ok
    DetailPrint "Firewall: $1"
    IfSilent fw_ok
    MessageBox MB_ICONEXCLAMATION|MB_OK "$(FwFailed)"
  fw_ok:
SectionEnd

Section "$(SecDeskName)" SecDesk
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\speak2much.exe" "" "$INSTDIR\icon.ico"
SectionEnd

Section "$(SecFpsName)" SecFps
  ; S-1-5-32-559 is "Performance Log Users" in every Windows language
  nsExec::Exec 'powershell -NoProfile -ExecutionPolicy Bypass -Command "try { Add-LocalGroupMember -SID S-1-5-32-559 -Member ([System.Security.Principal.WindowsIdentity]::GetCurrent().Name) -ErrorAction Stop } catch {}"'
SectionEnd

Section /o "$(SecRunName)" SecRun
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Speak2Much" '"$INSTDIR\speak2much.exe" --minimized'
SectionEnd

; automatic updates: the client runs the installer with /S and expects to be reopened
Function .onInstSuccess
  IfSilent 0 +2
    Exec '"$INSTDIR\speak2much.exe"'
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "$(DescCore)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecFw} "$(DescFw)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesk} "$(DescDesk)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecRun} "$(DescRun)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecFps} "$(DescFps)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM speak2much.exe'
  nsExec::Exec 'netsh advfirewall firewall delete rule name=all dir=in program="$INSTDIR\speak2much.exe"'
  nsExec::Exec 'netsh advfirewall firewall delete rule name="${APP}"'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Speak2Much"
  DeleteRegKey HKCU "Software\Classes\speak2much"
  Delete "$INSTDIR\speak2much.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}\*.lnk"
  RMDir "$SMPROGRAMS\${APP}"
  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "Software\${APP}"
SectionEnd
