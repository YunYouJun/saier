Unicode true

!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef APP_VI_VERSION
  !define APP_VI_VERSION "0.1.0.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\dist\Saier-Studio-WinUI-windows-x86_64"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\Saier-Studio-WinUI-windows-x86_64-setup.exe"
!endif
!ifndef UNINSTALL_LIST
  !define UNINSTALL_LIST "..\dist\winui-uninstall-files.nsh"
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
SetCompressorDictSize 32
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "${APP_VI_VERSION}"
VIAddVersionKey "ProductName" "云绘 (Saier Studio)"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "云绘 · Saier Studio (WinUI 3) Installer"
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

!define MUI_FINISHPAGE_RUN "$INSTDIR\SaierWin.exe"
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

LangString BrushTypeDesc ${LANG_SIMPCHINESE} "云绘笔刷包"
LangString BrushTypeDesc ${LANG_ENGLISH} "Saier Brush Package"

LangString PsdTypeDesc ${LANG_SIMPCHINESE} "Adobe Photoshop 文档 (用云绘打开)"
LangString PsdTypeDesc ${LANG_ENGLISH} "Adobe Photoshop Document (Saier)"

LangString Sai2TypeDesc ${LANG_SIMPCHINESE} "PaintTool SAI2 工程 (用云绘打开)"
LangString Sai2TypeDesc ${LANG_ENGLISH} "PaintTool SAI2 Project (Saier)"

LangString ExtensionTypeDesc ${LANG_SIMPCHINESE} "云绘扩展包"
LangString ExtensionTypeDesc ${LANG_ENGLISH} "Saier Extension Package"

LangString AppLockedAbort ${LANG_SIMPCHINESE} "云绘 (SaierWin.exe 或 saier_studio_ffi.dll) 仍在运行，无法安全更新。请先退出云绘后重试。"
LangString AppLockedAbort ${LANG_ENGLISH} "Saier Studio (SaierWin.exe or saier_studio_ffi.dll) is still running and cannot be updated safely. Please close Saier Studio and try again."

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

  ; Wait up to 5s (25x200ms) for both SaierWin.exe and saier_studio_ffi.dll to unlock after an in-app update
  StrCpy $0 0
  wait_unlock_loop:
    IfFileExists "$INSTDIR\SaierWin.exe" 0 wait_check_dll
      ClearErrors
      FileOpen $1 "$INSTDIR\SaierWin.exe" a
      IfErrors wait_unlock_retry
      FileClose $1
    wait_check_dll:
    IfFileExists "$INSTDIR\saier_studio_ffi.dll" 0 wait_unlock_ok
      ClearErrors
      FileOpen $1 "$INSTDIR\saier_studio_ffi.dll" a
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

  ; Clean obsolete legacy egui binaries while preserving any user project files (*.saier)
  Delete "$INSTDIR\saier-studio.exe"
  Delete "$INSTDIR\SDL3.dll"
  DeleteRegKey HKCU "Software\Classes\Applications\saier-studio.exe"

  ; Clean obsolete HTTP/3 native runtime only when upgrading a previous Saier build whose deps.json owned msquic.dll
  IfFileExists "$INSTDIR\SaierWin.deps.json" 0 skip_del_msquic
    ClearErrors
    FileOpen $1 "$INSTDIR\SaierWin.deps.json" r
    IfErrors skip_del_msquic
    msquic_scan_loop:
      ClearErrors
      FileRead $1 $2
      IfErrors msquic_scan_done
      StrLen $3 $2
      IntOp $3 $3 - 10
      IntCmp $3 0 0 msquic_scan_loop 0
      StrCpy $4 0
      msquic_substr_loop:
        StrCpy $5 $2 10 $4
        StrCmp $5 "msquic.dll" msquic_owned
        IntOp $4 $4 + 1
        IntCmp $4 $3 msquic_substr_loop msquic_substr_loop msquic_scan_loop
    msquic_owned:
      FileClose $1
      Delete "$INSTDIR\msquic.dll"
      Goto skip_del_msquic
    msquic_scan_done:
      FileClose $1
  skip_del_msquic:

  File /r "${STAGE_DIR}\*.*"

!ifdef IMPORT_UNINSTALLER
  File /oname=Uninstall.exe "${IMPORT_UNINSTALLER}"
!else
  WriteUninstaller "$INSTDIR\Uninstall.exe"
!endif

  ; Start Menu & Desktop shortcuts using localized brand name
  CreateDirectory "$SMPROGRAMS\$(ShortcutName)"
  CreateShortcut "$SMPROGRAMS\$(ShortcutName)\$(ShortcutName).lnk" "$INSTDIR\SaierWin.exe" "" "$INSTDIR\SaierWin.exe" 0
  CreateShortcut "$SMPROGRAMS\$(ShortcutName)\$(UninstallLabel).lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\AppIcon.ico" 0
  CreateShortcut "$DESKTOP\$(ShortcutName).lnk" "$INSTDIR\SaierWin.exe" "" "$INSTDIR\SaierWin.exe" 0

  ; Per-user .saier and .saierbrush file associations + non-destructive .psd / .sai2 OpenWith
  WriteRegStr HKCU "Software\Classes\.saier" "" "SaierStudio.Project"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Project" "" "$(ProjectTypeDesc)"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Project\DefaultIcon" "" "$INSTDIR\SaierWin.exe,0"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Project\shell\open\command" "" '"$INSTDIR\SaierWin.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\.saierbrush" "" "SaierStudio.BrushPackage"
  WriteRegStr HKCU "Software\Classes\.saierbrushes" "" "SaierStudio.BrushPackage"
  WriteRegStr HKCU "Software\Classes\SaierStudio.BrushPackage" "" "$(BrushTypeDesc)"
  WriteRegStr HKCU "Software\Classes\SaierStudio.BrushPackage\DefaultIcon" "" "$INSTDIR\SaierWin.exe,0"
  WriteRegStr HKCU "Software\Classes\SaierStudio.BrushPackage\shell\open\command" "" '"$INSTDIR\SaierWin.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\.saierext" "" "SaierStudio.Extension"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Extension" "" "$(ExtensionTypeDesc)"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Extension\DefaultIcon" "" "$INSTDIR\SaierWin.exe,0"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Extension\shell\open\command" "" '"$INSTDIR\SaierWin.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\.psd\OpenWithProgids" "SaierStudio.Psd" ""
  WriteRegStr HKCU "Software\Classes\SaierStudio.Psd" "" "$(PsdTypeDesc)"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Psd\DefaultIcon" "" "$INSTDIR\SaierWin.exe,0"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Psd\shell\open\command" "" '"$INSTDIR\SaierWin.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\.sai2\OpenWithProgids" "SaierStudio.Sai2" ""
  WriteRegStr HKCU "Software\Classes\SaierStudio.Sai2" "" "$(Sai2TypeDesc)"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Sai2\DefaultIcon" "" "$INSTDIR\SaierWin.exe,0"
  WriteRegStr HKCU "Software\Classes\SaierStudio.Sai2\shell\open\command" "" '"$INSTDIR\SaierWin.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe" "FriendlyAppName" "$(BrandName)"
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\DefaultIcon" "" "$INSTDIR\SaierWin.exe,0"
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\shell\open\command" "" '"$INSTDIR\SaierWin.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".saier" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".sai2" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".saierbrush" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".saierbrushes" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".saierext" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".psd" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".png" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".jpg" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".jpeg" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".webp" ""
  WriteRegStr HKCU "Software\Classes\Applications\SaierWin.exe\SupportedTypes" ".bmp" ""

  ; Install location & Uninstall metadata
  WriteRegStr HKCU "Software\SaierStudio" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "$(BrandName)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\SaierWin.exe,0"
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

  Delete "$DESKTOP\云绘.lnk"
  Delete "$DESKTOP\Saier.lnk"
  Delete "$SMPROGRAMS\云绘\云绘.lnk"
  Delete "$SMPROGRAMS\云绘\卸载 云绘.lnk"
  RMDir "$SMPROGRAMS\云绘"
  Delete "$SMPROGRAMS\Saier\Saier.lnk"
  Delete "$SMPROGRAMS\Saier\Uninstall Saier.lnk"
  RMDir "$SMPROGRAMS\Saier"

  ReadRegStr $0 HKCU "Software\Classes\.saier" ""
  StrCmp $0 "SaierStudio.Project" 0 skip_del_saier_default
    DeleteRegValue HKCU "Software\Classes\.saier" ""
  skip_del_saier_default:
  DeleteRegKey HKCU "Software\Classes\SaierStudio.Project"

  ReadRegStr $0 HKCU "Software\Classes\.saierbrush" ""
  StrCmp $0 "SaierStudio.BrushPackage" 0 skip_del_brush_default
    DeleteRegValue HKCU "Software\Classes\.saierbrush" ""
  skip_del_brush_default:
  ReadRegStr $0 HKCU "Software\Classes\.saierbrushes" ""
  StrCmp $0 "SaierStudio.BrushPackage" 0 skip_del_brushes_default
    DeleteRegValue HKCU "Software\Classes\.saierbrushes" ""
  skip_del_brushes_default:
  DeleteRegKey HKCU "Software\Classes\SaierStudio.BrushPackage"

  ReadRegStr $0 HKCU "Software\Classes\.saierext" ""
  StrCmp $0 "SaierStudio.Extension" 0 skip_del_ext_default
    DeleteRegValue HKCU "Software\Classes\.saierext" ""
  skip_del_ext_default:
  DeleteRegKey HKCU "Software\Classes\SaierStudio.Extension"

  DeleteRegValue HKCU "Software\Classes\.psd\OpenWithProgids" "SaierStudio.Psd"
  DeleteRegKey HKCU "Software\Classes\SaierStudio.Psd"
  DeleteRegValue HKCU "Software\Classes\.sai2\OpenWithProgids" "SaierStudio.Sai2"
  DeleteRegKey HKCU "Software\Classes\SaierStudio.Sai2"
  DeleteRegKey HKCU "Software\Classes\Applications\SaierWin.exe"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\SaierStudio"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
!endif
