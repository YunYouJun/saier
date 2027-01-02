Unicode true

!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef APP_VI_VERSION
  !define APP_VI_VERSION "0.1.0.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\dist\YunMerch-windows-x86_64"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\YunMerch-windows-x86_64-setup.exe"
!endif
!ifndef UNINSTALL_LIST
  !define UNINSTALL_LIST "..\dist\merch-uninstall-files.nsh"
!endif

!define APP_ID "fun.yunle.saier.merch"
!define APP_PUBLISHER "YunLeFun"
!define APP_URL "https://www.yunle.fun/apps/yunmerch"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\YunMerch"

!include "MUI2.nsh"
!include "FileFunc.nsh"

Name "$(BrandName)"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\YunMerch"
InstallDirRegKey HKCU "Software\YunMerch" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "${APP_VI_VERSION}"
VIAddVersionKey "ProductName" "云打样 (YunMerch)"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "云打样 · YunMerch (WinUI 3) Installer"
VIAddVersionKey "FileVersion" "${APP_VI_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VI_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (C) YunLeFun (MPL-2.0)"

!define MUI_ABORTWARNING
!define MUI_ICON "${STAGE_DIR}\AppIcon.ico"
!define MUI_UNICON "${STAGE_DIR}\AppIcon.ico"
!define MUI_LANGDLL_ALLLANGUAGES
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "Software\YunMerch"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"

!define MUI_FINISHPAGE_RUN "$INSTDIR\SaierMerchWin.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(LaunchNow)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!ifndef IMPORT_UNINSTALLER
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!endif

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

LangString BrandName ${LANG_SIMPCHINESE} "云打样"
LangString BrandName ${LANG_ENGLISH} "YunMerch"

LangString ShortcutName ${LANG_SIMPCHINESE} "云打样"
LangString ShortcutName ${LANG_ENGLISH} "YunMerch"

LangString UninstallLabel ${LANG_SIMPCHINESE} "卸载 云打样"
LangString UninstallLabel ${LANG_ENGLISH} "Uninstall YunMerch"

LangString LaunchNow ${LANG_SIMPCHINESE} "立即启动 云打样"
LangString LaunchNow ${LANG_ENGLISH} "Launch YunMerch"

LangString ProjectTypeDesc ${LANG_SIMPCHINESE} "云打样工程文件"
LangString ProjectTypeDesc ${LANG_ENGLISH} "YunMerch Project"

LangString AppLockedAbort ${LANG_SIMPCHINESE} "云打样 (SaierMerchWin.exe 或 saier_merch_ffi.dll) 仍在运行，无法安全更新。请先退出云打样后重试。"
LangString AppLockedAbort ${LANG_ENGLISH} "YunMerch (SaierMerchWin.exe or saier_merch_ffi.dll) is still running and cannot be updated safely. Please close YunMerch and try again."

Function .onInit
  IfSilent done
  !insertmacro MUI_LANGDLL_DISPLAY
  done:
FunctionEnd

!ifndef IMPORT_UNINSTALLER
Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd
!endif

Section "MainApplication" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  ; Wait up to 5s (25x200ms) for both SaierMerchWin.exe and saier_merch_ffi.dll to unlock
  StrCpy $0 0
  wait_unlock_loop:
    IfFileExists "$INSTDIR\SaierMerchWin.exe" 0 wait_check_dll
      ClearErrors
      FileOpen $1 "$INSTDIR\SaierMerchWin.exe" a
      IfErrors wait_unlock_retry
      FileClose $1
    wait_check_dll:
    IfFileExists "$INSTDIR\saier_merch_ffi.dll" 0 wait_unlock_ok
      ClearErrors
      FileOpen $1 "$INSTDIR\saier_merch_ffi.dll" a
      IfErrors wait_unlock_retry
      FileClose $1
    Goto wait_unlock_ok
    wait_unlock_retry:
      IntOp $0 $0 + 1
      IntCmp $0 25 wait_locked_abort wait_unlock_sleep wait_locked_abort
    wait_unlock_sleep:
      Sleep 200
      Goto wait_unlock_loop
  wait_locked_abort:
    SetErrorLevel 1
    IfSilent +2
      MessageBox MB_ICONSTOP|MB_OK "$(AppLockedAbort)"
    Abort "$(AppLockedAbort)"
  wait_unlock_ok:

  File /r "${STAGE_DIR}\*.*"

!ifdef IMPORT_UNINSTALLER
  File /oname=Uninstall.exe "${IMPORT_UNINSTALLER}"
!else
  WriteUninstaller "$INSTDIR\Uninstall.exe"
!endif

  ; Remove legacy 云造 shortcuts when upgrading
  Delete "$DESKTOP\云造.lnk"
  Delete "$SMPROGRAMS\云造\云造.lnk"
  Delete "$SMPROGRAMS\云造\卸载 云造.lnk"
  RMDir "$SMPROGRAMS\云造"

  ; Start Menu & Desktop shortcuts using localized brand name
  CreateDirectory "$SMPROGRAMS\$(ShortcutName)"
  CreateShortcut "$SMPROGRAMS\$(ShortcutName)\$(ShortcutName).lnk" "$INSTDIR\SaierMerchWin.exe" "" "$INSTDIR\SaierMerchWin.exe" 0
  CreateShortcut "$SMPROGRAMS\$(ShortcutName)\$(UninstallLabel).lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\AppIcon.ico" 0
  CreateShortcut "$DESKTOP\$(ShortcutName).lnk" "$INSTDIR\SaierMerchWin.exe" "" "$INSTDIR\SaierMerchWin.exe" 0

  ; Per-user .saiermerch file association
  WriteRegStr HKCU "Software\Classes\.saiermerch" "" "YunMerch.Project"
  WriteRegStr HKCU "Software\Classes\YunMerch.Project" "" "$(ProjectTypeDesc)"
  WriteRegStr HKCU "Software\Classes\YunMerch.Project\DefaultIcon" "" "$INSTDIR\SaierMerchWin.exe,0"
  WriteRegStr HKCU "Software\Classes\YunMerch.Project\shell\open\command" "" '"$INSTDIR\SaierMerchWin.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe" "FriendlyAppName" "$(BrandName)"
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\DefaultIcon" "" "$INSTDIR\SaierMerchWin.exe,0"
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\shell\open\command" "" '"$INSTDIR\SaierMerchWin.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\SupportedTypes" ".saiermerch" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\SupportedTypes" ".png" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\SupportedTypes" ".jpg" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\SupportedTypes" ".jpeg" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierMerchWin.exe\SupportedTypes" ".webp" ""

  ; Install location & Uninstall metadata
  WriteRegStr HKCU "Software\YunMerch" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "$(BrandName)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\SaierMerchWin.exe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

!ifdef EXPORT_UNINSTALLER
  !uninstfinalize 'copy /Y "%1" "${EXPORT_UNINSTALLER}" >nul' = 0
!endif

!ifndef IMPORT_UNINSTALLER
Section "Uninstall"
  ; Remove only explicit packaged files/dirs so user projects saved in $INSTDIR are never deleted
  !include "${UNINSTALL_LIST}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\云打样.lnk"
  Delete "$DESKTOP\云造.lnk"
  Delete "$DESKTOP\YunMerch.lnk"
  Delete "$SMPROGRAMS\云打样\云打样.lnk"
  Delete "$SMPROGRAMS\云打样\卸载 云打样.lnk"
  RMDir "$SMPROGRAMS\云打样"
  Delete "$SMPROGRAMS\云造\云造.lnk"
  Delete "$SMPROGRAMS\云造\卸载 云造.lnk"
  RMDir "$SMPROGRAMS\云造"
  Delete "$SMPROGRAMS\YunMerch\YunMerch.lnk"
  Delete "$SMPROGRAMS\YunMerch\Uninstall YunMerch.lnk"
  RMDir "$SMPROGRAMS\YunMerch"

  ReadRegStr $0 HKCU "Software\Classes\.saiermerch" ""
  StrCmp $0 "YunMerch.Project" 0 skip_del_saiermerch_default
    DeleteRegValue HKCU "Software\Classes\.saiermerch" ""
  skip_del_saiermerch_default:
  DeleteRegKey HKCU "Software\Classes\YunMerch.Project"

  DeleteRegKey HKCU "Software\Classes\Applications\SaierMerchWin.exe"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\YunMerch"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
!endif
