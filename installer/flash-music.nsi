; FlashMusic 纯原生 Rust 版 NSIS 安装脚本（Unicode / 用户级免提权）
; 包标识符：xyz.byqy.flashmusic（严禁触碰 UserChoice）

Unicode True
!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"

!define APP_NAME "FlashMusic"
!ifndef APP_VERSION
  !define APP_VERSION "1.6.0"
!endif
!define APP_ID "xyz.byqy.flashmusic"
!define APP_PROGID "xyz.byqy.flashmusic.audio"
!define APP_PLUGIN_PROGID "xyz.byqy.flashmusic.plugin"
!define APP_CAP_KEY "Software\Classes\xyz.byqy.flashmusic.Capabilities"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"
!define EXE_NAME "flash-music.exe"
!ifndef EXE_DIR
  !define EXE_DIR "..\target\release"
!endif

Name "${APP_NAME}"
OutFile "..\dist\FlashMusic_${APP_VERSION}_x64-setup.exe"
InstallDir "$LOCALAPPDATA\${APP_NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID /FINAL lzma
SetCompressorDictSize 32

!define MUI_ICON "..\assets\icons\icon.ico"
!define MUI_UNICON "..\assets\icons\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE_NAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
UninstPage custom un.DataOptionPageCreate un.DataOptionPageLeave
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

LangString MsgRunningInstall ${LANG_SIMPCHINESE} "检测到 FlashMusic 正在运行，是否关闭当前运行的程序并继续安装？"
LangString MsgRunningInstall ${LANG_ENGLISH} "FlashMusic is currently running. Close it and continue installing?"
LangString MsgRunningInstall ${LANG_RUSSIAN} "FlashMusic сейчас запущен. Закрыть программу и продолжить установку?"

LangString MsgRunningUninstall ${LANG_SIMPCHINESE} "检测到 FlashMusic 正在运行，是否关闭当前运行的程序并继续卸载？"
LangString MsgRunningUninstall ${LANG_ENGLISH} "FlashMusic is currently running. Close it and continue uninstalling?"
LangString MsgRunningUninstall ${LANG_RUSSIAN} "FlashMusic сейчас запущен. Закрыть программу и продолжить удаление?"

LangString MsgKillFailed ${LANG_SIMPCHINESE} "无法自动关闭 FlashMusic，请手动从系统托盘退出后重试。"
LangString MsgKillFailed ${LANG_ENGLISH} "Unable to close FlashMusic automatically. Please exit it from the system tray and try again."
LangString MsgKillFailed ${LANG_RUSSIAN} "Не удалось автоматически закрыть FlashMusic. Закройте программу в системном трее и повторите попытку."

LangString MsgDeleteAppData ${LANG_SIMPCHINESE} "同时删除应用数据（歌单、收藏、播放记录与设置）"
LangString MsgDeleteAppData ${LANG_ENGLISH} "Also delete application data (playlists, favorites, history, and settings)"
LangString MsgDeleteAppData ${LANG_RUSSIAN} "Также удалить данные приложения (плейлисты, избранное, историю и настройки)"

Var DeleteAppDataCheckbox
Var DeleteAppDataState

Function .onInit
  ; 检测是否已有正在运行的 flash-music.exe，询问用户是否自动关闭后继续安装
  nsExec::ExecToStack 'cmd /C tasklist /FI "IMAGENAME eq ${EXE_NAME}" | find /I "${EXE_NAME}"'
  Pop $0
  Pop $1
  ${If} $0 == 0
    MessageBox MB_ICONQUESTION|MB_YESNO "$(MsgRunningInstall)" /SD IDYES IDYES close_running
    Abort
  close_running:
    nsExec::ExecToStack 'taskkill /F /T /IM "${EXE_NAME}"'
    Pop $0
    Pop $1
    Sleep 600
    nsExec::ExecToStack 'cmd /C tasklist /FI "IMAGENAME eq ${EXE_NAME}" | find /I "${EXE_NAME}"'
    Pop $0
    Pop $1
    ${If} $0 == 0
      MessageBox MB_ICONSTOP|MB_OK "$(MsgKillFailed)"
      Abort
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  ; 卸载前同样检测运行态并询问是否自动关闭，并校验进程确实退出
  nsExec::ExecToStack 'cmd /C tasklist /FI "IMAGENAME eq ${EXE_NAME}" | find /I "${EXE_NAME}"'
  Pop $0
  Pop $1
  ${If} $0 == 0
    MessageBox MB_ICONQUESTION|MB_YESNO "$(MsgRunningUninstall)" /SD IDYES IDYES un_close_running
    Abort
  un_close_running:
    nsExec::ExecToStack 'taskkill /F /T /IM "${EXE_NAME}"'
    Pop $0
    Pop $1
    Sleep 600
    nsExec::ExecToStack 'cmd /C tasklist /FI "IMAGENAME eq ${EXE_NAME}" | find /I "${EXE_NAME}"'
    Pop $0
    Pop $1
    ${If} $0 == 0
      MessageBox MB_ICONSTOP|MB_OK "$(MsgKillFailed)"
      Abort
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install"
  SetOutPath "$INSTDIR"
  File "${EXE_DIR}\${EXE_NAME}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; 开始菜单与桌面快捷方式
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\${EXE_NAME}" 0
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\${EXE_NAME}" 0

  ; 卸载注册表信息
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "byqy"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE_NAME},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ; 注册音频 ProgID（xyz.byqy.flashmusic.audio）
  WriteRegStr HKCU "Software\Classes\${APP_PROGID}" "" "FlashMusic Audio"
  WriteRegStr HKCU "Software\Classes\${APP_PROGID}\DefaultIcon" "" "$INSTDIR\${EXE_NAME},0"
  WriteRegStr HKCU "Software\Classes\${APP_PROGID}\shell\open\command" "" '"$INSTDIR\${EXE_NAME}" "%1"'

  ; 注册插件包 ProgID（xyz.byqy.flashmusic.plugin）与 .fmplugin 双击打开关联
  WriteRegStr HKCU "Software\Classes\${APP_PLUGIN_PROGID}" "" "FlashMusic Plugin Package"
  WriteRegStr HKCU "Software\Classes\${APP_PLUGIN_PROGID}\DefaultIcon" "" "$INSTDIR\${EXE_NAME},0"
  WriteRegStr HKCU "Software\Classes\${APP_PLUGIN_PROGID}\shell\open\command" "" '"$INSTDIR\${EXE_NAME}" "%1"'
  WriteRegStr HKCU "Software\Classes\.fmplugin" "" "${APP_PLUGIN_PROGID}"
  WriteRegStr HKCU "Software\Classes\.fmplugin\OpenWithProgids" "${APP_PLUGIN_PROGID}" ""

  ; 注册 Windows 默认应用 Capabilities 与 RegisteredApplications（严禁写 UserChoice）
  WriteRegStr HKCU "${APP_CAP_KEY}" "ApplicationName" "${APP_NAME}"
  WriteRegStr HKCU "${APP_CAP_KEY}" "ApplicationDescription" "FlashMusic local music player"
  WriteRegStr HKCU "${APP_CAP_KEY}" "ApplicationIcon" "$INSTDIR\${EXE_NAME},0"

  WriteRegStr HKCU "${APP_CAP_KEY}\FileAssociations" ".mp3" "${APP_PROGID}"
  WriteRegStr HKCU "${APP_CAP_KEY}\FileAssociations" ".flac" "${APP_PROGID}"
  WriteRegStr HKCU "${APP_CAP_KEY}\FileAssociations" ".wav" "${APP_PROGID}"
  WriteRegStr HKCU "${APP_CAP_KEY}\FileAssociations" ".m4a" "${APP_PROGID}"
  WriteRegStr HKCU "${APP_CAP_KEY}\FileAssociations" ".ogg" "${APP_PROGID}"

  WriteRegStr HKCU "Software\Classes\.mp3\OpenWithProgids" "${APP_PROGID}" ""
  WriteRegStr HKCU "Software\Classes\.flac\OpenWithProgids" "${APP_PROGID}" ""
  WriteRegStr HKCU "Software\Classes\.wav\OpenWithProgids" "${APP_PROGID}" ""
  WriteRegStr HKCU "Software\Classes\.m4a\OpenWithProgids" "${APP_PROGID}" ""
  WriteRegStr HKCU "Software\Classes\.ogg\OpenWithProgids" "${APP_PROGID}" ""

  WriteRegStr HKCU "Software\RegisteredApplications" "${APP_ID}" "${APP_CAP_KEY}"

  ; 通知资源管理器刷新文件关联与图标缓存
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Function un.DataOptionPageCreate
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateCheckbox} 0 12u 100% 14u "$(MsgDeleteAppData)"
  Pop $DeleteAppDataCheckbox
  ${NSD_Uncheck} $DeleteAppDataCheckbox
  nsDialogs::Show
FunctionEnd

Function un.DataOptionPageLeave
  ${NSD_GetState} $DeleteAppDataCheckbox $DeleteAppDataState
FunctionEnd

Section "Uninstall"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"

  Delete "$INSTDIR\${EXE_NAME}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  ; 清理所有 xyz.byqy.flashmusic 注册表项
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\Classes\${APP_PROGID}"
  DeleteRegKey HKCU "Software\Classes\${APP_PLUGIN_PROGID}"
  DeleteRegKey HKCU "Software\Classes\.fmplugin"
  DeleteRegKey HKCU "${APP_CAP_KEY}"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${APP_ID}"
  DeleteRegValue HKCU "Software\Classes\.mp3\OpenWithProgids" "${APP_PROGID}"
  DeleteRegValue HKCU "Software\Classes\.flac\OpenWithProgids" "${APP_PROGID}"
  DeleteRegValue HKCU "Software\Classes\.wav\OpenWithProgids" "${APP_PROGID}"
  DeleteRegValue HKCU "Software\Classes\.m4a\OpenWithProgids" "${APP_PROGID}"
  DeleteRegValue HKCU "Software\Classes\.ogg\OpenWithProgids" "${APP_PROGID}"

  ; 仅当用户显式勾选「删除应用数据」时才清理配置目录
  ${If} $DeleteAppDataState == ${BST_CHECKED}
    RMDir /r "$APPDATA\${APP_ID}"
    RMDir /r "$LOCALAPPDATA\${APP_ID}"
  ${EndIf}

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
