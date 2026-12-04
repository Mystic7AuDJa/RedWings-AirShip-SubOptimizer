; Red Wings: Enterprise - Windows installer (NSIS 3, Modern UI 2)
; Build: makensis -DVERSION=2.0.2 -DSRC=<folder with red-wings.exe etc.> -DOUT=<setup.exe> app/installer/setup.nsi
Unicode true
SetCompressor /SOLID lzma

!ifndef VERSION
  !define VERSION "2.0.2"
!endif
!ifndef SRC
  !error "Pass -DSRC=<staging folder>"
!endif
!ifndef OUT
  !define OUT "FFXIV-RedWings-Enterprise-Setup-${VERSION}.exe"
!endif

!define APPNAME   "Red Wings Enterprise"
!define DISPLAY   "FFXIV - Red Wings Enterprise"
!define PUBLISHER "Red Wings Enterprise"
!define EXE       "red-wings.exe"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\RedWingsEnterprise"
!define DATADIR   "$APPDATA\RedWingsEnterprise"
; Evergreen WebView2 runtime client GUID
!define WV2KEY    "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

Name "${DISPLAY}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${APPNAME}"
InstallDirRegKey HKCU "${UNINSTKEY}" "InstallLocation"
RequestExecutionLevel user
BrandingText "${DISPLAY} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${DISPLAY}"
VIAddVersionKey "FileDescription" "${DISPLAY} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "MIT License. FINAL FANTASY XIV (c) SQUARE ENIX"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"

!define MUI_ICON   "${SRC}\icon.ico"
!define MUI_UNICON "${SRC}\icon.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "${DISPLAY} ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "FFXIV Free Company submarine and airship planner.$\r$\n$\r$\nRoutes, builds, leveling plans and loot value with marketboard prices from Ascian Marketboard or Universalis.$\r$\n$\r$\nYour fleet, settings and price cache live in %APPDATA%\RedWingsEnterprise and are kept when you update."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${DISPLAY}"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\README.md"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Open the README"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${SRC}\LICENSE.txt"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${DISPLAY} needs 64-bit Windows 10 or 11."
    Abort
  ${EndIf}
FunctionEnd

; Close a running copy so files can be replaced.
!macro CloseApp
  nsExec::ExecToStack 'tasklist /FI "IMAGENAME eq ${EXE}" /NH'
  Pop $0
  Pop $1
  ${If} $0 == 0
    StrCpy $2 $1 11
    ${If} $2 != "INFO: No ta"
    ${AndIf} $1 != ""
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "${DISPLAY} is running. Click OK to close it and continue." IDOK +2
      Abort
      nsExec::Exec 'taskkill /IM ${EXE} /F'
      Sleep 800
    ${EndIf}
  ${EndIf}
!macroend

Section "!${DISPLAY} (required)" SecMain
  SectionIn RO
  !insertmacro CloseApp
  SetOutPath "$INSTDIR"
  ; Clean files from earlier versions, keep nothing user-owned here (user data is in %APPDATA%).
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\redwings-cli.exe"
  RMDir /r "$INSTDIR\data"
  RMDir /r "$INSTDIR\docs"

  File "${SRC}\${EXE}"
  File "${SRC}\WebView2Loader.dll"
  File "${SRC}\redwings-cli.exe"
  File "${SRC}\icon.ico"
  File "${SRC}\README.md"
  File "${SRC}\LICENSE.txt"
  File "${SRC}\THIRD_PARTY.md"
  SetOutPath "$INSTDIR\data"
  File "${SRC}\data\gamedata.json"
  File "${SRC}\data\loot.json"
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Start Menu entry, named like the other apps (Game - App)
  CreateShortcut "$SMPROGRAMS\${DISPLAY}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\icon.ico" 0

  ; Add/Remove Programs (per user)
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${DISPLAY}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  SectionGetSize ${SecMain} $0
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" $0

  ; WebView2 runtime (preinstalled on Windows 11; may be missing on Windows 10)
  ClearErrors
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\${WV2KEY}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\${WV2KEY}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    MessageBox MB_YESNO|MB_ICONQUESTION "${DISPLAY} needs the Microsoft Edge WebView2 Runtime, which was not found.$\r$\n$\r$\nOpen Microsoft's download page now?" IDNO +2
    ExecShell "open" "https://developer.microsoft.com/microsoft-edge/webview2/#download-section"
  ${EndIf}
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\${DISPLAY}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\icon.ico" 0
SectionEnd

LangString DESC_Main ${LANG_ENGLISH} "The planner, its command-line tool, the shipped game-data snapshot and the research memo."
LangString DESC_Desktop ${LANG_ENGLISH} "Put a shortcut on the desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_Main)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_Desktop)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ---------------------------------------------------------------- uninstall
Section "un.${DISPLAY}" UnSecMain
  SectionIn RO
  !insertmacro CloseApp
  Delete "$SMPROGRAMS\${DISPLAY}.lnk"
  Delete "$DESKTOP\${DISPLAY}.lnk"
  RMDir /r "$INSTDIR\data"
  RMDir /r "$INSTDIR\docs"
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\redwings-cli.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD_PARTY.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTKEY}"
SectionEnd

Section /o "un.Also delete my fleet, settings and price cache" UnSecData
  RMDir /r "${DATADIR}"
  RMDir /r "$LOCALAPPDATA\app.redwings.enterprise" ; WebView2 cache
SectionEnd

LangString DESC_UnData ${LANG_ENGLISH} "Removes %APPDATA%\RedWingsEnterprise (fleet, unlocked sectors, settings, cached prices, refreshed game data). Leave unticked to keep them for a later reinstall."
!insertmacro MUI_UNFUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecData} $(DESC_UnData)
!insertmacro MUI_UNFUNCTION_DESCRIPTION_END
