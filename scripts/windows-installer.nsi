Unicode true

!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef APP_VI_VERSION
  !define APP_VI_VERSION "0.1.0.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\dist\Saier-Studio-windows-x86_64"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\Saier-Studio-windows-x86_64-setup.exe"
!endif

!define APP_ID "fun.yunle.saier"
!define APP_PUBLISHER "YunLeFun"
!define APP_URL "https://www.yunle.fun/apps/saier"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SaierStudio"

!include "MUI2.nsh"
!include "FileFunc.nsh"

Name "$(BrandName)"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Saier Studio"
InstallDirRegKey HKCU "Software\SaierStudio" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "${APP_VI_VERSION}"
VIAddVersionKey "ProductName" "云绘 (Saier Studio)"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "云绘 · Saier Studio Installer"
VIAddVersionKey "FileVersion" "${APP_VI_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VI_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (C) YunLeFun (MPL-2.0)"

!define MUI_ABORTWARNING
!define MUI_ICON "${STAGE_DIR}\AppIcon.ico"
!define MUI_UNICON "${STAGE_DIR}\AppIcon.ico"
!define MUI_LANGDLL_ALLLANGUAGES
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "Software\SaierStudio"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"

!define MUI_FINISHPAGE_RUN "$INSTDIR\saier-studio.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(LaunchNow)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

LangString BrandName ${LANG_SIMPCHINESE} "云绘 (Saier Studio)"
LangString BrandName ${LANG_ENGLISH} "Saier Studio (云绘)"

LangString ShortcutName ${LANG_SIMPCHINESE} "云绘"
LangString ShortcutName ${LANG_ENGLISH} "Saier"

LangString UninstallLabel ${LANG_SIMPCHINESE} "卸载 云绘"
LangString UninstallLabel ${LANG_ENGLISH} "Uninstall Saier"

LangString LaunchNow ${LANG_SIMPCHINESE} "立即启动 云绘"
LangString LaunchNow ${LANG_ENGLISH} "Launch Saier Studio"

LangString ProjectTypeDesc ${LANG_SIMPCHINESE} "云绘工程文件"
LangString ProjectTypeDesc ${LANG_ENGLISH} "Saier Studio Project"

Function .onInit
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

Section "MainApplication" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  File "${STAGE_DIR}\saier-studio.exe"
  File "${STAGE_DIR}\SDL3.dll"
  File "${STAGE_DIR}\AppIcon.ico"
  File "${STAGE_DIR}\README.txt"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Start Menu & Desktop shortcuts using localized brand name
  CreateDirectory "$SMPROGRAMS\$(ShortcutName)"
  CreateShortcut "$SMPROGRAMS\$(ShortcutName)\$(ShortcutName).lnk" "$INSTDIR\saier-studio.exe" "" "$INSTDIR\saier-studio.exe" 0
  CreateShortcut "$SMPROGRAMS\$(ShortcutName)\$(UninstallLabel).lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\AppIcon.ico" 0
  CreateShortcut "$DESKTOP\$(ShortcutName).lnk" "$INSTDIR\saier-studio.exe" "" "$INSTDIR\saier-studio.exe" 0

  ; Per-user .saier file association
  WriteRegStr HKCU "Software\Classes\.saier" "" "SaierStudio.Project"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Project" "" "$(ProjectTypeDesc)"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Project\DefaultIcon" "" "$INSTDIR\saier-studio.exe,0"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Project\shell\open\command" "" '"$INSTDIR\saier-studio.exe" "%1"'

  ; Install location & Uninstall metadata
  WriteRegStr HKCU "Software\SaierStudio" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "$(BrandName)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\saier-studio.exe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\saier-studio.exe"
  Delete "$INSTDIR\SDL3.dll"
  Delete "$INSTDIR\AppIcon.ico"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\云绘.lnk"
  Delete "$DESKTOP\Saier.lnk"
  Delete "$SMPROGRAMS\云绘\云绘.lnk"
  Delete "$SMPROGRAMS\云绘\卸载 云绘.lnk"
  RMDir "$SMPROGRAMS\云绘"
  Delete "$SMPROGRAMS\Saier\Saier.lnk"
  Delete "$SMPROGRAMS\Saier\Uninstall Saier.lnk"
  RMDir "$SMPROGRAMS\Saier"

  DeleteRegKey HKCU "Software\Classes\.saier"
  DeleteRegKey HKCU "Software\Classes\SaierStudio.Project"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\SaierStudio"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
